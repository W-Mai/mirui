# 嵌入式 Linux 与 RTOS {#linux-rtos}

本页汇总嵌入式 Linux（`DRM/KMS` 与 `fbdev`）以及 POSIX RTOS（Apache NuttX）在内置帧缓冲后端上的格式对齐、内存缓存、帧率节拍与编译选项指南。通用优化见[UI、布局与渲染优化](ui-and-rendering.md)与[编译、内存与总线优化](build-and-memory.md)。

---

## Linux `DRM/KMS` 与 `fbdev` {#linux-drm-and-fbdev}

### 1. 原生像素格式零通道交换 {#linux-native-pixel-formats}

Linux 32-bpp 线性显存大多采用内存序 `B, G, R, X/A`（小端 `XRGB8888` / `ARGB8888`）。`mirui` 内置后端已直接对齐零交换格式：

| 后端特性 | 表面类型 | 像素格式协商 |
| --- | --- | --- |
| `linux-drm` | `LinuxDrmSurface` | 原生使用 `ColorFormat::BGRA8888`，与 DRM `XRGB8888` 零 R/B 交换 |
| `linux-fb` | `LinuxFbSurface` | 自动读取 `FBIOGET_VSCREENINFO` 协商 `BGRA8888` / `RGBA8888` / `RGB565` |

若自行封装自定义 `Surface`，先读取内核驱动位域再设置 `DisplayInfo::format`，切勿在 `flush()` 中做全屏通道互换。

### 2. 区分系统缓存 DRAM 与非缓存 `mmap` 显存 {#linux-cached-vs-uncached}

- **统一内存 ARM / RISC-V SoC（可缓存系统内存）**：直接把 `mmap` 后的线性缓冲暴露给 `FramebufferAccess`，实现零拷贝渲染；
- **非缓存 / 写合并设备显存（如部分外置 GPU / PCIe 显存）**：软件抗锯齿 Alpha Blend 的“读目标像素 → 混合 → 写回”会因非缓存读变得极慢。此时应在普通可缓存内存（`Vec<u8>`）中保留 shadow framebuffer 供 `SwRenderer` 绘制，在 `flush(area)` 中**仅把物理脏矩形 `area` 逐行单向 `memcpy` 写入 `mmap` 显存**。

### 3. 页翻转双缓冲与脏区同步 {#linux-page-flip-and-pacing}

使用 `DRM` 双缓冲页翻转时，配合 `FramebufferAccess::all_buffers`（见[双缓冲扫描输出与自动脏区镜像](../porting.md#double-buffered-scanout-and-mirroring)）让 `SwRendererFactory` 自动仅同步本帧脏矩形；无 VSync 阻塞的 `fbdev` 面板可通过 `App::builder(surface).max_fps(60)` 控制节拍、避免 CPU 空转。

### 4. 应用处理器的编译 Profile {#linux-release-profile}

与小 I-Cache 的 XIP MCU 不同，拥有较大 L1/L2 Cache 且代码驻留 DRAM 的 ARM Cortex-A / RISC-V Linux 平台适合开启 `opt-level = 3` 与目标指令集（如 `RUSTFLAGS="-C target-cpu=cortex-a53"`），让 LLVM 自动向量化行填充与混合循环；上线前建议用 `FpsSummaryPlugin` 对比 `opt-level = 2` 与 `3` 的实测 P99。

---

## Apache NuttX {#apache-nuttx}

- 内置后端（`feature = "nuttx"`）提供 `NuttxFbSurface`，自动将 `FB_FMT_RGB32` 映射到 `ColorFormat::BGRA8888`、`FB_FMT_RGB16_565` 映射到 `ColorFormat::RGB565Swapped`；
- 针对支持局部区域刷新（`FBIO_UPDATE`）的面板，按 ioctl 开销在 `RedrawStrategy::Adaptive` 与 `RedrawStrategy::BoundingBox` 间实测择优；
- 结合 `App::builder(surface).max_fps(...)` 与 RTOS 睡眠节拍减少空闲唤醒；
- 功能参考工程：[`nuttx_demo`](https://github.com/W-Mai/mirui-examples/tree/main/examples/nuttx_demo)（QEMU `rv-virt:fb`，仅作功能验证参考，不作为真机跑分依据）。
