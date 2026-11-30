# Flux Run

Pilot a magnetic salvage skiff through an endless archipelago of sunlit and storm-lit island harbors. Hold the magnet to lock onto an energy core, use hydro-boost to whip around patrols, then release to slingshot the core into a recovery gate. Armed cores stun guards on impact—volatile cores trigger an AoE shockwave, while heavy cores plow straight through. Deliver all five cores to power up the exit warp arch and launch into the next harbor.

## Run

```sh
cargo run -p gallery --example flux_run_demo --features flux-run --release
cargo run -p gallery --example flux_run_demo --features flux-run --release -- --compact --auto
```

Use arrow keys or WASD to steer relative to the camera, hold Space or J to tow and release to slingshot-throw, and press Shift or K for a Hydro-Boost surge. Enter starts or resumes a run. Press P or Esc to pause, T to toggle autopilot, and V to cycle cameras (or open View for the 8-way compass, Top, and Follow views; digits 1–9 select compass/top and 0 selects Follow).

## Architecture, districts & rendering

- **Harbor generation** ([world.rs](src/world.rs), [world/layout.rs](src/world/layout.rs), [world/generate.rs](src/world/generate.rs)) cycles through four distinct districts—**Outer Basin**, **Twin Locks** (alternating timed sluice gates), **Relay Archipelago** (directional magnetic **Flux Pads** across split islands), and **Storm Foundry** (pulsing Tesla magnetic surges)—with varied multi-height warehouse skylines, lighthouses, port cranes, containers, and floating ocean buoys.
- **Game rules & autopilot** ([gameplay.rs](src/gameplay.rs), [gameplay/entities.rs](src/gameplay/entities.rs), [gameplay/fx.rs](src/gameplay/fx.rs), [gameplay/autopilot.rs](src/gameplay/autopilot.rs)) advance fixed 16 ms steps in Q24.8 fixed point with Standard / Volatile / Heavy cores, Rammer / Skimmer / Disruptor guard archetypes, hydro-boost, trick callouts, combo multipliers, and a zero-allocation 3D particle/shockwave pool.
- **Rendering** ([scene.rs](src/presentation/scene.rs), [terrain.rs](src/presentation/terrain.rs), [vfx.rs](src/presentation/vfx.rs), [palette.rs](src/presentation/palette.rs), [models.rs](src/presentation/models.rs)) uses `mirui-sprite-stack`'s `ViewportContent` pipeline: an infinite animated procedural ocean (`TerrainSurface`), coastal shoals and surf foam, smooth `TerrainColumn::slab` arched bridges with water shadows, cast ground shadows, 3-axis directional-lit closed `SolidStack` voxel models, and depth-tested 3D pixel VFX across Day and Night host themes.
- **Desktop & Compact UI** ([view.rs](src/presentation/view.rs), [view/desktop.rs](src/presentation/view/desktop.rs), [view/compact.rs](src/presentation/view/compact.rs), [view/controls.rs](src/presentation/view/controls.rs)) compose a full-bleed 2× pixel-art viewport with floating translucent HUD on desktop and a bounded RGB565 `ViewportOutput::Bounded` layout on 128×128 Compact targets.
