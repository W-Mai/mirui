use super::SampleLayout;

macro_rules! open_color_value {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(u8);

        impl $name {
            pub const fn new(value: u8) -> Self {
                Self(value)
            }

            pub const fn raw(self) -> u8 {
                self.0
            }
        }

        impl From<u8> for $name {
            fn from(value: u8) -> Self {
                Self::new(value)
            }
        }

        impl From<$name> for u8 {
            fn from(value: $name) -> Self {
                value.raw()
            }
        }
    };
}

open_color_value!(/// Open color-primary identifier.
                  ColorPrimaries);

impl ColorPrimaries {
    pub const UNSPECIFIED: Self = Self(0);
    pub const BT709: Self = Self(1);
    pub const BT470_M: Self = Self(2);
    pub const BT470_BG: Self = Self(3);
    pub const BT601_525: Self = Self(4);
    pub const BT601_625: Self = Self(5);
    pub const BT2020: Self = Self(6);
    pub const DISPLAY_P3: Self = Self(7);
    pub const ADOBE_RGB: Self = Self(8);
}

open_color_value!(/// Open transfer-function identifier.
                  TransferFunction);

impl TransferFunction {
    pub const UNSPECIFIED: Self = Self(0);
    pub const LINEAR: Self = Self(1);
    pub const SRGB: Self = Self(2);
    pub const GAMMA_22: Self = Self(3);
    pub const BT709: Self = Self(4);
    pub const PQ: Self = Self(5);
    pub const HLG: Self = Self(6);
}

open_color_value!(/// Open color-matrix identifier.
                  ColorMatrix);

impl ColorMatrix {
    pub const UNSPECIFIED: Self = Self(0);
    pub const IDENTITY: Self = Self(1);
    pub const BT601: Self = Self(2);
    pub const BT709: Self = Self(3);
    pub const BT2020_NCL: Self = Self(4);
    pub const YCGCO: Self = Self(5);
}

open_color_value!(/// Open signal-range identifier.
                  ColorRange);

impl ColorRange {
    pub const UNSPECIFIED: Self = Self(0);
    pub const FULL: Self = Self(1);
    pub const LIMITED: Self = Self(2);
}

open_color_value!(/// Open chroma-siting identifier.
                  ChromaSiting);

impl ChromaSiting {
    pub const NONE: Self = Self(0);
    pub const LEFT: Self = Self(1);
    pub const CENTER: Self = Self(2);
    pub const TOP_LEFT: Self = Self(3);
    pub const TOP: Self = Self(4);
    pub const BOTTOM_LEFT: Self = Self(5);
    pub const BOTTOM: Self = Self(6);
}

/// Color interpretation independent of sample packing and byte coding.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ColorDescription {
    primaries: ColorPrimaries,
    transfer: TransferFunction,
    matrix: ColorMatrix,
    range: ColorRange,
    chroma_siting: ChromaSiting,
    profile_id: u16,
}

impl ColorDescription {
    /// No color channels. This is the canonical description for alpha-only
    /// layouts.
    pub const NONE: Self = Self::new(
        ColorPrimaries::UNSPECIFIED,
        TransferFunction::UNSPECIFIED,
        ColorMatrix::UNSPECIFIED,
        ColorRange::UNSPECIFIED,
        ChromaSiting::NONE,
        0,
    );

    /// Full-range sRGB samples with BT.709 primaries.
    pub const SRGB: Self = Self::new(
        ColorPrimaries::BT709,
        TransferFunction::SRGB,
        ColorMatrix::IDENTITY,
        ColorRange::FULL,
        ChromaSiting::NONE,
        0,
    );

    /// Limited-range BT.709 YUV with left-sited 4:2:0 chroma.
    pub const BT709_YUV_LIMITED: Self = Self::new(
        ColorPrimaries::BT709,
        TransferFunction::BT709,
        ColorMatrix::BT709,
        ColorRange::LIMITED,
        ChromaSiting::LEFT,
        0,
    );

    pub const fn new(
        primaries: ColorPrimaries,
        transfer: TransferFunction,
        matrix: ColorMatrix,
        range: ColorRange,
        chroma_siting: ChromaSiting,
        profile_id: u16,
    ) -> Self {
        Self {
            primaries,
            transfer,
            matrix,
            range,
            chroma_siting,
            profile_id,
        }
    }

    pub const fn primaries(self) -> ColorPrimaries {
        self.primaries
    }

    pub const fn transfer(self) -> TransferFunction {
        self.transfer
    }

    pub const fn matrix(self) -> ColorMatrix {
        self.matrix
    }

    pub const fn range(self) -> ColorRange {
        self.range
    }

    pub const fn chroma_siting(self) -> ChromaSiting {
        self.chroma_siting
    }

    pub const fn profile_id(self) -> u16 {
        self.profile_id
    }

    pub const fn with_profile_id(mut self, profile_id: u16) -> Self {
        self.profile_id = profile_id;
        self
    }

    /// Validates the color interpretation required by a known sample layout.
    pub fn validate_for(self, layout: SampleLayout) -> Result<(), ColorDescriptionError> {
        if !layout.is_known() {
            return Err(ColorDescriptionError::UnknownSampleLayout(layout));
        }
        if layout.is_alpha() {
            return if self == Self::NONE {
                Ok(())
            } else {
                Err(ColorDescriptionError::UnexpectedColorChannels)
            };
        }
        if self.primaries == ColorPrimaries::UNSPECIFIED {
            return Err(ColorDescriptionError::MissingPrimaries);
        }
        if self.transfer == TransferFunction::UNSPECIFIED {
            return Err(ColorDescriptionError::MissingTransfer);
        }
        if self.range == ColorRange::UNSPECIFIED {
            return Err(ColorDescriptionError::MissingRange);
        }

        if layout.is_yuv() {
            if self.matrix == ColorMatrix::UNSPECIFIED || self.matrix == ColorMatrix::IDENTITY {
                return Err(ColorDescriptionError::MissingYuvMatrix);
            }
            if self.chroma_siting == ChromaSiting::NONE {
                return Err(ColorDescriptionError::MissingChromaSiting);
            }
        } else {
            if self.matrix != ColorMatrix::IDENTITY {
                return Err(ColorDescriptionError::UnexpectedColorMatrix);
            }
            if self.range != ColorRange::FULL {
                return Err(ColorDescriptionError::UnexpectedColorRange);
            }
            if self.chroma_siting != ChromaSiting::NONE {
                return Err(ColorDescriptionError::UnexpectedChromaSiting);
            }
        }
        Ok(())
    }
}

/// Invalid pairing of a color description and decoded sample layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ColorDescriptionError {
    UnknownSampleLayout(SampleLayout),
    UnexpectedColorChannels,
    MissingPrimaries,
    MissingTransfer,
    MissingRange,
    MissingYuvMatrix,
    MissingChromaSiting,
    UnexpectedColorMatrix,
    UnexpectedColorRange,
    UnexpectedChromaSiting,
}

#[cfg(test)]
#[path = "../../tests/unit/image/color.rs"]
mod tests;
