//! Reusable CPU-staged GPU upload arenas for per-pass batching.
//!
//! All draw commands append into retained CPU staging vectors during frame
//! recording and upload in at most one `queue.write_buffer` per arena inside
//! `flush_ops`, avoiding per-draw `write_buffer` and `create_buffer_init`
//! churn across frames.

use alloc::vec::Vec;
use core::ops::Range;

use super::pipeline::{GlyphInstance, RectInstance};

/// Fixed 1 MiB dynamic uniform arena (4,096 × 256 B slots).
/// Never reallocated during a device's lifetime so bind groups stay valid.
pub(super) const UNIFORM_ARENA_SIZE: u64 = 1024 * 1024;

/// Dynamic uniform offset alignment across desktop/mobile GPUs.
pub(super) const UNIFORM_ALIGN: u32 = 256;

pub(super) const GLYPHS_PER_BATCH: usize = 2_048;
pub(super) const GLYPH_BUFFER_CAPACITY: usize = GLYPHS_PER_BATCH * 2;

const INITIAL_RECT_CAPACITY: usize = 1_024;
const MAX_RECT_INSTANCES_PER_PASS: usize = 32_768;

const INITIAL_DYNAMIC_BYTES: usize = 64 * 1024;
const MAX_DYNAMIC_BYTES_PER_PASS: usize = 4 * 1024 * 1024;

pub(super) const fn uniform_arena_full(cursor: u32) -> bool {
    cursor as u64 + UNIFORM_ALIGN as u64 > UNIFORM_ARENA_SIZE
}

#[inline]
const fn align_up_4(n: usize) -> usize {
    (n + 3) & !3
}

/// CPU-staged dynamic uniform ring backed by one fixed-size `wgpu::Buffer`.
pub(super) struct UniformArena {
    pub(super) buffer: wgpu::Buffer,
    staging: Vec<u8>,
    pub(super) cursor: u32,
}

impl UniformArena {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mirui-frame-uniform-arena"),
            size: UNIFORM_ARENA_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            staging: Vec::new(),
            cursor: 0,
        }
    }

    pub(super) fn is_full(&self) -> bool {
        uniform_arena_full(self.cursor)
    }

    pub(super) fn push<T: bytemuck::Pod>(&mut self, value: &T) -> Option<u32> {
        debug_assert!(core::mem::size_of::<T>() <= UNIFORM_ALIGN as usize);
        if self.is_full() {
            return None;
        }
        let offset = self.cursor;
        let start = offset as usize;
        let bytes = bytemuck::bytes_of(value);
        if self.staging.len() < start {
            self.staging.resize(start, 0);
        }
        self.staging.extend_from_slice(bytes);
        let aligned_len = align_up_4(self.staging.len());
        if self.staging.len() < aligned_len {
            self.staging.resize(aligned_len, 0);
        }
        self.cursor += UNIFORM_ALIGN;
        Some(offset)
    }

    pub(super) fn upload(&self, queue: &wgpu::Queue) {
        if !self.staging.is_empty() {
            queue.write_buffer(&self.buffer, 0, &self.staging);
        }
    }

    pub(super) fn clear(&mut self) {
        self.staging.clear();
        self.cursor = 0;
    }
}

/// CPU-staged instanced rect/border upload arena.
pub(super) struct RectBufferArena {
    buffer: Option<wgpu::Buffer>,
    capacity: usize,
    staging: Vec<RectInstance>,
}

impl RectBufferArena {
    pub(super) const fn new() -> Self {
        Self {
            buffer: None,
            capacity: 0,
            staging: Vec::new(),
        }
    }

    pub(super) fn can_fit(&self, count: usize) -> bool {
        self.staging
            .len()
            .checked_add(count)
            .is_some_and(|end| end <= MAX_RECT_INSTANCES_PER_PASS)
    }

    pub(super) fn push(&mut self, instance: RectInstance) -> Option<Range<u64>> {
        if !self.can_fit(1) {
            return None;
        }
        let stride = core::mem::size_of::<RectInstance>();
        let start = (self.staging.len() * stride) as u64;
        self.staging.push(instance);
        let end = (self.staging.len() * stride) as u64;
        Some(start..end)
    }

    pub(super) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<&wgpu::Buffer> {
        if self.staging.is_empty() {
            return None;
        }
        let needed = self.staging.len();
        if self.buffer.is_none() || needed > self.capacity {
            let new_cap = needed
                .next_power_of_two()
                .clamp(INITIAL_RECT_CAPACITY, MAX_RECT_INSTANCES_PER_PASS);
            let bytes = (new_cap * core::mem::size_of::<RectInstance>()) as u64;
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mirui-rect-instance-arena"),
                size: bytes,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.capacity = new_cap;
        }
        let buf = self.buffer.as_ref()?;
        queue.write_buffer(buf, 0, bytemuck::cast_slice(&self.staging));
        Some(buf)
    }

    pub(super) fn clear(&mut self) {
        self.staging.clear();
    }
}

/// CPU-staged instanced glyph upload arena.
pub(super) struct GlyphBufferArena {
    instance: Option<wgpu::Buffer>,
    staging: Vec<GlyphInstance>,
    pub(super) glyph_cursor: usize,
}

impl GlyphBufferArena {
    pub(super) const fn new() -> Self {
        Self {
            instance: None,
            staging: Vec::new(),
            glyph_cursor: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.staging.clear();
        self.glyph_cursor = 0;
    }

    pub(super) fn can_fit(&self, glyph_count: usize) -> bool {
        self.glyph_cursor
            .checked_add(glyph_count)
            .is_some_and(|end| end <= GLYPH_BUFFER_CAPACITY)
    }

    pub(super) fn range(glyph_start: usize, glyph_count: usize) -> Option<Range<u64>> {
        let start = glyph_start.checked_mul(core::mem::size_of::<GlyphInstance>())? as u64;
        let end = start
            .checked_add(glyph_count.checked_mul(core::mem::size_of::<GlyphInstance>())? as u64)?;
        Some(start..end)
    }

    pub(super) fn stage(&mut self, instances: &[GlyphInstance]) -> Option<Range<u64>> {
        let glyph_count = instances.len();
        if !self.can_fit(glyph_count) {
            return None;
        }
        let range = Self::range(self.glyph_cursor, glyph_count)?;
        self.staging.extend_from_slice(instances);
        self.glyph_cursor += glyph_count;
        Some(range)
    }

    pub(super) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<&wgpu::Buffer> {
        if self.staging.is_empty() {
            return None;
        }
        if self.instance.is_none() {
            self.instance = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mirui-glyph-instance-arena"),
                size: (GLYPH_BUFFER_CAPACITY * core::mem::size_of::<GlyphInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let instance = self.instance.as_ref()?;
        queue.write_buffer(instance, 0, bytemuck::cast_slice(&self.staging));
        Some(instance)
    }
}

/// CPU-staged dynamic vertex or index byte arena for paths, SDF quads, and blit quads.
pub(super) struct ByteBufferArena {
    buffer: Option<wgpu::Buffer>,
    capacity: usize,
    staging: Vec<u8>,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl ByteBufferArena {
    pub(super) const fn new(usage: wgpu::BufferUsages, label: &'static str) -> Self {
        Self {
            buffer: None,
            capacity: 0,
            staging: Vec::new(),
            usage,
            label,
        }
    }

    pub(super) fn can_fit(&self, bytes: usize) -> bool {
        if self.staging.is_empty() {
            return true;
        }
        let Some(end) = align_up_4(self.staging.len()).checked_add(bytes) else {
            return false;
        };
        let aligned_end = align_up_4(end);
        aligned_end <= MAX_DYNAMIC_BYTES_PER_PASS
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Option<Range<u64>> {
        if !self.can_fit(bytes.len()) {
            return None;
        }
        let start = align_up_4(self.staging.len());
        if self.staging.len() < start {
            self.staging.resize(start, 0);
        }
        self.staging.extend_from_slice(bytes);
        let end = self.staging.len();
        let aligned_end = align_up_4(end);
        if self.staging.len() < aligned_end {
            self.staging.resize(aligned_end, 0);
        }
        Some(start as u64..end as u64)
    }

    pub(super) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<&wgpu::Buffer> {
        if self.staging.is_empty() {
            return None;
        }
        let needed = self.staging.len();
        if self.buffer.is_none() || needed > self.capacity {
            let new_cap = align_up_4(needed.next_power_of_two().max(INITIAL_DYNAMIC_BYTES));
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: new_cap as u64,
                usage: self.usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.capacity = new_cap;
        }
        let buf = self.buffer.as_ref()?;
        queue.write_buffer(buf, 0, &self.staging);
        Some(buf)
    }

    pub(super) fn clear(&mut self) {
        self.staging.clear();
    }
}
