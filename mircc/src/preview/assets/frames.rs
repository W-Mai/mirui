//! Animated `FRAMES` `.mirx` viewer sharing the declarative asset canvas with
//! exact single-frame stepping (`+1` / `-1`), timeline progress rail, zoom/pan,
//! true source-pixel grid, and live eyedropper.

use std::rc::Rc;

use mirui::core::cache::Handle;
use mirui::core::resource::SharedBytes;
use mirui::ecs::{Entity, MonoClock};
use mirui::render::font::FontManager;
use mirui::render::frames::{Frames, LiveFrames};
use mirui::render::mirx::MirxDecodeOptions;
use mirui::ui::widgets::{Image, Text};

use super::canvas::{
    AssetCanvasHost, AssetCanvasModel, AssetLoupeImage, asset_backdrop_view,
    asset_canvas_sync_system, asset_sprite_view, compute_snapshot, initial_stage_rect,
};
use super::{
    AssetBuildParams, AssetCanvasControl, GuestApp, GuestFlushDamage, asset_canvas_viewer_ui,
    format_bytes, new_guest_app,
};

struct FramesPlaybackState {
    live: LiveFrames,
    fps: f32,
    last_ns: u64,
    meta_entity: Option<Entity>,
    dims_label: String,
    control: AssetCanvasControl,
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

    let frame_count = pb.live.meta().frame_count;
    if frame_count <= 1 {
        return;
    }

    let changed = if manual_step != 0 {
        let current = pb.live.current_frame().unwrap_or(0);
        let target =
            (i64::from(current) + i64::from(manual_step)).rem_euclid(i64::from(frame_count)) as u32;
        pb.live.present(target).unwrap_or(false)
    } else if dt_ns > 0 {
        pb.live.advance_ns(dt_ns).unwrap_or(false)
    } else {
        false
    };

    if changed && let Some(target) = pb.live.current_frame() {
        {
            let mut st = pb.control.borrow_mut();
            st.frame_status = Some((target + 1, frame_count, pb.fps));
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
                frame_count,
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
    let player = Frames::from_payload_with(shared, MirxDecodeOptions::host())
        .map_err(|err| format!("failed to open FRAMES payload: {err}"))?
        .with_looping(true);

    let meta_info = player.meta();
    let timeline = player.timeline();
    let frame_count = meta_info.frame_count;
    let timescale_hz = meta_info.timescale_hz;
    let cycle_ticks = timeline.cycle_duration_ticks().max(1);
    let fps = ((f64::from(frame_count) * f64::from(timescale_hz)) / (cycle_ticks as f64)) as f32;

    let (live, tex) = player
        .into_live()
        .map_err(|err| format!("failed to wrap FRAMES texture: {err}"))?;
    let handle = Handle::new(tex);

    let initial_snap = {
        let mut st = params.control.borrow_mut();
        st.asset_size = Some((meta_info.width, meta_info.height));
        st.asset_extent = Some((f32::from(meta_info.width), f32::from(meta_info.height)));
        st.active_texture = Some(handle.clone());
        st.frame_status = Some((1, frame_count, fps));
        st.frame_rev = 0;
        st.pending_frame_step = 0;
        let stage_rect = initial_stage_rect(params.width, params.height, params.embedded_chrome);
        compute_snapshot(&mut st, stage_rect, false)
    };

    let dims_label = format!("{}×{}", meta_info.width, meta_info.height);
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
        live,
        fps,
        last_ns: 0,
        meta_entity,
        dims_label,
        control: Rc::clone(&params.control),
    });
    app.add_system(frames_playback_system::system());

    app.step();
    Ok((app, meta))
}
