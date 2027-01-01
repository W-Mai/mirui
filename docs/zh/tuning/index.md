# 性能调优 {#performance-tuning}

在嵌入式与受限设备上，同一份 UI 代码的实机帧率往往有 **2× 以上差距来自应用写法与固件工程配置**（布局失效范围、像素格式、外存时钟、Cache 行长、热路径 IRAM 放置与刷屏策略）。

本专栏承接[屏幕、输入与硬件加速移植](../porting.md)（如何接通）和[帧耗时剖析与追踪](../timing-diagnostics.md)（如何测量），拆成**通用领域优化**与**芯片及设备实战**两层，帮助你先定位瓶颈，再按平台落地。

---

## 文档结构一览 {#tuning-map}

### 通用优化（按问题领域，芯片无关） {#general-guides}

| 专题页 | 适用场景 | 涵盖内容 |
| --- | --- | --- |
| **[UI、布局与渲染优化](ui-and-rendering.md)** | `layout` / `render` CPU 偏高、堆碎片化、每帧无效重绘 | 纯绘制属性走 `PaintOnly`、解析原语（`Arc`/`Fill`）替代每帧 `Path`、有界预算与零堆 `MIRX` 资产、像素格式源头对齐、`RedrawStrategy` 选型 |
| **[编译、内存与总线优化](build-and-memory.md)** | Flash XIP 抖动、外存带宽受限、二进制膨胀、刷屏阻塞 | `opt-level = "s"` vs `3` 权衡、`.affine()` 与日志裁剪、热路径放入可执行 RAM 原理与通用链接模板、Cache 与写分配带宽墙、DMA/多核解耦、SIMD 适用边界 |

### 芯片与设备优化（按硬件家族与具体板卡） {#device-guides}

| 芯片家族 / 平台 | 已涵盖芯片与参考环境 | 主要优化内容 | 直达页面 |
| --- | --- | --- | --- |
| **ESP32 系列** | [`ESP32-S31`](esp32/esp32-s31.md)（320 MHz RV32IMAFC + 250 MHz Octal PSRAM + PPA）、[`ESP32-S3`](esp32/esp32-s3.md)（PSRAM 屏板）、[`ESP32-C3`](esp32/esp32-c3.md)（RV32IMC 片上 SRAM 小屏） | Octal PSRAM / `code_in_psram`、硬件 2D PPA + `DMA_AXI` Age-1 滚动拷贝、64 KiB D-Cache、`rwtext_hook.x`、双核 QSPI 刷屏与 PIE 边界 | [ESP32 系列总览](esp32/index.md) |
| **ARM Cortex-M 系列** | `STM32H7 / F7 / U5`、`NXP i.MX RT1060 / 1170`、`STM32F4 / G4`、`RP2040 / RP2350`、`nRF52840` | ITCM/DTCM 分区、`DMA2D`/`PXP` 路由、按脏区 D-Cache 维护、`.ramfunc` 模板 | [ARM Cortex-M 系列](cortex-m.md) |
| **嵌入式 Linux 与 RTOS** | Linux `DRM/KMS`、Linux `fbdev`、Apache NuttX `/dev/fb0` | 零交换像素格式、Shadow Buffer、双缓冲页翻转与 `max_fps` 节拍 | [嵌入式 Linux 与 RTOS](linux-rtos.md) |

---

## 跨平台标准基准与实机评分 {#benchmark-overview}

`mirui-bench`（`#![no_std] + alloc`）提供覆盖 **ECS 核心引擎、2D/矢量/文本/滚动光栅原语、存储墙微基准、综合应用界面与 Native vs `mirvm` 同源对照** 的 24 项标准基准，并采用分档几何加权 **`mirui Score v1`**（`核心与 ECS 15%` + `图形光栅 35%` + `排版与布局 20%` + `综合体验 30%`，同时计入帧间 MAD 抖动与 P99 尾延迟惩罚，另附独立 `0–100` 稳定性指数）。右上角可在**标准画质**与[**精锐实战**](ui-and-rendering.md#embedded-crisp)（1:1 多字号 `A4` 点阵 + `SwQuality::CRISP`）之间一键切换；表格支持切到 **CPU / 内存** 视图查看目标帧率 CPU 占用（`@30 / @60 FPS`）、片上 `IRAM`/`SRAM` 与外置 `PSRAM` 实测峰值及稳态堆分配次数；所有视觉项均经 FNV-64 帧缓冲哈希与宿主机参考逐比特核对。可通过 `cargo xtask bench <gen-assets|export-assets|import|patch-footprint|verify|quality-ab>` 管理基准参考资产、导入实机 JSON 跑分并校验逐比特哈希。

<TuningBenchmark overview />

---

## 先量再改：按帧阶段定位瓶颈 {#measure-first}

动链接脚本或改时钟之前，先用[帧耗时剖析与追踪](../timing-diagnostics.md)中的 `FpsSummaryPlugin` 或 `FrameTimings` 把单帧拆成 6 个阶段，再直奔对应优化页：

| 主导阶段 | 典型表现 | 第一步该看哪里 |
| --- | --- | --- |
| **`input` 偏高** | 触控滑动或点击切页耗时占 15% 以上 | 检查事件回调内是否做了重格式化或隐式触发布局；在 XIP 单片机上核对输入与绑定热函数是否触发 I-Cache 抖动 → [编译、内存与总线优化](build-and-memory.md#executable-ram) |
| **`layout` 偏高** | 高频更新数值或动画时布局耗时突增 | 检查动画值是否直接绑在 `width`/`height` 等布局属性上，改用纯绘制 `#[component]`；排查 `Text` 宽度变化是否触发全树重排 → [UI、布局与渲染优化](ui-and-rendering.md#paint-only-hot-props) |
| **`render` 偏高（填色 / 贴图慢）** | 耗时与脏区像素数严格成正比 | 优先排查**像素格式**（消除软件字节翻转）、**外存时钟与 D-Cache**，以及是否可路由给 2D 硬件外设 → [编译、内存与总线优化](build-and-memory.md#memory-bandwidth-and-cache) |
| **`render` 偏高（圆环 / 曲线 / 文字慢）** | 脏区不大但 CPU 耗时高 | 检查自定义 `#[view]` 是否每帧构造 `Path` 走 `FillPath`（能用 `DrawCommand::Arc` / `Fill` 则换解析原语）；将光栅与字形解码热路径放入 IRAM / ITCM → [UI、布局与渲染优化](ui-and-rendering.md#prefer-analytic-draw-commands) |
| **`flush` 偏高** | 渲染很快但整帧上不去 | 核对 SPI/QSPI 时钟与 DMA 是否阻塞主循环；对比 `RedrawStrategy::Adaptive` 与 `BoundingBox`；双核芯片将刷屏下放到副核 → [编译、内存与总线优化](build-and-memory.md#dma-and-multicore-flush) |
| **`seed` 偏高** | 树节点很多，局部改动却全树扫覆盖 | 检查是否误在祖先节点挂了变换或离屏裁剪，阻止了 `PaintOnly` 局部覆盖更新通道 → [UI、布局与渲染优化](ui-and-rendering.md#dirty-and-redraw-strategy) |

---

## 未来新增 MCU 或开发板应该加在哪里 {#adding-new-devices}

为了让调优文档随着支持的硬件增多依然好找、不零散，新增内容按以下位置归档：

1. **新增通用优化技巧（不绑定具体芯片）**
   - 涉及 UI 写法、布局、绘制命令、资产或脏区策略 → 补进[UI、布局与渲染优化](ui-and-rendering.md)；
   - 涉及编译 profile、链接段、Cache、总线带宽、DMA 或 SIMD → 补进[编译、内存与总线优化](build-and-memory.md)。
2. **新增已有家族下的新芯片型号**（例如 `ESP32-S2`、`ESP32-C6`、`ESP32-P4`，或未来把 `ARM Cortex-M` 拆分为 `STM32H7` / `RP2350`）
   - 在对应芯片家族目录（如 `docs/{zh,en}/tuning/esp32/`）中成对新增三级页面 `<chip>.md`（如 `esp32-p4.md`），并在该家族总览页（`esp32/index.md`）与 `docs/.vitepress/lib/handbook.mjs` 的手册目录中登记；
   - 若只是同一芯片下的具体商业开发板（如 Waveshare / M5Stack 屏板），直接在该芯片三级页底部追加 `### <开发板型号>` 小节记录专属引脚、时序或屏驱差异。
3. **新增全新芯片家族**（例如 `WCH CH32`、`Bouffalo Lab`、`Allwinner` 等独立生态）
   - 初期内容精简时在 `docs/{zh,en}/tuning/` 下成对新增二级页 `<family>.md`；当家族内出现多个具体芯片型号时，升级为 `<family>/index.md`（二级总览）+ `<family>/<chip>.md`（三级芯片页），并同步更新本页总表、`docs/.vitepress/lib/handbook.mjs` 与 `docs/.vitepress/lib/page-index.mjs`。
4. **完整可编译烧录的板级工程**
   - 统一维护在外部示例仓 [`W-Mai/mirui-examples`](https://github.com/W-Mai/mirui-examples)（或社区板级模板仓），本专栏只收录可复用的调优配置、链接片段与实测对比表，并附链接指向对应工程。

> [!TIP]
> 补充实机数据时，请注明主频、Flash/RAM 模式、分辨率、像素格式与构建 profile，方便他人复现对照。
