#[cfg(any(feature = "persistence", test))]
use super::cells::CELL_COUNT;
use super::cells::{GRID_HEIGHT, GRID_WIDTH, MossCells};
use crate::gallery::play::change::ChangeSet;
#[cfg(any(feature = "persistence", test))]
use crate::gallery::play::expeditions::{ExpeditionSaveError, finish_packet, validate_packet};

const HISTORY_CAPACITY: usize = 16;
const MAX_GENERATION: u32 = 999_999;

#[cfg(any(feature = "persistence", test))]
const SAVE_MAGIC: [u8; 4] = *b"MOS1";
#[cfg(any(feature = "persistence", test))]
const SAVE_VERSION: u8 = 1;
/// Magic, version, seed, rate and generation, then one age byte per cell.
#[cfg(any(feature = "persistence", test))]
const SAVE_PAYLOAD: usize = 11 + CELL_COUNT;
#[cfg(any(feature = "persistence", test))]
pub(crate) const SAVE_LEN: usize = SAVE_PAYLOAD + 4;

/// What a restart keeps: the garden as it stands, its generation, the seed
/// it grew from and the pace.
#[cfg(any(feature = "persistence", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MossGarden {
    cells: MossCells,
    generation: u32,
    seed_id: u8,
    rate_index: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Snapshot {
    cells: MossCells,
    previous: MossCells,
    generation: u32,
    seed_id: u8,
}

impl Snapshot {
    const EMPTY: Self = Self {
        cells: MossCells::EMPTY,
        previous: MossCells::EMPTY,
        generation: 0,
        seed_id: 0,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MossTool {
    Plant,
    Erase,
    Glider,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MossModal {
    None,
    Seeds,
    Clear,
}

#[derive(Clone, Copy, Debug)]
struct PaintTransaction {
    snapshot: Snapshot,
    tip: Option<(u8, u8)>,
}

#[crate::model(
    change = ChangeSet,
    watch(visual = ChangeSet::VISUAL),
    persistence(key = "moss_study/garden")
)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct MossModel {
    cells: MossCells,
    previous: MossCells,
    history: crate::core::history::InlineHistory<Snapshot, HISTORY_CAPACITY>,
    transaction: Option<PaintTransaction>,
    live_count: u16,
    generation: u32,
    elapsed_ms: u16,
    tool: MossTool,
    modal: MossModal,
    preview: u8,
    seed_id: u8,
    rate_index: u8,
    rotation: u8,
    running: bool,
}

impl Default for MossModel {
    fn default() -> Self {
        let cells = MossCells::seed(0).expect("built-in seed");
        Self {
            cells,
            previous: MossCells::EMPTY,
            history: crate::core::history::InlineHistory::new(Snapshot::EMPTY),
            transaction: None,
            live_count: cells.live_count(),
            generation: 0,
            elapsed_ms: 0,
            tool: MossTool::Plant,
            modal: MossModal::None,
            preview: 0,
            seed_id: 0,
            rate_index: 2,
            rotation: 0,
            running: false,
        }
    }
}

impl MossModel {
    pub(crate) const fn cells(&self) -> &MossCells {
        &self.cells
    }

    pub(crate) const fn previous(&self) -> &MossCells {
        &self.previous
    }

    #[cfg(test)]
    pub(crate) const fn history_len(&self) -> u8 {
        self.history.len() as u8
    }

    /// Current cell of the live planting or erasing gesture.
    pub(crate) fn brush_tip(&self) -> Option<(u8, u8)> {
        self.transaction.as_ref().and_then(|stroke| stroke.tip)
    }

    /// The catalogue is paused. Generate only the requested thumbnail and
    /// keep the working garden, undo history and save untouched until a tap.
    pub(crate) fn preview_cells(&self, id: u8) -> Option<MossCells> {
        let mut patch = MossCells::seed(id)?;
        for _ in 0..self.preview {
            patch = patch.evolve();
        }
        Some(patch)
    }

    /// A drag is painting and not committed yet.
    #[cfg(feature = "persistence")]
    pub(crate) const fn stroking(&self) -> bool {
        self.transaction.is_some()
    }

    #[cfg(any(feature = "persistence", test))]
    pub(crate) fn encode_into(&self, output: &mut [u8]) -> Result<usize, ExpeditionSaveError> {
        if output.len() < SAVE_LEN {
            return Err(ExpeditionSaveError::BufferTooSmall);
        }
        output[..4].copy_from_slice(&SAVE_MAGIC);
        output[4] = SAVE_VERSION;
        output[5] = self.seed_id;
        output[6] = self.rate_index;
        output[7..11].copy_from_slice(&self.generation.to_le_bytes());
        output[11..SAVE_PAYLOAD].copy_from_slice(self.cells.ages());
        finish_packet(output, SAVE_PAYLOAD);
        Ok(SAVE_LEN)
    }

    #[cfg(any(feature = "persistence", test))]
    pub(crate) fn decode_garden(input: &[u8]) -> Result<MossGarden, ExpeditionSaveError> {
        validate_packet(input, SAVE_PAYLOAD)?;
        if input[..4] != SAVE_MAGIC {
            return Err(ExpeditionSaveError::InvalidMagic);
        }
        if input[4] != SAVE_VERSION {
            return Err(ExpeditionSaveError::UnsupportedVersion);
        }
        let (seed_id, rate_index) = (input[5], input[6]);
        let generation = u32::from_le_bytes([input[7], input[8], input[9], input[10]]);
        if MossCells::seed(seed_id).is_none() || rate_index > 3 || generation > MAX_GENERATION {
            return Err(ExpeditionSaveError::InvalidState);
        }
        let mut ages = [0; CELL_COUNT];
        ages.copy_from_slice(&input[11..SAVE_PAYLOAD]);
        Ok(MossGarden {
            cells: MossCells::from_ages(ages),
            generation,
            seed_id,
            rate_index,
        })
    }

    /// Plants a saved garden, paused, with nothing to undo.
    #[cfg(any(feature = "persistence", test))]
    pub(crate) fn restore_garden(&mut self, garden: MossGarden) {
        *self = Self {
            cells: garden.cells,
            live_count: garden.cells.live_count(),
            generation: garden.generation,
            seed_id: garden.seed_id,
            rate_index: garden.rate_index,
            ..Self::default()
        };
    }

    const fn snapshot(&self) -> Snapshot {
        Snapshot {
            cells: self.cells,
            previous: self.previous,
            generation: self.generation,
            seed_id: self.seed_id,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.cells = snapshot.cells;
        self.previous = snapshot.previous;
        self.live_count = snapshot.cells.live_count();
        self.generation = snapshot.generation;
        self.seed_id = snapshot.seed_id;
    }

    fn push_current(&mut self) {
        self.history.push(self.snapshot());
    }

    fn set_cell(&mut self, x: u8, y: u8, age: u8) -> bool {
        let was_live = self.cells.get(x, y) != 0;
        if !self.cells.set(x, y, age) {
            return false;
        }
        let is_live = age != 0;
        if was_live != is_live {
            if is_live {
                self.live_count += 1;
            } else {
                self.live_count -= 1;
            }
        }
        true
    }

    fn paint_inner(&mut self, x: u8, y: u8) -> bool {
        match self.tool {
            MossTool::Plant => self.set_cell(x, y, 1),
            MossTool::Erase => self.set_cell(x, y, 0),
            MossTool::Glider => {
                let mut changed = false;
                for (cell_x, cell_y) in MossCells::glider(x, y, self.rotation) {
                    changed |= self.set_cell(cell_x, cell_y, 1);
                }
                changed
            }
        }
    }

    fn evolve_once(&mut self) {
        let next = self.cells.evolve();
        self.previous = self.cells;
        self.cells = next;
        self.live_count = next.live_count();
        self.generation = self.generation.saturating_add(1).min(MAX_GENERATION);
        if self.live_count == 0 {
            self.running = false;
            self.elapsed_ms = 0;
        }
    }
}

#[crate::model]
impl MossModel {
    #[observe]
    pub(crate) fn generation(&self) -> u32 {
        self.generation
    }

    #[observe]
    pub(crate) fn tool(&self) -> MossTool {
        self.tool
    }

    #[observe]
    pub(crate) fn modal(&self) -> MossModal {
        self.modal
    }

    #[observe]
    pub(crate) fn seed_id(&self) -> u8 {
        self.seed_id
    }

    #[observe]
    pub(crate) fn rotation(&self) -> u8 {
        self.rotation
    }

    #[observe]
    pub(crate) fn running(&self) -> bool {
        self.running
    }

    #[observe]
    pub(crate) fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    #[observe]
    pub(crate) fn rate(&self) -> u8 {
        [1, 2, 4, 8][self.rate_index as usize]
    }

    #[observe]
    pub(crate) fn live_count(&self) -> u16 {
        self.live_count
    }

    #[observe]
    pub(crate) fn preview(&self) -> u8 {
        self.preview
    }

    /// Four steps let a glider reach its original pose one cell further on.
    pub(crate) fn turn_preview(&mut self, forward: bool) -> ChangeSet {
        if self.modal != MossModal::Seeds {
            return ChangeSet::NONE;
        }
        self.preview = (self.preview + if forward { 1 } else { 4 }) % 5;
        ChangeSet::MODEL
    }

    pub(crate) fn begin_stroke(&mut self, x: u8, y: u8) -> ChangeSet {
        if self.modal != MossModal::None || x >= GRID_WIDTH || y >= GRID_HEIGHT {
            return ChangeSet::NONE;
        }
        self.running = false;
        self.elapsed_ms = 0;
        if self.transaction.is_none() {
            self.transaction = Some(PaintTransaction {
                snapshot: self.snapshot(),
                tip: Some((x, y)),
            });
        }
        if self.tool == MossTool::Glider || self.paint_inner(x, y) {
            ChangeSet::MODEL | ChangeSet::VISUAL
        } else {
            ChangeSet::MODEL
        }
    }

    pub(crate) fn leave_board(&mut self) -> ChangeSet {
        if self.tool == MossTool::Glider
            && let Some(stroke) = self.transaction.as_mut()
            && stroke.tip.take().is_some()
        {
            return ChangeSet::VISUAL;
        }
        ChangeSet::NONE
    }

    pub(crate) fn continue_stroke(&mut self, x: u8, y: u8) -> ChangeSet {
        if x >= GRID_WIDTH || y >= GRID_HEIGHT {
            return self.leave_board();
        }
        let Some(stroke) = self.transaction.as_mut() else {
            return ChangeSet::NONE;
        };
        let previous = stroke.tip.replace((x, y));
        if self.tool == MossTool::Glider {
            return if previous == Some((x, y)) {
                ChangeSet::NONE
            } else {
                ChangeSet::VISUAL
            };
        }
        let (mut x0, mut y0) = previous.map_or((i16::from(x), i16::from(y)), |(i, j)| {
            (i16::from(i), i16::from(j))
        });
        let (x1, y1) = (i16::from(x), i16::from(y));
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;
        let mut changed = false;
        for _ in 0..40 {
            changed |= self.paint_inner(x0 as u8, y0 as u8);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let doubled = error * 2;
            if doubled >= dy {
                error += dy;
                x0 += sx;
            }
            if doubled <= dx {
                error += dx;
                y0 += sy;
            }
        }
        if changed {
            ChangeSet::VISUAL
        } else {
            ChangeSet::NONE
        }
    }

    pub(crate) fn end_stroke(&mut self, cancelled: bool) -> ChangeSet {
        let Some(transaction) = self.transaction.take() else {
            return ChangeSet::NONE;
        };
        if self.tool == MossTool::Glider {
            let Some((x, y)) = transaction.tip else {
                return ChangeSet::VISUAL;
            };
            if cancelled || !self.paint_inner(x, y) {
                return ChangeSet::VISUAL;
            }
        } else if cancelled {
            let changed = self.cells != transaction.snapshot.cells;
            if !changed {
                return ChangeSet::NONE;
            }
            self.restore(transaction.snapshot);
            return ChangeSet::MODEL | ChangeSet::VISUAL;
        }
        if self.cells == transaction.snapshot.cells {
            return ChangeSet::NONE;
        }
        self.history.push(transaction.snapshot);
        self.previous = MossCells::EMPTY;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn paint_cell(&mut self, x: u8, y: u8) -> ChangeSet {
        let changes = self.begin_stroke(x, y);
        changes | self.end_stroke(false)
    }

    pub(crate) fn set_tool(&mut self, tool: MossTool) -> ChangeSet {
        if self.modal != MossModal::None || self.tool == tool {
            return ChangeSet::NONE;
        }
        self.end_stroke(true);
        self.tool = tool;
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn rotate_glider(&mut self) -> ChangeSet {
        if self.modal != MossModal::None || self.tool != MossTool::Glider {
            return ChangeSet::NONE;
        }
        self.rotation = (self.rotation + 1) % 4;
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    /// The glider tool: picks it, or turns it a quarter once it is picked.
    pub(crate) fn pick_glider(&mut self) -> ChangeSet {
        if self.tool == MossTool::Glider {
            self.rotate_glider()
        } else {
            self.set_tool(MossTool::Glider)
        }
    }

    pub(crate) fn cycle_rate(&mut self) -> ChangeSet {
        self.rate_index = (self.rate_index + 1) % 4;
        self.elapsed_ms = 0;
        ChangeSet::MODEL
    }

    pub(crate) fn toggle_running(&mut self) -> ChangeSet {
        if self.modal != MossModal::None {
            return ChangeSet::NONE;
        }
        self.end_stroke(true);
        self.running = !self.running;
        self.elapsed_ms = 0;
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn step(&mut self) -> ChangeSet {
        if self.modal != MossModal::None {
            return ChangeSet::NONE;
        }
        self.end_stroke(true);
        self.push_current();
        self.running = false;
        self.elapsed_ms = 0;
        self.evolve_once();
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn advance_ms(&mut self, elapsed_ms: u16) -> ChangeSet {
        if !self.running || self.modal != MossModal::None {
            self.elapsed_ms = 0;
            return ChangeSet::NONE;
        }
        let period = [1_000_u16, 500, 250, 125][self.rate_index as usize];
        self.elapsed_ms = self.elapsed_ms.saturating_add(elapsed_ms.min(250));
        let mut evolved = false;
        for _ in 0..2 {
            if self.elapsed_ms < period || !self.running {
                break;
            }
            self.elapsed_ms -= period;
            self.evolve_once();
            evolved = true;
        }
        if evolved {
            ChangeSet::MODEL | ChangeSet::VISUAL
        } else {
            ChangeSet::NONE
        }
    }

    pub(crate) fn open_seeds(&mut self) -> ChangeSet {
        self.end_stroke(true);
        self.running = false;
        self.elapsed_ms = 0;
        self.modal = MossModal::Seeds;
        self.preview = 0;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT
    }

    pub(crate) fn open_clear(&mut self) -> ChangeSet {
        self.end_stroke(true);
        self.running = false;
        self.elapsed_ms = 0;
        self.modal = MossModal::Clear;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT
    }

    pub(crate) fn close_modal(&mut self) -> ChangeSet {
        if self.modal == MossModal::None {
            return ChangeSet::NONE;
        }
        self.modal = MossModal::None;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT
    }

    pub(crate) fn load_seed(&mut self, seed_id: u8) -> ChangeSet {
        if self.modal != MossModal::Seeds {
            return ChangeSet::NONE;
        }
        let Some(cells) = self.preview_cells(seed_id) else {
            return ChangeSet::NONE;
        };
        self.push_current();
        self.cells = cells;
        self.previous = MossCells::EMPTY;
        self.live_count = cells.live_count();
        self.generation = u32::from(self.preview);
        self.seed_id = seed_id;
        self.modal = MossModal::None;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT | ChangeSet::PERSISTENCE
    }

    pub(crate) fn confirm_clear(&mut self) -> ChangeSet {
        if self.modal != MossModal::Clear {
            return ChangeSet::NONE;
        }
        self.push_current();
        self.cells = MossCells::EMPTY;
        self.previous = MossCells::EMPTY;
        self.live_count = 0;
        self.generation = 0;
        self.modal = MossModal::None;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT | ChangeSet::PERSISTENCE
    }

    pub(crate) fn undo(&mut self) -> ChangeSet {
        let cancelled = self.end_stroke(true);
        self.running = false;
        self.elapsed_ms = 0;
        let Some(snapshot) = self.history.pop_undo() else {
            return cancelled;
        };
        self.restore(snapshot);
        cancelled | ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }
}
