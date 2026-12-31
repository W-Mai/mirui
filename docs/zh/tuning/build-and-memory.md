# 编译、内存与总线优化 {#build-and-memory}

当界面写法本身已经干净、没有多余的布局重算与堆分配后，剩余耗时就落在了**工具链编译选项、指令与数据缓存命中率、外存总线带宽、以及刷屏同步方式**上。本页给出适用于所有嵌入式与受限平台的通用系统级优化方法，具体芯片的寄存器、HAL 开关与实机数据请移步对应芯片页（如[ESP32 系列](esp32/index.md)、[ARM Cortex-M 系列](cortex-m.md)）。

---

## 1. 编译 Profile 与 Feature 裁剪 {#build-profile-and-features}

### 为何 XIP 单片机默认应选 `opt-level = "s"` 而非 `3` {#opt-level-tradeoff}

在 8–32 KiB I-Cache 的 XIP 单片机上，代码膨胀会直接拉低指令缓存命中率，并在 Flash/PSRAM 共享总线芯片上引发更频繁的总线争抢。`opt-level = 3` 激进内联与循环展开通常会让 `.text` 膨胀 50%–70%，实测在常规文本与交互帧上反而更慢（见 [ESP32-S3 编译选项取舍](esp32/esp32-s3.md#esp32-s3-dual-core-pie)）。

推荐的嵌入式 release 基线配置：

```toml
[profile.release]
opt-level = "s"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = "debuginfo"
```

仅在两类场景下考虑 `opt-level = 3`：
1. 拥有大容量 L1/L2 Cache 且代码全驻留 DRAM 的应用处理器（如 ARM Cortex-A Linux）；
2. 对某个单独的计算密集型叶子 crate，用 `[profile.release.package.<crate>] opt-level = 3` 做局部覆盖并经实机 A/B 验证确认更快。

### 裁剪 3D 透视与日志路径 {#feature-trimming}

- **`affine()` 与 `projective()` 2D/3D 边界**：纯 `no_std` 下软件渲染器默认已是 2D 仿射模式（`SwRasterizer::AFFINE`），3D 透视投影表自动被链接器裁掉（RV32IMC 省约 27 KiB Flash），仅在需要 `WidgetTransform3D` 时才显式调 `.projective()`；若项目启用了 `std`（或被 workspace 特性统一拉进了 `std`），默认会切换为 `projective()`，此时在 `App::builder(surface)` 上显式调用 `.affine()` 即可关闭 3D 透视并裁掉对应代码；
- 发布固件关闭未使用的日志级别（`features = ["log-max-level-off"]` 或按需留 `log-max-level-error`），让编译器彻底 DCE 掉格式串与 `core::fmt` 路径（详见[日志系统与 Feature 裁剪](../logging-features.md)）；
- 目标芯片无硬件原子指令（如 `riscv32imc-unknown-none-elf`）时，在 CI 或本地加一条交叉编译门禁：

```bash
cargo build --lib --no-default-features --features quad-aa --target riscv32imc-unknown-none-elf
```

### 紧凑型 MCU 链接期裁切（DCE）与低内存布局 {#micro-mcu-dce}

面向 SRAM（128–400 KiB）与 Flash（256 KiB–1 MiB）受限的微控制器，`mirui` 提供四处无需堆叠 Cargo Feature 即可在链接期自动裁切的接口边界：

- **7 组可裁切 `SwRasterizer` 能力表**：`SwRasterizer` 将 7 项可选软件光栅能力——`projection`、`path`、`arc`、`gradient`、`transformed`、`blur` 与 `sdf_font`——拆分为独立静态分发表。从 `SwRasterizer::BASIC`（包含全部 5 种像素格式下的纯色/圆角矩形、边框、像素对齐直线、轴对齐贴图与位图覆盖字形）出发，按需用 `.with_path()`、`.with_arc()`、`.with_gradient()`、`.with_transformed()`、`.with_blur()`、`.with_sdf_font()`、`.with_projective()` 逐项启用（或从 `AFFINE`/`PROJECTIVE` 用 `.without_*()` 裁减），通过 `App::builder(surface).rasterizer(...)` 传入；未启用能力表统一返回 `RenderError::Unsupported`，即使经过 `dyn Renderer` 也能被 LTO 彻底裁切。
- **`StaticBitmapFont` + `ResolveFonts` 类型状态裁切**：用 `Font::from_static_bitmap(&FONT)` 零堆包装常驻 Flash 的 `&'static StaticBitmapFont`（支持 `A1`/`A4`、`O(1)` 可打印 ASCII 表 + 可选排序 `StaticSparseGlyph` 二分查找，`memory_bytes() == 0`），并通过 `App::builder(surface).fonts(FontManager::new(MaxSize::Bytes(0), font))` 注入。由于 `AppBuilder` 采用 `ResolveFonts` 类型状态（`UseDefaultFonts` vs `ExplicitFonts`），显式传入字体后，内置默认 MIRX 字体与 MIRX 字体解码表不会被链接进固件。
- **`TextEngine::SIMPLE`**：在 `AppBuilder` 或 `AppConfig` 上调用 `.text_engine(TextEngine::SIMPLE)` 启用零 Unicode 查表、零整形工作区的单标量 LTR 排版引擎，LTO 可直接裁掉完整的 Unicode、双向排版、字素切分与复杂整形表（遇到不支持的脚本或特性时显式返回 `TextLayoutError::UnsupportedCapability`）。
- **扁平 `SnapshotTree` 与 64 字节 `SnapshotNode`**：保留式布局树将活跃节点按 BFS 层序紧密存放在 `SnapshotTree` 中，单个 `SnapshotNode` 在编译期断言固定为 **64 字节**（通过确定性 64 位 `style_hash` 校验 `World` 中的 `Style`，而非逐节点拷贝 `LayoutStyle`），显著降低 SRAM 占用并提升布局与脏区遍历的缓存局部性。

```rust,ignore
use mirui::app::{App, AppConfig};
use mirui::core::cache::MaxSize;
use mirui::render::font::{Font, FontManager, StaticBitmapFont};
use mirui::render::{SwQuality, SwRasterizer};
use mirui::text::TextEngine;

// 极简 MCU 配置：仅保留基础矩形/贴图/点阵字形 + 圆弧，使用 Flash 静态点阵字体、
// 零 Unicode/整形查表与 CRISP 画质档。
let font = Font::from_static_bitmap(&MY_STATIC_A4_FONT);
let app = App::builder(surface)
    .rasterizer(SwRasterizer::BASIC.with_arc().with_quality(SwQuality::CRISP))
    .fonts(FontManager::new(MaxSize::Bytes(0), font))
    .text_engine(TextEngine::SIMPLE)
    .config(AppConfig::mcu_standard())
    .build();
```

---

## 2. 将热路径函数放入可执行 RAM（IRAM / ITCM / `.ramfunc`） {#executable-ram}

当代码从片外 Flash XIP 执行、或高频核心访问片内 Flash 存在等待周期时，把 `mirui` 的最热函数放进零等待可执行 RAM 往往是**单步收益最大**的工程侧手段。固件链接脚本按剩余 RAM 预算挑选输入段即可生效：

### 按预算分档挑选热模块 {#hot-module-tiers}

| 预算档位 | 大致占用 | 优先放进可执行 RAM 的 `mirui` 模块 | 适用场景 |
| --- | --- | --- | --- |
| **极简档** | 15–25 KiB | `render::texture::pixels`、`sw::label::draw_binary`、`sw::rect_fill`、`ui::layout::solver::compute_snapshot_layout` | 片上 SRAM 紧张、或需共存 BLE/Wi-Fi 协议栈的紧凑 MCU |
| **均衡档** | 45–60 KiB | 在极简档基础上增加 `sw::label::draw_glyph_run`、`render::raster`（AET 扫描线）、`font::mirx::raster`、`text::layout::try_layout`、`textflow::layout::push_line`、`render_system::paint::draw_tree_content`、`try_update_local_leaf_geometry` | 有一定 RAM 余量的 PSRAM 屏板或带 64 KiB ITCM 的 Cortex-M7 |
| **满血档** | 150–200 KiB | 完整涵盖 `sw` 2D 光栅、`font::mirx`（避开冷初始化 `preflight_in`）、`text::layout`、`textflow::layout`、`ui::layout::solver`、`render_system::{paint,damage,layout_snapshot}`、`widgets::text` | 内部 RAM 充裕、追求极限帧率的专用 HMI 面板 |

### 通用 GNU `ld` 链接脚本写法要点 {#generic-ld-rules}

1. **按架构决定是否成对匹配 `.literal.*`**：
   - **Xtensa**（如 ESP32-S3）：PC 相对 `l32r` 指令要求字面量池紧邻函数体，必须写成 `*(.literal.<pattern> .text.<pattern>)`；
   - **RISC-V / ARM Cortex-M**：只需匹配 `*(.text.<pattern>)`。
2. **避免误拉冷路径函数**：用 `nm -S --size-sort -r` 或 `size -A` 检查链接产物中实际进入 RAM 的符号清单，剔除只在启动期运行一次的大函数（例如字体/图像加载预检函数）。
3. **核实栈与堆安全余量**：指令与数据共享同一片 SRAM 时，每次扩容可执行 RAM 后都必须在最重页面下复测峰值栈和剩余堆水位。

---

## 3. 理解内存带宽墙与 Cache 配置 {#memory-bandwidth-and-cache}

很多开发者直觉认为“把软件渲染换更快的算法或汇编就能无限提速”，但真实硬件上必须先区分 **CPU 受限**还是**内存带宽受限**：

- **片上 SRAM 帧缓冲**：带宽通常在数百 MB/s，此时瓶颈主要是 CPU 算力、I-Cache 命中率与 SPI 刷屏时间；
- **片外 PSRAM / SDRAM 帧缓冲**：受外部总线频率与位宽制约（例如 80 MHz Quad SPI 理论上限仅 40 MB/s），且在 **Write-Allocate D-Cache** 策略下，一旦脏区面积超过 D-Cache 容量，哪怕是纯色 `fill` 也会产生“读整条 Cache Line + 写回脏 Cache Line”的 2× 流量。

遇到内存带宽墙时的标准排查顺序：
1. 提高外存总线时钟并验证读写完整性；
2. 增大 D-Cache 容量与 Cache Line 长度（例如 32 B → 64 B 可让每次总线突发传输减半命令/等待开销，且让中等脏区完整驻留在片上 Cache 中完成多层叠加）；
3. 控制单帧脏区像素数与过度绘制（不要在透明容器背后叠多层无意义背景填充）；
4. 若芯片配备 `DMA2D` / `PXP` 等 2D 引擎，通过 `compose_backend!` 将大面积填色与贴图交给硬件外设（详见[移植指南 · Tier 3](../porting.md#tier-3-hardware-acceleration)）。

---

## 4. DMA 与多核刷屏解耦 {#dma-and-multicore-flush}

渲染帧率与屏幕显示帧率是两条独立流水线：
- **零拷贝 `PixelTransport` 与 `BandSurface`**：在片上 SRAM 放不下整屏帧缓冲时使用 `BandSurface::ping_pong`，或在全屏双缓冲下使用 `FramebufSurface::ping_pong`（Age-2 `BackbufferPersistence::DoubleBuffered`，省去槽位间脏区镜像拷贝），配合 [`PixelTransport`](../porting.md#band-surface-and-pixel-transport) 让第 `N + 1` 条带/帧的 CPU 光栅与第 `N` 条带/帧的 SPI/QSPI/LTDC DMA 传输流水并行；
- **单核 + 回调 DMA**：在 `Surface::flush(area)` 中仅启动异步 SPI/QSPI DMA 传输，把等待上一笔 DMA 完成的屏障放在下一帧的 `begin_flush()`（或行缓冲交换处），避免 CPU 在像素传输期间空等；
- **双核分工**：当双核共享同一外部内存总线时，把单帧软渲染拆给两个核心同时写外存往往收益有限甚至受总线争抢拖累；更干净、零同步风险的做法是 **Core 0 专注运行 `mirui::App::try_step()`，Core 1 负责屏幕 DMA 刷新、触控 I2C/SPI 轮询、网络与传感器采样**。

---

## 5. SIMD 加速的真实适用边界 {#simd-boundaries}

目标架构自带的向量扩展（如 Xtensa LX7 PIE、ARM Helium / NEON、RISC-V Vector）并不是在所有场景都有效：
- **外置 PSRAM 帧缓冲上的不透明 `fill` / `copy`**：标量 32 位写循环已足以打满外存写分配带宽，换 128-bit SIMD 实测仅为 `1.00×`；
- **高价值场景**：
  1. **CPU 密集型 Alpha Blend**（抗锯齿圆角、半透明叠层、灰度字形混合）：即使目标在 PSRAM 中，SIMD 也可将 CPU 混合开销压平至内存墙（实测可达 ~2×）；
  2. **渲染目标位于高速片上 SRAM**（如片上 SRAM 帧缓冲或小块条带行缓冲）：无外存带宽瓶颈，128-bit SIMD 在 `fill` 与 `blend` 上可释放 **4×～8×** 算力提升。
