# UI, Layout & Rendering Optimization {#ui-and-rendering}

These techniques are completely chip-agnostic and operate at the `mirui` authoring, custom `#[view]`, asset, and dirty-region layers. Cleaning these up before touching linker scripts or bus clocks often eliminates half or more of wasted frame work.

---

## 1. Use Paint-Only Properties for High-Frequency Animations {#paint-only-hot-props}

In `mirui`, mutating layout properties such as `width`, `height`, `padding`, or `gap` marks `Dirty` and triggers layout reconciliation; mutating paint-only properties marks only `VisualDirty` and stays on the O(dirty) `PaintOnly` fast path.

For 30–60 Hz progress bars, level meters, or dial needles, avoid rebinding a `View`'s layout width on every frame. Wrap the widget in a fixed-size custom `#[component]` whose `#[property]` only drives painting inside `#[view]` relative to `paint.rect()`:

```rust
#[component]
#[derive(Default)]
struct SmoothBar {
    #[property]
    pub frac: Fixed,
}

#[view(component = SmoothBar, name = "SmoothBar", priority = 60)]
fn smooth_bar_render(
    bar: component!(),
    theme: res!(mirui::ui::Theme),
    paint: paint!(),
) {
    let rect = paint.rect();
    let state = paint.state();
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    let radius = rect.h / Fixed::from_int(2);

    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: track,
        radius,
        opa: 255,
    });
    let w = rect.w * bar.frac.clamp(Fixed::ZERO, Fixed::ONE);
    if w > Fixed::ZERO {
        paint.draw(&DrawCommand::Fill {
            area: Rect { w, ..rect },
            transform: paint.transform(),
            quad: paint.quad(),
            color: fill,
            radius: radius.min(w / Fixed::from_int(2)),
            opa: 255,
        });
    }
}
```

> [!TIP]
> `mirui` also has an in-place local-leaf fast path for fixed-box leaf resizes and width-preserving `Text` updates (such as `"45"` → `"46"`). If a high-frequency counter fluctuates in glyph width, give it a fixed box width and zero-alloc formatting (`Text(text: ${ format_args!("{:02}", fps) }, capacity: 4)`) so it stays off full-tree Flexbox solves.

---

## 2. Prefer Zero-Heap Analytic Primitives Over Per-Frame `Path` Construction {#prefer-analytic-draw-commands}

Calling `Path::new()` with trigonometric sampling and `DrawCommand::FillPath` on every frame inside a custom `#[view]` pays three costs: heap allocation for the command buffer, curve flattening, and active-edge-table scanline sorting.

Whenever a built-in analytic command covers your shape, use it directly:

| Shape | Recommended Command | Why |
| --- | --- | --- |
| Arcs / radial rings / dial tracks | `DrawCommand::Arc` | Zero-heap integer analytic rasterizer with no vertex `Vec` or edge table |
| Cards / pills / bars / rounded buttons | `DrawCommand::Fill` + `radius` / `DrawCommand::Border` | Uses analytic rounded-rect span fills and RGB565 fast paths |
| Static icons and vector decorations | Compile-time `path!` macro or pre-baked `MIRX` assets | Borrowed from `.rodata` with zero runtime heap allocations |
| Arbitrary Bézier paths when required | Rebuild only when parameters change and reuse across frames | Avoids per-frame heap churn and redundant flattening |

---

## 3. Enforce Bounded Caches and Zero-Heap Static Assets {#bounded-caches-and-assets}

On embedded targets (100–200 KiB heap), heap fragmentation and unbounded cache growth are the leading causes of jitter and OOM failures:

- **Use embedded limits at build time**: start from `AppConfig::mcu_standard()` (32 live paths, 32 KiB text layout cache, 0 offscreen pool bytes) and refine via `.text_layout_limits(...)`, `.path_capacity(...)`, and `.offscreen_pool_budget(...)`;
- **Bound the font manager explicitly**: avoid `MaxSize::Unbound` on MCUs; pass `FontManager::new(MaxSize::Bytes(32 * 1024), Font::default())` sized to your active font set;
- **Borrow static assets directly from Flash `.rodata`**: package fonts, images, and animations with `include_mirx!` (see [MIRX media assets](../mirx-media.md)) for zero-copy startup;
- **Reserve text capacities**: declare `capacity: N` and use `format_args!` on frequently updated `Text` widgets (for example `Text(text: ${ format_args!("{:03}", val) }, capacity: 8)`) to avoid per-frame string heap allocations.

---

## 4. Align Pixel Format at Rasterization Time {#pixel-format-alignment}

Never run a per-pixel byte-swap or R/B channel-swap loop inside `Surface::flush()`. Match `DisplayInfo::format` to your display bus directly:

| Display Path | Recommended `ColorFormat` | Benefit |
| --- | --- | --- |
| Little-endian MCU + SPI / QSPI TFT (`ST7789`, `ST7735`, `GC9A01`, `ILI9341`) | `RGB565Swapped` | Writes big-endian 565 directly for zero-copy SPI DMA; symmetric fast paths for binary glyphs and 1:1 / 2:2 blits |
| Parallel RGB / LTDC / MIPI DSI 16-bpp | `RGB565` | Matches native little-endian 16-bit bus with zero swapping |
| Linux DRM / `fbdev` / NuttX 32-bpp (memory-order BGRX/BGRA) | `BGRA8888` | Writes B-G-R-A natively and eliminates full-frame R↔B swaps |
| Desktop WGPU / Web Canvas / OpenGL textures | `RGBA8888` | Matches GPU API upload expectations |

---

## 5. Pick the Right Redraw Strategy and Double-Buffer Mirroring {#dirty-and-redraw-strategy}

`mirui` redraws only changed `PhysicalRect` regions by default. Choose `Surface::redraw_strategy()` to fit your display bus:

- **`RedrawStrategy::Adaptive` (default)**: flushes disjoint small dirty rectangles separately. Ideal when 1–3 isolated widgets update (such as a clock tick plus a status icon), minimizing transferred pixels;
- **`RedrawStrategy::BoundingBox`**: coalesces all dirty rectangles in a frame into one bounding box. Ideal when SPI/QSPI chip-select and `CASET`/`RASET` command overhead outweighs transferring a few extra rows across 5+ neighboring widgets;
- **Avoid full-screen `memcpy` on double buffers**: implement `FramebufferAccess::all_buffers` (see [Double-buffered scanout and automatic mirroring](../porting.md#double-buffered-scanout-and-mirroring)) so `SwRendererFactory` mirrors only last frame's dirty rectangles.

> [!NOTE]
> Avoid attaching unnecessary runtime transforms (`WidgetTransform`) or full-page `OffscreenRender` to root containers on large UI trees; doing so disqualifies leaf updates from the `PaintOnly` coverage path and widens per-frame `seed_prev` walks.

---

## 6. Embedded Crisp Profile: 1:1 Multi-Strike `A4` Fonts + `SwQuality::CRISP` {#embedded-crisp}

The default Standard profile (`SwQuality::STANDARD` + single-strike font scaling + `quad-aa`) preserves full sub-pixel anti-aliasing across every primitive. On small- and mid-size embedded panels (`128×128` to `360×360`), combining these minimal-visual-loss switches (together with `TextEngine::SIMPLE` when single-scalar LTR text suffices) unlocks an additional **+26% to +55%** total score—while making small UI text visibly *sharper*:

```rust
use mirui::prelude::*;
use mirui::render::{SwQuality, SwRendererFactory};

// Enable SwQuality::CRISP directly on AppBuilder (works with FramebufSurface and BandSurface):
let app = App::builder(surface)
    .sw_quality(SwQuality::CRISP)
    .build();

// Or configure the software factory explicitly:
let renderer_factory = SwRendererFactory::default().with_quality(SwQuality::CRISP);
```

1. **Bake exact 1:1 multi-strike `A4` bitmap fonts for your UI sizes (largest win *and* sharper text)**:
   - Scaling a single `16 px` bitmap strike down to `9–14 px` triggers per-pixel bilinear filtering, which is both slower and softer.
   - Baking exact `8..=16 px` 4-bit anti-aliased (`A4`) strikes into a `MIRX` font hits `SwRenderer`'s exact 1:1 `RGB565`/`RGB565Swapped` fast loop—speeding up text and scrollable lists by **`2.17×` to `2.24×`** on ESP32-S3 (`+16.3%` total score by itself) while rendering crisper glyphs.
   - **Avoid dropping to auto-thresholded 1-bit (`A1`) strikes**: `A1` adds only `+1.9%` over 1:1 `A4` while visibly breaking thin stems at `8–11 px`.
2. **Use `SwQuality::CRISP` (`snap_pixels = true`, `path_aa = false`, `arc_aa = true`, `fast_blend_565 = true`, `analytic_circle_border = true`)**:
   - `snap_pixels = true` snaps axis-aligned fills and blits to physical integer pixels, skipping fractional resampling (`+3.3%` overall, sharper icons).
   - `path_aa = false` switches polygon AET filling from 4× sub-scanlines to zero-buffer 1× centered solid spans, accelerating lines and vector paths by **`+43%` to `+59%`**.
   - `fast_blend_565 = true` switches opaque `RGB565`/`RGB565Swapped` blending to 5-bit SWAR (formally verified to stay within `<= 1 LSB` of exact 565-domain blending) and enables hardware SIMD solid-blend accelerators on the exact same bit-for-bit curve.
   - `analytic_circle_border = true` routes axis-aligned full-circle strokes through the analytic radial ring rasterizer instead of 4×4 supersampling.
   - **Keep `arc_aa = true`**: disabling arc AA adds only `+1.1%` overall while noticeably breaking thin `1–2 px` dial rings.
3. **Disable `quad-aa` (`default-features = false`) when rotated sprite borders do not need edge AA**:
   - Accelerates rotated 2D sprites by **`1.94×`** on ESP32-S3 (`3.4 → 6.6 FPS`) with zero visual effect on cards, text, icons, or arcs.

> [!TIP]
> Toggle **Standard / Embedded Crisp** in the benchmark explorer to inspect full real-hardware results for every chip (ESP32-S3 `E-240 → E-373` `+55.4%` / `C-693 → C-940` `+35.6%`, ESP32-C3 `C-467 → C-588` `+25.9%` / `E-118 → E-155` `+31.4%`), and switch to **CPU / Mem** or expand any row to inspect target-FPS CPU load, peak heap usage, and **Std / Crisp** real framebuffer screenshots.
