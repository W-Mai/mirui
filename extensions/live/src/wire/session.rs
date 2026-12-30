//! Session, handshake, acknowledgment, playback, telemetry, and log messages.

use super::TransferId;
use super::io::{WireMessage, WireReader, WireWriter};
use super::types::{Caps, RuntimeMode, StatusCode};

/// Starts a new connection. The device discards any partial upload and
/// leaves the running preview intact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    pub proto_version: u8,
    pub max_frame: u16,
    pub window_size: u8,
}

impl WireMessage<'_> for Hello {
    const ID: u8 = 0x01;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u8(self.proto_version)?;
        w.u16(self.max_frame)?;
        w.u8(self.window_size)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            proto_version: r.u8()?,
            max_frame: r.u16()?,
            window_size: r.u8()?,
        })
    }
}

impl Hello {
    /// Decode only a complete, compatible handshake before switching ports.
    pub fn accepts(frame: &[u8]) -> bool {
        let Some(hdr) = super::io::decode_header(frame).filter(|h| h.msg_id == Self::ID) else {
            return false;
        };
        let mut r = WireReader::new(hdr.body);
        Self::decode_body(&mut r)
            .is_some_and(|hello| r.remaining().is_empty() && hello.compatible())
    }

    pub(crate) fn compatible(self) -> bool {
        self.proto_version == super::PROTOCOL_VERSION
            && self.max_frame >= 64
            && self.window_size != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ping {
    pub timestamp_ms: u32,
}

impl WireMessage<'_> for Ping {
    const ID: u8 = 0x02;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.timestamp_ms)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            timestamp_ms: r.u32()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetPlayback {
    pub paused: bool,
    pub time_scale_x100: u16,
}

impl WireMessage<'_> for SetPlayback {
    const ID: u8 = 0x0F;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.bool(self.paused)?;
        w.u16(self.time_scale_x100)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            paused: r.bool()?,
            time_scale_x100: r.u16()?,
        })
    }
}

/// Host -> Device preview request to switch the device's system [`PowerLevel`]
/// (`0 = Active`, `1 = Dimmed`, `2 = Ambient`, `3 = Standby`, `4 = DeepSleep`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetPowerLevel {
    pub level: u8,
}

impl WireMessage<'_> for SetPowerLevel {
    const ID: u8 = 0x14;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        if self.level > 4 {
            return None;
        }
        w.u8(self.level)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let level = r.u8()?;
        if level > 4 || !r.remaining().is_empty() {
            return None;
        }
        Some(Self { level })
    }
}

/// Pixel format reported by a connected device during `Welcome`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WireColorFormat {
    #[default]
    Rgba8888 = 0,
    Bgra8888 = 1,
    Rgb888 = 2,
    Rgb565 = 3,
    Rgb565Swapped = 4,
}

impl WireColorFormat {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Rgba8888),
            1 => Some(Self::Bgra8888),
            2 => Some(Self::Rgb888),
            3 => Some(Self::Rgb565),
            4 => Some(Self::Rgb565Swapped),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rgba8888 => "RGBA8888",
            Self::Bgra8888 => "BGRA8888",
            Self::Rgb888 => "RGB888",
            Self::Rgb565 => "RGB565",
            Self::Rgb565Swapped => "RGB565 (BE)",
        }
    }

    pub const fn is_rgb565(self) -> bool {
        matches!(self, Self::Rgb565 | Self::Rgb565Swapped)
    }
}

#[cfg(feature = "device")]
impl From<mirui::render::texture::ColorFormat> for WireColorFormat {
    fn from(fmt: mirui::render::texture::ColorFormat) -> Self {
        use mirui::render::texture::ColorFormat;
        match fmt {
            ColorFormat::RGBA8888 => Self::Rgba8888,
            ColorFormat::BGRA8888 => Self::Bgra8888,
            ColorFormat::RGB888 => Self::Rgb888,
            ColorFormat::RGB565 => Self::Rgb565,
            ColorFormat::RGB565Swapped => Self::Rgb565Swapped,
        }
    }
}

/// Display geometry, HiDPI density, pixel format, safe area, and screen glass curvature
/// reported by a device during `Welcome`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceDisplay {
    /// Logical viewport width in mirui logical pixels.
    pub logical_w: u16,
    /// Logical viewport height in mirui logical pixels.
    pub logical_h: u16,
    /// Display scale factor in Q8.8 fixed point (`256 = 1.0x`, `512 = 2.0x`).
    pub scale_q8: u16,
    /// Native display framebuffer color format.
    pub color_format: WireColorFormat,
    /// Clockwise logical display rotation (`0` = 0°, `1` = 90°, `2` = 180°, `3` = 270°).
    pub rotation: u8,
    /// Logical safe-area insets `[top, right, bottom, left]`.
    pub safe_insets: [u16; 4],
    /// Physical screen glass corner radius in logical pixels (`0` = sharp rect, `w/2` = circle).
    pub screen_radius: u16,
    /// Physical straight-edge screen glass occlusion insets `[top, right, bottom, left]`.
    pub screen_insets: [u16; 4],
}

impl Default for DeviceDisplay {
    fn default() -> Self {
        Self {
            logical_w: 128,
            logical_h: 128,
            scale_q8: 256,
            color_format: WireColorFormat::Rgba8888,
            rotation: 0,
            safe_insets: [0; 4],
            screen_radius: 0,
            screen_insets: [0; 4],
        }
    }
}

/// Live Device -> Host notification emitted when the device display geometry,
/// scale, color format, safe area, or rotation changes mid-session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayChanged {
    pub logical_w: u16,
    pub logical_h: u16,
    pub scale_q8: u16,
    pub color_format: WireColorFormat,
    pub rotation: u8,
    pub safe_insets: [u16; 4],
    pub screen_radius: u16,
    pub screen_insets: [u16; 4],
}

impl DisplayChanged {
    #[inline]
    pub const fn from_display(d: DeviceDisplay) -> Self {
        Self {
            logical_w: d.logical_w,
            logical_h: d.logical_h,
            scale_q8: d.scale_q8,
            color_format: d.color_format,
            rotation: d.rotation,
            safe_insets: d.safe_insets,
            screen_radius: d.screen_radius,
            screen_insets: d.screen_insets,
        }
    }

    #[inline]
    pub const fn display(&self) -> DeviceDisplay {
        DeviceDisplay {
            logical_w: self.logical_w,
            logical_h: self.logical_h,
            scale_q8: self.scale_q8,
            color_format: self.color_format,
            rotation: self.rotation,
            safe_insets: self.safe_insets,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
        }
    }
}

impl WireMessage<'_> for DisplayChanged {
    const ID: u8 = 0x8D;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        if self.scale_q8 == 0 || self.rotation > 3 {
            return None;
        }
        w.u16(self.logical_w)?;
        w.u16(self.logical_h)?;
        w.u16(self.scale_q8)?;
        w.u8(self.color_format as u8)?;
        w.u8(self.rotation)?;
        for inset in self.safe_insets {
            w.u16(inset)?;
        }
        w.u16(self.screen_radius)?;
        for inset in self.screen_insets {
            w.u16(inset)?;
        }
        Some(())
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        let logical_w = r.u16()?;
        let logical_h = r.u16()?;
        let scale_q8 = r.u16()?;
        if scale_q8 == 0 {
            return None;
        }
        let color_format = WireColorFormat::from_u8(r.u8()?)?;
        let rotation = r.u8()?;
        if rotation > 3 {
            return None;
        }
        let safe_insets = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
        let screen_radius = r.u16()?;
        let screen_insets = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
        if !r.remaining().is_empty() {
            return None;
        }
        Some(Self {
            logical_w,
            logical_h,
            scale_q8,
            color_format,
            rotation,
            safe_insets,
            screen_radius,
            screen_insets,
        })
    }
}

/// Optional physical hardware shell preset or parametric bezel class.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellKind {
    /// No outer bezel; Studio applies `screen_radius` only.
    #[default]
    None = 0,
    /// Built-in Studio development-board frame (`esp32`).
    DevBoard = 1,
    /// Built-in Studio round watch frame (`watch`).
    Watch = 2,
    /// Built-in Studio handheld frame (`handheld`).
    Handheld = 3,
    /// Built-in Studio wide bar display frame (`bar`).
    Bar = 4,
    /// Lightweight parametric rounded enclosure defined by [`DeviceShell`].
    Parametric = 5,
}

impl ShellKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::None),
            1 => Some(Self::DevBoard),
            2 => Some(Self::Watch),
            3 => Some(Self::Handheld),
            4 => Some(Self::Bar),
            5 => Some(Self::Parametric),
            _ => None,
        }
    }
}

/// Optional exterior hardware fittings rendered around a parametric shell in Studio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellFittings(pub u16);

impl ShellFittings {
    pub const NONE: Self = Self(0);
    pub const USB_BOTTOM: Self = Self(1 << 0);
    pub const SIDE_BUTTON_RIGHT: Self = Self(1 << 1);
    pub const SIDE_BUTTON_LEFT: Self = Self(1 << 2);
    pub const CROWN_RIGHT: Self = Self(1 << 3);
    pub const SPEAKER_BOTTOM: Self = Self(1 << 4);
    pub const TOP_BUTTON: Self = Self(1 << 5);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }
}

/// Compact parametric enclosure descriptor (~22 bytes on the wire).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceShell {
    pub kind: ShellKind,
    /// Outer chassis bezel thickness `[top, right, bottom, left]` in logical pixels.
    pub bezel_insets: [u16; 4],
    /// Outer housing corner radius in logical pixels.
    pub housing_radius: u16,
    /// Inner black glass lip width around active pixels in logical pixels.
    pub ring_width: u8,
    /// Housing body RGBA (`alpha == 0` uses Studio theme default).
    pub housing_rgba: [u8; 4],
    /// Accent / trim RGBA (`alpha == 0` uses Studio theme default).
    pub accent_rgba: [u8; 4],
    /// Exterior hardware trim bitmask.
    pub fittings: ShellFittings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Welcome<'a> {
    pub session: u32,
    pub proto_version: u8,
    pub viewport_w: u16,
    pub viewport_h: u16,
    pub max_frame: u16,
    pub max_chunk: u16,
    pub max_module_bytes: u32,
    pub window_size: u8,
    pub caps: Caps,
    pub free_heap: u32,
    pub device_name: &'a str,
    pub scale_q8: u16,
    pub color_format: WireColorFormat,
    pub rotation: u8,
    pub safe_insets: [u16; 4],
    pub screen_radius: u16,
    pub screen_insets: [u16; 4],
    pub shell: Option<DeviceShell>,
    /// Byte length of the currently resident `.mirx` bundle (`0` if none).
    pub active_mirx_len: u32,
    /// Castagnoli CRC-32C (`0x82F6_3B78`) of the currently resident `.mirx` bundle (`0` if none).
    pub active_mirx_crc32: u32,
    /// Device runtime execution mode (`Aot` or `Mrvm`).
    pub runtime_mode: RuntimeMode,
    /// Static firmware version string (up to 32 bytes, e.g. `"0.65.0"`).
    pub fw_version: &'a str,
    /// Static firmware build/git tag (up to 32 bytes, e.g. `"g1d286b5-release"`).
    pub fw_build: &'a str,
}

impl Welcome<'_> {
    #[inline]
    pub const fn display(&self) -> DeviceDisplay {
        DeviceDisplay {
            logical_w: self.viewport_w,
            logical_h: self.viewport_h,
            scale_q8: self.scale_q8,
            color_format: self.color_format,
            rotation: self.rotation,
            safe_insets: self.safe_insets,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
        }
    }
}

impl<'a> WireMessage<'a> for Welcome<'a> {
    const ID: u8 = 0x81;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        if self.rotation > 3 {
            return None;
        }
        w.u32(self.session)?;
        w.u8(self.proto_version)?;
        w.u16(self.viewport_w)?;
        w.u16(self.viewport_h)?;
        w.u16(self.max_frame)?;
        w.u16(self.max_chunk)?;
        w.u32(self.max_module_bytes)?;
        w.u8(self.window_size)?;
        w.u32(self.caps.0)?;
        w.u32(self.free_heap)?;
        w.str_u8(self.device_name, 48)?;
        w.u16(self.scale_q8.max(1))?;
        w.u8(self.color_format as u8)?;
        w.u8(self.rotation)?;
        for inset in self.safe_insets {
            w.u16(inset)?;
        }
        w.u16(self.screen_radius)?;
        for inset in self.screen_insets {
            w.u16(inset)?;
        }
        match self.shell {
            None => w.u8(0)?,
            Some(shell) => {
                w.u8(1)?;
                w.u8(shell.kind as u8)?;
                for inset in shell.bezel_insets {
                    w.u16(inset)?;
                }
                w.u16(shell.housing_radius)?;
                w.u8(shell.ring_width)?;
                w.bytes(&shell.housing_rgba)?;
                w.bytes(&shell.accent_rgba)?;
                w.u16(shell.fittings.0)?;
            }
        }
        w.u32(self.active_mirx_len)?;
        w.u32(self.active_mirx_crc32)?;
        w.u8(self.runtime_mode as u8)?;
        w.str_u8(self.fw_version, 32)?;
        w.str_u8(self.fw_build, 32)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let session = r.u32()?;
        let proto_version = r.u8()?;
        let viewport_w = r.u16()?;
        let viewport_h = r.u16()?;
        let max_frame = r.u16()?;
        let max_chunk = r.u16()?;
        let max_module_bytes = r.u32()?;
        let window_size = r.u8()?;
        let caps = Caps(r.u32()?);
        let free_heap = r.u32()?;
        let device_name = r.str_u8()?;
        let scale_q8 = r.u16()?;
        if scale_q8 == 0 {
            return None;
        }
        let color_format = WireColorFormat::from_u8(r.u8()?)?;
        let rotation = r.u8()?;
        if rotation > 3 {
            return None;
        }
        let safe_insets = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
        let screen_radius = r.u16()?;
        let screen_insets = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
        let shell = match r.u8()? {
            0 => None,
            1 => {
                let kind = ShellKind::from_u8(r.u8()?)?;
                let bezel_insets = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
                let housing_radius = r.u16()?;
                let ring_width = r.u8()?;
                let housing_rgba = [r.u8()?, r.u8()?, r.u8()?, r.u8()?];
                let accent_rgba = [r.u8()?, r.u8()?, r.u8()?, r.u8()?];
                let fittings = ShellFittings(r.u16()?);
                Some(DeviceShell {
                    kind,
                    bezel_insets,
                    housing_radius,
                    ring_width,
                    housing_rgba,
                    accent_rgba,
                    fittings,
                })
            }
            _ => return None,
        };
        let active_mirx_len = r.u32()?;
        let active_mirx_crc32 = r.u32()?;
        let runtime_mode = RuntimeMode::from_u8(r.u8()?)?;
        let fw_version = r.str_u8()?;
        let fw_build = r.str_u8()?;
        if !r.remaining().is_empty() {
            return None;
        }
        Some(Self {
            session,
            proto_version,
            viewport_w,
            viewport_h,
            max_frame,
            max_chunk,
            max_module_bytes,
            window_size,
            caps,
            free_heap,
            device_name,
            scale_q8,
            color_format,
            rotation,
            safe_insets,
            screen_radius,
            screen_insets,
            shell,
            active_mirx_len,
            active_mirx_crc32,
            runtime_mode,
            fw_version,
            fw_build,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pong {
    pub timestamp_ms: u32,
    pub viewport_w: u16,
    pub viewport_h: u16,
    pub free_heap: u32,
    pub fps_x10: u16,
    pub reloads: u16,
    pub xray_on: bool,
}

impl WireMessage<'_> for Pong {
    const ID: u8 = 0x82;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.timestamp_ms)?;
        w.u16(self.viewport_w)?;
        w.u16(self.viewport_h)?;
        w.u32(self.free_heap)?;
        w.u16(self.fps_x10)?;
        w.u16(self.reloads)?;
        w.bool(self.xray_on)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            timestamp_ms: r.u32()?,
            viewport_w: r.u16()?,
            viewport_h: r.u16()?,
            free_heap: r.u32()?,
            fps_x10: r.u16()?,
            reloads: r.u16()?,
            xray_on: r.bool()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ack {
    /// The addressed transfer, or zero for a non-upload command.
    pub transfer: TransferId,
    pub req_seq: u16,
    pub req_type: u8,
    pub status: StatusCode,
    pub arg: u32,
}

impl WireMessage<'_> for Ack {
    const ID: u8 = 0x83;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        self.transfer.encode(w)?;
        w.u16(self.req_seq)?;
        w.u8(self.req_type)?;
        w.u8(self.status as u8)?;
        w.u32(self.arg)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            transfer: TransferId::decode(r)?,
            req_seq: r.u16()?,
            req_type: r.u8()?,
            status: StatusCode::from_u8(r.u8()?),
            arg: r.u32()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Telemetry {
    pub free_heap: u32,
    pub fps_x10: u16,
    pub reloads: u16,
    pub last_frame_us: u32,
    pub mirx_bytes: u32,
    pub xray_on: bool,
}

impl WireMessage<'_> for Telemetry {
    const ID: u8 = 0x85;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u32(self.free_heap)?;
        w.u16(self.fps_x10)?;
        w.u16(self.reloads)?;
        w.u32(self.last_frame_us)?;
        w.u32(self.mirx_bytes)?;
        w.bool(self.xray_on)
    }

    fn decode_body(r: &mut WireReader<'_>) -> Option<Self> {
        Some(Self {
            free_heap: r.u32()?,
            fps_x10: r.u16()?,
            reloads: r.u16()?,
            last_frame_us: r.u32()?,
            mirx_bytes: r.u32()?,
            xray_on: r.bool()?,
        })
    }
}

/// A change in the device's actual render result. The header sequence
/// identifies the Hello. The diagnostic is opaque and empty on recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderStatus<'a> {
    pub error: &'a str,
}

impl<'a> WireMessage<'a> for RenderStatus<'a> {
    const ID: u8 = 0x8b;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.str_u8(self.error, 255)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let error = r.str_u8()?;
        r.remaining().is_empty().then_some(Self { error })
    }
}

/// A diagnostic for the accepted Hello sequence. A device may also send
/// startup diagnostics with sequence zero before the first handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Log<'a> {
    pub level: u8,
    pub msg: &'a str,
}

impl Log<'_> {
    pub(crate) const MAX_BYTES: usize = 180;
}

impl<'a> WireMessage<'a> for Log<'a> {
    const ID: u8 = 0x86;

    fn encode_body(&self, w: &mut WireWriter<'_>) -> Option<()> {
        w.u8(self.level)?;
        w.str_u8(self.msg, Self::MAX_BYTES)
    }

    fn decode_body(r: &mut WireReader<'a>) -> Option<Self> {
        let level = r.u8()?;
        let msg = r.str_u8()?;
        (msg.len() <= Self::MAX_BYTES && r.remaining().is_empty()).then_some(Self { level, msg })
    }
}
