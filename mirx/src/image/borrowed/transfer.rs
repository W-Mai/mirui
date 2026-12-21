use super::SurfaceView;
use crate::image::{
    BufferRequirementError, BufferRequirements, Region, RegionMemoryPlan, SurfaceDescriptor,
    SurfaceMemoryPlan, UnitMemoryPlan, samples,
};

/// Failure before any destination pixel or padding is changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum SurfaceCopyError {
    SurfaceMismatch,
    UnsupportedSourceOver(super::SampleLayout),
    UnsupportedPlaneFlags { index: u8, flags: u16 },
    Output(BufferRequirementError),
}

impl<'source> SurfaceView<'source> {
    /// Copies logical RAW samples into a caller-owned physical layout.
    ///
    /// Validation precedes every write. Row padding, allocation-only rows,
    /// inter-plane gaps, and unused low bits in sub-byte rows become zero.
    /// Unused output suffix bytes remain unchanged. No color conversion or
    /// allocation occurs. An indexed color table remains borrowed from the
    /// source; only sample planes move to the destination.
    pub fn copy_into<'output>(
        self,
        output: &'output mut [u8],
        plan: SurfaceMemoryPlan,
    ) -> Result<SurfaceView<'output>, SurfaceCopyError>
    where
        'source: 'output,
    {
        self.check_copy(plan.surface(), plan.buffer_requirements(), output)?;

        let output = &mut output[..plan.byte_len() as usize];
        output.fill(0);
        for (source, memory) in self.planes().zip(plan.planes()) {
            let geometry = source.geometry();
            let row_size = geometry.minimum_stride().expect("validated plane geometry") as usize;
            if row_size == 0 {
                continue;
            }
            let tail_mask = geometry.row_tail_mask();
            for (row, samples) in source.rows().expect("validated linear storage").enumerate() {
                let target_start = memory.data_offset() as usize + row * memory.stride() as usize;
                let target = &mut output[target_start..target_start + row_size];
                target.copy_from_slice(samples);
                if tail_mask != 0xff {
                    target[row_size - 1] &= tail_mask;
                }
            }
        }

        Ok(SurfaceView::from_plan(plan, output, self.color_table))
    }

    /// Copies an exact region into cropped output, with zero physical padding.
    ///
    /// No allocation or color conversion occurs. Palette bytes remain borrowed
    /// from the source. Invalid source identity, storage flags or caller buffers
    /// are rejected before writes; unused output suffix bytes remain unchanged.
    pub fn copy_region_into<'output>(
        self,
        output: &'output mut [u8],
        plan: RegionMemoryPlan,
    ) -> Result<SurfaceView<'output>, SurfaceCopyError>
    where
        'source: 'output,
    {
        self.copy_region_samples_into(output, plan)?;
        Ok(SurfaceView::from_plan(
            plan.memory_plan(),
            output,
            self.color_table,
        ))
    }

    /// Copies sample bytes without retaining source palette metadata.
    pub(crate) fn copy_region_samples_into(
        self,
        output: &mut [u8],
        plan: RegionMemoryPlan,
    ) -> Result<(), SurfaceCopyError> {
        let memory = plan.memory_plan();
        self.check_copy(plan.source_surface(), memory.buffer_requirements(), output)?;
        let output = &mut output[..memory.byte_len() as usize];
        output.fill(0);
        for (index, source) in self.planes().enumerate() {
            let geometry = source.geometry();
            let region = Region::new(0, 0, geometry.width(), geometry.height())
                .expect("logical plane bounds");
            plan.copy_plane(source, index as u8, region, output);
        }
        Ok(())
    }

    /// Copies one unit's selected source regions into the tight output prefix.
    pub(crate) fn copy_unit_tight_into(
        self,
        output: &mut [u8],
        memory: UnitMemoryPlan,
    ) -> Result<(), SurfaceCopyError> {
        self.check_copy(
            memory.source_surface(),
            memory.buffer_requirements(),
            output,
        )?;
        let output = &mut output[..memory.byte_len() as usize];
        output.fill(0);
        let mut target_start = 0;
        for target in memory.planes() {
            let source = self
                .plane(target.index())
                .expect("selected source surface plane");
            let region = target.source_region();
            let bits_per_element = u64::from(source.geometry().bits_per_element());
            let row_bits = u64::from(region.width()) * bits_per_element;
            let row_len = row_bits.div_ceil(8) as usize;
            if row_len == 0 {
                continue;
            }
            let source_start = u64::from(region.x()) * bits_per_element;
            let source_byte = (source_start / 8) as usize;
            let source_bit = (source_start % 8) as u8;
            for row in 0..region.height() {
                let source = source
                    .row(region.y() + row)
                    .expect("validated unit source row")
                    .expect("in-bounds unit source row");
                let target = &mut output[target_start..target_start + row_len];
                samples::copy(&source[source_byte..], source_bit, target, 0, row_bits);
                target_start += row_len;
            }
        }
        debug_assert_eq!(target_start, memory.sample_byte_len());
        Ok(())
    }

    fn check_copy(
        self,
        source: SurfaceDescriptor,
        buffer: BufferRequirements,
        output: &[u8],
    ) -> Result<(), SurfaceCopyError> {
        if self.surface != source {
            return Err(SurfaceCopyError::SurfaceMismatch);
        }
        for (index, plane) in self.planes().enumerate() {
            let flags = plane.memory().flags().bits();
            if flags != 0 {
                return Err(SurfaceCopyError::UnsupportedPlaneFlags {
                    index: index as u8,
                    flags,
                });
            }
        }
        buffer.validate(output).map_err(SurfaceCopyError::Output)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/image/borrowed/transfer.rs"]
mod tests;
