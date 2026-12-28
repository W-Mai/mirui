//! Static assets, demo seed tables, and `ShowcaseTree` source for `tui_showcase`.

use crate::prelude::*;
use crate::render::texture::{ColorFormat, Texture};
use crate::ui::widgets::{ImageSource, TextAlign};

pub(crate) const SAMPLE_RUST_SOURCE: &str = r#"//! Built-in virtualized CodeEditor (GUI + TUI + no_std)
pub fn render_frame(grid: &mut Grid, aspect: Fixed) -> usize {
    let mut drawn = 0usize;
    /* nested /* block */ comment */
    let greeting = "mirui 你好 👍🏽";
    if aspect > Fixed::ONE {
        drawn += oops_unresolved_symbol(grid, greeting);
    }
    for row in 0..grid.rows() {
        grid.flush_row(row);
    }
    drawn
}
"#;

pub(crate) const MAX_COMPLETIONS: usize = 5;

const EMBLEM_W: usize = 32;
const EMBLEM_H: usize = 16;

const fn build_emblem_rgba() -> [u8; EMBLEM_W * EMBLEM_H * 4] {
    let mut buf = [0u8; EMBLEM_W * EMBLEM_H * 4];
    let mut y = 0;
    while y < EMBLEM_H {
        let mut x = 0;
        while x < EMBLEM_W {
            let dx = x as i32 - (EMBLEM_W as i32 / 2);
            let dy = (y as i32 - (EMBLEM_H as i32 / 2)) * 2;
            let dist2 = dx * dx + dy * dy;
            let idx = (y * EMBLEM_W + x) * 4;
            let (r, g, b) = if dist2 <= 42 {
                (96, 175, 255)
            } else if dist2 <= 78 {
                (140, 214, 232)
            } else {
                (
                    (28 + x * 2) as u8,
                    (32 + y * 3) as u8,
                    (52 + x + y * 2) as u8,
                )
            };
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = 255;
            x += 1;
        }
        y += 1;
    }
    buf
}

static EMBLEM_RGBA: [u8; EMBLEM_W * EMBLEM_H * 4] = build_emblem_rgba();

pub(crate) fn emblem_image_source() -> ImageSource {
    let tex = Texture::from_static(
        &EMBLEM_RGBA,
        EMBLEM_W as u16,
        EMBLEM_H as u16,
        ColorFormat::RGBA8888,
    )
    .expect("static RGBA emblem");
    ImageSource::from(tex)
}

pub(crate) const SERVICE_COLUMNS: &[TableColumn] = &[
    TableColumn::const_fill("SERVICE", Fixed::ONE)
        .with_min_width_fixed(Fixed::from_int(10))
        .sortable(),
    TableColumn::const_px("STATE", Fixed::from_int(6)).sortable(),
    TableColumn::const_px("CPU", Fixed::from_int(5))
        .with_align(TextAlign::End)
        .sortable(),
];

pub(crate) const WAVE_SAMPLES: usize = 64;
pub(crate) const WAVE_WINDOW_MS: i64 = 6_400;
pub(crate) const HISTOGRAM_BINS: usize = 8;
pub(crate) const MAX_SPIKES: usize = 8;
pub(crate) const MAX_TASKS: usize = 16;
pub(crate) const MAX_LOGS: usize = 24;

pub(crate) const DEMO_TREE_NAMES: [&str; 7] = [
    "src/",
    "ui/widgets/",
    "scrollbar.rs",
    "table.rs",
    "popover.rs",
    "split_pane.rs",
    "tui_showcase.rs",
];

pub(crate) const DEMO_SERVICES: [(&str, &str, u8); 6] = [
    ("api-gw", "RUN", 42),
    ("auth", "RUN", 18),
    ("cache", "RUN", 61),
    ("db-main", "WARN", 84),
    ("ingest", "RUN", 53),
    ("metrics", "IDLE", 9),
];

pub(crate) struct ShowcaseTree {
    pub(crate) expanded: [bool; 7],
}

impl TreeSource for ShowcaseTree {
    fn root_count(&self) -> usize {
        1
    }
    fn root_at(&self, _index: usize) -> TreeNodeId {
        TreeNodeId(0)
    }
    fn child_count(&self, id: TreeNodeId) -> usize {
        match id.0 {
            0 => 2, // ui/widgets/, tui_showcase.rs
            1 => 4, // scrollbar.rs, table.rs, popover.rs, split_pane.rs
            _ => 0,
        }
    }
    fn child_at(&self, id: TreeNodeId, index: usize) -> TreeNodeId {
        match (id.0, index) {
            (0, 0) => TreeNodeId(1),
            (0, 1) => TreeNodeId(6),
            (1, 0) => TreeNodeId(2),
            (1, 1) => TreeNodeId(3),
            (1, 2) => TreeNodeId(4),
            (1, 3) => TreeNodeId(5),
            _ => TreeNodeId(0),
        }
    }
    fn is_expanded(&self, id: TreeNodeId) -> bool {
        self.expanded.get(id.0 as usize).copied().unwrap_or(false)
    }
}
