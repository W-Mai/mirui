//! Hardware display synchronization (`--device`) and unified widget inspection
//! tree extraction for both local Guest `World`s and live connected `mirui-live` devices.

#[cfg(any(feature = "live", test))]
use std::collections::HashMap;

use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::widgets::{Canvas, Text};
use mirui::ui::{Children, ComputedRect, InteractionFeedback, NamedId, Style};

use super::config::{PhysicalDisplaySpec, PreviewColorFormat};

/// Simplified widget category for 2D X-Ray and 3D Exploded View inspection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectNodeKind {
    #[default]
    Container,
    Text,
    Interactive,
    Canvas,
    Other,
}

impl InspectNodeKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Container => "Container",
            Self::Text => "Text",
            Self::Interactive => "Control",
            Self::Canvas => "Canvas",
            Self::Other => "Widget",
        }
    }

    pub const fn from_wire_u8(v: u8) -> Self {
        match v {
            0 => Self::Container,
            1 => Self::Text,
            2 => Self::Interactive,
            3 => Self::Canvas,
            _ => Self::Other,
        }
    }
}

/// One node in the active UI layout hierarchy (from local Guest `World` or live `--device`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectNode {
    pub entity_id: u32,
    pub parent_id: u32,
    pub depth: u16,
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
    pub pad: [u8; 4],
    pub kind: InspectNodeKind,
    pub id_label: String,
    pub text_snippet: String,
}

/// Display geometry & identity snapshot pulled from a connected `mirui-live` device (`Welcome`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedDeviceInfo {
    pub device_name: String,
    pub transport_label: String,
    pub logical_size: (u16, u16),
    pub physical: PhysicalDisplaySpec,
    pub format: PreviewColorFormat,
    pub rotation: u8,
    pub shell_kind: u8,
    pub shell_housing_rgba: [u8; 4],
    pub shell_accent_rgba: [u8; 4],
    pub has_screenshot: bool,
}

/// Walk a local Guest `World` from `root` and populate `out` in pre-order with tree depth.
pub(crate) fn collect_world_inspect_nodes(world: &World, root: Entity, out: &mut Vec<InspectNode>) {
    out.clear();
    let mut stack: Vec<(Entity, u32, u16)> = vec![(root, 0, 0)];
    while let Some((entity, parent_id, depth)) = stack.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            for &child in children.0.iter().rev() {
                stack.push((child, entity.id, depth.saturating_add(1)));
            }
        }
        if entity == root {
            continue;
        }
        let Some(rect) = world.get::<ComputedRect>(entity).map(|r| r.0) else {
            continue;
        };
        let w = rect.w.to_int().clamp(0, i32::from(u16::MAX)) as u16;
        let h = rect.h.to_int().clamp(0, i32::from(u16::MAX)) as u16;
        if w == 0 || h == 0 {
            continue;
        }
        let pad = world
            .get::<Style>(entity)
            .map(|s| {
                let p = &s.layout.padding;
                [
                    p.top.resolve_or(rect.h, Fixed::ZERO).to_int().clamp(0, 255) as u8,
                    p.right
                        .resolve_or(rect.w, Fixed::ZERO)
                        .to_int()
                        .clamp(0, 255) as u8,
                    p.bottom
                        .resolve_or(rect.h, Fixed::ZERO)
                        .to_int()
                        .clamp(0, 255) as u8,
                    p.left
                        .resolve_or(rect.w, Fixed::ZERO)
                        .to_int()
                        .clamp(0, 255) as u8,
                ]
            })
            .unwrap_or([0; 4]);
        let kind = if world.get::<Text>(entity).is_some() {
            InspectNodeKind::Text
        } else if world.get::<Canvas>(entity).is_some() {
            InspectNodeKind::Canvas
        } else if world.get::<InteractionFeedback>(entity).is_some() {
            InspectNodeKind::Interactive
        } else if world
            .get::<Children>(entity)
            .is_some_and(|c| !c.0.is_empty())
        {
            InspectNodeKind::Container
        } else {
            InspectNodeKind::Other
        };
        let id_label = world
            .get::<NamedId>(entity)
            .map(|n| n.as_str().to_string())
            .unwrap_or_default();
        let i18n = world.resource::<mirui::core::i18n::I18n>();
        let text_snippet = world
            .get::<Text>(entity)
            .map(|t| {
                let resolved = t.resolve(i18n);
                truncate_snippet(resolved.as_ref(), 40)
            })
            .unwrap_or_default();
        out.push(InspectNode {
            entity_id: entity.id,
            parent_id,
            depth: depth.max(1),
            x: rect
                .x
                .to_int()
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            y: rect
                .y
                .to_int()
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            w,
            h,
            pad,
            kind,
            id_label,
            text_snippet,
        });
    }
}

fn truncate_snippet(raw: &str, max_chars: usize) -> String {
    let single: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max_chars + 1)
        .collect();
    let trimmed = single.trim();
    if trimmed.chars().count() > max_chars {
        let mut s: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    } else {
        trimmed.to_string()
    }
}

/// Reconstruct hierarchical `depth` from flat `(entity_id, parent_id)` pairs reported by hardware `QueryLayout`.
#[cfg(any(feature = "live", test))]
pub(crate) fn compute_depths_from_parents(nodes: &mut [InspectNode]) {
    let parent_map: HashMap<u32, u32> = nodes.iter().map(|n| (n.entity_id, n.parent_id)).collect();
    for node in nodes.iter_mut() {
        let mut depth = 1u16;
        let mut cur = node.parent_id;
        let mut hops = 0u16;
        while cur != 0 && hops < 32 {
            if let Some(&next) = parent_map.get(&cur) {
                depth = depth.saturating_add(1);
                cur = next;
                hops += 1;
            } else {
                break;
            }
        }
        node.depth = depth;
    }
}

#[cfg(feature = "live")]
pub(crate) struct LiveDeviceBridge {
    session: Box<dyn crate::live::LiveSession>,
    timeout: std::time::Duration,
    synced: SyncedDeviceInfo,
}

#[cfg(feature = "live")]
impl LiveDeviceBridge {
    pub(crate) fn connect(
        device: Option<&str>,
        bridge: Option<&str>,
        timeout_ms: u64,
    ) -> Result<Self, String> {
        let timeout = std::time::Duration::from_millis(timeout_ms.max(250));
        let port = match device {
            Some("") | Some("auto") => None,
            other => other,
        };
        let session = crate::live::connect_session(port, bridge, timeout, None)?;
        let synced = synced_from_device_info(session.device_info(), session.transport_label());
        Ok(Self {
            session,
            timeout,
            synced,
        })
    }

    pub(crate) fn synced_info(&self) -> &SyncedDeviceInfo {
        &self.synced
    }

    pub(crate) fn query_inspect_nodes(&mut self, out: &mut Vec<InspectNode>) -> Result<(), String> {
        let snap = self.session.query_layout(self.timeout)?;
        out.clear();
        out.reserve(snap.nodes.len());
        for n in snap.nodes {
            if n.rect.w == 0 || n.rect.h == 0 {
                continue;
            }
            out.push(InspectNode {
                entity_id: n.entity_id,
                parent_id: n.parent_id,
                depth: 1,
                x: n.rect.x,
                y: n.rect.y,
                w: n.rect.w,
                h: n.rect.h,
                pad: n.pad,
                kind: InspectNodeKind::from_wire_u8(n.kind),
                id_label: String::new(),
                text_snippet: String::new(),
            });
        }
        compute_depths_from_parents(out);
        Ok(())
    }

    /// Capture live hardware framebuffer pixels (`QueryFramebuffer` with RLE)
    /// when the device advertises `Caps::SCREENSHOT`.
    pub(crate) fn query_framebuffer_rgba(&mut self) -> Result<(u16, u16, Vec<u8>), String> {
        if !self.synced.has_screenshot {
            return Err("device does not advertise SCREENSHOT capability".to_string());
        }
        let fb = self
            .session
            .query_framebuffer(mirui_live::wire::FrameEncoding::Rle, self.timeout)?;
        Ok((fb.width, fb.height, fb.rgba))
    }

    pub(crate) fn send_pointer(
        &mut self,
        kind: mirui_live::wire::PointerEventKind,
        x: i16,
        y: i16,
    ) -> Result<(), String> {
        self.session.send_pointer(kind, x, y)
    }

    pub(crate) fn set_theme(&mut self, dark: bool) -> Result<(), String> {
        self.session.set_theme(dark, "studio")
    }

    pub(crate) fn set_xray(&mut self, enabled: bool) -> Result<(), String> {
        let state = if enabled {
            mirui_live::wire::XrayState {
                flags: mirui_live::wire::XRAY_FLAG_ENABLED
                    | mirui_live::wire::XRAY_FLAG_ALL_BOXES
                    | mirui_live::wire::XRAY_FLAG_SHOW_PADDING,
                ..mirui_live::wire::XrayState::empty()
            }
        } else {
            mirui_live::wire::XrayState::empty()
        };
        self.session.set_xray(&state)
    }
}

#[cfg(feature = "live")]
fn synced_from_device_info(
    info: &mirui_live::host::DeviceInfo,
    transport_label: &str,
) -> SyncedDeviceInfo {
    let has_safe = info.safe_insets.iter().any(|&v| v > 0);
    SyncedDeviceInfo {
        device_name: info.device_name.clone(),
        transport_label: transport_label.to_string(),
        logical_size: (info.viewport_w.max(1), info.viewport_h.max(1)),
        physical: PhysicalDisplaySpec {
            scale_q8: info.scale_q8,
            screen_radius: info.screen_radius,
            screen_insets: info.screen_insets,
            safe_insets: has_safe.then_some(info.safe_insets),
        },
        format: PreviewColorFormat::from_wire(info.color_format),
        rotation: info.rotation,
        shell_kind: info.shell.map_or(0, |s| s.kind as u8),
        shell_housing_rgba: info.shell.map_or([0; 4], |s| s.housing_rgba),
        shell_accent_rgba: info.shell.map_or([0; 4], |s| s.accent_rgba),
        has_screenshot: info.caps.contains(mirui_live::wire::Caps::SCREENSHOT),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/preview/device_sync.rs"]
mod tests;
