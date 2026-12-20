# MIRX media assets {#mirx-media}

`mirx` is mirui's checked binary container for `IMAGE`, `FONT`, and `FRAMES` timelines. Assets are encoded and preflighted at build time with `cargo xtask gen-mirx`, then decoded at runtime under explicit `DecodeRequest` geometry, alignment, memory-placement, and cache-coherency contracts.

<MiruiSnippet recipe="mirx-preview" label="Indexed Palette & Region Decode" file="recipes.rs" height="190px">

<template #exercise>

Click `Swap Palette` to remap the indexed swatch across three palettes and toggle `Crop / Full` to compare full-frame blitting (`16×16`) against an `8×8` center region crop.

</template>

</MiruiSnippet>

<ArchFlow kind="mirx-container" />

| Chunk / API | Storage & Coding | Runtime Memory Model |
| --- | --- | --- |
| **`IMAGE`** (`Texture::from_mirx`, `Texture::plan_mirx`, `Texture::plan_mirx_region`) | `RAW`, native pixel, `RLE`, `LZ4`, reversible frequency, quantized frequency, custom `UnitCodec` | Compatible `RAW` stays zero-copy borrowed from `include_mirx!`; compressed images decode into managed CPU storage or caller-owned buffers |
| **`FONT`** (`Font::from_mirx`, `MirxFontProvider::from_mirx`, `from_mirx_with_storage`) | `RAW` or encoded glyph strikes | `RAW` borrows flash slices directly; `Font::from_mirx` transparently decodes compressed faces, or use `MirxFontStorage` for zero-alloc static arenas |
| **`FRAMES`** (`Frames::from_mirx`, `Frames::plan_mirx`, `FramesSession`) | Whole-frame, sparse-tile (`--tile 32x32`), previous-frame delta + any codec | Caller binds `groups`, `canvas`, `workspace`, and `backup` slices once; `present` / `present_at_ticks` / `present_at_ms` return borrowed `Texture<'_>` |

## Encoding assets with `gen-mirx` {#gen-mirx}

`gen-mirx` converts source PNGs or frame sequences, evaluates candidate codecs, writes a checked `.mirx` file, and reopens it through `mirx::Reader` before returning success.

```sh
# Single image with quantized frequency coding
cargo xtask gen-mirx image \
  --in logo.png --out logo.mirx \
  --format rgba8888 --coding frequency-quantized --quality 75

# Animated sequence with 32x32 sparse tile evaluation
cargo xtask gen-mirx frames \
  --in frame-000.png --in frame-001.png --out animation.mirx \
  --format rgba8888 --tile 32x32
```

Deployment alignment, stride multiples, and cache domains can be declared on the same command (`--input-align`, `--input-memory`, `--output-align`, `--stride-multiple`, `--output-memory`, `--workspace-align`, `--workspace-memory`). `--stride-align` applies only to stored `RAW` rows; decoded GPU/DMA output geometry remains a runtime `DecodeRequest` decision.

## Image loading and `DecodeRequest` {#image-loading}

`Texture::from_mirx` uses target-appropriate default limits (`PayloadLimits::HOST` on `std`, `PayloadLimits::EMBEDDED` on `no_std`) and borrows compatible static `RAW` pixel planes without copying. Use `MirxDecodeOptions` and `SurfaceRequirements` when hardware DMA or GPU upload requires aligned base addresses, plane alignment, or stride multiples:

```rust,ignore
use mirui::render::mirx::{ByteAlignment, MirxDecodeOptions, SurfaceRequirements, include_mirx};
use mirui::render::texture::Texture;

static LOGO: &[u8] = include_mirx!(align = 64, "logo.mirx");

let options = MirxDecodeOptions::new()
    .with_requirements(SurfaceRequirements::aligned(ByteAlignment::B64).with_stride_multiple(64));

let texture = Texture::from_mirx_with(LOGO, options)?;
```

- **Exact caller-buffer & ROI planning**: call `Texture::plan_mirx` (or `Texture::plan_mirx_region` for exact cropped regions) to inspect required group slots, aligned output bytes, and reusable codec workspace bytes before decoding into caller-owned RAM or shared DMA memory.
- **Random-access streaming (`ReadAt` + `StreamReader`)**: for external SPI Flash or large files that do not fit in RAM, `mirx::reader::StreamReader` parses headers with a 64-byte stack buffer, caches tile indexes once via `open_primary_image(meta_buf)`, and decodes ROI crops reading only intersecting tiles or rows.
- **Custom codecs (`UnitCodec`)**: private `CodingId` bands (`0x8000..=0xFFFF`) and hardware accelerator overrides implement `mirx::coding::UnitCodec` with zero overhead when unused (`BuiltInCodecs` ZST).
- **Non-CPU memory domains**: when `DecodeRequest` places output or workspace in non-CPU / shared-noncoherent memory, managed CPU loading is rejected so cache maintenance (`input_sync` / `output_sync`) stays explicit at the caller boundary.
- **Row geometry**: primary-plane pixel width is derived exclusively from `ColorFormat::bits_per_pixel()` and `minimum_stride(width)`.

## Frame timelines (`Frames` & `FramesSession`) {#frames-playback}

For desktop/managed playback, `Frames::from_mirx` / `into_live()` handles allocation and timing in two lines. On `no_std` targets, `Frames::plan_mirx` validates every frame representation once and reports exact buffer sizes, host input address alignment, and cache actions. Binding `FramesStorage` attaches caller-owned buffers once so playback performs zero per-frame allocations:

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
    // `frame_tex` borrows `canvas`; clean cache if `session.output_sync()` requests it.
    let _ = frame_tex.size();
}
```

`present_at_ticks(elapsed_ticks)` (and `present_at_ms(elapsed_ms)`) resolve variable frame durations and finite or unbounded repeat counts directly from absolute sequence ticks without allocating a timing table. Run `cargo run -p gallery --example mirx_frames_snapshot -- /tmp/mirx-frames.ppm` to inspect a complete planning and contact-sheet workflow.

## Static font arenas (`MirxFontProvider`) {#font-arenas}

`MirxFontProvider::from_mirx` opens a single `FONT` chunk and borrows `RAW` glyph rasters straight from static bytes. For compressed glyph strikes, supply a `MirxFontStorage` that separates persistent decoded surfaces from temporary construction scratch:

```rust,ignore
use mirui::render::font::mirx::{MirxFontProvider, MirxFontStorage};
use mirx::PayloadLimits;

// `surfaces` and `output` remain borrowed by the provider;
// `groups` and `workspace` can be reused after construction returns.
let storage = MirxFontStorage::new(surfaces, output, &mut groups, &mut workspace);
let provider = MirxFontProvider::from_mirx_with_storage(
    include_bytes!("ui-font.mirx"),
    &PayloadLimits::default(),
    storage,
)?;
```

All encoded glyph surfaces are reconstructed once during construction, so subsequent text layout and rendering perform zero hidden heap allocations and return stable borrowed rasters. See [Typography](typography.md) for registering `MirxFontProvider` in a fallback font stack and [Resources](resources.md) for `MirxLoader` integration.
