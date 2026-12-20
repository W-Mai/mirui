# MIRX 媒体资产与编解码 {#mirx-media}

`mirx` 是 mirui 用于 `IMAGE`、`FONT` 与 `FRAMES` 时间线的受检二进制资产容器。资产在构建期由 `cargo xtask gen-mirx` 编码并预检，在运行期通过统一的 `DecodeRequest` 显式约束几何尺寸、地址对齐、内存域与缓存一致性动作。

<MiruiSnippet recipe="mirx-preview" label="索引调色板与区域解码预览" file="recipes.rs" height="190px">

<template #exercise>

点击 `Swap Palette` 在三套调色板间切换索引采样结果，点击 `Crop / Full` 对比 `16×16` 整帧绘制与 `8×8` 中心区域裁剪。

</template>

</MiruiSnippet>

<ArchFlow kind="mirx-container" />

| 块类型 / API | 存储与编码方式 | 运行期内存模型 |
| --- | --- | --- |
| **`IMAGE`**（`Texture::from_mirx`、`Texture::plan_mirx`、`Texture::plan_mirx_region`） | `RAW`、原生像素、`RLE`、`LZ4`、可逆频域、量化频域、自定义 `UnitCodec` | 兼容的静态 `RAW` 直接零拷贝借用 `include_mirx!`；压缩图像解码到托管 CPU 缓冲或调用方自有缓冲 |
| **`FONT`**（`Font::from_mirx`、`MirxFontProvider::from_mirx`、`from_mirx_with_storage`） | `RAW` 或压缩字形点阵 | `RAW` 直接借用 Flash 切片；`Font::from_mirx` 透明解码压缩字形，或用 `MirxFontStorage` 构造零分配静态区 |
| **`FRAMES`**（`Frames::from_mirx`、`Frames::plan_mirx`、`FramesSession`） | 整帧、稀疏分块（`--tile 32x32`）、前帧残差 + 任意编解码 | 调用方一次性绑定 `groups`、`canvas`、`workspace`、`backup` 切片；`present` / `present_at_ticks` / `present_at_ms` 返回借用 `Texture<'_>` |

## 使用 `gen-mirx` 生成资产 {#gen-mirx}

`gen-mirx` 负责将源 PNG 或帧序列按候选编解码评估并写入受检 `.mirx` 容器，写出前会用与运行期相同的 `mirx::Reader` 路径重新打开预检。

```sh
# 单张图像（量化频域有损压缩）
cargo xtask gen-mirx image \
  --in logo.png --out logo.mirx \
  --format rgba8888 --coding frequency-quantized --quality 75

# 动画帧序列（32x32 稀疏分块评估）
cargo xtask gen-mirx frames \
  --in frame-000.png --in frame-001.png --out animation.mirx \
  --format rgba8888 --tile 32x32
```

同一命令还支持声明部署期对齐、步幅倍数与内存域（`--input-align`、`--input-memory`、`--output-align`、`--stride-multiple`、`--output-memory`、`--workspace-align`、`--workspace-memory`）。其中 `--stride-align` 仅作用于存储态 `RAW` 行，而解码后的 GPU/DMA 几何约束始终由运行期 `DecodeRequest` 决定。

## 图像加载与 `DecodeRequest` {#image-loading}

`Texture::from_mirx` 默认采用目标适配限额（`std` 下为 `PayloadLimits::HOST`，`no_std` 下为 `PayloadLimits::EMBEDDED`），并在格式兼容时直接零拷贝借用静态 `RAW` 像素平面。当硬件 DMA 或 GPU 上传要求基址对齐、平面地址对齐或行步幅倍数时，通过 `MirxDecodeOptions` 与 `SurfaceRequirements` 传入约束：

```rust,ignore
use mirui::render::mirx::{ByteAlignment, MirxDecodeOptions, SurfaceRequirements, include_mirx};
use mirui::render::texture::Texture;

static LOGO: &[u8] = include_mirx!(align = 64, "logo.mirx");

let options = MirxDecodeOptions::new()
    .with_requirements(SurfaceRequirements::aligned(ByteAlignment::B64).with_stride_multiple(64));

let texture = Texture::from_mirx_with(LOGO, options)?;
```

- **调用方定长缓冲与 ROI 局部规划**：调用 `Texture::plan_mirx`（或局部区域裁剪 `Texture::plan_mirx_region`）可预先获取精确的分组槽位数、对齐后的输出字节数以及可复用工作区字节数，再解码到调用方自有 RAM 或共享 DMA 缓冲。
- **外置存储随机读（`ReadAt` + `StreamReader`）**：对于放不进整帧 RAM 的外置 SPI Flash 或大文件，`mirx::reader::StreamReader` 仅用 64 字节栈缓冲解析头部，通过 `open_primary_image(meta_buf)` 一次缓存瓦片索引表，ROI 解码只读取相交瓦片或行。
- **自定义编解码插件（`UnitCodec`）**：支持 `0x8000..=0xFFFF` 私有 `CodingId` 及硬件加速覆盖内建编码，未启用时以 ZST `BuiltInCodecs` 做到零额外体积。
- **非 CPU 内存域保护**：当 `DecodeRequest` 将输出或工作区置于非 CPU / 非一致性共享内存时，托管 CPU 加载器会显式拒绝，确保平台缓存维护（`input_sync` / `output_sync`）完全由调用方边界显式掌控。
- **行几何唯一真源**：主平面像素位宽与最小行字节数统一经 `ColorFormat::bits_per_pixel()` 与 `minimum_stride(width)` 计算。

## 帧序列播放（`Frames` 与 `FramesSession`） {#frames-playback}

桌面与托管场景可直接通过 `Frames::from_mirx` / `into_live()` 两行完成解码与播放。在 `no_std` 目标上，`Frames::plan_mirx` 一次性校验整条时间线的每帧表示，并报告所需缓冲大小、宿主输入地址对齐检查结果与缓存同步动作；绑定 `FramesStorage` 后逐帧播放全程零堆分配：

```rust,ignore
use mirui::render::frames::{Frames, FramesStorage};
use mirui::render::mirx::MirxDecodeOptions;

let mut groups = [None; 8];
let plan = Frames::plan_mirx(
    include_bytes!("animation.mirx"),
    MirxDecodeOptions::new(),
    &mut groups,
)?;

let mut canvas = vec![0u8; plan.canvas_bytes()];
let mut workspace = vec![0u8; plan.workspace_bytes()];
let mut backup = vec![0u8; plan.backup_bytes()];

let mut session = plan.bind(FramesStorage {
    groups: &mut groups,
    canvas: &mut canvas,
    workspace: &mut workspace,
    backup: &mut backup,
})?;

if let Some((_pos, frame_tex)) = session.present_at_ticks(elapsed_ticks)? {
    // `frame_tex` 直接借用 `canvas`；若 `session.output_sync()` 有要求则在提交前执行缓存清理。
    let _ = frame_tex.size();
}
```

`present_at_ticks(elapsed_ticks)`（以及 `present_at_ms(elapsed_ms)`）直接按绝对 tick 解析变长帧持续时间与有限/无限循环次数，不额外分配时间查找表。可运行 `cargo run -p gallery --example mirx_frames_snapshot -- /tmp/mirx-frames.ppm` 查看完整的缓冲规划与接触表输出。

## 静态字体区（`MirxFontProvider`） {#font-arenas}

`MirxFontProvider::from_mirx` 打开单个 `FONT` 块并直接从静态字节借用 `RAW` 字形点阵。对于压缩字形，传入 `MirxFontStorage` 将持久解码表面与临时构造工作区分离开：

```rust,ignore
use mirui::render::font::mirx::{MirxFontProvider, MirxFontStorage};
use mirx::PayloadLimits;

// `surfaces` 与 `output` 由字体提供者长期借用；
// `groups` 与 `workspace` 仅在构造期临时使用，返回后即可复用。
let storage = MirxFontStorage::new(surfaces, output, &mut groups, &mut workspace);
let provider = MirxFontProvider::from_mirx_with_storage(
    include_bytes!("ui-font.mirx"),
    &PayloadLimits::default(),
    storage,
)?;
```

所有压缩字形表面都在构造阶段一次性还原，后续文本布局与光栅化不会发生隐藏堆分配，且每次字形查询都返回稳定的借用点阵。关于把 `MirxFontProvider` 接入后备字体栈见[字体栈与曲线排字](typography.md)，资源管理器集成见[静态与托管资源池](resources.md)。
