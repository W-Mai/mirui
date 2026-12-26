# 屏幕、输入与硬件加速移植 {#porting-a-display-and-input-backend}

`mirui` 通过四组正交的接口将声明式 UI 树、布局引擎与响应式状态同底层硬件解耦：
- **`Surface`**：汇报屏幕逻辑尺寸与像素格式（`DisplayInfo`）、排空原始输入事件（`InputEvent`），并将发生变化的物理像素脏矩形（`PhysicalRect`）刷上屏幕；
- **`FramebufferAccess` 与 `RendererFactory`**：将单缓冲或多缓冲 CPU 帧缓冲暴露给 `SwRendererFactory`（自动获得滚动像素平移复用与双缓冲脏区镜像同步），或绑定自定义 GPU 渲染器；
- **`RenderEngine` 与 `compose_backend!`**：将受支持的操作路由给 2D 位块搬运外设（如 `STM32 DMA2D`、`NXP PXP`）或 2.5D 矢量 GPU（如支持硬件路径绘制与 `vg_lite_query_feature` 动态特性查询的 `VeriSilicon VG-Lite`），仅在遇到当前硬件不支持的特性时回退给软件光栅化器；
- **`set_clock`、`Storage` 与 `AudioSink`**：在 `no_std` 裸机或 RTOS 上接入硬件单调时钟、Flash 键值存储与 I2S/DMA 音频合成。

<MiruiSnippet recipe="porting-inspector" label="Surface & Dirty Window" file="recipes.rs" height="220px">

<template #exercise>

点击 `Touch Tap` 或 `Rotary +1` 切换触发重绘的 `PhysicalRect` 脏矩形，或点击 `RGB565 (2B)` / `RGBA8 (4B)` 切换像素格式，观察 `flush(area)` 如何计算 SPI 窗口指令（`CASET` / `RASET` 起止坐标）与本次 DMA 传输字节数。

</template>

</MiruiSnippet>

<ArchFlow kind="porting-dma-vsync" />

| 移植目标 | 直达章节 |
| --- | --- |
| 为当前硬件选择最轻量的接入层级 | [选择移植层级](#choosing-a-porting-tier) |
| 快速点亮 SPI LCD（`ST7735` / `ILI9341` / `GC9A01`） | [Tier 1：`FramebufSurface`](#tier-1-callback-framebuffer) |
| 无全屏帧缓冲条带渲染与零拷贝 DMA（`BandSurface` 与 `PixelTransport`） | [条带渲染与 `PixelTransport` 零拷贝 DMA](#band-surface-and-pixel-transport) |
| 对接双缓冲 SDRAM / DMA 扫描输出 | [Tier 2：`Surface` 与 `FramebufferAccess`](#tier-2-custom-surface-and-framebuffer) |
| 接入触摸屏、旋钮编码器与物理按键 | [输入驱动接入](#wiring-touch-rotary-and-keys) |
| 挂载 DMA2D / PXP / VG-Lite 硬件加速 | [Tier 3：`compose_backend!`](#tier-3-hardware-acceleration) |
| 对接裸机单调时钟、Flash 存储与 I2S 音频 | [时钟、存储与音频](#clocks-storage-and-audio) |

---

## 选择移植层级 {#choosing-a-porting-tier}

根据目标硬件的屏幕接口与内存形态，选择最轻量的接入层级：

| 层级 | 典型硬件场景 | 需要实现的接口 | 帧缓冲所有权 | 输入与硬件加速能力 |
| --- | --- | --- | --- | --- |
| **Tier 1 · 回调帧缓冲 / 条带缓冲** | SPI / QSPI / I2C 小屏（`ST7789`、`ST7735`、`GC9A01`、`ILI9341`） | 向 `FramebufSurface` / `BandSurface` 传入 `\|buf, area: PhysicalRect\|` 闭包或 `PixelTransport` | `FramebufSurface` 持有 `Vec<u8>` 或调用方静态缓冲（`from_buffer`）；`BandSurface` 仅用 `16–40` 行小条带缓冲 | 可用 `.input(...)` 挂输入、用 `ping_pong` 跑零拷贝 DMA，或平滑升级至 Tier 2 |
| **Tier 2 · 自定义 `Surface` + `FramebufferAccess` / `BandAccess`** | 静态 BSS/SRAM DMA 缓冲、RTOS（`NuttX`、`Vela`、`Zephyr`、`FreeRTOS`）、Linux `fbdev` / `DRM` | 实现 `Surface` + `FramebufferAccess`（或条带渲染用的 `BandAccess`） | 调用方持有的静态数组、`mmap` 显存或双缓冲 DMA 环 | 完整的 `poll_event()` 队列（触控、旋钮、按键、滚轮）+ Age-2 `DoubleBuffered` 或自动双缓冲镜像 |
| **Tier 3 · 2D Blitter / VG-Lite 矢量 GPU** | 2D 位块外设（`STM32 DMA2D`、`NXP PXP`）或 2.5D 矢量 GPU（`VG-Lite`，支持 `vg_lite_query_feature`） | 实现 `RenderEngine<SwRenderer>` + `compose_backend!` + `FullFrameFactory` / `RendererFactory`（或完整 `Renderer`） | 与 `SwRenderer` 共享帧缓冲，或由设备管理 `BackendTarget` | 硬件加速矩形/位块搬运或贝塞尔路径绘制（`vg_lite_draw`），不支持的特性按命令自动回退至软件光栅化 |

---

## Tier 1：用 `FramebufSurface` 快速点亮 SPI 屏幕 {#tier-1-callback-framebuffer}

如果板级工程已配置好全局分配器（`extern crate alloc`），并通过 SPI 或 8080 并口向外部屏幕控制器推送像素，直接使用内置的 `FramebufSurface` 即可在十几行代码内跑通画面。

### 像素格式与 SPI 字节序 (`RGB565Swapped` vs `RGB565`) {#pixel-formats-and-spi-byte-order}

绝大多数 SPI 屏幕驱动芯片（`ST7789`、`ST7735`、`GC9A01`、`ILI9341`）要求按 **高字节在前（MSB-first / 大端序）** 发送 16 位 RGB565 像素，而 ARM Cortex-M 与 RISC-V MCU 是小端序。此时应直接选择 `ColorFormat::RGB565Swapped`——软件光栅化器在画像素时就会直接写出高低字节交换后的 RGB565，SPI DMA 可以直接发送内存切片，无需在 `flush` 里再跑一遍字节翻转循环：

| `ColorFormat` | 每像素字节数 | 内存字节排列 | 适用屏幕与总线 |
| --- | --- | --- | --- |
| `RGB565Swapped` | `2` | `[msb, lsb]`（大端序 RGB565） | 小端序 MCU 通过 SPI / QSPI 驱动 `ST7789`、`GC9A01`、`ILI9341` 等屏幕 |
| `RGB565` | `2` | `[lsb, msb]`（原生小端序） | 并口 RGB / LTDC / MIPI DSI / Linux `fbdev` 16-bpp 显存 |
| `RGB888` | `3` | `[r, g, b]` 紧凑排列 | 24 位并口 RGB 或 MIPI DSI |
| `RGBA8888` | `4` | `[r, g, b, a]` | 桌面窗口、Web Canvas 与 GPU 纹理上传目标 |
| `BGRA8888` | `4` | `[b, g, r, a]` | Linux DRM、X11 与 Windows 原生扫描输出缓冲 |

### 按 `PhysicalRect` 切片发送 `CASET` / `RASET` 窗口指令 {#slicing-the-dirty-rectangle-for-caset-raset}

在调用 `app.render_dirty()`（或 `app.tick()`）期间，`FramebufSurface` 会针对本帧的每个物理脏矩形调用一次闭包。注意：`buf` 是完整的 `W × H` 全屏帧缓冲（行跨距 `STRIDE = W * bpp` 字节）；当局部脏区宽度小于全屏宽度（`area.width() < W`）时，请按行截取该矩形窗口对应的切片发送给 SPI：

```rust
use mirui::prelude::*;
use mirui::render::texture::ColorFormat;
use mirui::surface::{RedrawStrategy, framebuf::FramebufSurface};
use mirui::types::PhysicalRect;

const W: u16 = 240;
const H: u16 = 240;
const BPP: usize = ColorFormat::RGB565Swapped.bytes_per_pixel(); // 2
const STRIDE: usize = W as usize * BPP;

let surface = FramebufSurface::builder(
    W,
    H,
    |buf: &[u8], area: PhysicalRect| {
        if area.is_empty() {
            return;
        }
        let x0 = area.x();
        let y0 = area.y();
        let w = area.width();
        let h = area.height();
        let x1 = x0 + w - 1;
        let y1 = y0 + h - 1;

        // 1. 发送 CASET (0x2A)，参数为闭区间 [(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8]
        // 2. 发送 RASET (0x2B)，参数为闭区间 [(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8]
        // 3. 发送 RAMWR (0x2C)，随后通过 SPI DMA 传输窗口像素：
        if x0 == 0 && w == W {
            // 若脏区横跨整屏宽度，直接发起单次连续 DMA 传输：
            let start = y0 as usize * STRIDE;
            let end = (y0 + h) as usize * STRIDE;
            let _contiguous = &buf[start..end];
        } else {
            // 否则按行遍历局部窗口内的像素切片（每行偏移递增 STRIDE）：
            for row in y0..(y0 + h) {
                let offset = row as usize * STRIDE + x0 as usize * BPP;
                let _slice = &buf[offset..offset + w as usize * BPP];
            }
        }
        let _ = (x1, y1);
    },
)
.format(ColorFormat::RGB565Swapped)
// 当 SPI 片选/指令建立开销较大时，可将多块稀疏脏区合并为单个外接矩形一次性刷新：
.redraw_strategy(RedrawStrategy::BoundingBox)
.build();

let mut app = App::new(surface);
let _root = app.spawn_root().id();
app.render().unwrap();
```

---

## 条带渲染与 `PixelTransport` 零拷贝 DMA {#band-surface-and-pixel-transport}

当完整帧缓冲放不进片上 SRAM（例如 `360×360` RGB565 全屏帧缓冲需 `253 KiB`，已超出 ESP32-C3 或紧凑型 Cortex-M 的 SRAM 预算），或者希望通过所有权移交式 DMA 零拷贝推屏、避免驱动侧中转缓冲拷贝时，请使用 `BandSurface`、`BandAccess` 与 `PixelTransport`：

### 有界条带渲染（`BandSurface` 与 `BandAccess`） {#band-surface}

`BandSurface` 实现 `Surface` 与 `BandAccess`（`band_capacity_pixels`、`acquire_band`、`submit_band`），并自动配对 `SwBandRendererFactory`（`BandRendererMaker` + `present_band_frame`）。本帧每个物理脏矩形都会被切分为若干互不重叠的小条带，逐条渲染进调用方提供的小块条带缓冲（例如 16–40 行）：

- **`BandSurface::single(storage, w, h, format, flush_cb)`**：同步单条带表面，底层使用调用方自有存储（`&mut [u8]` 或 `[u8; N]`，零堆分配）。与 `FramebufSurface` 不同，传给 `flush_cb` 的切片**仅紧凑包含当前 `area`**（长度为 `area.width() * area.height() * bpp` 字节，字节 `0` 即 `(area.x(), area.y())`），直接发 `CASET`/`RASET` 后一次性连续写入整段切片即可。
- **`BandSurface::with_transport(buf, w, h, format, transport)`**：基于 `PixelTransport<Buf>` 的单缓冲零拷贝 DMA 条带表面。
- **`BandSurface::ping_pong(buf_a, buf_b, w, h, format, transport)`**：双缓冲乒乓零拷贝 DMA 条带表面，让 CPU 光栅化第 `k` 条带与硬件 DMA 发送第 `k - 1` 条带流水重叠执行。

由于条带渲染不保留完整 CPU 帧缓冲，`SwBandRendererFactory` 汇报 `supports_scroll_blit() == false` 且 `supports_snapshot() == false`（屏幕端 GRAM 保留旧像素，因此 `persistence()` 仍为 `BackbufferPersistence::Persistent`，仅切分并发送本帧脏区）。

### 零拷贝 DMA（`PixelTransport`、`TransferFrame`）与 Age-2 双缓冲 `FramebufSurface` {#pixel-transport-and-age2}

`mirui::surface::transport::PixelTransport<Buf>` 同时服务于 `BandSurface` 与 `FramebufSurface`：

- **`buffer_slice` / `buffer_slice_mut`** 定义在传输 trait 本身上，硬件 HAL 的 DMA 缓冲类型无需编写绕开孤儿规则的包装结构体即可直接接入。
- **`start(&mut self, buf: Buf, frame: TransferFrame<'_>)`** 接管 `Buf` 所有权并依据 `frame`（包含 `format`、`buffer_rect`、`stride_bytes`、`regions`，以及辅助方法 `packed_len()`、`contiguous_range(rect)`、`contiguous_row_band()` 和零分配迭代器 `row_ranges(rect)`）发起硬件传输。在带 D-Cache 的芯片上，请在 `start()` 中对 `frame.regions`（或 `contiguous_row_band()`）执行 Clean D-Cache，并在 `Self::Transfer::drop` 中取消或等待 DMA 完成再释放 `Buf`。
- **`wait(&mut self, transfer)`** 在总线传输完成后归还 `Buf`；可选的非阻塞探测 **`is_done(&self, transfer)`** 会在 `Surface::frame_end()` 中轮询，让空闲帧及时拉高片选释放总线而不阻塞流水重叠。
- **`FramebufSurface` 零拷贝构造器**：
  - `FramebufSurface::from_buffer(storage, w, h, format, flush_cb)` — 调用方静态缓冲 + 同步刷新回调（零堆分配）；
  - `FramebufSurface::with_transport(buf, w, h, format, transport)` — 单槽零拷贝 DMA 全屏帧缓冲（默认 `BackbufferPersistence::Persistent`；若传输层另持有一份前台扫描缓冲，可调用 `.persistence(BackbufferPersistence::DoubleBuffered)`）；
  - `FramebufSurface::ping_pong(buf_a, buf_b, w, h, format, transport)` — 双槽乒乓零拷贝 DMA / 扫描输出，默认启用 **`BackbufferPersistence::DoubleBuffered`（buffer age = 2）**：`App` 自动向新获取的槽位重绘“上一帧 + 本帧”的脏区并集，让第 `N + 1` 帧 CPU 渲染与第 `N` 帧硬件传输并行且**无需在两槽之间做脏区镜像拷贝**（若传输层还持有第三块前台缓冲以做 VSync 三缓冲，可调用 `.transient()`）。

```rust
use mirui::prelude::*;
use mirui::render::RenderError;
use mirui::render::texture::ColorFormat;
use mirui::surface::band::BandSurface;
use mirui::surface::transport::{PixelTransport, TransferFrame};

const W: u16 = 240;
const H: u16 = 240;
const BAND_LINES: usize = 20;
const BAND_BYTES: usize = W as usize * BAND_LINES * 2; // 每条带 9.6 KiB

#[repr(C, align(32))]
struct DmaBandBuf([u8; BAND_BYTES]);

struct SpiDmaTransport;

impl PixelTransport<DmaBandBuf> for SpiDmaTransport {
    type Transfer = DmaBandBuf;

    fn buffer_slice(buf: &DmaBandBuf) -> &[u8] {
        &buf.0
    }

    fn buffer_slice_mut(buf: &mut DmaBandBuf) -> &mut [u8] {
        &mut buf.0
    }

    fn start(
        &mut self,
        buf: DmaBandBuf,
        frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (DmaBandBuf, RenderError)> {
        // 条带表面保证从偏移 0 起为单个紧凑矩形区域：
        if let Some(len) = frame.packed_len() {
            let _bytes = &buf.0[..len];
            // 执行 Clean D-Cache，按 `frame.buffer_rect` 发 CASET/RASET 并启动 SPI DMA。
        }
        Ok(buf)
    }

    fn wait(&mut self, transfer: Self::Transfer) -> Result<DmaBandBuf, (DmaBandBuf, RenderError)> {
        // 等待 SPI DMA 完成中断后将条带缓冲归还给 CPU。
        Ok(transfer)
    }
}

let surface = BandSurface::ping_pong(
    DmaBandBuf([0; BAND_BYTES]),
    DmaBandBuf([0; BAND_BYTES]),
    W,
    H,
    ColorFormat::RGB565Swapped,
    SpiDmaTransport,
)
.build()
.unwrap();

let mut app = App::new(surface);
let _root = app.spawn_root().id();
app.render().unwrap();
```

---

## Tier 2：实现 `Surface` 与 `FramebufferAccess` {#tier-2-custom-surface-and-framebuffer}

当你的硬件工程需要：
1. 将帧缓冲放在**静态 BSS / SRAM / PSRAM 段**（32 字节对齐以配合 DMA 与 Cache 行，零堆分配）；
2. 在 `poll_event()` 中投递电容触摸、旋钮编码器或矩阵按键事件；
3. 利用 `begin_flush()` → `flush(area)` → `end_flush()` 协调异步 DMA 通道或 VSync 同步信号；或
4. 在**双缓冲 / 多缓冲**之间轮换扫描输出，

请直接在板级结构体上实现 `Surface` 与 `FramebufferAccess`。由于 `SwRendererFactory` 已经为所有实现了 `FramebufferAccess` 的类型提供了泛型实现（blanket impl），写好后直接调用 `App::new(your_surface)` 即可获得完整的软件光栅化与局部脏区更新能力；`Surface` 与 `RendererFactory` 也自带默认空的 `visit_caches` 方法，无内部缓存的表面无需实现任何额外的缓存检查 trait：

```rust
use mirui::prelude::*;
use mirui::render::RenderError;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::{
    BackbufferPersistence, DisplayInfo, FramebufferAccess, InputEvent, RedrawStrategy,
    SafeAreaInsets, Surface,
};
use mirui::types::{Fixed, PhysicalRect};

const PHYS_W: u16 = 240;
const PHYS_H: u16 = 280;
const FB_LEN: usize = PHYS_W as usize * PHYS_H as usize * 2;

#[repr(C, align(32))]
pub struct AlignedFb(pub [u8; FB_LEN]);

pub struct BoardSurface {
    fb: AlignedFb,
    pending_events: [Option<InputEvent>; 8],
    event_head: usize,
    event_len: usize,
    dirty_count: u32,
}

impl BoardSurface {
    pub const fn new() -> Self {
        Self {
            fb: AlignedFb([0; FB_LEN]),
            pending_events: [const { None }; 8],
            event_head: 0,
            event_len: 0,
            dirty_count: 0,
        }
    }

    pub fn push_input(&mut self, event: InputEvent) {
        if self.event_len < self.pending_events.len() {
            let slot = (self.event_head + self.event_len) % self.pending_events.len();
            self.pending_events[slot] = Some(event);
            self.event_len += 1;
        }
    }
}

impl Surface for BoardSurface {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(PHYS_W, PHYS_H, Fixed::ONE, ColorFormat::RGB565Swapped)
    }

    fn physical_size(&self) -> (u32, u32) {
        (u32::from(PHYS_W), u32::from(PHYS_H))
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        // 为圆角表盘或传感器开孔预留逻辑安全区内边距：
        SafeAreaInsets {
            top: Fixed::from_int(12),
            right: Fixed::ZERO,
            bottom: Fixed::from_int(12),
            left: Fixed::ZERO,
        }
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        // 在本帧开始传输前等待上一轮异步 SPI DMA 完成。
        Ok(())
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        if !area.is_empty() {
            self.dirty_count += 1;
            // 对 `area` 所在内存范围执行 Clean D-Cache 并启动 SPI/QSPI DMA。
        }
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        // 本帧所有脏矩形传输完毕后提交（例如拉高 CS 或触发面板刷新）。
        Ok(())
    }

    fn abort_flush(&mut self) {
        // 若渲染中途报错中止，释放总线占用；未完成的脏区会由 App 自动保留到下一帧重试。
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        if self.event_len == 0 {
            return None;
        }
        let event = self.pending_events[self.event_head].take();
        self.event_head = (self.event_head + 1) % self.pending_events.len();
        self.event_len -= 1;
        event
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        RedrawStrategy::Adaptive
    }
}

impl FramebufferAccess for BoardSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.fb.0,
            PHYS_W,
            PHYS_H,
            ColorFormat::RGB565Swapped,
        )
        .expect("static buffer matches PHYS_W * PHYS_H * 2")
    }
}

let mut app = App::new(BoardSurface::new());
let _root = app.spawn_root().id();
app.render().unwrap();
```

### 仿射软件渲染 {#affine-software-rendering}

在 `no_std` 目标上，`SwRendererFactory::platform_default()`（`App::new(surface)` 与 `App::builder(surface).build()` 的默认选择）默认使用 2D 仿射光栅器，从而让 3D 透视代码在 MCU 固件中被编译器彻底裁切（DCE）；在 `std` 桌面端则默认启用 3D 透视光栅器。调用 `App::builder(surface).affine().build()` 可在任意平台显式锁定 2D 仿射模式，调用 `App::builder(surface).projective().build()` 可在 `no_std` 上显式启用 3D 透视。仿射模式下旋转、缩放、平移与显式四边形均可用；非单位 `DrawRequest::projective` 会在路由阶段返回 `RenderError::Unsupported(RenderFeature::ProjectiveGeometry)`。

使用透视效果或允许脚本引入透视效果时，保留默认渲染器。软件离屏目标和局部回退区域继承
当前选择。自定义包装渲染器应转发 `Renderer::software_rasterizer()`。

### 双缓冲扫描输出与自动脏区镜像 {#double-buffered-scanout-and-mirroring}

在使用 LTDC / MIPI DSI / Linux DRM 等直接从内存扫描输出（scanout）的显示控制器时，单缓冲边画边扫会产生画面撕裂。使用双缓冲（一个前台缓冲供硬件扫描、一个后台缓冲供 `mirui` 绘制）时，局部脏区重绘要求两个缓冲区始终保持像素一致。

你**不需要**自己手写脏区拷贝逻辑，也不需要退化回每帧全屏重绘。只需让 `Surface::buffer_count` 返回 `2`，并在 `end_flush()` 翻转缓冲区后，通过 `FramebufferAccess::all_buffers` 返回 `[刚刚绘制完成的缓冲, 待同步的空闲缓冲]`。`SwRendererFactory::mirror_buffers` 会在 `end_flush()` 成功后自动完成两步同步：
1. 先在空闲缓冲上原地执行本帧的滚动像素平移（`plan.shifts`）；
2. 再将本帧实际重绘的物理脏矩形（`redraw`）从已完成缓冲拷贝到空闲缓冲中。

<ArchFlow kind="double-buffer-mirror" />

```rust
use alloc::{vec, vec::Vec};
use mirui::render::RenderError;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::{DisplayInfo, FramebufferAccess, InputEvent, Surface};
use mirui::types::{Fixed, PhysicalRect};

const W: u16 = 320;
const H: u16 = 240;
const LEN: usize = W as usize * H as usize * 2;

pub struct DoubleBufferedSurface {
    buffers: [[u8; LEN]; 2],
    draw_index: usize,
    last_presented: usize,
}

impl Surface for DoubleBufferedSurface {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(W, H, Fixed::ONE, ColorFormat::RGB565)
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        // 在 VSync 边界将扫描输出切换到 `self.draw_index`，并交换下一帧的可写槽位：
        self.last_presented = self.draw_index;
        self.draw_index ^= 1;
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        None
    }

    fn buffer_count(&self) -> usize {
        2
    }
}

impl FramebufferAccess for DoubleBufferedSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.buffers[self.draw_index],
            W,
            H,
            ColorFormat::RGB565,
        )
        .unwrap()
    }

    fn all_buffers(&mut self) -> Vec<Texture<'_>> {
        // 在 `end_flush()` 成功后调用：
        // 第一个元素必须是刚刚完成的帧缓冲（`last_presented`），后面依次是可写的非活动缓冲。
        let (first, second) = self.buffers.split_at_mut(1);
        let (completed, inactive) = if self.last_presented == 0 {
            (&mut first[0], &mut second[0])
        } else {
            (&mut second[0], &mut first[0])
        };
        vec![
            Texture::new(completed, W, H, ColorFormat::RGB565).unwrap(),
            Texture::new(inactive, W, H, ColorFormat::RGB565).unwrap(),
        ]
    }
}
```

### D-Cache 缓存一致性与 DMA 防撕裂屏障 {#dcache-coherency-and-dma}

在启用了数据缓存（D-Cache）的高性能 MCU/SoC（如 **ARM Cortex-M7**、**Cortex-A** 或带缓存的 **RISC-V** 核心）上，CPU 软件光栅化写入的是 D-Cache，而 SPI DMA、LTDC 与 DMA2D 直接通过总线矩阵读写物理 SRAM/PSRAM。请严格遵守以下三条缓存同步规则，防止局部刷新区域出现陈旧横纹或混合花屏：

| 访问交接方向 | 必须执行的屏障操作 | 物理原因 |
| --- | --- | --- |
| **CPU `SwRenderer` → SPI / LTDC DMA 读取** | 启动 DMA 前对脏矩形覆盖的缓存行执行 **Clean D-Cache** (`SCB_CleanDCache_by_Addr`) | 将 CPU 刚画在缓存里的新像素写回物理 SRAM，防止 DMA 传出旧数据 |
| **CPU `SwRenderer` → 2D 加速器 (`DMA2D` / `PXP`)** | 在 `RenderEngine::begin` 中执行 **Clean & Invalidate D-Cache** (`SCB_CleanInvalidateDCache_by_Addr`) | 确保硬件加速器看到之前的 CPU 像素，同时作废即将被硬件覆写的 CPU 缓存行 |
| **2D 加速器 (`DMA2D`) → CPU `SwRenderer`** | 在 `RenderEngine::end` 中等待硬件传输完成标志（TCIF）并执行内存屏障 (`dmb`) | 防止 2D 引擎仍在写内存时 CPU 提前介入读写同一行像素 |

---

## 接入触摸屏、旋钮编码器与物理按键 {#wiring-touch-rotary-and-keys}

`Surface::poll_event(&mut self)` 每次返回一条 `InputEvent`，直到队列排空返回 `None`。所有空间坐标（`PointerDown`、`PointerMove`、`PointerUp`、`Wheel`）均使用**逻辑像素坐标**（`0..display_info().width`、`0..display_info().height`）并以定点数 `Fixed` 表示：
- 当 `display_info().scale` 为 `Fixed::ONE`（`1.0`）时，直接用 `Fixed::from_int(raw_x)` 转换触摸芯片读出的整数坐标；
- 当启用了 HiDPI 缩放（例如 `480×480` 物理屏幕设置 `scale = 2.0`、逻辑视口 `240×240`）时，将物理触摸坐标除以缩放比：`Fixed::from_int(raw_x) / scale`。

### 屏幕旋转 (`MADCTL`) 与触控坐标映射 {#panel-rotation-and-touch-mapping}

当通过屏幕驱动芯片的 `MADCTL (0x36)` 寄存器（`MV`、`MX`、`MY` 位）旋转显示方向时，电容触摸芯片往往仍按原生竖屏方向汇报坐标。在构造 `InputEvent` 前按以下公式将 `(raw_x, raw_y)` 映射为逻辑 `(x, y)`：

| 旋转角度 | `MADCTL` 寄存器位 | 逻辑宽高 `(W, H)` | 触控坐标变换公式 `(raw_x, raw_y) -> (x, y)` |
| --- | --- | --- | --- |
| **0°（原生竖屏）** | `0x00` | `(PHYS_W, PHYS_H)` | `(raw_x, raw_y)` |
| **顺时针 90°（横屏）** | `MV \| MX` (`0x60`) | `(PHYS_H, PHYS_W)` | `(raw_y, PHYS_W - 1 - raw_x)` |
| **180°（倒置竖屏）** | `MX \| MY` (`0xC0`) | `(PHYS_W, PHYS_H)` | `(PHYS_W - 1 - raw_x, PHYS_H - 1 - raw_y)` |
| **顺时针 270°（反向横屏）** | `MV \| MY` (`0xA0`) | `(PHYS_H, PHYS_W)` | `(PHYS_H - 1 - raw_y, raw_x)` |

```rust
use mirui::input::event::input::{
    InputEvent, KEY_HW_BUTTON_0, KEY_RETURN, KEY_ROTARY_PRESS, Key, PointerKind, Rotary,
};
use mirui::types::Fixed;

/// 电容触摸采样转换（如 FT6336 / CST816 / GT911）。
pub fn map_touch_sample(touching: bool, was_touching: bool, x: i32, y: i32) -> Option<InputEvent> {
    let x = Fixed::from_int(x);
    let y = Fixed::from_int(y);
    match (was_touching, touching) {
        (false, true) => Some(InputEvent::PointerDown {
            kind: PointerKind::Touch,
            id: 0,
            x,
            y,
        }),
        (true, true) => Some(InputEvent::PointerMove {
            kind: PointerKind::Touch,
            id: 0,
            x,
            y,
        }),
        (true, false) => Some(InputEvent::PointerUp {
            kind: PointerKind::Touch,
            id: 0,
            x,
            y,
        }),
        (false, false) => None,
    }
}

/// 正交旋钮编码器或智能手表表冠刻度（顺时针 +1，逆时针 -1）。
pub fn map_rotary_detent(delta: i16) -> InputEvent {
    Rotary { id: 0, delta }.into()
}

/// 表冠下按或侧边 GPIO 物理按键（`0..N`）。
pub fn map_hw_button(button_index: u32, pressed: bool) -> InputEvent {
    let code = if button_index == 0 {
        KEY_ROTARY_PRESS
    } else {
        KEY_HW_BUTTON_0 + (button_index - 1)
    };
    Key {
        code,
        physical: None,
        pressed,
        modifiers: None,
        repeat: Some(false),
    }
    .into()
}

/// 键盘/按键导航的确认键（触发聚焦控件的提交或默认动作）。
pub fn map_enter_key(pressed: bool) -> InputEvent {
    Key {
        code: KEY_RETURN,
        physical: None,
        pressed,
        modifiers: None,
        repeat: Some(false),
    }
    .into()
}
```

### 中断服务函数 (ISR) 到 UI 主线程的无锁环形队列 {#lock-free-isr-event-queue}

严禁在硬件中断（ISR）内直接调用 `App` 的任何方法。正确做法是在 GPIO / 正交编码器 / 触摸中断中将轻量原始事件推入单生产者单消费者（SPSC）无锁环形队列，唤醒主线程，并在 `Surface::poll_event()` 中排空：

```rust
use core::sync::atomic::{AtomicUsize, Ordering};
use mirui::input::event::input::{InputEvent, KEY_ROTARY_PRESS, Key, Rotary};

#[derive(Clone, Copy)]
pub enum RawIrqEvent {
    RotaryStep(i16),
    CrownPress(bool),
}

pub struct IsrRing<const N: usize> {
    slots: [core::cell::UnsafeCell<Option<RawIrqEvent>>; N],
    head: AtomicUsize,
    tail: AtomicUsize,
}

unsafe impl<const N: usize> Sync for IsrRing<N> {}

impl<const N: usize> IsrRing<N> {
    pub const fn new() -> Self {
        Self {
            slots: [const { core::cell::UnsafeCell::new(None) }; N],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// 在 GPIO / 旋钮编码器中断服务函数（ISR，单生产者）中调用：
    pub fn push_from_isr(&self, ev: RawIrqEvent) -> bool {
        let tail = self.tail.load(Ordering::Relaxed);
        let next = (tail + 1) % N;
        if next == self.head.load(Ordering::Acquire) {
            return false; // 队列已满
        }
        unsafe { *self.slots[tail].get() = Some(ev) };
        self.tail.store(next, Ordering::Release);
        true
    }

    /// 在 UI 主线程的 `Surface::poll_event(&mut self)`（单消费者）中调用：
    pub fn pop_for_surface(&self) -> Option<InputEvent> {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return None;
        }
        let raw = unsafe { (*self.slots[head].get()).take() }?;
        self.head.store((head + 1) % N, Ordering::Release);
        Some(match raw {
            RawIrqEvent::RotaryStep(delta) => Rotary { id: 0, delta }.into(),
            RawIrqEvent::CrownPress(pressed) => Key {
                code: KEY_ROTARY_PRESS,
                physical: None,
                pressed,
                modifiers: None,
                repeat: Some(false),
            }
            .into(),
        })
    }
}
```

### 休眠生命周期与内存告警钩子 {#lifecycle-and-memory-pressure-hooks}

- **息屏挂起与唤醒恢复（`AppSuspend` / `AppResume`）**：在关闭屏幕背光或进入低功耗睡眠前投递 `InputEvent::AppSuspend`，唤醒后投递 `InputEvent::AppResume`。`App` 会在挂起时自动取消未完成的触摸拖拽手势，并触发 `PersistencePlugin` 将待存状态写入 Flash。
- **内存吃紧清理（`app.handle_memory_warning()`）**：当系统堆水位告警时，调用 `app.handle_memory_warning()` 可立即释放可重建的文本整形、路径排布与离屏渲染缓存，同时完整保留应用业务状态。

---

## Tier 3：用 `compose_backend!` 接入 2D 位块加速与 VG-Lite 矢量 GPU {#tier-3-hardware-acceleration}

嵌入式 SoC 上的图形加速外设通常分为两类，它们的能力边界差异很大，而 `RenderEngine<T>` + `compose_backend!` 可以同时覆盖这两种硬件形态：

| 硬件加速类别 | 典型 IP 与芯片平台 | 原生硬件加速能力 | 动态特性查询与回退边界 |
| --- | --- | --- | --- |
| **固定功能 2D Blitter** | **STM32 Chrom-ART DMA2D**、**NXP PXP**、**Renesas DRW2D**、**ESP32-P4 PPA** | 轴对齐纯色矩形填充（`fill_rect`）、像素格式转换（`RGB565` ↔ `ARGB8888`）与无旋转/仅缩放纹理搬运（`blit`） | 无硬件矢量路径光栅化器与 3D 透视能力——将 `fill_rect` 与 `blit` 路由给硬件，圆角、贝塞尔路径与文字交还 `SwRenderer` |
| **2.5D 矢量与合成 GPU** | **VeriSilicon VG-Lite**（NXP i.MX RT1170 / RT595、恒玄 BES2700 / BES2800、炬芯等） | 硬件二次/三次贝塞尔路径细分与填充（`vg_lite_draw`，支持 `NonZero` / `EvenOdd`）、路径描边（`gcFEATURE_BIT_VG_STROKE_PATH`）、3×3 透视矩阵纹理合成（`vg_lite_blit`）、硬件线性/径向渐变（`gcFEATURE_BIT_VG_LINEAR_GRADIENT_EXT` / `RADIAL_GRADIENT`）与遮罩裁剪（`gcFEATURE_BIT_VG_MASK`） | 不同芯片集成的 VG-Lite IP 裁剪配置不同：在 `RenderEngine::route` 中通过 **`vg_lite_query_feature(feature)`** 查询当前芯片支持的特性位，将受支持的 `fill_path`、`stroke_path`、透视 `blit` 与渐变直接交由 `vg_lite_*` 硬件执行，仅在当前芯片未合成某项扩展特性（或遇到高斯模糊 `ApplyBlur`）时回退至 `SwRenderer` |

借助 `RenderEngine<T>` 与 `compose_backend!`，你只需按外设真实能力实现对应的加速分支：
1. 在 `route(&self, target, request)` 中检查 `DrawRequest`（对于 **VG-Lite** 等可配置 IP，同时结合 `vg_lite_query_feature(gcFEATURE_BIT_VG_*)` 的特性位）；
2. 若当前硬件支持该几何、画刷与混合模式，返回 `Ok(RenderRoute::Native)` 并在 `submit` 中提交给外设（写 `DMA2D` 寄存器或调用 `vg_lite_draw` / `vg_lite_blit`）；
3. 其余操作委托给 `target.route(request)` 或返回 `RenderRoute::ExactFallback(...)`——`compose_backend!` 会在从硬件引擎切回 `SwRenderer` 时自动调用一次 `end(&mut self, target)`（如等待 `DMA2D TCIF` 标志或调用 `vg_lite_finish()` 提交并等待 GPU 命令缓冲完成），随后由 `SwRenderer` 在同一块帧缓冲上接力绘制。

<ArchFlow kind="compose-backend-route" />

### 示例 A：固定功能 2D 位块加速器 (`DMA2D` / `PXP`) {#example-a-fixed-function-2d-blitter}

整帧工厂需同时实现 `FullFrameFactory<B>`（声明 `type Renderer<'a>` 与 `make`）和 `RendererFactory<B>`，并将 `present_frame` / `snapshot_frame` 委托给 `present_full_frame` / `snapshot_full_frame`（无内部缓存时直接继承默认空的 `visit_caches` 即可）：

```rust
use mirui::render::{
    ActiveFlush, DrawCommand, DrawRequest, FramePaintContext, FullFrameFactory, PreparedDraw,
    PresentError, PresentTimings, RenderEngine, RenderError, RenderRoute, Renderer,
    RendererFactory, SwRenderer, SwRendererFactory, present_full_frame, snapshot_full_frame,
};
use mirui::surface::FramebufferAccess;
use mirui::types::{Fixed, PhysicalRect, Viewport};
use mirui_macros::compose_backend;

#[derive(Default)]
pub struct Dma2dEngine {
    pub hw_fills: u32,
}

impl<'a> RenderEngine<SwRenderer<'a>> for Dma2dEngine {
    fn route(
        &self,
        target: &SwRenderer<'a>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        request.validate()?;
        // DMA2D 仅加速无旋转、无透视、直角（radius == 0）且不透明的纯色矩形填充：
        if request.projective.is_identity()
            && request.command.transform().is_identity()
            && let DrawCommand::Fill {
                quad: None,
                radius,
                opa: 255,
                ..
            } = request.command
            && *radius == Fixed::ZERO
        {
            return Ok(RenderRoute::Native);
        }
        // 圆角矩形、矢量路径、字形与复杂混合自动交还给 SwRenderer：
        target.route(request)
    }

    fn begin(&mut self, _target: &mut SwRenderer<'a>) -> Result<(), RenderError> {
        // 进入连续硬件绘制会话前执行 Clean & Invalidate D-Cache。
        Ok(())
    }

    fn submit(
        &mut self,
        target: &mut SwRenderer<'a>,
        draw: &PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        let request = draw.request();
        if self.route(target, &request)? == RenderRoute::Native
            && let DrawCommand::Fill { area, color, .. } = request.command
        {
            self.hw_fills += 1;
            // 实际驱动中在此处根据 `target.viewport.physical_rect(...)` 配置 DMA2D OMAR/OOR/NLR 寄存器。
            let _ = (area, color);
        }
        target.submit(draw)
    }

    fn end(&mut self, _target: &mut SwRenderer<'a>) {
        // 在切回 CPU 软件光栅化器访问同一块 RAM 帧缓冲前，轮询等待 DMA2D TCIF 传输完成标志。
    }
}

compose_backend! {
    pub struct Dma2dHybrid {
        sw: SwRenderer,
        dma2d: Dma2dEngine,
    }
    route {
        default => sw,
        fill_rect => dma2d,
    }
}

#[derive(Default)]
pub struct Dma2dFactory {
    sw: SwRendererFactory,
}

impl<B: FramebufferAccess> FullFrameFactory<B> for Dma2dFactory {
    type Renderer<'a>
        = Dma2dHybrid<SwRenderer<'a>, Dma2dEngine>
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> Self::Renderer<'a> {
        let sw = self.sw.make(backend, transform);
        Dma2dHybrid::new(sw, Dma2dEngine::default())
    }
}

impl<B: FramebufferAccess> RendererFactory<B> for Dma2dFactory {
    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }

    fn mirror_buffers(
        &mut self,
        backend: &mut B,
        plan: &mirui::ui::dirty::DirtyRegions,
        redraw: &[PhysicalRect],
        transform: &Viewport,
    ) -> Result<(), RenderError> {
        self.sw.mirror_buffers(backend, plan, redraw, transform)
    }

    fn trim_memory(&mut self) {
        RendererFactory::<B>::trim_memory(&mut self.sw);
    }
}
```

### 示例 B：支持路径绘制与 `vg_lite_query_feature` 的 VG-Lite 2.5D 矢量 GPU {#example-b-vg-lite-vector-gpu}

与单纯的 2D DMA 位块搬运器不同，**VeriSilicon VG-Lite** 原生支持矢量路径光栅化（将 `M / L / Q / C / Z` 路径编码为 `vg_lite_path_t` 并通过 `vg_lite_draw` 硬件填充或描边）、圆角矩形、3×3 单应性透视矩阵纹理合成（`vg_lite_blit`）以及硬件渐变。由于不同 SoC 厂商在综合 VG-Lite IP 时开启的硬件特性位（`gcFEATURE_BIT_VG_*`）不尽相同，可在初始化时通过 `vg_lite_query_feature` 读取硬件能力表，并将 `fill_path`、`stroke_path`、`fill_rect` 与 `blit` 全部纳入 `compose_backend!` 路由：

```rust
use mirui::render::{
    DrawCommand, DrawRequest, Paint, PreparedDraw, RenderEngine, RenderError, RenderRoute,
    Renderer, SwRenderer,
};
use mirui_macros::compose_backend;

/// 启动时通过 `vg_lite_query_feature(gcFEATURE_BIT_VG_*)` 探测并缓存的硬件特性表。
#[derive(Clone, Copy)]
pub struct VgLiteFeatures {
    pub stroke_path: bool,     // gcFEATURE_BIT_VG_STROKE_PATH != 0
    pub linear_grad_ext: bool, // gcFEATURE_BIT_VG_LINEAR_GRADIENT_EXT != 0
    pub radial_grad: bool,     // gcFEATURE_BIT_VG_RADIAL_GRADIENT != 0
}

pub struct VgLiteEngine {
    pub features: VgLiteFeatures,
    pub hw_paths: u32,
}

impl<'a> RenderEngine<SwRenderer<'a>> for VgLiteEngine {
    fn route(
        &self,
        target: &SwRenderer<'a>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        request.validate()?;
        match request.command {
            // VG-Lite 原生支持二次/三次贝塞尔曲线填充与圆角矩形（根据特性位决定是否硬件加速渐变画刷）：
            DrawCommand::FillPath { paint, .. } => {
                let paint_ok = match paint {
                    Paint::Color(_) => true,
                    Paint::LinearGradient(_) => self.features.linear_grad_ext,
                    Paint::RadialGradient(_) => self.features.radial_grad,
                };
                if paint_ok {
                    Ok(RenderRoute::Native)
                } else {
                    target.route(request)
                }
            }
            DrawCommand::StrokePath { paint, .. } if self.features.stroke_path => match paint {
                Paint::Color(_) => Ok(RenderRoute::Native),
                _ => target.route(request),
            },
            // VG-Lite 的 vg_lite_blit / vg_lite_draw 原生支持 3x3 仿射与透视变换矩阵：
            DrawCommand::Fill { .. } | DrawCommand::Blit { .. } => Ok(RenderRoute::Native),
            // 高斯模糊（ApplyBlur）或当前芯片未开启的扩展特性自动交还 SwRenderer：
            _ => target.route(request),
        }
    }

    fn submit(
        &mut self,
        target: &mut SwRenderer<'a>,
        draw: &PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        let request = draw.request();
        if self.route(target, &request)? == RenderRoute::Native {
            self.hw_paths += 1;
            // 将 mirui::render::PathCmd 编码为 VLC_OP_MOVE / LINE / QUAD / CUBIC / CLOSE，
            // 并调用 `vg_lite_draw(&vg_target, &vg_path, fill_rule, &matrix, blend, color)`。
        }
        target.submit(draw)
    }

    fn end(&mut self, _target: &mut SwRenderer<'a>) {
        // 调用 `vg_lite_finish()` 提交命令缓冲并等待 GPU 完成后，再允许 CPU 访问同一块帧缓冲。
    }
}

compose_backend! {
    pub struct VgLiteHybrid {
        sw: SwRenderer,
        vglite: VgLiteEngine,
    }
    route {
        default => sw,
        fill_rect => vglite,
        fill_path => vglite,
        stroke_path => vglite,
        blit => vglite,
    }
}
```

构造应用时调用 `App::builder(surface).renderer(Dma2dFactory::default()).build()`（或自定义的 `VgLiteFactory`）即可启用混合加速管线。如果目标平台是拥有独立显存纹理的完整 GPU 后端，请直接实现 `Renderer` 与 `BackendTarget`（详见[各平台渲染目标存储](backend-targets.md)与[混合后端与软件回退](backend-fallback.md)）。

---

## 裸机时钟、Flash 存储与 I2S 音频 {#clocks-storage-and-audio}

### 1. 单调时钟注入 (`mirui::core::time::set_clock`) {#_1-monotonic-clock-mirui-core-time-set-clock}

在 `std` 环境下，`mirui` 会在首次读取时自动锚定系统单调时钟；在 `no_std` 裸机或 RTOS 环境下，可在构造应用时直接调用一行 `App::builder(surface).clock(board_uptime_ns).build()`——一步完成 `mirui::core::time::set_clock` 注册与 `MonoClock` 安装——也可以封装为可复用 `Plugin`：

```rust
use mirui::app::plugin::{Plugin, PluginContext};
use mirui::core::time;
use mirui::ecs::MonoClock;

fn board_uptime_ns() -> u64 {
    // 读取硬件定时器、DWT 周期计数器或 RTOS tick 并折算为纳秒：
    16_666_667
}

pub struct BoardClockPlugin;

impl Plugin for BoardClockPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        time::set_clock(board_uptime_ns);
        app.add_resource(MonoClock::from_time_source());
    }
}
```

用 `app.add_plugin(BoardClockPlugin)` 安装插件（或直接使用单行写法 `App::builder(surface).clock(board_uptime_ns).build()`）。

### 2. 动态节拍与低功耗睡眠主循环 (`wfi` & RTOS 唤醒) {#_2-tick-less-sleep-and-low-power-main-loop}

在电池供电的手表、手环与传感器终端上，空转轮询 `app.tick()` 会白白消耗电量。`app.try_step()` 一次完成输入、系统与脏区渲染，并直接返回 `Result<StepOutcome, RenderError>`（`StepOutcome::Presented`、`StepOutcome::Idle` 或 `StepOutcome::Quit`），无需在 flush 回调里手工维护原子标志：遇到 `Presented` 时按帧节拍推进，遇到 `Idle` 时挂起在 RTOS 信号量上或执行 `wfi`（Wait For Interrupt）。除触摸与旋钮中断外，还要保留一个周期性唤醒定时器，让长按判定与 `#[timer]` 定时器继续推进：

```rust
use mirui::app::StepOutcome;
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;

let surface = FramebufSurface::new(240, 240, |_buf, _area| {
    // 将脏区像素刷到显示总线（SPI/DMA）。
});
let mut app = App::new(surface);
let _root = app.spawn_root().id();
app.render().unwrap();

// 低功耗嵌入式事件循环的单轮迭代：
match app.try_step() {
    Ok(StepOutcome::Presented) => {
        // 活动帧：按 16ms 节拍或等待 VSync / DMA 完成中断。
    }
    Ok(StepOutcome::Idle) => {
        // 静止帧：本帧没有 flush。执行 cortex_m::asm::wfi() 或阻塞等待中断信号量。
    }
    Ok(StepOutcome::Quit) => { /* 退出循环 */ }
    Err(_err) => { /* 记录或处理 RenderError */ }
}
```

### 3. Flash 键值存储对接 (`mirui::core::storage::Storage`) {#_2-flash-kv-storage-mirui-core-storage-storage}

若要将 `#[model(persistence)]` 状态保存到 SPI NorFlash、LittleFS、KVDB、NVS 或 EEPROM，只需实现同步的 `Storage` trait 并传给 `PersistencePlugin::new(storage)`。当待写入的字节与已存储字节相同时，返回 `WriteOutcome::Unchanged` 即可跳过擦写，保护 Flash 寿命：

```rust
use alloc::vec::Vec;
use mirui::core::storage::{Storage, StorageError, WriteOutcome};

pub struct FlashKvStorage;

impl Storage for FlashKvStorage {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let _ = key;
        // 仅当键不存在时返回 Ok(None)；遇到 CRC 校验失败或总线错误时返回 Err(StorageError::Io)。
        Ok(None)
    }

    fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
        if self.read(key)?.as_deref() == Some(value) {
            return Ok(WriteOutcome::Unchanged);
        }
        // 将 `value` 字节写入对应 `key` 的 Flash / KV 扇区：
        Ok(WriteOutcome::Written)
    }

    fn remove(&mut self, key: &str) -> Result<(), StorageError> {
        let _ = key;
        Ok(())
    }
}
```

### 4. I2S / DMA 音频合成 (`AudioMixer` 与 `AudioSink`) {#_3-i2s-dma-audio-synthesis-audiomixer-audiosink}

启用 `audio` 特性后，`AudioMixer<V>` 可以在**零堆分配**的前提下将多声部合成波形与乐谱直接渲染进调用方提供的 `i16` PCM 缓冲区。在 I2S DMA 半传输/全传输中断或 RTOS 音频线程中调用 `mixer.render_mono(&mut dma_half_buffer)`，并实现 `AudioSink` 接收来自 `app.audio()` 的控制命令：

```rust
use mirui::audio::{AudioBank, AudioCommand, AudioMixer, AudioSink, MixerError};

static BANK: AudioBank = AudioBank::new(&[]);

pub struct I2sAudioSink {
    mixer: AudioMixer<8>,
}

impl I2sAudioSink {
    pub fn new(sample_rate: u32) -> Result<Self, MixerError> {
        Ok(Self {
            mixer: AudioMixer::new(&BANK, sample_rate)?,
        })
    }

    /// 在 I2S DMA 半缓冲中断或 RTOS 音频线程中调用：
    pub fn fill_dma_buffer(&mut self, pcm_mono: &mut [i16]) {
        self.mixer.render_mono(pcm_mono);
    }
}

impl AudioSink for I2sAudioSink {
    type Error = MixerError;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        Ok(())
    }

    fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error> {
        self.mixer.apply(command)
    }
}
```

---

## 板级移植验收清单 {#porting-checklist}

| 阶段 | 验收项 | 常见配置错误表现 | 排查与修正方法 |
| --- | --- | --- | --- |
| **01 · 无头冒烟测试** | 在宿主机 `cargo test` 中将 `#[compose]` 树挂载到 `App::headless(W, H)` | 上板后偶发文本截断或路径超限 | 上板前先在单测中验证布局尺寸与 `Text(capacity: N)` / `PathStore` 容量 |
| **02 · 三色条与字节序** | 并排绘制纯红 `(255,0,0)`、纯绿 `(0,255,0)`、纯蓝 `(0,0,255)` 色块 | 红蓝颠倒，或绿色条出现高低位断裂杂色 | 红蓝颠倒切换 `MADCTL` 的 BGR 位；绿色断裂在 `RGB565` 与 `RGB565Swapped` 间切换 |
| **03 · 局部脏区跨距** | 点击独立小按钮触发 `area.width() < W` 的局部刷新 | 局部重绘区域变成斜纹或画面错位 | 确认 `CASET/RASET` 终点坐标为闭区间 `(x+w-1, y+h-1)`，且逐行偏移按 `W * bpp` 递增 |
| **04 · D-Cache 与 DMA 同步** | 快速拖动滑块或滚动列表 | 局部脏矩形内出现水平陈旧像素条纹 | 启动 DMA 前执行 `SCB_CleanDCache_by_Addr`，并在 `begin_flush()` 中等待上一帧 DMA 完成 |
| **05 · 触控旋转与空闲功耗** | 依次点击屏幕四角按钮，随后静置屏幕 | 触控坐标镜像/旋转错位；静止时电流偏高 | 对照 `MADCTL` 触控变换表修正 `(x, y)`，并在某次 `tick()` 没有任何 flush 时进入 `wfi` 休眠 |

---

## 硬件参考工程 (`mirui-examples`) {#hardware-reference-projects}

完整的板级点亮与外设驱动示例维护在 [`W-Mai/mirui-examples`](https://github.com/W-Mai/mirui-examples)，直接复用上文的 `Surface`、局部脏区刷屏、输入映射与 `no_std` 契约：

| 示例工程 | 目标硬件 / 仿真环境 | 涵盖的移植要点 |
| --- | --- | --- |
| **[`esp32c3-animation`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-animation)** | ESP32-C3 Super Mini + ST7735S `128×128` SPI 屏（`SCK=GPIO5`、`SDA=GPIO4`、`CS=GPIO6`、`DC=GPIO7`、`RST=GPIO3`、`LED=GPIO2`） | 全量画廊演示、`RGB565Swapped` 26 MHz SPI 局部脏区刷新（可达 160 FPS），以及 Espressif QEMU 串口离屏帧校验（`esp-test-offscreen`）。 |
| **[`esp32c3-chord-prompter`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-chord-prompter)** | ESP32-C3 Super Mini + ST7735S + BLE 射频（`esp-radio` + `trouble-host`） | 基于 Embassy 异步运行时的浏览器 BLE GATT 曲谱下发，与 `128×128` 屏上的节拍同步和弦提词 UI 并行运行。 |
| **[`nuttx_demo`](https://github.com/W-Mai/mirui-examples/tree/main/examples/nuttx_demo)** | Apache NuttX `rv-virt:fb`（QEMU `virtio-gpu`） | 通过 `nuttx` 后端特性接入 POSIX `/dev/fb0`（支持 `RGB565` / `RGBA8888`）、触控与键盘轮询以及局部刷新。 |

### 将热路径代码放入指令 RAM {#hot-code-iram}

在指令缓存较小的 XIP 单片机上，把 `mirui` 的高频模块从 Flash 移入可执行 RAM（如 `esp-hal` 的 `.rwtext`、Cortex-M 的 `.itcm` / `.ramfunc` 等）可显著消除 Flash XIP 缓存抖动。由于不同芯片和 HAL 的可执行段名与片上 RAM 预算差异很大，`mirui` 框架本身不写死芯片或链接段，而是由固件工程按板级预算通过链接脚本自行配置。

以 `esp-hal` 为例，在 `.cargo/config.toml` 中开启其内置 `.rwtext` 钩子（`ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK = "true"`），并在链接搜索路径（如 `build.rs` 的 `cargo:rustc-link-search`）下提供板级 `rwtext_hook.x`。需同时匹配 `.literal.*` 与 `.text.*`，确保 Xtensa 架构的字面量池紧邻函数体：

```ld
/* rwtext_hook.x — 按具体芯片的 IRAM 余量增删模块 */
*(.literal.*mirui*ecs*world* .text.*mirui*ecs*world*)
*(.literal.*mirui*app*frame* .text.*mirui*app*frame*)
*(.literal.*mirui*app*runner* .text.*mirui*app*runner*)
*(.literal.*mirui*ui*render_system* .text.*mirui*ui*render_system*)
*(.literal.*mirui*render*backends*sw*rect_fill* .text.*mirui*render*backends*sw*rect_fill*)
```

`rwtext_hook.x` 会被包含在 `.rwtext` 内、`_rwtext_len` 之前，`esp-hal` 会自动计入 IRAM 边界。启用后请务必检查链接产物的 `.rwtext` 体量与栈预留，并在真实负载下实测峰值栈用量——尤其在指令与数据共享片上 SRAM 的芯片上。Cortex-M 或其他 HAL 可按对应链接脚本将选定 `.text.*` 放入 `.itcm` / `.ramfunc` 等可执行 RAM 段。

更完整的通用领域优化（布局、绘制、编译与总线）与分芯片配置（ESP32-S3/C3、ARM Cortex-M 与 Linux/NuttX）见[性能调优](tuning/index.md)。
