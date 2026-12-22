# ARM Cortex-M 系列 {#cortex-m-family}

本页汇总 ARM Cortex-M 家族（带 TCM 与 2D 外设的高性能 M7/M33，以及紧凑片上 SRAM 的 M4/M0+）在 `mirui` 上的固件侧调优模板。通用优化原则见[UI、布局与渲染优化](ui-and-rendering.md)与[编译、内存与总线优化](build-and-memory.md)。

---

## 高性能 Cortex-M7 / M33（STM32H7 / F7 / U5 · NXP i.MX RT1060 / 1170） {#high-perf-cortex-m}

**硬件特征**：400–600 MHz 主频、独立零等待 ITCM / DTCM、32 字节行长 I/D-Cache、带硬件 2D 位块外设（STM32 `DMA2D` / NXP `PXP`）或 2.5D 矢量 GPU（`VG-Lite`），常接 LTDC / MIPI DSI / 并口 RGB 与外部 SDRAM 双缓冲。

### 1. 用 ITCM 放热代码、DTCM 放栈与暂存区、AXI/SDRAM 放帧缓冲 {#cortex-m-tcm-placement}

- **ITCM**：放入 `mirui` 软件光栅回退热路径、字体光栅化、文本排版与 Flex 布局；
- **DTCM**：放入主线程栈、活跃 ECS 状态与 `SwRenderer` 暂存工作区；
- **AXI SRAM / 外部 SDRAM**：存放双缓冲帧缓冲与 DMA 源纹理（注意：Cortex-M7 上多数外设 DMA **无法直接访问核心私有的 DTCM**）。

通用 GNU `ld` 链接脚本片段（由启动代码在 `main` 之前从 Flash LMA 复制到 ITCM VMA）：

```txt
.itcm_text : ALIGN(4)
{
  _sitcm = .;
  *(.text.*5mirui6render7texture6pixels*)
  *(.text.*5mirui6render8backends2sw5label*)
  *(.text.*5mirui6render8backends2sw9rect_fill*)
  *(.text.*5mirui6render6raster*aet*)
  *(.text.*5mirui6render4font4mirx*6raster*)
  *(.text.*5mirui4text6layout*try_layout*)
  *(.text.*8textflow6layout*)
  *(.text.*5mirui2ui6layout4flex*compute_node*)
  *(.text.*5mirui2ui13render_system5paint*)
  . = ALIGN(4);
  _eitcm = .;
} > ITCM AT > FLASH
_siitcm = LOADADDR(.itcm_text);
```

### 2. 用 `compose_backend!` 接管 `DMA2D` / `PXP` {#cortex-m-2d-blitter}

遵循[移植指南 · Tier 3](../porting.md#tier-3-hardware-acceleration)：
- 优先把占像素面积最大的**轴对齐不透明 / 恒定 Alpha 矩形填充**（`Fill`，`radius == 0`）和 **1:1 位块贴图**（`Blit`）路由给 `DMA2D` / `PXP`；
- 圆角、路径、缩放贴图与字形继续自动回退给运行在 ITCM 中的 `SwRenderer`；
- 在 `RenderEngine::end`（或硬件与软件交替写同一目标前）等待 2D 外设完成，避免读写竞态。

### 3. 按脏矩形精细维护 D-Cache {#cortex-m-dcache}

不要每次刷屏都调用全局 `SCB_CleanDCache()`（会冲掉热在缓存里的布局树）：
- **CPU 画完 → DMA/LTDC 读前**：按物理脏矩形首尾行地址做 32 字节向下/向上对齐，调用 `SCB_CleanDCache_by_Addr`；
- **DMA2D 写完 → CPU 叠画抗锯齿文字前**：对该脏区调用 `SCB_InvalidateDCache_by_Addr`，防止 CPU 读到旧缓存行；
- **MPU 方案**：可将外部 SDRAM 帧缓冲配成 **Write-Through**（省去 LTDC 扫描前的写后 Clean，只需在 DMA 写入后做 Invalidate）或 **Normal Non-Cacheable**。

### 4. 并口 RGB / LTDC 格式与双缓冲镜像 {#cortex-m-ltdc}

- 使用原生小端 `ColorFormat::RGB565`（16-bpp）或 `BGRA8888`/`RGBA8888`（对齐外设通道序），不要误用 SPI 专用的 `RGB565Swapped`；
- 实现 `FramebufferAccess::all_buffers`（见[双缓冲扫描输出与自动脏区镜像](../porting.md#double-buffered-scanout-and-mirroring)），让框架只同步本帧脏区而非整屏拷贝。

---

## 紧凑型 Cortex-M（STM32F4 / G4 · RP2040 / RP2350 · nRF52840） {#compact-cortex-m}

**硬件特征**：128–520 KiB 片上 SRAM、无外置 PSRAM、常接 `128×128`～`240×320` SPI 屏。

### 关键调优清单 {#compact-cortex-m-checklist}

1. **构建与内存预算**：`opt-level = "s"` + `lto = "fat"` + `log-max-level-off` + `AppConfig::mcu_standard()`（纯 `no_std` 默认已走 2D `affine()`）；静态字体与图标用 `include_mirx!` / `path!` 常驻 Flash `.rodata`。
2. **静态帧缓冲 + SPI DMA**：帧缓冲放 `#[repr(C, align(32))]` 静态 BSS，使用 `ColorFormat::RGB565Swapped` 零翻转直发 SPI DMA；在 `RP2040` 上尤其要注意 XIP QSPI Cache 只有 16 KiB，优先把最热像素循环放进 `.ramfunc`：

```txt
.ramfunc : ALIGN(4)
{
  _sramfunc = .;
  *(.text.*5mirui6render7texture6pixels*)
  *(.text.*5mirui6render8backends2sw5label*draw_binary*)
  *(.text.*5mirui6render8backends2sw9rect_fill*)
  . = ALIGN(4);
  _eramfunc = .;
} > RAM AT > FLASH
```

3. **双核 RP2040 / RP2350**：Core 0 运行 `mirui` 渲染与输入，Core 1 驱动 PIO/SPI DMA 刷新与传感器采集。
