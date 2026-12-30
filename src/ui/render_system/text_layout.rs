use crate::ecs::{Entity, World};
use crate::text::TextGeometry;
use crate::types::{Fixed, Rect, Transform, Transform3D};
use crate::ui::geometry::widget_render_geometry;
use crate::ui::layout::{LayoutStyleReader, SnapshotNode, SnapshotTree};
use crate::ui::widgets::text::Text;
use crate::ui::{self, Outputs, Style, Widget};

/// Stage at which a text widget failed to prepare its layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextLayoutStage {
    Measure,
    Layout,
}

/// Cause of a text preparation failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextLayoutFailureKind {
    Text(crate::text::TextLayoutError),
    FontStackCapacity { required: usize, limit: usize },
    PathBaselineBudget { required: usize, budget: usize },
    PathBaselineAllocation,
    PathBaseline,
    MissingLayout,
    OutputPublication,
}

/// The text widget and operation that stopped a layout pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextLayoutFailure {
    pub entity: Entity,
    pub stage: TextLayoutStage,
    pub kind: TextLayoutFailureKind,
}

impl TextLayoutFailure {
    pub(crate) const fn text(
        entity: Entity,
        stage: TextLayoutStage,
        error: crate::text::TextLayoutError,
    ) -> Self {
        Self {
            entity,
            stage,
            kind: TextLayoutFailureKind::Text(error),
        }
    }

    pub(crate) const fn font_stack(
        entity: Entity,
        stage: TextLayoutStage,
        required: usize,
        limit: usize,
    ) -> Self {
        Self {
            entity,
            stage,
            kind: TextLayoutFailureKind::FontStackCapacity { required, limit },
        }
    }

    pub(super) const fn baseline(
        entity: Entity,
        stage: TextLayoutStage,
        error: crate::text::baseline::PathBaselineError,
    ) -> Self {
        use crate::text::baseline::PathBaselineError;

        let kind = match error {
            PathBaselineError::CacheBudget { required, budget } => {
                TextLayoutFailureKind::PathBaselineBudget { required, budget }
            }
            PathBaselineError::Allocation => TextLayoutFailureKind::PathBaselineAllocation,
            _ => TextLayoutFailureKind::PathBaseline,
        };
        Self {
            entity,
            stage,
            kind,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum TextInputReuse {
    #[default]
    Disabled,
    CleanNodes,
    UnchangedInputs,
}

impl TextInputReuse {
    pub(super) fn enabled(self) -> bool {
        !matches!(self, Self::Disabled)
    }
}

pub(super) struct LaidOutText {
    pub(super) handle: crate::text::TextLayoutHandle,
    pub(super) measure: crate::text::TextMeasure,
}

type LabelLayoutResult = Result<Option<LaidOutText>, TextLayoutFailure>;
type InPlaceTextResult = Result<Option<InPlaceTextOutcome>, TextLayoutFailure>;

pub(super) struct InPlaceTextUpdate<'a> {
    pub(super) old_rect: Rect,
    pub(super) depends_w: bool,
    pub(super) depends_h: bool,
    pub(super) old_measure: crate::text::TextMeasure,
    pub(super) old_padded: (Fixed, Fixed),
    pub(super) resize_parent: Option<(&'a SnapshotTree, u32, usize)>,
}

#[derive(Clone, Copy)]
pub(super) struct InPlaceTextOutcome {
    pub(super) handle: crate::text::TextLayoutHandle,
    pub(super) new_rect: Rect,
    pub(super) new_padded: (Fixed, Fixed),
}

/// Measure and resolve a non-path, non-localized `Text` leaf in place using one
/// font-stack resolution and one typeface borrow. Returns `Ok(None)` when the
/// measured dimensions no longer fit the previous layout or eligible fixed-box
/// parent container.
pub(super) fn update_in_place_text_layout(
    world: &World,
    entity: Entity,
    update: InPlaceTextUpdate<'_>,
) -> InPlaceTextResult {
    let Some(text) = world.get::<Text>(entity) else {
        return Ok(None);
    };
    (text.layout.update_in_place)(text, world, entity, update)
}

// Constructing Text links all label layout passes. Nodes without a label
// still run the independent input layout pass.
pub(in crate::ui) struct TextLayoutOps {
    measure: fn(&Text, &World, Entity, &mut SnapshotNode) -> Result<(), TextLayoutFailure>,
    resolve: fn(&Text, &World, Entity, Fixed, TextInputReuse) -> LabelLayoutResult,
    update_in_place: fn(&Text, &World, Entity, InPlaceTextUpdate<'_>) -> InPlaceTextResult,
}

pub(in crate::ui) static TEXT_LAYOUT: TextLayoutOps = TextLayoutOps {
    measure: measure_text,
    resolve: layout_text,
    update_in_place: update_in_place_text,
};

fn update_in_place_text(
    text: &Text,
    world: &World,
    entity: Entity,
    update: InPlaceTextUpdate<'_>,
) -> InPlaceTextResult {
    let Some(style) = world.get::<Style>(entity) else {
        return Ok(None);
    };
    let Some(resource) = world.resource::<Outputs<TextGeometry>>() else {
        return Ok(None);
    };
    let stage = if update.depends_w {
        TextLayoutStage::Measure
    } else {
        TextLayoutStage::Layout
    };
    let typography = ui::Typography::inherited(world, entity, style);
    let Some(fonts) = ({
        let storage = resource.storage();
        storage.resolve_font_stack(
            world.resource::<crate::render::font::FontManager>(),
            typography.font_stack,
            typography.font_size,
            storage.layouts.limits().fallback_faces,
        )
    })
    .map_err(|error| TextLayoutFailure::font_stack(entity, stage, error.required, error.limit))?
    else {
        return Ok(None);
    };
    let content = text.resolve(world.resource());
    let metrics = fonts.metrics();
    let space_advance = fonts.space_advance();
    let language = text
        .paragraph()
        .language
        .as_ref()
        .map(crate::ui::widgets::LanguageTag::as_str);
    let font_fingerprint = fonts.layout_fingerprint(language, text.paragraph().shaping);
    let owner = text_layout_owner(entity);
    let needs_carets = resource.is_requested(entity);

    let mut storage = resource.storage_mut();
    if update.depends_w {
        #[cfg(test)]
        super::local_layout_tests::record_text_preparation(true);
        let unconstrained = text
            .paragraph()
            .layout_request(&content, metrics, space_advance, None)
            .with_needs_carets(needs_carets);
        let (measured, staged_slot) = storage
            .layouts
            .measure_cached_with_slot(owner, font_fingerprint, unconstrained, &fonts)
            .map_err(|error| TextLayoutFailure::text(entity, TextLayoutStage::Measure, error))?;
        let new_padded = crate::ui::widgets::text::padded_text_intrinsic_size(
            style,
            measured,
            metrics.line_height,
        );
        let needs_resize = new_padded.0 != update.old_padded.0
            || (update.depends_h && new_padded.1 != update.old_padded.1);
        let new_rect = if !needs_resize {
            update.old_rect
        } else if let Some((tree, parent_idx, child_offset)) = update.resize_parent
            && let Some(rect) =
                crate::ui::layout::snapshot_flex::solve_fixed_box_intrinsic_snapshot_leaf(
                    tree,
                    parent_idx,
                    child_offset,
                    &LayoutStyleReader::new(world),
                    new_padded.0,
                    new_padded.1,
                    true,
                )
        {
            rect
        } else {
            if let Some(slot) = staged_slot {
                storage.layouts.discard_staged_slot(slot);
            }
            return Ok(None);
        };
        let content_width = crate::ui::widgets::text::linear_text_content_rect(
            style,
            Rect {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                w: new_rect.w,
                h: Fixed::ZERO,
            },
            metrics.line_height,
        )
        .w;
        #[cfg(test)]
        super::local_layout_tests::record_text_preparation(false);
        let constrained = text
            .paragraph()
            .layout_request(&content, metrics, space_advance, Some(content_width))
            .with_needs_carets(needs_carets);
        let handle = storage
            .layouts
            .promote_staged_or_layout_cached(
                staged_slot,
                owner,
                font_fingerprint,
                constrained,
                &fonts,
            )
            .map_err(|error| TextLayoutFailure::text(entity, TextLayoutStage::Layout, error))?;
        let laid_out = storage
            .layouts
            .entry_measure(handle)
            .ok_or(TextLayoutFailure {
                entity,
                stage: TextLayoutStage::Layout,
                kind: TextLayoutFailureKind::MissingLayout,
            })?;
        if needs_resize {
            if laid_out != measured {
                return Ok(None);
            }
        } else if laid_out.width != update.old_measure.width
            || (update.depends_h && laid_out.height != update.old_measure.height)
        {
            return Ok(None);
        }
        Ok(Some(InPlaceTextOutcome {
            handle,
            new_rect,
            new_padded,
        }))
    } else {
        let content_width = crate::ui::widgets::text::linear_text_content_rect(
            style,
            Rect {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                w: update.old_rect.w,
                h: Fixed::ZERO,
            },
            metrics.line_height,
        )
        .w;
        #[cfg(test)]
        super::local_layout_tests::record_text_preparation(false);
        let constrained = text
            .paragraph()
            .layout_request(&content, metrics, space_advance, Some(content_width))
            .with_needs_carets(needs_carets);
        let handle = storage
            .layouts
            .layout_cached(owner, font_fingerprint, constrained, &fonts)
            .map_err(|error| TextLayoutFailure::text(entity, TextLayoutStage::Layout, error))?;
        let laid_out = storage
            .layouts
            .entry_measure(handle)
            .ok_or(TextLayoutFailure {
                entity,
                stage: TextLayoutStage::Layout,
                kind: TextLayoutFailureKind::MissingLayout,
            })?;
        if !update.depends_h {
            return Ok(Some(InPlaceTextOutcome {
                handle,
                new_rect: update.old_rect,
                new_padded: update.old_padded,
            }));
        }
        let new_padded = crate::ui::widgets::text::padded_text_intrinsic_size(
            style,
            laid_out,
            metrics.line_height,
        );
        let new_rect = if new_padded.1 == update.old_padded.1 {
            if laid_out.height != update.old_measure.height {
                return Ok(None);
            }
            update.old_rect
        } else if let Some((tree, parent_idx, child_offset)) = update.resize_parent
            && let Some(rect) =
                crate::ui::layout::snapshot_flex::solve_fixed_box_intrinsic_snapshot_leaf(
                    tree,
                    parent_idx,
                    child_offset,
                    &LayoutStyleReader::new(world),
                    new_padded.0,
                    new_padded.1,
                    false,
                )
            && rect.w == update.old_rect.w
        {
            rect
        } else {
            return Ok(None);
        };
        Ok(Some(InPlaceTextOutcome {
            handle,
            new_rect,
            new_padded,
        }))
    }
}

fn layout_text(
    text: &Text,
    world: &World,
    entity: Entity,
    width: Fixed,
    reuse_inputs: TextInputReuse,
) -> LabelLayoutResult {
    let Some(style) = world.get::<Style>(entity) else {
        return Ok(None);
    };
    let Some(resource) = world.resource::<Outputs<TextGeometry>>() else {
        return Ok(None);
    };
    let lh = super::resolve_padding_line_height(world, entity, style);
    let content_width = crate::ui::widgets::text::linear_text_content_rect(
        style,
        Rect {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            w: width,
            h: Fixed::ZERO,
        },
        lh,
    )
    .w;
    let needs_carets = resource.is_requested(entity);
    if reuse_inputs.enabled()
        && reuse_text_inputs(world, entity, reuse_inputs)
        && let Some(handle) = world.get::<crate::text::TextLayoutHandle>(entity).copied()
        && let Some(measure) = resource.storage_mut().layouts.reuse_layout(
            handle,
            text_layout_owner(entity),
            crate::types::fixed::to_textflow(content_width.max(Fixed::ZERO)),
            needs_carets,
        )
    {
        return Ok(Some(LaidOutText { handle, measure }));
    }
    #[cfg(test)]
    super::local_layout_tests::record_text_preparation(false);
    let typography = ui::Typography::inherited(world, entity, style);
    let Some(fonts) = ({
        let storage = resource.storage();
        storage.resolve_font_stack(
            world.resource::<crate::render::font::FontManager>(),
            typography.font_stack,
            typography.font_size,
            storage.layouts.limits().fallback_faces,
        )
    })
    .map_err(|error| {
        TextLayoutFailure::font_stack(entity, TextLayoutStage::Layout, error.required, error.limit)
    })?
    else {
        return Ok(None);
    };
    let content = text.resolve(world.resource());
    let metrics = fonts.metrics();
    let space_advance = fonts.space_advance();
    let text_path = world.get::<crate::text::TextPath>(entity).copied();
    let request = text
        .paragraph()
        .layout_request(
            &content,
            metrics,
            space_advance,
            text_path.is_none().then_some(content_width),
        )
        .with_needs_carets(needs_carets);
    let language = text
        .paragraph()
        .language
        .as_ref()
        .map(crate::ui::widgets::LanguageTag::as_str);
    let font_fingerprint = fonts.layout_fingerprint(language, text.paragraph().shaping);
    let handle = match text_path {
        Some(path) => {
            let mut storage = resource.storage_mut();
            if !storage.layouts.engine().is_full() {
                return Err(TextLayoutFailure::text(
                    entity,
                    TextLayoutStage::Layout,
                    crate::text::TextLayoutError::UnsupportedCapability,
                ));
            }
            let Some(paths) = world.resource::<crate::render::path::PathStore>() else {
                return Ok(None);
            };
            let crate::text::geometry::TextGeometryStorage {
                layouts,
                paths: baselines,
                ..
            } = &mut *storage;
            let line_limit = request.max_lines.min(layouts.limits().lines);
            baselines
                .with_lines(
                    paths,
                    path,
                    crate::text::baseline::DEFAULT_TOLERANCE,
                    line_limit,
                    |widths| {
                        let mut request = request;
                        request.max_lines = request.max_lines.min(widths.line_count());
                        request.line_widths = Some(widths);
                        layouts.layout_cached(
                            text_layout_owner(entity),
                            font_fingerprint,
                            request,
                            &fonts,
                        )
                    },
                )
                .map_err(|error| {
                    TextLayoutFailure::baseline(entity, TextLayoutStage::Layout, error)
                })?
                .map_err(|error| TextLayoutFailure::text(entity, TextLayoutStage::Layout, error))?
        }
        None => resource
            .storage_mut()
            .layouts
            .layout_cached(text_layout_owner(entity), font_fingerprint, request, &fonts)
            .map_err(|error| TextLayoutFailure::text(entity, TextLayoutStage::Layout, error))?,
    };
    let measure = resource
        .storage()
        .layouts
        .get(handle)
        .map(|layout| layout.measure())
        .ok_or(TextLayoutFailure {
            entity,
            stage: TextLayoutStage::Layout,
            kind: TextLayoutFailureKind::MissingLayout,
        })?;
    Ok(Some(LaidOutText { handle, measure }))
}

pub(super) fn prepare_input_layout(
    world: &mut World,
    entity: Entity,
    rect: Rect,
) -> Result<bool, TextLayoutFailure> {
    use ui::widgets::text_editing::geometry::{TextEditingLayoutHandle, prepare_layout};

    match prepare_layout(world, entity, rect)? {
        Some(handle) => {
            if world
                .get::<TextEditingLayoutHandle>(entity)
                .map(|value| value.0)
                != Some(handle)
            {
                world.insert(entity, TextEditingLayoutHandle(handle));
                return Ok(true);
            }
        }
        None => {
            return Ok(world.remove::<TextEditingLayoutHandle>(entity).is_some());
        }
    }
    Ok(false)
}

#[inline(never)]
pub(super) fn prepare_text_geometry(
    world: &mut World,
    entities: &[Entity],
) -> Result<bool, TextLayoutFailure> {
    let mut changed = false;
    if world.has_any_by_id(core::any::TypeId::of::<ui::widgets::TextEditing>()) {
        for &entity in entities {
            if !world.has::<ui::widgets::TextEditing>(entity)
                || crate::ui::branch::is_hidden_in_tree(world, entity)
            {
                continue;
            }
            let Some(rect) = world.get::<ui::ComputedRect>(entity).map(|rect| rect.0) else {
                continue;
            };
            changed |= prepare_input_layout(world, entity, rect)?;
        }
    }
    let check_caret_upgrade = world
        .resource::<Outputs<TextGeometry>>()
        .is_some_and(|outputs| outputs.has_requests());
    if check_caret_upgrade {
        for &entity in entities {
            let needs_upgrade = world
                .resource::<Outputs<TextGeometry>>()
                .is_some_and(|outputs| {
                    outputs.is_requested(entity)
                        && !crate::ui::branch::is_hidden_in_tree(world, entity)
                        && world
                            .get::<crate::text::TextLayoutHandle>(entity)
                            .is_some_and(|handle| {
                                !outputs.storage().layouts.entry_has_carets(*handle)
                            })
                });
            if !needs_upgrade {
                continue;
            }
            let resolved = {
                let (Some(text), Some(rect)) = (
                    world.get::<Text>(entity),
                    world.get::<ui::ComputedRect>(entity).map(|rect| rect.0),
                ) else {
                    continue;
                };
                (text.layout.resolve)(text, world, entity, rect.w, TextInputReuse::Disabled)?
            };
            if let Some(layout) = resolved {
                world.insert(entity, layout.handle);
                changed = true;
            }
        }
    }
    prepare_path_text_placements(world, entities)?;
    Ok(changed)
}

#[inline(never)]
pub(super) fn publish_text_geometry(
    world: &World,
    entities: &[Entity],
) -> Result<(), TextLayoutFailure> {
    use crate::text::baseline::{DEFAULT_TOLERANCE, PlacementKey};
    use crate::text::geometry::TextGeometryRecord;
    use crate::text::{TextLayoutHandle, TextPath};
    use crate::ui::widgets::text::{linear_text_content_rect, vertical_offset};

    let Some(outputs) = world.resource::<Outputs<TextGeometry>>() else {
        return Ok(());
    };
    if !outputs.has_requests() {
        return Ok(());
    }
    for &entity in entities {
        if !outputs.is_requested(entity) {
            continue;
        }
        let record = (|| {
            if crate::ui::branch::is_hidden_in_tree(world, entity) {
                return None;
            }
            let text = world.get::<Text>(entity)?;
            let style = world.get::<Style>(entity)?;
            let handle = world.get::<TextLayoutHandle>(entity).copied()?;
            let (rect, affine, projective) = widget_render_geometry(world, entity)?;
            let storage = outputs.storage();
            let layout = storage.layouts.get(handle)?;
            let typography = ui::Typography::inherited(world, entity, style);
            let fonts = storage
                .resolve_font_stack(
                    world.resource::<crate::render::font::FontManager>(),
                    typography.font_stack,
                    typography.font_size,
                    storage.layouts.limits().fallback_faces,
                )
                .ok()??;
            let metrics = fonts.metrics();
            let text_path = world.get::<TextPath>(entity).copied();
            let placement = match text_path {
                Some(path) => Some(PlacementKey::new(
                    entity,
                    handle,
                    path,
                    world
                        .resource::<crate::render::path::PathStore>()?
                        .revision(path.path())
                        .ok()?,
                    DEFAULT_TOLERANCE,
                )),
                None => None,
            };
            let local = Rect {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                w: rect.w,
                h: rect.h,
            };
            let mut content_rect = if text_path.is_some() {
                local
            } else {
                linear_text_content_rect(style, local, metrics.line_height)
            };
            if text_path.is_none() {
                content_rect.y += vertical_offset(
                    text.paragraph().vertical_align,
                    content_rect.h,
                    layout.measure().height,
                );
            }
            let transform = if projective.is_identity() {
                Transform3D::from(affine)
            } else {
                projective
            }
            .compose(&Transform3D::from(Transform::translate(rect.x, rect.y)));
            let caret_ready =
                placement.is_some_and(|key| storage.paths.caret_frames(key, |_| ()).is_some());
            Some(TextGeometryRecord {
                layout: handle,
                placement,
                metrics,
                content_rect,
                transform,
                text_path,
                caret_ready,
            })
        })();
        if let Some(record) = record {
            outputs
                .publish_text(entity, record)
                .map_err(|_| TextLayoutFailure {
                    entity,
                    stage: TextLayoutStage::Layout,
                    kind: TextLayoutFailureKind::OutputPublication,
                })?;
        } else {
            outputs.reset(entity);
        }
    }
    Ok(())
}

#[inline(never)]
fn prepare_path_text_placements(
    world: &World,
    entities: &[Entity],
) -> Result<(), TextLayoutFailure> {
    use crate::text::baseline::{DEFAULT_TOLERANCE, PathBaselineError, PlacementKey};
    use crate::text::{TextLayoutHandle, TextPath};

    let Some(outputs) = world.resource::<Outputs<TextGeometry>>() else {
        return Ok(());
    };
    let mut storage = outputs.storage_mut();
    let crate::text::geometry::TextGeometryStorage {
        layouts,
        paths: baselines,
        ..
    } = &mut *storage;
    baselines.begin_placements();
    if !world.has_any_by_id(core::any::TypeId::of::<TextPath>()) {
        return Ok(());
    }
    let (Some(_fonts), Some(paths)) = (
        world.resource::<crate::render::font::FontManager>(),
        world.resource::<crate::render::path::PathStore>(),
    ) else {
        return Ok(());
    };
    let key_for = |entity| -> Result<Option<(PlacementKey, TextLayoutHandle)>, TextLayoutFailure> {
        if !world.has::<crate::ui::widgets::Text>(entity)
            || crate::ui::branch::is_hidden_in_tree(world, entity)
        {
            return Ok(None);
        }
        let (Some(path), Some(handle)) = (
            world.get::<TextPath>(entity).copied(),
            world.get::<TextLayoutHandle>(entity).copied(),
        ) else {
            return Ok(None);
        };
        let revision = paths.revision(path.path()).map_err(|error| {
            TextLayoutFailure::baseline(
                entity,
                TextLayoutStage::Layout,
                PathBaselineError::Store(error),
            )
        })?;
        Ok(Some((
            PlacementKey::new(entity, handle, path, revision, DEFAULT_TOLERANCE),
            handle,
        )))
    };
    for &entity in entities {
        if let Some((key, _)) = key_for(entity)? {
            baselines.pin_placement(key);
        }
    }
    for &entity in entities {
        let Some((key, handle)) = key_for(entity)? else {
            continue;
        };
        let layout = layouts.get(handle).ok_or(TextLayoutFailure {
            entity,
            stage: TextLayoutStage::Layout,
            kind: TextLayoutFailureKind::MissingLayout,
        })?;
        baselines
            .prepare_glyph_frames(paths, key, &layout)
            .map_err(|error| TextLayoutFailure::baseline(entity, TextLayoutStage::Layout, error))?;
        // Caret storage is optional; exhausted interaction geometry does not discard glyphs.
        let _ = baselines.prepare_caret_frames(paths, key, &layout);
    }
    Ok(())
}

pub(crate) fn layout_text_subtree_snapshot(
    tree: &mut SnapshotTree,
    root_idx: u32,
    world: &mut World,
) -> Result<bool, TextLayoutFailure> {
    if (root_idx as usize) >= tree.nodes.len() {
        return Ok(false);
    }
    const INLINE: usize = 16;
    let mut inline = [0u32; INLINE];
    let mut inline_len = 1usize;
    inline[0] = root_idx;
    let mut overflow: alloc::vec::Vec<u32> = alloc::vec::Vec::new();
    let mut intrinsic_changed = false;
    while let Some(idx) = if let Some(v) = overflow.pop() {
        Some(v)
    } else if inline_len > 0 {
        inline_len -= 1;
        Some(inline[inline_len])
    } else {
        None
    } {
        let Some(node) = tree.get(idx) else {
            continue;
        };
        let entity = node.entity;
        let first_child = node.first_child;
        let child_count = u32::from(node.child_count);
        intrinsic_changed |=
            layout_text_node(tree.node_mut(idx), world, entity, TextInputReuse::Disabled)?;
        for child_idx in (first_child..first_child + child_count).rev() {
            if overflow.is_empty() && inline_len < INLINE {
                inline[inline_len] = child_idx;
                inline_len += 1;
            } else {
                overflow.push(child_idx);
            }
        }
    }
    Ok(intrinsic_changed)
}

pub(super) fn layout_text_tree(
    tree: &mut SnapshotTree,
    world: &mut World,
    reuse_inputs: TextInputReuse,
) -> Result<bool, TextLayoutFailure> {
    let has_text = world.has_any_by_id(core::any::TypeId::of::<Text>());
    let has_text_editing = world.has_any_by_id(core::any::TypeId::of::<ui::widgets::TextEditing>())
        || world.has_any_by_id(core::any::TypeId::of::<
            ui::widgets::text_editing::geometry::TextEditingLayoutHandle,
        >());
    let has_text_input = world.has_any_by_id(core::any::TypeId::of::<ui::widgets::TextInput>());
    if !has_text && !has_text_editing && !has_text_input {
        return Ok(false);
    }
    let mut intrinsic_changed = false;
    for dfs_pos in 0..tree.dfs_to_node().len() {
        let node_idx = tree.dfs_to_node()[dfs_pos];
        let entity = tree.node(node_idx).entity;
        intrinsic_changed |= layout_text_node_with_flags(
            tree.node_mut(node_idx),
            world,
            entity,
            reuse_inputs,
            has_text,
            has_text_editing,
            has_text_input,
        )?;
    }
    Ok(intrinsic_changed)
}

pub(super) fn layout_text_node(
    node: &mut SnapshotNode,
    world: &mut World,
    entity: Entity,
    reuse_inputs: TextInputReuse,
) -> Result<bool, TextLayoutFailure> {
    layout_text_node_with_flags(node, world, entity, reuse_inputs, true, true, true)
}

fn layout_text_node_with_flags(
    node: &mut SnapshotNode,
    world: &mut World,
    entity: Entity,
    reuse_inputs: TextInputReuse,
    has_text: bool,
    has_text_editing: bool,
    has_text_input: bool,
) -> Result<bool, TextLayoutFailure> {
    #[cfg(test)]
    super::local_layout_tests::record_input_visit(true);

    let mut intrinsic_changed = false;
    if has_text
        && let Some(text) = world.get::<Text>(entity)
        && let Some(layout) = (text.layout.resolve)(text, world, entity, node.rect.w, reuse_inputs)?
    {
        let measured = (layout.measure.width, layout.measure.height);
        let (width, height) = if world.get::<crate::text::TextPath>(entity).is_none() {
            let (padded_w, padded_h) = world.get::<Style>(entity).map_or(measured, |style| {
                let lh = super::resolve_padding_line_height(world, entity, style);
                crate::ui::widgets::text::padded_text_intrinsic_size(style, layout.measure, lh)
            });
            // Keep the unconstrained single-line width as the intrinsic width
            // floor so wrapping to a constrained rect updates height without
            // shrinking `rect.w` below the width `layout_text` aligned against.
            let next_w = node
                .intrinsic_width()
                .map_or(padded_w, |current| current.max(padded_w));
            (next_w, padded_h)
        } else {
            measured
        };
        intrinsic_changed =
            node.intrinsic_width() != Some(width) || node.intrinsic_height() != Some(height);
        node.set_intrinsic_size(width, height);
        if world.get::<crate::text::TextLayoutHandle>(entity) != Some(&layout.handle) {
            world.insert(entity, layout.handle);
        }
    }
    if has_text_editing {
        prepare_input_layout(world, entity, node.rect)?;
    }
    if has_text_input
        && let Some(ti) = world.get::<ui::widgets::TextInput>(entity)
        && ti.is_auto_grow()
        && let Some(style) = world.get::<Style>(entity)
        && LayoutStyleReader::new(world)
            .style_from(entity, &style.layout)
            .height
            == crate::types::Dimension::Auto
        && let Some(handle) = world
            .get::<ui::widgets::text_editing::geometry::TextEditingLayoutHandle>(entity)
            .map(|h| h.0)
        && let Some(outputs) = world.resource::<Outputs<TextGeometry>>()
        && let Some(layout) = outputs.storage().layouts.get(handle)
    {
        let actual_lines = layout.lines().len().max(1).min(usize::from(u8::MAX)) as u8;
        let desired_rows = actual_lines.clamp(ti.effective_min_lines(), ti.effective_max_lines());
        let typography = ui::Typography::inherited(world, entity, style);
        if let Some(font) =
            crate::render::font::resolve_or_default(world, typography.font_stack.primary())
        {
            let ppem = font.ppem_for(typography.font_size);
            let line_height = font.metrics(ppem).line_height;
            let auto_pad = ui::widgets::text_editing::geometry::auto_height_padding(line_height);
            let pad = |side: crate::types::Dimension| match side {
                crate::types::Dimension::Px(value) => value.max(Fixed::ZERO),
                crate::types::Dimension::Em(em) => (em * line_height).max(Fixed::ZERO),
                _ => auto_pad,
            };
            let bw2 = style.border_inset() * Fixed::from_int(2);
            let desired_h = line_height * i32::from(desired_rows)
                + pad(style.layout.padding.top)
                + pad(style.layout.padding.bottom)
                + bw2;
            if node.intrinsic_height() != Some(desired_h) {
                node.set_intrinsic_height(desired_h);
                intrinsic_changed = true;
            }
        }
    }
    Ok(intrinsic_changed)
}

pub(crate) fn apply_text_intrinsic(
    world: &World,
    entity: Entity,
    node: &mut SnapshotNode,
) -> Result<(), TextLayoutFailure> {
    let Some(text) = world.get::<Text>(entity) else {
        return Ok(());
    };
    (text.layout.measure)(text, world, entity, node)
}

fn measure_text(
    text: &Text,
    world: &World,
    entity: Entity,
    node: &mut SnapshotNode,
) -> Result<(), TextLayoutFailure> {
    #[cfg(test)]
    super::local_layout_tests::record_text_preparation(true);
    let style = world.get::<Style>(entity).expect("text widget style");
    let Some(cache) = world.resource::<Outputs<TextGeometry>>() else {
        return Ok(());
    };
    let typography = ui::Typography::inherited(world, entity, style);
    let Some(fonts) = ({
        let storage = cache.storage();
        storage.resolve_font_stack(
            world.resource::<crate::render::font::FontManager>(),
            typography.font_stack,
            typography.font_size,
            storage.layouts.limits().fallback_faces,
        )
    })
    .map_err(|error| {
        TextLayoutFailure::font_stack(
            entity,
            TextLayoutStage::Measure,
            error.required,
            error.limit,
        )
    })?
    else {
        return Ok(());
    };
    let content = text.resolve(world.resource());
    let metrics = fonts.metrics();
    let space_advance = fonts.space_advance();
    let text_path = world.get::<crate::text::TextPath>(entity).copied();
    let request = text
        .paragraph()
        .layout_request(&content, metrics, space_advance, None)
        .with_needs_carets(cache.is_requested(entity));
    let language = text
        .paragraph()
        .language
        .as_ref()
        .map(crate::ui::widgets::LanguageTag::as_str);
    let font_fingerprint = fonts.layout_fingerprint(language, text.paragraph().shaping);
    let measure = match text_path {
        Some(path) => {
            let mut storage = cache.storage_mut();
            if !storage.layouts.engine().is_full() {
                return Err(TextLayoutFailure::text(
                    entity,
                    TextLayoutStage::Measure,
                    crate::text::TextLayoutError::UnsupportedCapability,
                ));
            }
            let Some(paths) = world.resource::<crate::render::path::PathStore>() else {
                return Ok(());
            };
            let crate::text::geometry::TextGeometryStorage {
                layouts,
                paths: baselines,
                ..
            } = &mut *storage;
            let line_limit = request.max_lines.min(layouts.limits().lines);
            baselines
                .with_lines(
                    paths,
                    path,
                    crate::text::baseline::DEFAULT_TOLERANCE,
                    line_limit,
                    |widths| {
                        let mut request = request;
                        request.max_lines = request.max_lines.min(widths.line_count());
                        request.line_widths = Some(widths);
                        layouts.measure_cached(
                            text_layout_owner(entity),
                            font_fingerprint,
                            request,
                            &fonts,
                        )
                    },
                )
                .map_err(|error| {
                    TextLayoutFailure::baseline(entity, TextLayoutStage::Measure, error)
                })?
                .map_err(|error| TextLayoutFailure::text(entity, TextLayoutStage::Measure, error))?
        }
        None => cache
            .storage_mut()
            .layouts
            .measure_cached(text_layout_owner(entity), font_fingerprint, request, &fonts)
            .map_err(|error| TextLayoutFailure::text(entity, TextLayoutStage::Measure, error))?,
    };
    let (width, height) = if text_path.is_none() {
        crate::ui::widgets::text::padded_text_intrinsic_size(style, measure, metrics.line_height)
    } else {
        (measure.width, measure.height)
    };
    node.set_intrinsic_size(width, height);
    Ok(())
}

pub(super) fn text_layout_owner(entity: Entity) -> u64 {
    u64::from(entity.id) | (u64::from(entity.generation) << 32)
}

pub(super) fn reuse_text_inputs(world: &World, entity: Entity, reuse: TextInputReuse) -> bool {
    (matches!(reuse, TextInputReuse::UnchangedInputs) || !world.has::<ui::dirty::Dirty>(entity))
        && !world.has::<crate::text::TextPath>(entity)
        && world
            .get::<crate::ui::widgets::Text>(entity)
            .is_some_and(|text| !text.is_localized())
}

pub(super) fn reuse_text_intrinsic(
    world: &World,
    entity: Entity,
    style: &Style,
    node: &mut SnapshotNode,
    settled_intrinsic: Option<(Fixed, Fixed)>,
) -> bool {
    let Some(cache) = world.resource::<Outputs<TextGeometry>>() else {
        return false;
    };
    let Some(measure) = cache
        .storage_mut()
        .layouts
        .reuse_measurement(text_layout_owner(entity))
    else {
        return false;
    };
    let lh = super::resolve_padding_line_height(world, entity, style);
    let (width, height) = crate::ui::widgets::text::padded_text_intrinsic_size(style, measure, lh);
    // Preserve the previously settled wrapped height while authored inputs are
    // unchanged so clean wrapped Text does not bounce back to single-line
    // height and force a redundant second full compute_layout pass.
    let height = match settled_intrinsic {
        Some((settled_w, settled_h)) if settled_w == width => settled_h,
        _ => height,
    };
    node.set_intrinsic_size(width, height);
    true
}

pub(super) fn visible_text_owner(world: &World, visible_entities: &[Entity], owner: u64) -> bool {
    let entity = Entity {
        id: owner as u32,
        generation: (owner >> 32) as u32,
    };
    visible_entities
        .binary_search_by_key(&(entity.id, entity.generation), |candidate| {
            (candidate.id, candidate.generation)
        })
        .is_ok()
        && world.get::<Widget>(entity).is_some()
        && world.get::<Style>(entity).is_some()
}

pub(super) fn apply_input_intrinsic(
    world: &World,
    entity: Entity,
    style: &Style,
    node: &mut SnapshotNode,
) {
    ui::widgets::text_editing::geometry::apply_intrinsic(world, entity, style, node);
}

pub(super) fn apply_static_glyph_intrinsic(
    world: &World,
    entity: Entity,
    style: &Style,
    node: &mut SnapshotNode,
) {
    let Some(run) = world.get::<crate::ui::widgets::StaticGlyphRun>(entity) else {
        return;
    };
    let typography = ui::Typography::inherited(world, entity, style);
    let Some(font) =
        crate::render::font::resolve_or_default(world, typography.font_stack.primary())
    else {
        return;
    };
    let ppem = font.ppem_for(typography.font_size);
    let metrics = font.metrics(ppem);
    let (width, height) = run.measure(metrics.line_height);
    let (width, height) = crate::ui::widgets::text::padded_text_intrinsic_size(
        style,
        crate::text::TextMeasure { width, height },
        metrics.line_height,
    );
    node.set_intrinsic_size(width, height);
}
