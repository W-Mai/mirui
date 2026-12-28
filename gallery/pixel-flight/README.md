# Pixel Flight

Fly over procedural islands with overhead, chase and cockpit views. The game builds two levels of aircraft detail from [jet.mirx](assets/jet.mirx) and renders the scene with [SpriteStack](../../extensions/sprite-stack).

## Run the demo

Run the desktop version from the mirui checkout:

```sh
cargo run -p gallery --example pixel_flight_demo --profile release-opt --no-default-features --features sdl-gpu,pixel-flight
```

Point to steer, click to roll, hold the pointer button or Shift to boost, and press Space to switch views. The compass shows your heading in degrees clockwise from north.

Tap the upper-right camera icon to change views. Pause with the button beside it or press P. While paused, choose a view, time of day and formation, then tap Resume. Tap Whole jet to separate the aircraft into its sprite layers and Exploded to bring them back together. During flight, T changes the light, F cycles the formation and E toggles the exploded view.

On screens with a short side of at least 185 pixels, the left stick steers and the two buttons on the right roll and boost. You can steer and boost with two fingers. On smaller screens, drag to steer, tap to roll or hold to boost. Both desktop and Compact support window resizing.

Compact renders at native 128×128 with bounded scene tiles and lossless MIRX cockpit rows. mirui selects the output format within a two-byte-per-pixel budget:

```sh
cargo run -p gallery --example pixel_flight_compact_demo --profile release-opt --no-default-features --features sdl-gpu,pixel-flight
```

Append `-- --auto` to either command for automatic flight with camera changes every twelve simulation seconds. In a `no_std` application, call `set_autoplay(true)` on the Model returned by `mirui_pixel_flight::setup_compact_app`. Passing `false` restores manual control without restarting the flight.

## How a frame is drawn

The flight model advances controls, aircraft and trail history. The stage system attaches the aircraft and ground as shared members. Each camera reads the same simulation. The attached `FrameContent` supplies the landscape and exhaust. SpriteStack projects the stage members using their material and pose. The cockpit builds its artwork on resize and reads the current flight state for its live instruments. [Model](src/gameplay/flight.rs) · [Camera](src/presentation/camera.rs) · [Stage system](src/presentation/stage.rs) · [Frame content](src/presentation/frame.rs) · [Layers](src/presentation/layers.rs) · [Artwork](src/presentation/hud/artwork.rs) · [Instruments](src/presentation/hud/instruments.rs)

[App](src/app.rs) wires host input and view composition. [Gameplay](src/gameplay.rs) advances and publishes state. [World](src/world.rs) supplies shared terrain to gameplay and presentation. [Presentation](src/presentation) binds the camera, stage members and layers to SpriteStack. The same layout scales down to a model, a height field and ordinary viewports in [Passing Lane](../../extensions/sprite-stack/examples/passing_lane.rs).

Desktop and Compact use the same [pixel exhaust shader](src/presentation/effects/pixel_flame.rs) for the curved flame, animated core and glow. Desktop samples at display scale into reusable textures. Compact composites directly into its bounded frame tiles.

![Pixel Flight updates the aircraft poses once per simulation tick. The active camera projects the island and aircraft into a desktop or Compact frame.](docs/architecture.svg)

Edit the RGB swatches in [atmosphere](src/presentation/palette/environment.rs), [terrain](src/presentation/palette/terrain.rs), and [aircraft](src/presentation/palette/aircraft.rs) to change the scene colors. The renderer reads palettes baked at compile time from these swatches.

## Add a tracking minimap

![Rust code for a second StackViewport. Both cameras draw the same StackStage. The map follows the player's observed position and lets pointer input reach the flight controls.](docs/authoring.svg)

Run the [minimap example](examples/minimap.rs):

```sh
cargo run -p mirui-pixel-flight --example minimap --features mirui/sdl --profile release-opt
```

Press Space to switch the main camera. The inset keeps tracking the aircraft from above. Set the minimap camera's pitch to `Fixed::from_int(35)` for an angled view. Both viewports read the same [flight update](src/gameplay.rs) and [stage members](src/presentation/stage.rs).
