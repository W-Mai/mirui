# Embedded Linux & RTOS {#linux-rtos}

This page covers pixel-format alignment, framebuffer caching, frame pacing, and compiler flags for embedded Linux (`DRM/KMS`, `fbdev`) and POSIX RTOS (Apache NuttX) targets. See [UI, Layout & Rendering](ui-and-rendering.md) and [Build, Memory & Bus](build-and-memory.md) for general guidelines.

---

## Linux `DRM/KMS` and `fbdev` {#linux-drm-and-fbdev}

### 1. Zero-Swap Native Pixel Formats {#linux-native-pixel-formats}

Most 32-bpp Linux scanout buffers use memory-order `B, G, R, X/A` (little-endian `XRGB8888` / `ARGB8888`). `mirui`'s built-in backends negotiate zero-swap formats automatically:

| Feature Flag | Surface Type | Pixel Format Negotiation |
| --- | --- | --- |
| `linux-drm` | `LinuxDrmSurface` | Uses `ColorFormat::BGRA8888` natively (zero R/B swap against DRM `XRGB8888`) |
| `linux-fb` | `LinuxFbSurface` | Reads `FBIOGET_VSCREENINFO` to select `BGRA8888`, `RGBA8888`, or `RGB565` |

When implementing a custom `Surface`, query kernel pixel bitfields first and pick the matching `ColorFormat` rather than converting channels inside `flush()`.

### 2. Cached System DRAM vs Uncached `mmap` VRAM {#linux-cached-vs-uncached}

- **Unified-memory ARM / RISC-V SoCs (cached system RAM)**: expose the `mmap` buffer directly through `FramebufferAccess` for zero-copy software rendering;
- **Uncached / write-combining device VRAM**: CPU read-modify-write alpha blending pays very slow uncached bus reads. Render with `SwRenderer` into a normal cacheable shadow `Vec<u8>`, then copy **only the damaged `PhysicalRect` rows with write-only `memcpy`** into the `mmap` VRAM inside `flush(area)`.

### 3. Page-Flip Double Buffering and Frame Pacing {#linux-page-flip-and-pacing}

With double-buffered `DRM` page flips, implement `FramebufferAccess::all_buffers` (see [Double-buffered scanout and automatic mirroring](../porting.md#double-buffered-scanout-and-mirroring)) so `SwRendererFactory` synchronizes only damaged rectangles. On non-blocking `fbdev` drivers without hardware VSync waits, cap idle spinning with `App::builder(surface).max_fps(60)`.

### 4. Release Profile for Application Processors {#linux-release-profile}

Unlike small-cache XIP MCUs, ARM Cortex-A and RISC-V Linux cores with large L1/L2 caches and DRAM-resident code generally benefit from `opt-level = 3` and explicit CPU targeting (such as `RUSTFLAGS="-C target-cpu=cortex-a53"`) to enable LLVM auto-vectorization of pixel spans. Confirm P99 latency against `opt-level = 2` on target hardware using `FpsSummaryPlugin`.

---

## Apache NuttX {#apache-nuttx}

- The built-in `nuttx` backend (`NuttxFbSurface`) maps `FB_FMT_RGB32` to `ColorFormat::BGRA8888` and `FB_FMT_RGB16_565` to `ColorFormat::RGB565Swapped`;
- On panels supporting partial area updates (`FBIO_UPDATE`), benchmark `RedrawStrategy::Adaptive` vs `RedrawStrategy::BoundingBox` against driver ioctl overhead;
- Pair `App::builder(surface).max_fps(...)` with RTOS sleep pacing to avoid unnecessary wakeups;
- Functional reference project: [`nuttx_demo`](https://github.com/W-Mai/mirui-examples/tree/main/examples/nuttx_demo) (QEMU `rv-virt:fb`; functional integration reference, not a hardware performance benchmark).
