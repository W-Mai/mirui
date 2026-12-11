//! Theme, `ColorToken`, and locale synchronization messages.

use super::io::{WireMessage, WireReader, WireWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetTheme<'a> {
    pub dark: bool,
    pub theme: &'a str,
}

impl<'a> WireMessage<'a> for SetTheme<'a> {
    const ID: u8 = 0x08;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.bool(self.dark)?;
        w.str_u8(self.theme, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self {
            dark: r.bool()?,
            theme: r.str_u8()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetColorToken<'a> {
    pub name: &'a str,
    pub rgba: [u8; 4],
}

impl<'a> WireMessage<'a> for SetColorToken<'a> {
    const ID: u8 = 0x09;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        if self.name.is_empty() {
            return None;
        }
        w.bytes(&self.rgba)?;
        w.str_u8(self.name, 64)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let s = r.take(4)?;
        let rgba = [s[0], s[1], s[2], s[3]];
        let name = r.str_u8()?;
        (!name.is_empty()).then_some(Self { name, rgba })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResetColorTokens;

impl WireMessage<'_> for ResetColorTokens {
    const ID: u8 = 0x0A;

    fn encode_body(&self, _w: &mut WireWriter<'_>) -> Option<()> {
        Some(())
    }

    fn decode_body(_r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetLocale<'a> {
    pub tag: &'a str,
}

impl<'a> WireMessage<'a> for SetLocale<'a> {
    const ID: u8 = 0x0B;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.str_u8(self.tag, 32)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        Some(Self { tag: r.str_u8()? })
    }
}
