# Dynamic modules (`mirvm` & `mircc`) {#dynamic-modules}

`mircc` and `mirvm` let you ship hot-reloadable, sandboxed mirui screens inside self-contained `.mirx` containers without leaving Rust. Write `#[model(export)]`, `#[compose(export)]`, `style!`, and `ui!` once: the exact same source file compiles natively through `mirui-macros` or dynamically to `MRVM` bytecode through `mircc`, then executes inside `mirvm`'s `#![no_std]` zero-steady-state-allocation virtual machine across desktop, WebAssembly, and MCUs.

<MirvmPlayground />

<ArchFlow kind="dynamic-modules-pipeline" />

## Crate architecture {#architecture}

The dynamic module stack shares one parser and one ABI table with statically compiled mirui apps so AOT and VM behavior stay aligned by construction:

| Crate | Role | Target Profile |
| --- | --- | --- |
| **`mirui-schema`** | Canonical widget, style, property, event, easing, color-token, and icon IDs, deterministic `schema_abi_fingerprint()`, and the `ApiDescription` / `ApiCatalog` native API contract (`.mrapi` wire format & per-namespace fingerprints) | `#![no_std]` |
| **`miril`** | Shared `syn` + `xrune` frontend, HIR/name resolution, type inference against `ApiCatalog`, and THIR lowering for `#[model]`, `#[compose]`, `#[view]`, `style!`, and `ui!` | Host / build / proc-macro |
| **`mircc`** | Typed safe-subset Rust compiler (`mircc::Compiler` + `mircc` CLI) lowering THIR into verified `MRVM` bytecode and typed `.bind.rs` host bindings | `std` & `wasm32` |
| **`mirvm`** | `#![no_std]` single-pass bytecode verifier, native API linker, `ModulePackage` `.mirx` packager, `ModuleResourcesPlugin`, `mirvm::mount` / `try_mount`, and per-`World` `VmRuntime` | `#![no_std]` + `alloc` (optional `std`) |
| **`mirx`** | Checked binary container holding the `MODULE` chunk alongside co-packaged `FONT`, `IMAGE`, `FRAMES`, `VECTOR`, and `META` i18n overlays | `#![no_std]` |

## Dual-mode authoring {#dual-mode-authoring}

Built-in widget properties use the same `animate: (property = transition)` declarations in `ui!` and `style!`. Compose prologues can use `animated!` for shared presented values, and event handlers can use `without_animation` or `with_transition` to control deferred updates. The host App's reduced-motion policy applies to dynamic modules. See [property transitions](./learn/motion#property-transitions).

Dynamic modules use the same macros and layout DSL as ordinary mirui applications. Add `export` to mark the models and compose entry points visible across the module boundary—`#[model(export)]` and `#[compose(export)]` automatically emit `#[allow(dead_code)]` for native compilation when the same module is compiled directly into a host crate:

```rust,ignore
use mirui::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DriveMode {
    Eco,
    Sport,
    Boost,
}

#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
    #[observe]
    pub mode: DriveMode,
}

#[model]
impl Telemetry {
    pub fn new() -> Self {
        Self { rpm: 4800, mode: DriveMode::Sport }
    }

    pub fn rev(&mut self, delta: i32) {
        let bonus = match self.mode {
            DriveMode::Eco => 0,
            DriveMode::Sport => 300,
            DriveMode::Boost => 600,
        };
        self.rpm = (self.rpm + delta + bonus).clamp(800, 9000);
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (padding: 14, gap: 10, bg_color: ColorToken::Surface) {
            Text (font_size: 14, t!("hud.banner"))
            Text (capacity: 12, font_size: 32, ${ format_args!("{:04}", state.rpm()) })
            Button ("+400 RPM") on Tap {
                state.rev(400);
            }
        }
    }
}
```

A model's `new()` initializer runs when the module instantiates (and initializes newly added or retyped fields on hot reload). Models support `#[observe]` fields, `#[model(persistence(key = "..."))]` with `#[persist]` fields, `#[model(change = C, watch(...))]` named change revisions, `#[effects]` methods, owned sub-models (`model!(owned Child)`), `ModelList<M>`, `ModelMap<K, M>`, and `ModelSet<K>` (collection operations, reactive `walk`, byte-for-byte `#[persist]`, and hot-reload state preservation), `TextDocument`, and generic framework models such as `NavigationPath<R>`.

### Responsive layout, presence, and navigation {#responsive-motion}

Use `@width` / `@height` to read the widget's own laid-out size, `@parent.width` / `@parent.height` to read the direct parent's size, or `@id(name).width` / `@id(name).height` to read any named widget. Both native and dynamic modules support responsive `style: @(...)`, `class: @(...)`, `frame:`/`gap:`, `direction:`, `padding:`, and all layout/border/clip fields.

```rust,ignore
#[compose]
fn alert_card() -> Entity {
    ui! {
        View (
            height: 36,
            bg_color: ColorToken::SurfaceVariant,
            enter: SNAPPY.slide_px(0, 12).fade(),
            exit: INTERACTIVE.fade()
        ) [OffscreenRender::new()] {
            Text ("Alert")
        }
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (frame: (300, 160)) {
            View (
                direction: @parent.width {
                    if parent.width < Fixed::from_int(320) { FlexDirection::Column } else { FlexDirection::Row }
                },
                padding: @parent.height {
                    if parent.height < Fixed::from_int(180) { Padding::px(8) } else { Padding::hv_px(12, 8) }
                }
            ) {
                Image (src: "anim", frame: (24, 24))
                if ${ state.rpm() > 6000 } {
                    alert_card ()
                }
            }
        }
    }
}
```

Bind `enter:` and `exit:` to `Presence` poses built from transition chains. Opacity and `.fade()` work directly on any node via `NodeOpacity` without allocating an offscreen buffer; add `[OffscreenRender::new()]` only when isolated group opacity is needed. `PageView` and `NavigationStack` accept `PageTransition::custom(enter, exit)` for page pairs. See [single-node presence](./learn/motion#presence) and [page transitions](./navigation#page-transitions).

Give nested `#[compose]` functions an explicit widget root when assigning presence to that root or attaching an `animated!` projection. A nested compose with a prologue or runtime value arguments is mounted as a separate blueprint and can take up to four value arguments. A compose call takes no children block; use a slot declaration when the caller supplies children.

As in native code, a `prop!(T)` parameter is read with `.get()` or `${ name }`, and a `$` argument keeps following the caller's state. Described native `#[compose(export)]` functions exposed via `NativeApi` can be called directly inside `ui!`, supporting owned, reference, `Into`, `model!`, and reactive `prop!(T)` parameter forwarding with upfront `Caps::IO` capability enforcement. Dynamic modules reject `$` arguments to a local composition that declares `let` bindings, and reject cross-module dynamic compose calls with actionable `help` diagnostics.

### Slot declarations {#slot-declarations}

Dynamic modules accept the native [`ui!(compose Name)`](./composition#reusable-niches) form: a module-level declaration with `@@slot` placeholders and optional default content, and `Name () { @slot { ... } }` at the call site. Register each declaration from an `#[install]` function of the module.

```rust,ignore
ui!(compose StatusCard(title: prop!(String)) {
    Column (height: 92) {
        Text (text: ${ title }, height: 22)
        @@body { Text ("empty") }
    }
});

#[install(export)]
pub fn setup(app: &mut Setup<'_>) {
    app.with_widget(ui!(compose StatusCard));
}

#[compose(export)]
pub fn panel(state: model!(State)) -> Entity {
    ui! {
        Column () {
            StatusCard (title: ${ if state.online() { "Online" } else { "Standby" } }) {
                @body { Button (text: "Toggle") on Tap { state.toggle(); } }
            }
        }
    }
}
```

Each instance is expanded at compile time. A declaration is visible to the module that declares it, not to the host application. The following forms are rejected with their line and column:

- A slot declared twice, or under `if` with a runtime condition, `match`, or `walk`.
- A fill under `match`, a runtime `if`, or a runtime `walk`.
- A parameter value read once from a model. Pass a constant or a composition parameter, or declare the parameter `prop!(T)` and pass `${ ... }`.
- A declaration that instantiates itself.
- `query!` or `com!` access to the declaration type.

### Text documents {#text-documents}

Editable text uses the native [`TextDocument`](./text-editing) form. A `model!(owned TextDocument)` field starts from `TextDocument::new().into()`, or from a local document prepared in `new()` with constant `set_capacity` and `set_text` calls. `[TextEditing::new(document)]` shares a document with a widget, and `[TextEditing::default()]` gives the widget a private one.

```rust,ignore
#[model(export)]
pub struct Notes {
    pub title: model!(owned TextDocument),
    #[observe]
    pub failures: i32,
}

#[model]
impl Notes {
    pub fn new() -> Self {
        let mut title = TextDocument::new();
        title.set_capacity(64).expect("title storage");
        title.set_text("Draft").unwrap();
        Self { title: title.into(), failures: 0 }
    }

    pub fn clear(&mut self) {
        if self.title.set_text("").is_err() {
            self.failures += 1;
        }
    }
}

#[compose(export)]
pub fn panel(state: model!(Notes)) -> Entity {
    let title = state.title();
    ui! {
        Column () {
            TextInput () [TextEditing::new(title)] on TextEditing::Submitted { state.clear(); }
            Text (capacity: 32, text: ${
                state.title().revision();
                state.title().read(|text| format!("{} bytes", text.len()))
            })
        }
    }
}
```

Documents offer `read`, `len`, `is_empty`, `revision`, `capacity`, `set_text`, `set_capacity`, and `replace`. Only `revision` and `capacity` subscribe the running effect. `set_capacity` is bounded by `VerifyLimits::max_text_capacity`, and failed edits return `Result<_, TextEditError>`. An event reaches an editor through `query!(TextEditing)`, with `read`, `len`, `is_empty`, `capacity`, and `set_text` through `query!(mut TextEditing)`.

`TextEditing::Changed` carries `len`; `TextEditing::Submitted` carries nothing. `TextInput` has no `text` or `value` attribute. A document keeps its content across a hot reload when the model field keeps its name. Documents are not part of the host bindings of an exported model.

### Supported Rust language & UI surface {#subset-denylist}

`mircc` type-checks dynamic modules against `mirui`'s `ApiCatalog` and enforces a deterministic safe subset before emitting bytecode:

- **Rust language**: full value model (`bool`, `char`, `i8`–`i64`, `u8`–`u64`, `isize`/`usize`, `f32`/`f64`, `Fixed`, `Fixed64`, `Color`, `ColorToken`, `String`/`&str`, `Cow<'static, [T]>`, tuples, fixed arrays `[T; N]`, slices `&[T]`/`&mut [T]`, `BoundedVec<T, N>`, module-heap `Vec<T>` bounded by `VmLimits::heap_bytes`, structs, enums with payloads, `Option`, `Result`), generics, traits, inherent and described trait `impl` blocks (such as `ModelCodec`), argument and return `impl Trait`, type-erased generic `Signal<T>` for user value types, non-escaping closures, zero-allocation iterator pipelines (`iter`, `iter_mut`, `enumerate`, `map`, `filter`, `zip`, `chain`, `flatten`, `Option` iteration, returned `impl Iterator`), `const` items, `macro_rules!` expansion, `include_bytes!`, `format!` / `format_args!` / `t!` / `tr!` (including reactive `Phrase::get()` and `locale()`), `#[cfg(test)]` stripping, and multi-file `mod sub;` module graphs.
- **UI & widgets**: `#[compose(export)]` (including described native `#[compose(export)]` calls via `NativeApi`), `const style! { ... }` presets, `ui!` trees across built-in widgets (`View`, `Row`, `Column`, `Scroll`, `Stack`, `Spacer`, `Text`, `Button`, `Image`, `Icon` with `mirui::ui::icons::ICON_*` assets, `ProgressBar`, `Slider`, `Switch`, `Checkbox`, `TextInput`, `TabBar`, `Canvas`, `MirrorOf`, `Divider`, `Spinner`, `SplitPane`, `Table`, `HelpBar`, `TreeGuides`, `CodeEditor`, `LazyList` with `on CreateCell` + `ListItem`, `PageView` and `NavigationStack` with `on CreatePage`), module-local `#[component]` + `#[view]` custom widgets directly inside `ui!`, `id("...")`, `style:`, `class:`, `animate:`, `enter:`/`exit:`, `${ ... }` / `$ sig` reactive bindings, `@width` / `@height` responsive layout queries, `if` / `match` with pattern bindings, `walk`, and `ui!(compose Name)` slot declarations.
- **Models, views, systems, resources, and events**: `#[model(export)]` (with `#[observe]`, `#[model(persistence(key = "..."))]` / `#[persist]`, `#[model(change = C, watch(...))]`, `#[effects]`, owned sub-models, `ModelList<M>`, `ModelMap<K, M>`, `ModelSet<K>`, `TextDocument`, and generic host models such as `NavigationPath<R>`), `#[view(component = C, ...)]` custom views (`paint!()`, `component!()`, `entity!()`, `res!()`, read-only `query!()`, model/watch invalidation, and zero-allocation helper functions taking `&Style`, `&Component`, or `&mut Component` rows), `#[system]`, `#[timer]`, `#[animate(component = ...)]`, `#[component]`, `#[install]`, staged `commands.set::<prop::P>(entity, val)`, parameterized command chains, borrowed non-`Clone` resources (`FontManager`, `PathStore`), `mirx` Font APIs, indexed-color (`I1`/`I2`/`I4`/`I8`) MIRX images in `ModulePackage`, `#[event]` handlers (named, inline closures, module-declared `#[event] struct` notifications, `LayoutNotification` such as `on SizeChanged`, and consumable `InputFallback` events such as `on Key` and `on TextCommitted`), and host extensions via `NativeApi`.
- **Rejected at compile time / boundaries**: `unsafe` blocks/functions/traits, raw pointers, `extern` / FFI items, `static` items, `async` / `await`, `std::fs` / `std::net` / `std::process` / `std::env` / `std::thread`, `dyn Trait` objects, storing references inside structs or returning local references, direct `World` access, cross-module dynamic compose calls, and unsupported proc-macros. Compilation fails immediately with span diagnostics and actionable `help` notes without emitting bytecode.
- **Native spellings & full type-checking**: every attribute, event, field, method, resource, and host model signature is statically type-checked against the registered `ApiCatalog` descriptions, matching native `mirui-macros` spellings.
- **Host models**: as in native code, a `model!(Name)` that the module does not declare is imported with `use`.

### Enchants {#enchants}

Use the bracket list on a UI node to attach built-in, module-local, or extension components. Built-in enchants share a schema across native and dynamic modules.

| Area | Built-in enchants |
| --- | --- |
| Input, focus, and state | `IgnoreHitTest`, `HitTarget`, `Focusable`, `FocusScope`, `InitialFocus`, `PointerFocus`, `UserState`, `TouchAction`, `Draggable`, `DropTarget`, `InteractionFeedback`, `Hidden`, `InputBlocked`, `Dirty` |
| Layout, scrolling, and navigation | `IgnoreSafeArea`, `SafeAreaPadding`, `ConcentricRadius`, `FollowContour`, `TabContent`, `ScrollConfig`, `ScrollOffset`, `Scrollbar`, `ListSelection`, `Popover`, `TreeNavigation` |
| Text | `Text`, `Placeholder`, `TextEditing` |
| Compositing and effects | `NodeOpacity`, `Outline`, `OffscreenRender`, `DropShadow`, `DropGlow`, `BackgroundBlur`, `FollowBounds`, `MirrorOf`, `TemporalMix` |
| Transforms | `TransformOrigin`, `WidgetTransform`, `WidgetTransform3D` |

The target fields on `DropShadow`, `DropGlow`, `FollowBounds`, `MirrorOf`, `TemporalMix`, and `TabContent` accept `id("name")` for a widget declared later in the tree. The runtime resolves those fields once the tree has registered its IDs.

### Native API extensions {#native-extensions}

Extend dynamic modules with custom value types, functions, traits, components, widgets, native `#[compose(export)]` functions, events, resources, or commands using the same `NativeApi` contract `mirui` itself uses:

1. Annotate extension items with `#[mirui::native(...)]` and collect them in `mirui::native_manifest!`:

```rust,ignore
use mirui::component;

#[mirui::native(namespace = "my_ext", component)]
#[component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Badge {
    pub level: u32,
}

#[mirui::native(namespace = "my_ext", path = "")]
pub fn boost(x: u32) -> u32 {
    x.saturating_mul(2)
}

mirui::native_manifest! {
    pub MyExt;
    namespace = "my_ext";
    version = 1;
    types: [Badge];
    fns: [boost];
    components: [Badge];
}
```

2. Export the description from a host tool with `mirui/std` enabled. The `.mrapi` file stores types and signatures. The extension crate provides the implementations.

```rust
fn main() -> std::io::Result<()> {
    std::fs::create_dir_all("dist")?;
    mirui::api::write_description_file::<MyExt>("dist/my_ext.mrapi")
}
```

3. Save this module as `panel.rs`. The label displays `42` when the host runs `boost(21)`.

```rust
use mirui::prelude::*;
use my_ext::boost;

#[compose(export)]
pub fn panel() -> Entity {
    let value = boost(21u32);
    ui! { Text(format!("{}", value)) }
}
```

Inspect the exported API, then pass `--extension` so the compiler can resolve `my_ext::boost`.

```sh
mircc inspect dist/my_ext.mrapi
mircc --check panel.rs -e dist/my_ext.mrapi
mircc panel.rs -e dist/my_ext.mrapi -o dist/panel.mirx --no-bind
```

4. Register the implementation in the host with `ModuleResourcesPlugin::new().with_native_api::<MyExt>()` or `VmRuntime::new().with_native_api::<MyExt>()?`. A module records the namespace, version, fingerprint and imported IDs for each dependency. The VM rejects missing or incompatible imports before execution.

#### Comparing an extension with a firmware profile {#inspect-native-api}

Inspecting a `.mrapi` file verifies its format and fingerprint, then lists declarations and all callable IDs. If the module only uses `boost` from this extension, the same description can identify that one entry in the [firmware profile](#native-profile).

```sh
mircc link dist/panel.mirx --api my_ext=::my_ext::MyExt -o device.rs
mircc inspect device.rs -e dist/my_ext.mrapi
```

In both reports, `my_ext#5` identifies `boost(x: u32) -> u32` in this example. IDs follow declaration order. Regenerate the profile with matching descriptions when the API changes.

A Rust program that links the extension can use `Compiler::new().with_api(MyExt::description())` or load the file with `with_api_file("dist/my_ext.mrapi")?`. The Flight PID example in the Playground uses the in-memory path. Its compiler and editor completions read `SpriteStackApi::description()`, and the preview VM registers the implementation with `with_native_api::<SpriteStackApi>()`.

### Module-local ECS {#module-ecs}

Declare module-local unit, tuple, or named-field components with `#[component]`. Initialize them in a node’s bracket list or with `commands!()`. Use `query!(Entity, mut Counter)` for entity and component rows, `res!(DeltaTimeMs)` for a built-in resource, `entity!()` for the current entity where the declaration provides one, and `com!` in the `let` statements of a `#[compose]` function to read a component. Plain functions take values and declare no roles. Commands queue insertions, removals, and despawns for successful callback completion.

Use [`#[component(requires(...))]`](composition.md#required-components) on a module-local type to request other local components or native components described by the host. `mircc` emits initializers for missing local data. The host supplies the dependencies of its own native components. For example, attaching only `ScrollConfig` needs no extra imports to construct or attach `ScrollOffset`.

Only local rules reachable from deferred insertions need entries in the module’s dependency table. Each direct edge takes four bytes. Edges with the same target share an initializer. VM call depth and instruction budgets apply. A command discarded on callback failure or targeting a retired entity runs no defaults.

Parameter roles follow the native declarations: `#[system]` takes `model!`, `res!`, `query!`, and `commands!`; `#[timer]` takes `model!`, `entity!`, and `commands!`. `res!` is a parameter role, not an expression. Systems and timers take no plain value parameters; their state lives in models.

Read the active palette through `res!(Theme)` and change it with `commands.set_theme(...)`, passing a theme id such as `"light"` or a palette built as `Theme::dark().with(token, color).with_info(ThemeInfo::new(id, name, description))`. The change applies after the current delivery. As in native code, a palette value is registered in the App's `ThemeCatalog` under its own id, replacing any theme with that id, so `commands.set_theme("<id>")` selects it again and the host application reads the same id, name and description. Without `with_info` the palette keeps the base id and replaces the `"dark"` or `"light"` entry.

The bytecode verifier requires `CapabilityMask::ECS_SYSTEMS` for system and command operations. The runtime uses `VmEntityOwner` to identify the module responsible for each mounted entity. ECS writes and commands are limited to entities owned by the executing module.

### Registering systems, timers, and installers {#registering-systems}

A declaration defines behavior. Register a system or timer to run it. Use `#[system(export)]`, `#[timer(every = 250, export)]`, and `#[animate(component = Pulse, export)]` to expose entry points. The animation export uses the component name, runs in the Animation slot, passes a `Fixed` value through `motion!()`, and removes the generated component when finite motion completes. Use `#[event]` for a named callback and bind it with `on Tap(handler::callback(...))`.

With `MirvmAppExt` in scope, use resource tokens for modules loaded through the resource manager.

```rust,ignore
app.install_module("hud")?; // Calls hud::setup
let pulse = app.module_system("hud::Pulse")?;
app.add_system(pulse);
```

Use `"hud::custom"` to select a different exported installer. Await the module handle while the application drives resources. A synchronous host can poll the same handle request in its main loop.

```rust,ignore
let hud = app.pending_module("hud").await?;
```

```rust,ignore
let mut pending = app.pending_module("hud");
// In the main loop
if let Poll::Ready(result) = pending.poll_ready(&mut app) {
    let hud = result?;
    app.compose(root, hud.mount("panel"));
}
```

Keep the pending value across loop iterations. `Poll::Ready(Err(error))` reports a failed load.

For a module already in memory, load a handle and extract exports directly. A handle can also be obtained from a resource token with `app.module("hud")`.

```rust,ignore
let hud = app.load_module(&module)?;
app.compose(root, hud.mount("panel"));
app.add_system(hud.system("Pulse")?);
app.add_timer(hud.timer("tick")?);
app.install_module(&hud)?;
```

Each example shows available registration methods. Register an export through the installer or attach it explicitly, according to the intended schedule.

Group registrations in a `#[install]` function that takes `&mut Setup<'_>`. Use `app.install(setup)` for native registrations. For a dynamic module, the default installer is an exported function named `setup`. Its registrations take effect after the function succeeds. Dynamic installers can read application state while preparing registrations. Make model and UI changes from registered callbacks.

Register class rules with `app.with_style_sheet(StyleSheet::new().class("accent", ACCENT_STYLE))`. Dynamic modules accept constant style presets and inline `style!(...)` rules, including button-specific presets. An installer can also build a local sheet with `StyleSheet::default()` and `sheet.set("accent", ACCENT_STYLE)`.

Re-run `install_module` after hot reload to apply updated style rules and attach newly registered exports. Existing bindings with the same export and captured arguments are retained and rebind to compatible code, and installed timers update their schedule in place when `#[timer(...)]` parameters change. A trap suspends the affected scheduler binding and discards its staged commands. A compatible reload can resume execution.

Maintainers can run `cargo xtask schema sync` to regenerate schema mirrors and `cargo xtask schema check` to verify them and the schema classifications. The check also rejects compiler or VM code that restates a `mirui-schema` table, and wire enums left out of the ABI fingerprint.

## Compiling with `mircc` (Rust API & CLI) {#compiling}

### Chainable `mircc::Compiler` API {#compiler-api}

Configure a reusable `Compiler` once and call `compile_str`, `compile_file`, `compile_sources`, `check_str`, or `check_file` as many times as needed:

```rust,ignore
use mircc::Compiler;
use mirui::api::NativeApi;

let cc = Compiler::new()
    .with_module_name("hud");
    // .with_api(MyExt::description()) // or .with_api_file("dist/my_ext.mrapi")?

let out = cc.compile_file("modules/hud.rs")?;
println!(
    "compiled {} B MRVM ({} fns, {} blueprints)",
    out.mrvm_bytes.len(),
    out.summary.function_count,
    out.summary.blueprint_count,
);
// Typed host wrapper ready to write to OUT_DIR or inspect:
let bind_rs: &str = &out.bind_rs;
```

### Command-line workflow {#cli-workflow}

Install `mircc` via Homebrew (`brew install W-Mai/cellar/mircc`), Scoop (`scoop bucket add w-mai https://github.com/W-Mai/scoop-bucket && scoop install w-mai/mircc`), npm (`npm i -g mircc` / `npm i -g @mirui-rs/mircc`), PyPI (`pip install mircc` / `uvx mircc`), Docker (`ghcr.io/w-mai/mircc`), `cargo binstall mircc`, `cargo install mircc`, or the platform installers attached to each GitHub Release. Compiling is the default action (like `gcc` / `rustc`):

```sh
# Compile to a .mirx container + typed .bind.rs host bindings
mircc modules/hud.rs \
  --name hud \
  -o dist/hud.mirx \
  --bind src/generated/hud.bind.rs
  # -e dist/my_ext.mrapi

# Fast type & subset check without emitting files (works on .rs and mirvm.toml)
mircc --check modules/hud.rs # -e dist/my_ext.mrapi

# Format `ui!` blocks in module sources (`--check` for CI, `--stdin` for editors)
mircc fmt --check modules/

# Live-preview a .rs module, mirvm.toml project, .mrvm bytecode, or .mirx asset
mircc preview modules/hud.rs
mircc preview modules/hud.rs --size 240x320 --format rgb565 --snapshot hud.png

# Discover `#[preview]` entries in a module file or directory
mircc preview --list modules/ --json

# Inspect ABI fingerprint, capabilities, executable/instruction/section sizes, and exports
mircc inspect dist/hud.mirx

# Generate shell completions (bash, zsh, fish, powershell, elvish)
mircc completions zsh
```

### Selecting native calls for firmware {#native-profile}

When you know which modules a device will run, pass the compiled files to
`mircc link`. It reads their import tables and emits one Rust expression.
For example, a controller can switch between a dashboard and a settings screen.

```sh
mircc link dist/hud.mirx dist/settings.mirx -o firmware/src/device.rs
mircc inspect firmware/src/device.rs
```

`inspect` reads the generated profile without running Rust. It shows how many
calls each namespace retains and lists their original IDs, operations and names.
For example, a search for `Canvas` can show both a drawing method and a component
attachment. The IDs match the ones in Live diagnostics.

For a [native extension](#native-extensions), add `--extension dist/my_ext.mrapi`
to the inspection command. Without a description, the extension's IDs are
marked unresolved. If the version or fingerprint differs, inspection fails.

In the firmware entry point, install the profile before loading any module.
This example embeds both modules and registers their tokens.

```rust
let profile = include!("device.rs");
app.add_plugin(
    mirvm::ModuleResourcesPlugin::from_profile(profile)
        .with_mirx("hud", include_bytes!("../../dist/hud.mirx").as_slice())
        .with_mirx("settings", include_bytes!("../../dist/settings.mirx").as_slice()),
);
```

For a Live device, `live.attach_with_profile(&mut app, include!("device.rs"))`
installs the plugin for you. For a general-purpose editor that
needs all calls in the enabled namespaces, keep `live.attach(&mut app)`.

- `mircc` accepts both `.mirx` and `.mrvm`. For an [extension](#native-extensions),
  add `--api my_ext=::my_ext::MyExt` to name the manifest in the firmware.
  Language intrinsics are supplied by the VM.
- The device keeps the original local IDs, access checks and namespace fingerprints.
  The Rust build rejects a stale profile. Regenerate the profile and rebuild the
  firmware when adding calls or changing a manifest.
- A new module can use any subset of the selected calls. Live rejects an unavailable
  import before replacing the current preview. The error names the namespace and
  local ID. Transfer limits, asset availability and runtime budgets still apply.

### Check a connected device before transfer {#device-preflight}

Playground and Studio keep the local preview running when a device lacks a
native call. They highlight the affected expressions where source locations
are available and stop the transfer before sending the package. Switching
devices rechecks the current build without recompiling it.

The editor compares draw requests submitted by the active preview with the
device's reported drawing capabilities. Two previews in one package can both
attach `WidgetTransform3D`. Only a preview that submits a projective draw
triggers the corresponding check. If the device lacks that feature or reports
its support as unknown, the device panel identifies the feature and the editor
blocks that transfer or preview switch.

Partial redraws add to the current record. Rebuilding or selecting a preview
starts a fresh record from a full frame. Later interactions can exercise new
paths, so the device checks draws as it executes them.

| Question | Where to look |
| --- | --- |
| Which types and functions can the compiler see in an extension? | `mircc inspect my_ext.mrapi` lists the extension declarations. |
| Which calls did the firmware build select? | `mircc inspect device.rs` shows the [build profile](#native-profile). |
| Which calls does this connected device provide? | The Live `DeviceManifest` lists installed IDs and queryable components. |

Two selections can share the same namespace version and fingerprint. Both
devices might render a button while only one has the call to set its border.
Check the final `.mirx` for size, dependencies, call IDs and component queries.

For a Rust tool, enable `host` and `preflight` on `mirui-live` and depend on
`mirvm` directly. This function takes the complete package. On success,
`module.raw_bytes()` gives you the original bytes to send.

<<< @/../extensions/live/tests/live_host/loopback_mirror.rs#live-package-check{rust}

With the transport open, obtain a fresh snapshot after each `HostClient` handshake.

```rust
use mirui_live::manifest::DeviceManifest;
use std::time::Duration;

let timeout = Duration::from_secs(2);
let info = client.hello(timeout)?;
let snapshot = client.query_caps(timeout)?;
let device = DeviceManifest::decode(&snapshot).ok_or("Invalid device manifest")?;
let module = check_package(&device, info.max_module_bytes, mirx)?;
```

An unsupported query or a timeout leaves native support unverified. Discard
the previous session's result and pause automatic transfers. The device
checks current heap space, assets and permissions at load time.

For an editor, enable `Compiler::new().with_native_uses(true)`. Match the
missing call's import index to `import` in `CompileOutput::native_uses`.
One import may have several source ranges. Lines and Unicode scalar columns
start at one and the end is exclusive. Report an issue at module level if it
has no reliable source location. The compiler returns this information
separately so the module and firmware carry no source map.

## Co-packaging assets with `ModulePackage` {#packaging}

`mirvm::ModulePackage` is independent of `mircc` and runs in `#![no_std] + alloc`. It wraps verified `MRVM` bytecode alongside module-scoped fonts, RGBA and indexed-color (`I1`/`I2`/`I4`/`I8`) MIRX images, frame sequences, vector paths/scenes, and `I18n` translations into one `.mirx` file whose `BundleAssets` table stays aligned with container chunks:

```rust,ignore
use mirui::core::i18n::Locale;
use mirui::render::path::Path;
use mirvm::{BundleFont, ModulePackage};

let bolt_path = Path::from_svg("M 13 2 L 4 14 H 11 L 10 22 L 20 10 H 13 Z");
let mirx_bytes: Vec<u8> = ModulePackage::new(out.mrvm_bytes)
    .with_i18n(Locale::EnUs, "hud.banner", "Telemetry Unit")
    .with_i18n(Locale::ZhCn, "hud.banner", "动力遥测")
    .with_font("hud_mono", 12, BundleFont::from_mirx(FONT_MIRX)?)
    .with_image_rgba("emblem_img", 24, 24, rgba_pixels)
    .with_frames("anim", encoded_frames)
    .with_path("bolt_vec", &bolt_path)
    .encode_mirx()?;
```

Reference the bundled assets in the module's `ui!`:

- `t!("hud.banner")` reads the module's co-packaged `I18n` overlay (falling back to the host `I18n` table).
- `FontToken::custom("hud_mono")` binds the bundled font face.
- `Image (src: "emblem_img", ...)` and `Image (src: "bolt_vec", ...)` resolve bundled raster images and vector paths.
- `Image (src: "anim", ...)` plays the bundled `BundleAssetKind::Frames` sequence using the host App clock. Pass MIRX frames encoded with `mirx::frames::FramesEncoder` (including compact RAW sequences) to `ModulePackage::with_frames`.

When the module reloads or unloads, its scoped fonts, textures, vector scenes, and i18n entries are replaced or cleaned up automatically without leaking into other modules or the host app.

### Declarative packaging with `mircc` and `icu` {#mircc-pack}

For CLI workflows, passing asset flags or a `mirvm.toml` manifest directly to `mircc` compiles Rust module source, merges `.toml`/`.json` i18n tables, and grafts pre-encoded `.mirx` assets without decoding or re-encoding:

```sh
# Direct single-file packaging with pre-encoded .mirx assets (zero external tools):
mircc src/hud.rs \
  --image gauge_bg=assets/gauge_bg.mirx \
  --frames anim=assets/anim.mirx \
  --vector bolt_icon=assets/bolt.mirx \
  --font hud_mono:14=assets/hud_mono.mirx \
  --i18n en=i18n/en.toml

# Declarative manifest packaging (or `mircc .` inside the project directory):
mircc mirvm.toml
```

A `mirvm.toml` manifest declares module outputs, i18n tables, pre-encoded `mirx` assets, and optional raw media sources (`src`) transcoded on demand through external [`icu`](https://github.com/W-Mai/icu) (`cargo install icu_tool`) with content-hash caching under `.mircc-cache/`:

```toml
[module]
name = "telemetry_hud"
entry = "src/module.rs"
out_mirx = "dist/telemetry_hud.mirx"

[i18n]
en = "i18n/en.toml"
zh = "i18n/zh.json"

[assets.images.gauge_bg]
src = "assets/gauge_bg.png"
format = "rgb565"
coding = "lz4"
stride_align = 4

[assets.frames.anim]
src = "assets/anim.gif"
play_count = 0

[assets.vectors.bolt_icon]
src = "assets/bolt.svg"

[assets.fonts.hud_mono]
src = "assets/font.ttf"
size = 14
format = "gray"
bit_depth = 4
charset = "auto" # extracts characters from compiled MRVM strings + i18n tables
extra_chars = "0123456789 "
```

Manifests referencing only pre-encoded `mirx = "..."` assets never invoke `icu` and run offline.

`assets.frames` accepts a pre-encoded FRAMES file via `mirx` or a GIF, APNG,
or animated WebP via `src` and `icu encode-frames`. Use the asset name in
`Image (src: "anim")`. `ModuleResourcesPlugin` drives playback from the app
clock. For explicit timing, call `MirvmAppExt::advance_frames` with a duration
in nanoseconds. A `play_count` of zero loops indefinitely. Finite sequences
hold the final frame.

## Loading, hot-reloading, and mounting in an `App` {#mounting}

Install `ModuleResourcesPlugin` on `App` to wire `ResourceManager<Module>`, `VmRuntime`, static or dynamic `.mirx` loaders, file watching, and reload notifications directly through `App`:

```rust,ignore
use mirui::prelude::*;
use mirvm::{MirvmAppExt, ModuleResourcesPlugin, mount};

app.add_plugin(
    ModuleResourcesPlugin::new()
        // Optional host extension APIs registered before modules link:
        // .with_native_api::<MyExt>()
        // Static flash-resident or embedded .mirx (zero-copy borrow on &'static [u8])
        .with_mirx("hud", include_bytes!("../dist/hud.mirx").as_slice())
        // Or one-line desktop disk load + live hot-reload (std, non-wasm32):
        // .with_watched_file("hud", "dist/hud.mirx")
        // Or disk hot-reload with embedded fallback when the file is absent:
        // .with_watched_file_fallback("hud", "dist/hud.mirx", include_bytes!("../dist/hud.mirx").as_slice())
        // Optional custom byte loader (network, flash partition, custom VFS):
        // .with_byte_loader(|token| load_from_storage(token))
        .on_sync(|ev| {
            if let Some(err) = &ev.error {
                mirui::warn!("module {} sync error: {err}", ev.token);
            } else {
                mirui::info!(
                    "module {} {} ({} B)",
                    ev.token,
                    if ev.is_reload { "reloaded" } else { "loaded" },
                    ev.mirx_len,
                );
            }
        }),
);

#[compose]
fn host_shell() -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL) {
            mount("hud::panel")
        }
    }
}
```

### Non-panicking `mount` vs fallible `try_mount` {#mount-vs-try-mount}

- **`mirvm::mount(target)`** is designed for declarative `ui!` trees and **never panics**. If a target compose entry is missing, fails verification, or traps at mount time, it logs a warning and renders a high-contrast `[MRVM // MOUNT FAULT]` diagnostic frame in place (try the **Mount Fault** button in the playground above).
- **`mirvm::try_mount(target)`** returns `Result<Entity, VmError>` when the host wants custom fallback UI or explicit error propagation.
- Both accept `"namespace::entry"`, a unique `"entry"`, `(ModuleId, "entry")`, or tuple arguments like `("hud::card", 42_i32)`.

### Atomic hot-reload with state preservation {#atomic-hot-reload}

Triggering a reload (via `.with_watched_file(...)`, `.watch_file(...)`, or `app.reload_module_token("hud")`) executes atomically:

1. The incoming `.mirx` payload (`Module::from_mirx(impl Into<SharedBytes>)`, supporting static slices, `Vec<u8>`, or mapped `SharedBytes` snapshots) is parsed, CRC32-checked, and single-pass verified before touching live state. `SourceModuleLoader` and `ModuleResourcesPlugin::with_max_source_bytes` bound on-the-fly `.rs` source compilation similarly.
2. If verification or mount fails, the previous module bytecode, UI subtree, and model values stay intact—zero half-torn UI or orphaned event listeners. For multi-stage device hosts that must confirm the first rendered frame before releasing the prior revision, `VmRuntime::activate_reload` retains the previous module revision until acceptance succeeds.
3. If verification succeeds, live `#[model(export)]` fields matching by name and compatible type are migrated in place, mounted `mirvm::mount(...)` subtrees are re-rendered in their exact sibling slots, and scoped assets swap cleanly. Over USB/BLE/Web Live-Link (`mirui-live`), `LiveHost::with_module_storage` streams large packages into mapped Flash slots and `LivePreview` hosts isolated preview lifecycles.

### Execution budgets and crate features {#execution-budgets}

`VmLimits::mcu_standard()` allows 12 nested calls, 512 shared value slots
(4 KiB on first execution), 8 KiB of strings and 8 KiB of vectors per module,
pre-decoding up to 2,048 instructions (`predecode_instructions`) and bounding
decoded module assets to 64 KiB (`asset_bytes`).
`VmLimits::desktop()` allows 16 calls, 1,536 slots (12 KiB), 32 KiB of
strings and 16 KiB of vectors per module, pre-decoding all instructions
(`u32::MAX`) with a 2 MiB `asset_bytes` budget. It remains the VM default on
every target. Both keep the same fuel, model count and generation limits.

`ram_bytes()` adds one module's two budgets to the shared stack, giving
20 KiB or 60 KiB. Budget separately for other modules, code, model storage,
reload staging, native resources and transfer buffers. A change to the
execution preset leaves the verifier and upload size limits unchanged.

Crate feature trims for MCU firmware:

- **`mirvm`** defaults to `["builtins", "mirx-api", "native-catalog"]`. Disable `mirx-api` (`default-features = false, features = ["builtins"]`) when modules do not call the `mirx` script API (~228 KiB Flash saved on ESP32-C3; reading `.mirx` packages still works). Enable `mirvm/audio` (and `mircc/audio`) to expose `mirui_audio` to dynamic modules.
- **`mirui-live`** (`extensions/live`) defaults to `["device", "mirvm?/mirx-api"]`; pass `default-features = false, features = ["device"]` on tight MCUs to keep `mirx-api` out unless explicitly requested.

```rust
use mirvm::{VmLimits, VmRuntime};

let vm = VmRuntime::new().with_vm_limits(VmLimits::mcu_standard());
assert_eq!(vm.vm_limits().ram_bytes(), 20 * 1024);
```

## Security model and embedded guarantees {#security-embedded}

`mirvm` is built to safely execute untrusted or OTA-updated UI packages on constrained hardware:

| Boundary | Guarantee |
| --- | --- |
| **Schema & Native API fingerprints** | Every `MRVM` header embeds `mirui_schema::schema_abi_fingerprint()` and every native API dependency records `(namespace, version, fingerprint)`; mismatched host/module tables fail verification before execution. |
| **Single-pass verifier & CRC32** | Validates header alignment, non-overlapping sections, duplicate sections, stack/local bounds, blueprint tree depth/cycles, and rejects forged `Entity` or handle constants. |
| **Derived `CapabilityMask`** | Permissions (`UI_TREE`, `MODELS`, `HOST_READ`, `HOST_WRITE`, `BUNDLE_ASSETS`, `ECS_SYSTEMS`) are derived from actual opcodes and checked against `VerifyLimits::allowed_capabilities`—header claims are never trusted. |
| **Cross-module isolation** | Every module runs in its own namespace; reading or mutating another module's model slot returns `VmError::CrossModuleAccessDenied`. |
| **Deterministic execution budgets & traps** | `VmLimits` bounds instruction fuel (`fuel_per_callback`), call depth (`max_call_depth`), value stack slots, `string_bytes`, `heap_bytes`, and `model_slots`. Out-of-bounds indexing, division by zero, `unwrap(None)`, and overflowing `Fixed` methods trap cleanly and discard staged commands without panicking the host. |
| **Zero-copy & zero-hot-alloc** | Static `.mirx` slices (`&'static [u8]`) are borrowed directly from flash without copying; steady-state reactive updates, bounded `Text` formatting, iterator pipelines, and `&Component`/`&Style` view helpers perform zero heap allocations. |
| **Per-`World` isolation** | `VmRuntime` lives inside `App`'s `World` with zero mutable shared runtime state, so multiple headless or window `App` instances run safely in parallel. |

### Native desktop hot-reload example {#native-example}

Run the full native desktop hot-reload workbench (with live `.rs` editing, file watching, and telemetry HUD) directly from the workspace:

```sh
cargo run -p gallery --example mirvm_hot_reload_demo --release --features wgpu
```

### Performance & Stress Benchmarks (9 Dimensions) {#vm-benchmarks}

`mircc/examples/vm_perf_bench.rs` exercises the compiler pipeline, single-pass bytecode verifier, zero-alloc iterators, collections, reactive UI mount/update loops, stateful hot-reload, and trap recovery across 9 dimensions while verifying zero steady-state allocations via `mirui-test-support`. For on-device same-source Native vs `mirvm` frame timing on real microcontrollers, open the **Memory Wall & VM** tab in the [ESP32-S3](/en/tuning/esp32/esp32-s3#profile-esp32-s3) and [ESP32-C3](/en/tuning/esp32/esp32-c3#profile-esp32-c3) benchmarks:

<TuningBenchmark profile="mirvm-host" />

## Related guides {#related}

- [MIRX media assets](/en/mirx-media) — container layout, codecs, and `DecodeRequest` memory contracts.
- [Reactive UI and styles](/en/state-management) — `#[model]`, `#[observe]`, `${ ... }` bindings, and `style!`.
- [Composition, roles, and views](/en/composition) — `#[compose]`, `model!(...)` roles, and `ui!` structure.
- [Resources](/en/resources) — `ResourceManager<T>`, loaders, and cache budgets shared by `ModuleResourcesPlugin`.
