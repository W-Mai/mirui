use super::types::{HISTORY_CAPACITY, PackedPicture, PictureCell, PictureMessage, PictureTool};
#[cfg(any(feature = "persistence", test))]
use super::types::{PACKED_BYTES, SAVE_LEN, SAVE_MAGIC, SAVE_PAYLOAD, SAVE_VERSION};
use crate::gallery::play::change::ChangeSet;
use crate::gallery::play::expeditions::{
    BoardShot, EXPEDITION_LEVELS, ExpeditionModal, ExpeditionProgress, LevelRecord,
    PictureLevelRef, accepted_change, picture_level, picture_stars, unlocked_level,
};
#[cfg(any(feature = "persistence", test))]
use crate::gallery::play::expeditions::{
    ExpeditionSaveError, RECORD_BYTES, finish_packet, read_records, validate_packet, write_records,
};

#[crate::model(
    change = ChangeSet,
    watch(visual = ChangeSet::VISUAL),
    persistence(key = "atlas_restoration/save")
)]
#[derive(Clone, Copy)]
pub(crate) struct PictureModel {
    pub(super) level: u8,
    pub(super) cells: PackedPicture,
    stroke_origin: PackedPicture,
    history: crate::core::history::InlineHistory<PackedPicture, HISTORY_CAPACITY>,
    stroke_last: u8,
    stroke_value: PictureCell,
    stroke_active: bool,
    tool: PictureTool,
    pub(super) cursor: u8,
    records: [LevelRecord; EXPEDITION_LEVELS],
    hints: u16,
    modal: ExpeditionModal,
    message: PictureMessage,
}

/// The run lengths of the cells along one line for which `filled` holds,
/// and how many runs there are.
fn runs(len: u8, filled: impl Fn(u8) -> bool) -> ([u8; 5], usize) {
    let mut runs = [0; 5];
    let mut count = 0;
    let mut run = 0;
    for offset in 0..=len {
        if offset < len && filled(offset) {
            run += 1;
        } else if run != 0 {
            if count == runs.len() {
                // More runs than any clue has: it cannot match.
                return ([u8::MAX; 5], runs.len() + 1);
            }
            runs[count] = run;
            count += 1;
            run = 0;
        }
    }
    (runs, count)
}

impl Default for PictureModel {
    fn default() -> Self {
        let mut model = Self {
            level: 0,
            cells: PackedPicture::default(),
            stroke_origin: PackedPicture::default(),
            history: crate::core::history::InlineHistory::default(),
            stroke_last: 0,
            stroke_value: PictureCell::Unknown,
            stroke_active: false,
            tool: PictureTool::Fill,
            cursor: 0,
            records: [LevelRecord::default(); EXPEDITION_LEVELS],
            hints: 0,
            modal: ExpeditionModal::None,
            message: PictureMessage::Ready,
        };
        model.reset_board();
        model
    }
}

#[crate::model]
impl PictureModel {
    #[observe]
    pub(crate) fn level_index(&self) -> u8 {
        self.level
    }

    #[model(local)]
    pub(crate) fn level(&self) -> PictureLevelRef {
        picture_level(self.level).expect("validated Picture level")
    }

    #[model(local)]
    pub(crate) const fn cell(&self, cell: u8) -> PictureCell {
        self.cells.get(cell)
    }

    #[observe]
    pub(crate) fn tool(&self) -> PictureTool {
        self.tool
    }

    #[model(local)]
    pub(crate) const fn cursor(&self) -> u8 {
        if self.stroke_active {
            self.stroke_last
        } else {
            self.cursor
        }
    }

    #[observe]
    pub(crate) fn hints(&self) -> u16 {
        self.hints
    }

    #[observe]
    pub(crate) fn history_len(&self) -> u8 {
        self.history.len() as u8
    }

    #[observe]
    pub(crate) fn modal(&self) -> ExpeditionModal {
        self.modal
    }

    #[observe]
    pub(crate) fn message(&self) -> PictureMessage {
        self.message
    }

    #[observe]
    pub(crate) fn unlocked(&self) -> u8 {
        unlocked_level(&self.records)
    }

    #[observe]
    pub(crate) fn progress(&self) -> ExpeditionProgress {
        ExpeditionProgress::of(&self.records)
    }

    /// What the board shows, for the director that starts its banner and
    /// result stars. Strokes count as steps.
    #[observe]
    pub(crate) fn board(&self) -> BoardShot {
        BoardShot {
            level: self.level,
            steps: self.history.len() as u16,
            bumps: 0,
            modal: self.modal,
            stars: self.records[usize::from(self.level)].stars(),
        }
    }

    /// The rows (bits 0 to 9) and columns (bits 16 to 25) whose filled
    /// cells already match their clues.
    #[observe]
    pub(crate) fn matched_lines(&self) -> u32 {
        let level = self.level();
        let size = level.size();
        let mut matched = 0;
        for line in 0..size {
            let target_row = runs(size, |offset| level.target(line * size + offset));
            let filled_row = runs(size, |offset| {
                self.cells.get(line * size + offset) == PictureCell::Filled
            });
            if target_row == filled_row {
                matched |= 1 << line;
            }
            let target_column = runs(size, |offset| level.target(offset * size + line));
            let filled_column = runs(size, |offset| {
                self.cells.get(offset * size + line) == PictureCell::Filled
            });
            if target_column == filled_column {
                matched |= 1 << (16 + line);
            }
        }
        matched
    }

    pub(crate) fn set_tool(&mut self, tool: PictureTool) -> ChangeSet {
        if self.stroke_active || self.tool == tool || self.modal != ExpeditionModal::None {
            return ChangeSet::NONE;
        }
        self.tool = tool;
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn begin_stroke(&mut self, cell: u8) -> ChangeSet {
        if self.stroke_active || self.modal != ExpeditionModal::None {
            return ChangeSet::NONE;
        }
        let level = self.level();
        if usize::from(cell) >= usize::from(level.size()).pow(2) || level.is_given(cell) {
            self.message = PictureMessage::Observed;
            return ChangeSet::MODEL | ChangeSet::VISUAL;
        }
        self.stroke_origin = self.cells;
        self.stroke_last = cell;
        let selected = self.tool.cell();
        self.stroke_value = if self.cells.get(cell) == selected {
            PictureCell::Unknown
        } else {
            selected
        };
        self.stroke_active = true;
        self.cells.set(cell, self.stroke_value);
        ChangeSet::VISUAL
    }

    pub(crate) fn continue_stroke(&mut self, cell: u8) -> ChangeSet {
        if self.modal != ExpeditionModal::None || !self.stroke_active || cell == self.stroke_last {
            return ChangeSet::NONE;
        }
        let size = self.level().size();
        if usize::from(cell) >= usize::from(size).pow(2) {
            return ChangeSet::NONE;
        }
        let from_x = i16::from(self.stroke_last % size);
        let from_y = i16::from(self.stroke_last / size);
        let to_x = i16::from(cell % size);
        let to_y = i16::from(cell / size);
        let mut x = from_x;
        let mut y = from_y;
        let dx = (to_x - from_x).abs();
        let sx = if from_x < to_x { 1 } else { -1 };
        let dy = -(to_y - from_y).abs();
        let sy = if from_y < to_y { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            let index = (y * i16::from(size) + x) as u8;
            if !self.level().is_given(index) {
                self.cells.set(index, self.stroke_value);
            }
            if x == to_x && y == to_y {
                break;
            }
            let twice = error * 2;
            if twice >= dy {
                error += dy;
                x += sx;
            }
            if twice <= dx {
                error += dx;
                y += sy;
            }
        }
        self.stroke_last = cell;
        ChangeSet::VISUAL
    }

    pub(crate) fn end_stroke(&mut self, cancelled: bool) -> ChangeSet {
        if !self.stroke_active {
            return ChangeSet::NONE;
        }
        self.stroke_active = false;
        if cancelled {
            self.cells = self.stroke_origin;
            return ChangeSet::VISUAL;
        }
        if self.cells == self.stroke_origin {
            return ChangeSet::NONE;
        }
        self.cursor = self.stroke_last;
        self.history.push(self.stroke_origin);
        self.finish_action()
    }

    pub(crate) fn undo(&mut self) -> ChangeSet {
        if self.stroke_active || self.modal != ExpeditionModal::None {
            return ChangeSet::NONE;
        }
        let Some(prev) = self.history.pop_undo() else {
            return ChangeSet::NONE;
        };
        self.cells = prev;
        self.message = PictureMessage::Undone;
        accepted_change()
    }

    pub(crate) fn reveal_hint(&mut self) -> ChangeSet {
        if self.stroke_active || self.modal != ExpeditionModal::None || self.complete() {
            return ChangeSet::NONE;
        }
        let level = self.level();
        let cell_count = level.size() * level.size();
        for cell in 0..cell_count {
            let expected = if level.target(cell) {
                PictureCell::Filled
            } else {
                PictureCell::EmptyMark
            };
            if self.cells.get(cell) != expected && !level.is_given(cell) {
                let previous = self.cells;
                self.cells.set(cell, expected);
                self.history.push(previous);
                self.hints = self.hints.saturating_add(1);
                let changes = self.finish_action();
                if self.modal == ExpeditionModal::None {
                    self.message = PictureMessage::Hint(cell);
                }
                return changes;
            }
        }
        ChangeSet::NONE
    }

    pub(crate) fn check(&mut self) -> ChangeSet {
        if self.stroke_active || self.modal != ExpeditionModal::None {
            return ChangeSet::NONE;
        }
        let level = self.level();
        let mut errors = 0;
        for cell in 0..level.size() * level.size() {
            let value = self.cells.get(cell);
            if (value == PictureCell::Filled && !level.target(cell))
                || (value == PictureCell::EmptyMark && level.target(cell))
            {
                errors += 1;
            }
        }
        self.message = PictureMessage::Checked(errors);
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn move_cursor(
        &mut self,
        direction: crate::gallery::play::expeditions::Direction4,
    ) -> ChangeSet {
        if self.stroke_active || self.modal != ExpeditionModal::None {
            return ChangeSet::NONE;
        }
        let size = self.level().size();
        let x = self.cursor % size;
        let y = self.cursor / size;
        self.cursor = match direction {
            crate::gallery::play::expeditions::Direction4::Up if y > 0 => self.cursor - size,
            crate::gallery::play::expeditions::Direction4::Right if x + 1 < size => self.cursor + 1,
            crate::gallery::play::expeditions::Direction4::Down if y + 1 < size => {
                self.cursor + size
            }
            crate::gallery::play::expeditions::Direction4::Left if x > 0 => self.cursor - 1,
            _ => return ChangeSet::NONE,
        };
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn apply_cursor(&mut self, tool: Option<PictureTool>) -> ChangeSet {
        if self.stroke_active || self.modal != ExpeditionModal::None {
            return ChangeSet::NONE;
        }
        if let Some(tool) = tool {
            self.tool = tool;
        }
        let cell = self.cursor;
        let changes = self.begin_stroke(cell);
        if !self.stroke_active {
            return changes;
        }
        changes | self.end_stroke(false)
    }

    pub(crate) fn apply_cell(&mut self, cell: u8) -> ChangeSet {
        if self.stroke_active || self.modal != ExpeditionModal::None {
            return ChangeSet::NONE;
        }
        let changes = self.begin_stroke(cell);
        if !self.stroke_active {
            return changes;
        }
        changes | self.end_stroke(false)
    }

    pub(crate) fn restart(&mut self) -> ChangeSet {
        if self.stroke_active {
            return ChangeSet::NONE;
        }
        self.reset_board();
        self.hints = 0;
        self.modal = ExpeditionModal::None;
        self.message = PictureMessage::Ready;
        accepted_change()
    }

    pub(crate) fn select_level(&mut self, level: u8) -> ChangeSet {
        if self.stroke_active || level > self.unlocked() || picture_level(level).is_none() {
            return ChangeSet::NONE;
        }
        self.level = level;
        self.restart()
    }

    pub(crate) fn continue_campaign(&mut self) -> ChangeSet {
        if self.stroke_active
            || self.modal != ExpeditionModal::Result
            || self.level as usize + 1 >= EXPEDITION_LEVELS
        {
            return ChangeSet::NONE;
        }
        self.level += 1;
        self.restart()
    }

    #[model(local)]
    pub(crate) fn complete(&self) -> bool {
        let level = self.level();
        (0..level.size() * level.size())
            .all(|cell| (self.cells.get(cell) == PictureCell::Filled) == level.target(cell))
    }

    #[cfg(test)]
    #[model(local)]
    pub(crate) fn clues(&self, row: bool, line: u8, output: &mut [u8; 5]) -> usize {
        let level = self.level();
        let size = level.size();
        let mut len = 0;
        let mut run = 0;
        for offset in 0..=size {
            let filled = if offset == size {
                false
            } else {
                let cell = if row {
                    line * size + offset
                } else {
                    offset * size + line
                };
                level.target(cell)
            };
            if filled {
                run += 1;
            } else if run != 0 {
                output[len] = run;
                len += 1;
                run = 0;
            }
        }
        if len == 0 {
            output[0] = 0;
            1
        } else {
            len
        }
    }

    #[model(local)]
    fn finish_action(&mut self) -> ChangeSet {
        if self.complete() {
            let stars = picture_stars(self.hints);
            self.records[usize::from(self.level)].submit(0, stars);
            self.modal = if self.level as usize + 1 == EXPEDITION_LEVELS {
                ExpeditionModal::Final
            } else {
                ExpeditionModal::Result
            };
            self.message = PictureMessage::Complete;
        } else {
            self.message = PictureMessage::Ready;
        }
        accepted_change()
    }

    #[model(local)]
    pub(super) fn reset_board(&mut self) {
        self.cells = PackedPicture::default();
        let level = self.level();
        for index in 0..usize::from(level.given_count()) {
            let (cell, filled) = level.given(index).expect("given count is validated");
            self.cells.set(
                cell,
                if filled {
                    PictureCell::Filled
                } else {
                    PictureCell::EmptyMark
                },
            );
        }
        self.stroke_origin = self.cells;
        self.history.clear();
        self.stroke_active = false;
        self.cursor = 0;
    }

    #[cfg(any(feature = "persistence", test))]
    #[model(local)]
    pub(crate) fn encode_into(&self, output: &mut [u8]) -> Result<usize, ExpeditionSaveError> {
        if output.len() < SAVE_LEN {
            return Err(ExpeditionSaveError::BufferTooSmall);
        }
        let ring_len = self.history.undo_len();
        output[..4].copy_from_slice(&SAVE_MAGIC);
        output[4] = SAVE_VERSION;
        output[5] = self.level;
        output[6] = self.tool as u8;
        output[7] = self.cursor;
        output[8..10].copy_from_slice(&self.hints.to_le_bytes());
        output[10] = 0;
        output[11] = ring_len as u8;
        write_records(&self.records, &mut output[12..12 + RECORD_BYTES])?;
        let mut offset = 12 + RECORD_BYTES;
        output[offset..offset + PACKED_BYTES].copy_from_slice(self.cells.bytes());
        offset += PACKED_BYTES;
        let empty = PackedPicture::default();
        let mut written = 0usize;
        for snapshot in self.history.undo_entries() {
            output[offset..offset + PACKED_BYTES].copy_from_slice(snapshot.bytes());
            offset += PACKED_BYTES;
            written += 1;
        }
        for _ in written..HISTORY_CAPACITY {
            output[offset..offset + PACKED_BYTES].copy_from_slice(empty.bytes());
            offset += PACKED_BYTES;
        }
        finish_packet(output, SAVE_PAYLOAD);
        Ok(SAVE_LEN)
    }

    #[cfg(any(feature = "persistence", test))]
    #[model(local)]
    pub(crate) fn decode(input: &[u8]) -> Result<Self, ExpeditionSaveError> {
        validate_packet(input, SAVE_PAYLOAD)?;
        if input[..4] != SAVE_MAGIC {
            return Err(ExpeditionSaveError::InvalidMagic);
        }
        if input[4] != SAVE_VERSION {
            return Err(ExpeditionSaveError::UnsupportedVersion);
        }
        let level_index = input[5];
        let level = picture_level(level_index).ok_or(ExpeditionSaveError::InvalidLevel)?;
        let tool = match input[6] {
            0 => PictureTool::Fill,
            1 => PictureTool::Mark,
            _ => return Err(ExpeditionSaveError::InvalidState),
        };
        let cursor = input[7];
        if cursor >= level.size() * level.size()
            || usize::from(input[10]) >= HISTORY_CAPACITY
            || usize::from(input[11]) > HISTORY_CAPACITY
        {
            return Err(ExpeditionSaveError::InvalidState);
        }
        let hints = u16::from_le_bytes([input[8], input[9]]);
        let records = read_records(&input[12..12 + RECORD_BYTES])?;
        let mut offset = 12 + RECORD_BYTES;
        let mut current = [0; PACKED_BYTES];
        current.copy_from_slice(&input[offset..offset + PACKED_BYTES]);
        let cells = PackedPicture::from_bytes(current).ok_or(ExpeditionSaveError::InvalidState)?;
        offset += PACKED_BYTES;
        let mut history = [PackedPicture::default(); HISTORY_CAPACITY];
        for snapshot in &mut history {
            let mut bytes = [0; PACKED_BYTES];
            bytes.copy_from_slice(&input[offset..offset + PACKED_BYTES]);
            *snapshot =
                PackedPicture::from_bytes(bytes).ok_or(ExpeditionSaveError::InvalidState)?;
            offset += PACKED_BYTES;
        }
        for index in 0..usize::from(level.given_count()) {
            let (cell, filled) = level
                .given(index)
                .ok_or(ExpeditionSaveError::InvalidState)?;
            let expected = if filled {
                PictureCell::Filled
            } else {
                PictureCell::EmptyMark
            };
            if cells.get(cell) != expected {
                return Err(ExpeditionSaveError::InvalidState);
            }
        }
        let ring_start = usize::from(input[10]);
        let ring_len = usize::from(input[11]);
        let mut restored_history =
            crate::core::history::InlineHistory::new(PackedPicture::default());
        for i in 0..ring_len {
            restored_history.push(history[(ring_start + i) % HISTORY_CAPACITY]);
        }
        restored_history.mark_saved();
        let mut model = Self {
            level: level_index,
            cells,
            stroke_origin: cells,
            history: restored_history,
            stroke_last: 0,
            stroke_value: PictureCell::Unknown,
            stroke_active: false,
            tool,
            cursor,
            records,
            hints,
            modal: ExpeditionModal::None,
            message: PictureMessage::Ready,
        };
        if model.complete() {
            model.modal = if level_index as usize + 1 == EXPEDITION_LEVELS {
                ExpeditionModal::Final
            } else {
                ExpeditionModal::Result
            };
            model.message = PictureMessage::Complete;
        }
        Ok(model)
    }

    #[cfg(any(feature = "persistence", test))]
    #[model(local)]
    pub(crate) const fn stroke_active(&self) -> bool {
        self.stroke_active
    }
}
