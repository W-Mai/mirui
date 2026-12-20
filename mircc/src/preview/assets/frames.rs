//! Animated `FRAMES` `.mirx` viewer sharing the declarative asset canvas with
//! exact single-frame stepping (`+1` / `-1`), timeline progress rail, zoom/pan,
//! true source-pixel grid, and live eyedropper.

use std::rc::Rc;

use mirui::core::cache::Handle;
use mirui::core::resource::SharedBytes;
use mirui::ecs::{Entity, MonoClock};
use mirui::render::font::FontManager;
use mirui::render::mirx_frames::{MirxFramesPlan, MirxFramesStorage};
use mirui::render::texture::{AlignedBytes, MirxTextureOptions, SharedTexturePixels, Texture};
use mirui::ui::widgets::{Image, Text};
use mirx::frames::{FrameCursor, FrameGroupSlot, OwnedFramesPlaybackPlan, OwnedPlaybackStorage};
use mirx::image::BufferRequirements;
use mirx::reader::PayloadLimits;

use super::canvas::{
    AssetCanvasHost, AssetCanvasModel, AssetLoupeImage, asset_backdrop_view,
    asset_canvas_sync_system, asset_sprite_view, compute_snapshot, initial_stage_rect,
};
use super::{
    AssetBuildParams, AssetCanvasControl, GuestApp, GuestFlushDamage, asset_canvas_viewer_ui,
    format_bytes, new_guest_app,
};

struct FramesPlaybackState {
    plan: OwnedFramesPlaybackPlan<SharedBytes>,
    groups: Vec<FrameGroupSlot>,
    canvas: SharedTexturePixels,
    workspace: AlignedBytes,
    backup: AlignedBytes,
    cursor: FrameCursor,
    timescale_hz: u32,
    cycle_ticks: u64,
    frame_count: u32,
    fps: f32,
    last_ns: u64,
    elapsed_scaled: u128,
    current_frame: u32,
    meta_entity: Option<Entity>,
    dims_label: String,
    control: AssetCanvasControl,
}

fn alloc_aligned(req: BufferRequirements) -> Result<AlignedBytes, String> {
    AlignedBytes::zeroed(req.byte_len(), req.base_alignment().get() as usize)
        .ok_or_else(|| "failed to allocate aligned playback buffer".to_string())
}

#[mirui::system(order = Animation)]
fn frames_playback_system(
    clock: res!(MonoClock),
    playback: res!(mut FramesPlaybackState),
    texts: query!(mut Text),
    loupes: query!(mut Image; with AssetLoupeImage;),
) {
    let pb = &mut *playback;
    let manual_step = {
        let mut st = pb.control.borrow_mut();
        let step = st.pending_frame_step;
        st.pending_frame_step = 0;
        step
    };

    let now_ns = clock.now_ns();
    let dt_ns = now_ns.saturating_sub(pb.last_ns);
    pb.last_ns = now_ns;

    if pb.frame_count <= 1 {
        return;
    }

    let canvas = pb.canvas.clone();
    let updated_target: Option<u32> = if manual_step != 0 {
        let target = (i64::from(pb.current_frame) + i64::from(manual_step))
            .rem_euclid(i64::from(pb.frame_count)) as u32;
        canvas
            .update(|canvas_bytes| {
                let mut session = pb
                    .plan
                    .bind(
                        OwnedPlaybackStorage {
                            groups: &mut pb.groups,
                            canvas: canvas_bytes,
                            workspace: pb.workspace.as_mut_slice(),
                            backup: pb.backup.as_mut_slice(),
                        },
                        &pb.cursor,
                    )
                    .ok()?;
                session.present(target).ok()?;
                pb.cursor = session.cursor();
                pb.current_frame = target;
                // Keep timeline accumulator aligned with the manually stepped frame.
                let approx_tick = (u128::from(pb.cycle_ticks) * u128::from(target))
                    / u128::from(pb.frame_count.max(1));
                pb.elapsed_scaled = approx_tick;
                Some(target)
            })
            .flatten()
    } else if dt_ns > 0 && pb.cycle_ticks > 0 {
        let delta_ticks = (u128::from(dt_ns) * u128::from(pb.timescale_hz)) / 1_000_000_000u128;
        if delta_ticks == 0 {
            None
        } else {
            pb.elapsed_scaled = pb.elapsed_scaled.saturating_add(delta_ticks);
            let within_cycle = (pb.elapsed_scaled % u128::from(pb.cycle_ticks)) as u64;
            canvas
                .update(|canvas_bytes| {
                    let mut session = pb
                        .plan
                        .bind(
                            OwnedPlaybackStorage {
                                groups: &mut pb.groups,
                                canvas: canvas_bytes,
                                workspace: pb.workspace.as_mut_slice(),
                                backup: pb.backup.as_mut_slice(),
                            },
                            &pb.cursor,
                        )
                        .ok()?;
                    let pos = session.frames().timeline().locate(within_cycle)?;
                    let target = pos.frame();
                    if target == pb.current_frame {
                        return None;
                    }
                    session.present(target).ok()?;
                    pb.cursor = session.cursor();
                    pb.current_frame = target;
                    Some(target)
                })
                .flatten()
        }
    } else {
        None
    };

    if let Some(target) = updated_target {
        {
            let mut st = pb.control.borrow_mut();
            st.frame_status = Some((target + 1, pb.frame_count, pb.fps));
            st.frame_rev = st.frame_rev.wrapping_add(1);
        }
        for mut image in loupes {
            image.set_changed();
        }
        if let Some(meta_ent) = pb.meta_entity
            && let Some(mut text) = texts.get(meta_ent)
        {
            text.set_content(format!(
                "Frame {}/{} · {}",
                target + 1,
                pb.frame_count,
                pb.dims_label
            ));
        }
    }
}

pub(super) fn build_frames_viewer_app(
    payload: &[u8],
    params: &AssetBuildParams<'_>,
    fonts: FontManager,
    flushed: GuestFlushDamage,
) -> Result<(GuestApp, String), String> {
    let shared: SharedBytes = Rc::<[u8]>::from(payload).into();
    let owned_for_retain = shared.clone();
    let frames = mirx::frames::FramesView::open(&shared, &PayloadLimits::HOST)
        .map_err(|err| format!("failed to open FRAMES payload: {err:?}"))?;

    let group_len = frames.group_workspace_len();
    let mut planning_groups: Vec<Option<mirx::image::UnitGroup<'_>>> = vec![None; group_len];
    let plan = MirxFramesPlan::from_frames_view(
        frames,
        MirxTextureOptions::default(),
        &mut planning_groups,
    )
    .map_err(|err| format!("failed to plan FRAMES playback: {err:?}"))?;

    let meta_tex = plan.meta();
    let timeline = plan.timeline();
    let frame_count = timeline.frame_count();
    let timescale_hz = timeline.timescale_hz();
    let cycle_ticks = timeline.cycle_duration_ticks().max(1);
    let fps = ((f64::from(frame_count) * f64::from(timescale_hz)) / (cycle_ticks as f64)) as f32;

    let mut canvas_bytes = alloc_aligned(plan.canvas_requirements())?;
    let mut workspace = alloc_aligned(plan.workspace_requirements())?;
    let mut backup = alloc_aligned(plan.backup_requirements())?;
    let mut session = plan
        .bind(MirxFramesStorage {
            groups: &mut planning_groups,
            canvas: canvas_bytes.as_mut_slice(),
            workspace: workspace.as_mut_slice(),
            backup: backup.as_mut_slice(),
        })
        .map_err(|err| format!("failed to bind FRAMES session: {err:?}"))?;
    session
        .present(0)
        .map_err(|err| format!("failed to decode frame 0: {err:?}"))?;
    let cursor = session.cursor();
    drop(planning_groups);

    let group_slots = plan.group_workspace_len();
    let owned_plan = plan
        .retain(owned_for_retain)
        .map_err(|err| format!("failed to retain owned FRAMES plan: {err:?}"))?;
    let groups = vec![FrameGroupSlot::default(); group_slots];
    let canvas = SharedTexturePixels::new(canvas_bytes);
    let tex = Texture::from_shared_pixels(
        canvas.clone(),
        meta_tex.width,
        meta_tex.height,
        meta_tex.format,
    )
    .map_err(|err| format!("failed to wrap FRAMES texture: {err:?}"))?;
    let handle = Handle::new(tex);

    let initial_snap = {
        let mut st = params.control.borrow_mut();
        st.asset_size = Some((meta_tex.width, meta_tex.height));
        st.asset_extent = Some((f32::from(meta_tex.width), f32::from(meta_tex.height)));
        st.active_texture = Some(handle.clone());
        st.frame_status = Some((1, frame_count, fps));
        st.frame_rev = 0;
        st.pending_frame_step = 0;
        let stage_rect = initial_stage_rect(params.width, params.height, params.embedded_chrome);
        compute_snapshot(&mut st, stage_rect, false)
    };

    let dims_label = format!("{}×{}", meta_tex.width, meta_tex.height);
    let fps_chip = format!("{fps:.1} fps");
    let size_chip = format_bytes(payload.len());
    let primary_meta = format!("Frame 1/{frame_count} · {dims_label}");
    let meta = format!("FRAMES · 1/{frame_count} · {dims_label} · {fps_chip}");

    let mut app = new_guest_app(
        params.width,
        params.height,
        params.format,
        params.theme,
        fonts,
        flushed,
    );
    app.with_widget(asset_backdrop_view::view());
    app.with_widget(asset_sprite_view::view());
    let model = app
        .add_model(AssetCanvasModel::from_snapshot(initial_snap))
        .finish();
    app.add_resource(AssetCanvasHost::new(
        Rc::clone(&params.control),
        model.clone(),
        params.embedded_chrome,
        false,
        initial_snap,
    ));
    app.add_system(asset_canvas_sync_system::system());

    let root = app.spawn_root().id();
    app.compose(
        root,
        asset_canvas_viewer_ui(
            params.embedded_chrome,
            "FRAMES".to_string(),
            primary_meta,
            vec![fps_chip, size_chip],
            handle,
            Some(frame_count),
            model,
        ),
    );
    let meta_entity = app.find_by_id("asset_meta");

    app.add_resource(FramesPlaybackState {
        plan: owned_plan,
        groups,
        canvas,
        workspace,
        backup,
        cursor,
        timescale_hz,
        cycle_ticks,
        frame_count,
        fps,
        last_ns: 0,
        elapsed_scaled: 0,
        current_frame: 0,
        meta_entity,
        dims_label,
        control: Rc::clone(&params.control),
    });
    app.add_system(frames_playback_system::system());

    app.step();
    Ok((app, meta))
}
