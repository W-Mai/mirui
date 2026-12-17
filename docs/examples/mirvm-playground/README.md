# Playground examples

## Pace

In `lib.rs`, switch between **Pace** (348 × 436) and **Pace Mini** (128 × 128) to follow the same run. **Pace** chooses its face from the viewport:
- **Split** when landscape (`width >= 208` and `width / height >= 5 / 4`), placing the live dial beside the activity list, run details, and goal controls;
- **Watch** when `width >= 300` and `height >= 392`;
- **Compact** for smaller square or portrait viewports.

**Pace Mini** always shows the compact face. Only the selected face is mounted, and the preview follows the selected file. In `activity.rs`, switch between the history and a single session. In `controls.rs`, press, drag away from and release the run button. Open `compact.rs` to edit and preview the compact face on its own.

## Chimes

`src/presets/chimes.rs` demonstrates `mirui::audio` (`AudioHandle::tone`) inside dynamic modules, playing polyphonic browser Web Audio tones (and optional I²S output over Live-Link) with theme-aware keycaps.

The page previews reuse the watch’s `page` composition. They compose the selected page directly so inspecting a detail does not navigate the full watch. The clock and goal live in `session.rs`. The dashboard and compact display share that model.

The tests next to the Rust code run natively. From the workspace root, run

```sh
cargo test -p mirui-mirvm-playground --test pace
cargo test -p mirui-mirvm-playground --lib tests::pace
```

The first command tests the watch logic. The second compiles the project in the VM and exercises navigation, input, animation and per-file previews with the MCU runtime limits.

## Formatting

Use **Format ui!** in the editor status bar to format the active Rust file. Press **Control + Shift + F** on macOS or **Alt + Shift + F** elsewhere. One undo restores the previous text. Comments stay with the code they describe, even when all the children of a widget are commented out. Blocks with multiline literals or unfinished syntax keep their original text.

For files on disk, run Rust formatting first, followed by DSL formatting.

```sh
rustfmt --edition 2024 docs/examples/mirvm-playground/src/presets/pace/lib.rs
cargo run -p mircc -- fmt docs/examples/mirvm-playground/src/presets/pace/*.rs
```
