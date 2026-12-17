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
| **`IMAGE`** (`Texture::from_mirx`, `Texture::plan_mirx`) | `RAW`, native pixel, `RLE`, `LZ4`, reversible frequency, quantized frequency | Compatible `RAW` stays zero-copy borrowed from `include_bytes!`; compressed images decode into managed CPU storage or caller-owned buffers |
| **`FONT`** (`MirxFontProvider::from_mirx`, `from_mirx_with_storage`) | `RAW` or encoded glyph strikes | `RAW` borrows flash slices directly; encoded faces unpack once into a caller-owned static `MirxFontStorage` arena with zero per-glyph allocation |
| **`FRAMES`** (`MirxFramesPlan::open`, `MirxFramesSession`) | Whole-frame, sparse-tile (`--tile 32x32`), previous-frame delta + any codec | Caller binds `groups`, `canvas`, `workspace`, and `backup` slices once; `present` / `present_at` return borrowed `Texture<'_>` |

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

`Texture::from_mirx` uses default limits and borrows compatible `RAW` pixel planes without copying. Use `MirxTextureOptions` when hardware DMA or GPU upload requires aligned base addresses, plane alignment, or stride multiples:

```rust,ignore
use mirui::render::texture::{MirxTextureOptions, Texture};
use mirx::types::ByteAlignment;

let options = MirxTextureOptions::new()
    .with_base_alignment(ByteAlignment::new(64).unwrap())
    .with_plane_alignment(ByteAlignment::new(64).unwrap())
    .with_stride_multiple(64);

let texture = Texture::from_mirx_with(include_bytes!("logo.mirx"), options)?;
```

- **Exact caller-buffer planning**: call `Texture::plan_mirx` to inspect required group slots, aligned output bytes, and reusable codec workspace bytes before decoding into caller-owned RAM or shared DMA memory.
- **Non-CPU memory domains**: when `DecodeRequest` places output or workspace in non-CPU / shared-noncoherent memory, managed CPU loading is rejected so cache maintenance (`input_sync` / `output_sync`) stays explicit at the caller boundary.
- **Row geometry**: primary-plane pixel width is derived exclusively from `ColorFormat::bits_per_pixel()` and `minimum_stride(width)`.

## Frame timelines (`MirxFramesSession`) {#frames-playback}

`MirxFramesPlan::open` validates every frame representation once and reports exact buffer sizes, host input address alignment, and cache actions. Binding `MirxFramesStorage` attaches caller-owned buffers once so playback performs zero per-frame allocations:

```rust,ignore
use mirui::render::mirx_frames::{MirxFramesPlan, MirxFramesStorage};
use mirui::render::texture::MirxTextureOptions;

let mut groups = [None; 8];
let plan = MirxFramesPlan::open(
    include_bytes!("animation.mirx"),
    MirxTextureOptions::new(),
    &mut groups,
)?;

let mut canvas = vec![0u8; plan.canvas_bytes()];
let mut workspace = vec![0u8; plan.workspace_bytes()];
let mut backup = vec![0u8; plan.backup_bytes()];

let mut session = plan.bind(MirxFramesStorage {
    groups: &mut groups,
    canvas: &mut canvas,
    workspace: &mut workspace,
    backup: &mut backup,
})?;

if let Some((_pos, frame_tex)) = session.present_at(elapsed_ticks)? {
    // `frame_tex` borrows `canvas`; clean cache if `session.output_sync()` requests it.
    let _ = frame_tex.size();
}
```

`present_at(elapsed_ticks)` resolves variable frame durations and finite or unbounded repeat counts directly from absolute sequence ticks without allocating a timing table. Run `cargo run -p gallery --example mirx_frames_snapshot -- /tmp/mirx-frames.ppm` to inspect a complete planning and contact-sheet workflow.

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
