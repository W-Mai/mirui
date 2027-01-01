# ESP32 系列总览 {#esp32-family}

本节汇总 Espressif ESP32 系列芯片在 `esp-hal` + `no_std` 环境下的固件侧调优策略。通用 UI 写法与系统原理请先参阅[UI、布局与渲染优化](../ui-and-rendering.md)和[编译、内存与总线优化](../build-and-memory.md)，具体芯片的寄存器配置与链接脚本请进入下方各芯片子页。

---

## 芯片架构与调优重心对照 {#esp32-matrix}

| 芯片型号 | CPU 架构与主频 | 内存拓扑 | 首要调优抓手 | 详细指南 |
| --- | --- | --- | --- | --- |
| **ESP32-S31** | 双核 RISC-V RV32IMAFC（320 MHz，带 FPU 与硬件 2D PPA） | 512 KiB 片上 HP SRAM + 16 MiB Octal PSRAM（250 MHz / 500 MHz MPLL，`code_in_psram`） | 整帧 Octal PSRAM + 定向 HP SRAM `.rwtext`、`PixelBlitter` PPA 填充/混合 + `DMA_AXI` Age-1 滚动拷贝、20 行 HP SRAM QSPI `RAMWRC` 多带刷屏、`opt-level = "s"` + `esp-hal = 3` | [ESP32-S31 调优指南](esp32-s31.md) |
| **ESP32-S3** | 双核 Xtensa LX7（240 MHz，带 PIE 128-bit SIMD） | 片上 ~512 KiB SRAM + 外置 Quad/Octal PSRAM（共享 MSPI0） | Flash QIO + PSRAM 80 MHz、64 KiB/64 B D-Cache、`rwtext_hook.x` 热路径 IRAM、双核刷屏 | [ESP32-S3 调优指南](esp32-s3.md) |
| **ESP32-C3** | 单核 RISC-V RV32IMC（160 MHz，无 `A` 原子扩展） | 400 KiB 片上 SRAM（无外置 PSRAM） | 静态 BSS 小帧缓冲、紧凑 15–25 KiB `.rwtext`、严格堆预算与无原子目标校验 | [ESP32-C3 调优指南](esp32-c3.md) |

---

## ESP32 家族共性工程要点 {#esp32-common-rules}

1. **显式指定烧录 Flash 模式与频率**：烧录时始终向 `espflash` 传入 `--flash-mode qio --flash-freq 80mhz`（受模组支持的芯片），避免工具静默回退到慢约 1.5× 的 `DIO 40 MHz`。
2. **默认 `opt-level = "s"` + 纯 2D 默认路径 + 零日志裁剪**：ESP32 系列 I-Cache 容量有限（16–32 KiB），优先控制热点函数体积而非盲开 `opt-level = 3`；纯 `no_std` 构建默认已是 2D 仿射模式（不含 3D 透视表，需要 3D 时再显式调 `.projective()`；若工程启用了 `std`，可显式调 `.affine()` 锁定 2D），生产固件开启 `log-max-level-off`。
3. **像素格式一步对齐屏幕总线**：SPI / QSPI RGB565 屏直接把帧缓冲设为 `ColorFormat::RGB565Swapped`，让软件光栅写入时直接输出大端字节序，DMA 刷屏零软件翻转。
4. **`rwtext_hook.x` 架构差异**：
   - **Xtensa（ESP32 / ESP32-S2 / ESP32-S3）**：常量池与指令分离，必须成对匹配 `.literal.*` 与 `.text.*`；
   - **RISC-V（ESP32-C3 / ESP32-C6 / ESP32-S31 / ESP32-P4）**：无需 `.literal.*`，直接匹配 `.text.*` 即可。

---

## 实机性能总览 {#esp32-benchmarks}

下方总览自动汇总 `docs/data/benchmarks/` 中全部 ESP32 系列设备档案的**最优调优状态**，按统一分辨率档位排名对比；进入各芯片子页可查看逐层调优收益阶梯、6 阶段耗时栈、实渲染截图、脏区叠加框与对应 Rust 源码。新增芯片数据文件后将自动出现在此总表中。

<TuningBenchmark overview family="esp32" />

---

## 芯片与开发板子页 {#esp32-chips}

- **[ESP32-S31](esp32-s31.md)**：320 MHz 双核 RV32IMAFC + 250 MHz Octal PSRAM（`code_in_psram`）、硬件 2D PPA 与 `DMA_AXI` Age-1 滚动拷贝、Core 1 80 MHz QSPI `RAMWRC` 多带刷屏、480×480 2× HiDPI 60 Hz TE 锁帧调优及固件瘦身 42% / 双核并行开机。
- **[ESP32-S3](esp32-s3.md)**：外置 PSRAM 屏板四层调优、64 KiB/64 B D-Cache、轻量与满血两档 IRAM 模板、双核刷屏与 PIE SIMD 总线墙边界。
- **[ESP32-C3](esp32-c3.md)**：纯片上 SRAM 紧凑帧缓冲、15–25 KiB 极简 `.rwtext`、无原子扩展编译门禁与 BLE 并发内存余量建议。
