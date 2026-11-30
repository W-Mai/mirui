# Continuum

Procedural stylized endless highway built on `mirui` and `mirui-sprite-stack`.

## Run the demo

Desktop (wgpu backend):

```sh
cargo run -p gallery --example continuum_demo --profile release-opt --no-default-features --features wgpu,continuum
```

Compact embedded layout (`128×128`, bounded tile output):

```sh
cargo run -p gallery --example continuum_demo --profile release-opt --no-default-features --features wgpu,continuum -- --compact
```

Optional flags: `--manual`, `--mph`, `--zh`, `--world=<alpine|hills|valley|coast|desert|city|cavern|inferno|abyss|heaven|space|upside>`, `--style=<voxel|ink|qianjiang|blueprint|cel|woodblock|pixel|dither>`, `--cam=<chase|director|drone|side|low|front|hood|diorama|surveyor>`.

## Controls

| Action | Key |
| --- | --- |
| Toggle Autopilot / Manual Drive | `P` |
| Throttle / Brake / Steer | `W` `A` `S` `D` or Arrow keys |
| Cycle visual style (`Voxel / Ink / Qianjiang / Blueprint / Cel / Woodblock / Pixel / Dither`) | `V` |
| Request next world (seamless transition ahead) | `N` (or `1`–`0`, `-`, `=`) |
| Cycle camera (`Chase / Director / Drone / Side / Low / Front / Hood / Diorama / Surveyor`) | `C` |
| Toggle live split-curtain style comparison / adjust split | `B` / `Q` `E` |
| Toggle wallpaper mode (hide HUD) | `H` |
| Toggle contour radar / sky mood / car livery | `G` / `T` / `L` |
| Return car to highway centerline | `R` |

## Architecture

- **Single-source road engineering** (`world/road.rs`, `world/corridor.rs`): corridor alignment, switchbacks, grade-clamped vertical profile (`±9.5%`), viaduct bridges with piers, mountain tunnels, 180° corkscrew twist into `UpsideDown`, and roadbed cut/embankment earthwork feed terrain, rendering, physics, autopilot, and the CAD longitudinal profile HUD from one `RoadNetwork` ring buffer.
- **Procedural `SolidStack` models** (`presentation/models/`): zero external assets. The Stratos-GT Hover Tourer splits into a sculpted wedge body plus four articulated wheel/thruster pods that lift and fold 90° flat above 40 km/h.
- **Depth-aware stylizer** (`presentation/styles.rs`): runs in-place inside `SceneLayers::post_tile` on each `SceneCanvas` tile (`color + depth`) before `RollMapping` rotation, supporting full-frame desktop and `32×32` tiled Compact output with zero per-frame allocations.
