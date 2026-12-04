# 动态模块（`mirvm` 与 `mircc`） {#dynamic-modules}

`mircc` 与 `mirvm` 让你在不离开 Rust 生态的前提下，把可热更新、强沙箱隔离的 mirui 界面封装进自包含的 `.mirx` 容器。同一份包含 `#[model(export)]`、`#[compose(export)]`、`style!` 与 `ui!` 的源码，既可以由 `mirui-macros` 静态编译进固件，也可以由 `mircc` 编译为 `MRVM` 字节码，在桌面、WebAssembly 与 MCU 上运行于 `#![no_std]` 零稳态堆分配虚拟机 `mirvm` 中。

<MirvmPlayground />

<ArchFlow kind="dynamic-modules-pipeline" />

## Crate 分层架构 {#architecture}

动态模块栈与静态编译路径共用同一套解析前端与 Schema ABI 表，从结构上保证 AOT 与 VM 行为一致：

| Crate | 职责 | 目标环境 |
| --- | --- | --- |
| **`mirui-schema`** | 定义内置控件、样式、属性、事件、缓动、色板 Token 与扩展 Schema 的稳定数值 ID，以及确定性 64 位 `schema_abi_fingerprint()` | `#![no_std]` |
| **`miril`** | 共享 `syn` + `xrune` 解析前端，将 `#[model]`、`#[compose]`、`style!`、`ui!` 规范化为统一中间表示 | 宿主 / 构建期 / proc-macro |
| **`mircc`** | 安全 Rust 子集编译器（`mircc::Compiler` 与 `mircc` CLI），将 `miril` IR 降级为通过校验的 `MRVM` 字节码，并生成强类型 `.bind.rs` 宿主胶水 | `std` 与 `wasm32` |
| **`mirvm`** | `#![no_std]` 单遍字节码 Verifier、`ModulePackage` `.mirx` 打包器、`ModuleResourcesPlugin`、`mirvm::mount` / `try_mount` 与每 `World` 独立的 `VmRuntime` | `#![no_std]` + `alloc`（可选 `std`） |
| **`mirx`** | 受检二进制容器，在单个文件内封装 `MODULE` 块以及同包的 `FONT`、`IMAGE`、`FRAMES`、`VECTOR` 与 `META` 多语言词表 | `#![no_std]` |

## 同源双模编写方式 {#dual-mode-authoring}

动态模块中的内置控件可以在 `ui!` 和 `style!` 中使用相同的 `animate: (属性 = 过渡)` 声明，在 `#[compose]` 开头用 `animated!` 共享动画值，在事件处理函数中用 `without_animation` 或 `with_transition` 控制延迟执行的属性更新。宿主应用的减少动效策略同样适用。参见[属性过渡](./learn/motion#property-transitions)。

动态模块直接沿用常规 mirui 应用的宏与布局语法。在需要暴露给宿主或外部挂载的 Model 与 Compose 上标注 `export` 即可——`#[model(export)]` 与 `#[compose(export)]` 会自动补齐 `#[allow(dead_code)]`，同一份文件静态编译到宿主工程时也无需手写额外属性：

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

动态模块不执行模型的 `new()`：它以字段均为编译期常量的结构体字面量结尾，之前的语句只能用于准备所持有的 `TextDocument`。

### 响应式布局、进退场与导航 {#responsive-motion}

用 `container: true` 定义布局查询范围。后代可用 `@width` 和 `@height` 读取最近容器布局后的尺寸。原生和动态模块均支持用 `FlexDirection` 设置响应式 `direction:`，用 `Padding::px` 或 `Padding::hv_px` 设置响应式 `padding:`。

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
        Column (container: true, frame: (300, 160)) {
            View (
                direction: @width {
                    if width < Fixed::from_int(320) { FlexDirection::Column } else { FlexDirection::Row }
                },
                padding: @height {
                    if height < Fixed::from_int(180) { Padding::px(8) } else { Padding::hv_px(12, 8) }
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

`enter:` 和 `exit:` 接受由过渡方法链构造的 `Presence` 姿态。姿态包含透明度时，在动效节点上挂载 `[OffscreenRender::new()]`。`PageView` 和 `NavigationStack` 接受 `PageTransition::custom(enter, exit)`，用于一对页面的转场。参见[单节点进退场](./learn/motion#presence)和[页面转场](./navigation#page-transitions)。

嵌套的 `#[compose]` 若要在根节点上声明进退场或挂载 `animated!` 投影，请写出明确的控件根节点。带局部变量声明或运行时值参数的嵌套组合会作为独立蓝图挂载，最多接受四个值参数。组合调用不带子节点块；需要由调用方提供子节点时使用插槽声明。

与原生代码一致，`prop!(T)` 参数用 `.get()` 或 `${ name }` 读取，带 `$` 的实参持续跟随调用方状态。动态模块拒绝向声明了 `let` 绑定的组合、以及从其他模块或宿主导入的组合传递 `$` 实参。

### 插槽声明 {#slot-declarations}

动态模块接受原生的 [`ui!(compose Name)`](./composition#reusable-niches) 写法：模块级声明里用 `@@slot` 占位并可带默认内容，调用处写 `Name () { @slot { ... } }`。每个声明须在本模块的 `#[install]` 函数中注册。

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

每个实例在编译期展开。声明对所在模块可见，对宿主应用不可见。以下写法会带行列号报错：

- 同一插槽声明两次，或声明在运行时条件的 `if`、`match`、`walk` 之下。
- 填充写在 `match`、运行时 `if` 或运行时 `walk` 之下。
- 参数类型超出 `i32`、`u32`、`bool`、`Fixed`、`Dimension`、`String`、`&'static str`。
- 参数值从 Model 一次性读取。传常量或组合参数，或把参数声明为 `prop!(T)` 并传 `${ ... }`。
- 声明实例化自身。
- 以声明类型做 `query!` 或 `com!` 访问。

### 文本文档 {#text-documents}

可编辑文本采用原生的 [`TextDocument`](./text-editing) 写法。`model!(owned TextDocument)` 字段以 `TextDocument::new().into()` 初始化，或在 `new()` 里用常量参数的 `set_capacity`、`set_text` 准备好局部文档后放入。`[TextEditing::new(document)]` 让组件共享该文档，`[TextEditing::default()]` 给组件一份私有文档。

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

文档提供 `read`、`len`、`is_empty`、`revision`、`capacity`、`set_text`、`set_capacity` 和 `replace`。只有 `revision` 与 `capacity` 会让当前 effect 订阅。`set_capacity` 受 `VerifyLimits::max_text_capacity` 限制；编辑失败时的错误值不带字段，用 `is_err()` 判断。事件通过 `query!(TextEditing)` 访问编辑器，支持 `read`、`len`、`is_empty`、`capacity`，`set_text` 需要 `query!(mut TextEditing)`。

`TextEditing::Changed` 携带 `len`，`TextEditing::Submitted` 不带数据。`TextInput` 没有 `text` 或 `value` 属性。热重载时，字段名不变的文档保留内容。导出模型的宿主绑定不包含文档字段。

### 支持的 Rust 子集与编译期拦截清单 {#subset-denylist}

`mircc` 在生成字节码前执行严格的安全子集检查：

- **支持能力**：`#[model(export)]` 结构体与 `impl` 方法、`#[compose(export)]`、`#[timer]`、`const style! { ... }` 预设、完整 `ui!` 控件树（`Column`、`Row`、`Stack`、`Text`、`Button`、`Image`、`Slider`、`Switch`、`Checkbox`、`ProgressBar`、`LazyList` 等）、`${ ... }` 响应式绑定、`@width` / `@(width, height)` 响应式布局查询、`walk range with idx`、`if` / `match` / 循环、`i32` / `bool` / `Fixed` / `Color` / `ColorToken` / `FontToken::custom(...)` / 枚举 / `Option` / `Result`、`format_args!`、`t!("key")`、多文件 `mod sub;` 模块图，以及宿主注册的 `ExtensionSchema` 自定义控件与事件。
- **编译期直接拒绝**：`unsafe` 代码块/函数/Trait、裸指针、`extern` / FFI、`async` / `await`、`std::fs` / `std::net` / `std::process` / `std::env` / `std::thread`、任意 Trait 实现及非子集宏。一旦命中立即报错中止，绝不产出不受信任的字节码。
- **响应式 `walk`**：区间只能是 `0..count` 或 `0..=last`，行按下标识别，`by` 只接受循环变量本身。与原生构建一致，响应式 `walk` 体、缓存的 `if` 分支、响应式 `match` 分支内的响应式 `walk` 必须放在控件父节点之下。
- **只接受原生写法**：属性、事件、字段和方法名与原生宏一致。`Image` 和 `Icon` 没有响应式 `color`，用 `if` 在控件间选择。原生宏不接受的写法会报出行号和列号。
- **类型**：运算、赋值、实参、条件、`if` / `match` 分支类型与模式按模块内的声明做类型检查，错误带行号和列号。模块没有声明类型的值，例如宿主模型的返回值、资源和事件数据，不做检查。
- **宿主模型**：与原生代码一样，模块没有声明的 `model!(Name)` 要用 `use` 引入。

### 附加组件 {#enchants}

在 UI 节点的方括号列表中挂载内置组件或宿主注册的组件。原生和动态模块共用内置附加组件的 schema。

| 类别 | 内置附加组件 |
| --- | --- |
| 输入、焦点和状态 | `IgnoreHitTest`、`HitTarget`、`Focusable`、`PointerFocus`、`UserState`、`TouchAction`、`InteractionFeedback`、`Hidden`、`InputBlocked` |
| 布局和导航 | `RespectSafeArea`、`LayoutContainer`、`TabContent`、`ScrollConfig`、`ScrollOffset` |
| 文本 | `Text`、`Placeholder` |
| 合成和特效 | `OffscreenRender`、`DropShadow`、`DropGlow`、`BackgroundBlur`、`FollowBounds`、`MirrorOf`、`TemporalMix` |
| 变换 | `TransformOrigin`、`WidgetTransform`、`WidgetTransform3D` |

`DropShadow`、`DropGlow`、`FollowBounds`、`MirrorOf`、`TemporalMix` 和 `TabContent` 的目标字段可用 `id("name")` 引用树中稍后声明的控件。运行时在树完成 ID 注册后解析目标。自定义附加组件需在 `ExtensionSchema::enchants` 中向编译器声明参数 schema，并在宿主中用 `ModuleResourcesPlugin::with_enchant` 注册同一个 ID。

### 模块局部 ECS {#module-ecs}

使用 `#[component]` 声明模块局部的单元组件、元组组件或具名字段组件。可在节点的方括号列表中初始化组件，也可通过 `commands!()` 插入组件。`query!(Entity, mut Counter)` 读取实体和组件行，`res!(DeltaTimeMs)` 读取内置资源，`entity!()` 在相应声明中绑定当前实体，`com!` 在 `#[compose]` 函数的 `let` 语句中读取组件。普通函数只接收值，不声明角色。插入、移除和销毁命令在回调成功后提交。

参数角色与原生声明一致：`#[system]` 接受 `model!`、`res!`、`query!` 和 `commands!`；`#[timer]` 接受 `model!`、`entity!` 和 `commands!`。`res!` 是参数角色，不能作表达式使用。系统和定时器没有普通值参数，状态放在模型里。

通过 `res!(Theme)` 读取当前调色板，用 `commands.set_theme(...)` 切换：参数可以是 `"light"` 这样的主题 id，或 `Theme::dark().with(token, color).with_info(ThemeInfo::new(id, name, description))` 构造的调色板。变更在本次派发结束后生效。与原生代码一致，调色板值按自己的 id 登记进 App 的 `ThemeCatalog`，同 id 的主题会被替换，因此之后 `commands.set_theme("<id>")` 能切回它，宿主应用读到同一个 id、名称和描述。没有 `with_info` 时调色板沿用基础 id，替换 `"dark"` 或 `"light"` 条目。单个运行时最多保留 `ThemeInfo::new` 给出的 32 个不同 id、32 个名称和 32 个描述；id 与名称不超过 64 字节，描述不超过 192 字节。超限的回调或系统返回错误，其命令被丢弃。

字节码验证器要求系统和命令操作具备 `CapabilityMask::ECS_SYSTEMS` 权限。运行时用 `VmEntityOwner` 标记挂载实体所属的模块。ECS 写入和命令仅能作用于执行模块拥有的实体。

### 注册系统、定时器和安装函数 {#registering-systems}

声明定义行为。系统和定时器经注册后执行。使用 `#[system(export)]`、`#[timer(every = 250, export)]` 和 `#[animate(component = Pulse, export)]` 暴露入口。动画按组件名导出，在 Animation 槽位执行，通过 `motion!()` 传入 `Fixed`，并在有限动效完成后移除生成的组件。通过 `#[event]` 声明具名回调，再用 `on Tap(handler::callback(...))` 绑定。

引入 `MirvmAppExt` 后，可通过资源 token 注册由资源管理器加载的模块入口。

```rust,ignore
app.install_module("hud")?; // 调用 hud::setup
let pulse = app.module_system("hud::Pulse")?;
app.add_system(pulse);
```

用 `"hud::custom"` 可指定其他导出的安装函数。应用驱动资源加载时，可异步等待模块句柄。同步宿主可在主循环中轮询同一个请求。

```rust,ignore
let hud = app.pending_module("hud").await?;
```

```rust,ignore
let mut pending = app.pending_module("hud");
// 在主循环中
if let Poll::Ready(result) = pending.poll_ready(&mut app) {
    let hud = result?;
    app.compose(root, hud.mount("panel"));
}
```

在主循环的各次迭代间保留待就绪值。`Poll::Ready(Err(error))` 表示加载失败。

模块已在内存中时，可加载句柄并直接提取导出入口。对于资源管理器加载的模块，也可用 `app.module("hud")` 获取句柄。

```rust,ignore
let hud = app.load_module(&module)?;
app.compose(root, hud.mount("panel"));
app.add_system(hud.system("Pulse")?);
app.add_timer(hud.timer("tick")?);
app.install_module(&hud)?;
```

示例展示了可用的注册方式。根据所需调度，通过安装函数注册导出入口，或将入口显式添加到应用。

可用接收 `&mut Setup<'_>` 的 `#[install]` 函数集中注册。原生代码调用 `app.install(setup)`。动态模块默认使用名为 `setup` 的导出安装函数，函数成功执行后才提交注册。动态安装函数在准备注册时可以读取应用状态。对模型和界面的修改应在已注册的回调中执行。

可调用 `app.with_style_sheet(StyleSheet::new().class("accent", ACCENT_STYLE))` 注册样式类。动态模块支持常量样式预设和内联 `style!(...)` 规则，包括按钮专用预设。也可通过 `StyleSheet::default()` 创建局部样式表，再用 `sheet.set("accent", ACCENT_STYLE)` 添加规则。

热重载后可重新调用 `install_module`，应用更新后的样式规则并添加新注册的导出入口。具有相同入口和绑定参数的现有注册会保留，并重新绑定到兼容代码；已安装的定时器会在 `#[timer(...)]` 调度参数变化时就地更新周期与模式。运行时陷阱会暂停受影响的调度注册项，并丢弃该次暂存的命令。兼容的热重载可恢复执行。

维护者可运行 `cargo xtask schema sync` 重新生成 schema 镜像，再运行 `cargo xtask schema check` 校验镜像和 schema 分类。该检查还会拒绝编译器或虚拟机中重抄 `mirui-schema` 表的代码，以及未纳入 ABI 指纹的 wire 枚举。

## 使用 `mircc` 编译（Rust API 与 CLI） {#compiling}

### 链式 `mircc::Compiler` API {#compiler-api}

只需配置一次 `Compiler` 实例，即可反复调用 `compile_str`、`compile_file`、`compile_sources`、`check_str` 或 `check_file`：

```rust,ignore
use mircc::Compiler;

let cc = Compiler::new()
    .with_module_name("hud");
    // .with_extension(&MY_HOST_EXTENSION) // 可选：注册宿主扩展控件与事件

let out = cc.compile_file("modules/hud.rs")?;
println!(
    "compiled {} B MRVM ({} fns, {} blueprints)",
    out.mrvm_bytes.len(),
    out.summary.function_count,
    out.summary.blueprint_count,
);
// 可写入 OUT_DIR 或检视的强类型宿主绑定：
let bind_rs: &str = &out.bind_rs;
```

### 命令行工具流 {#cli-workflow}

```sh
# 编译为 .mirx 容器并生成强类型 .bind.rs 宿主绑定
cargo run -p mircc -- compile modules/hud.rs \
  --name hud \
  --out-mirx dist/hud.mirx \
  --out-bind src/generated/hud.bind.rs

# 仅执行语法与安全子集校验，不写出产物
cargo run -p mircc -- check modules/hud.rs

# 检视 ABI 指纹、推导权限掩码、段表与导出符号
cargo run -p mircc -- inspect dist/hud.mirx
```

## 使用 `ModulePackage` 同包封装资产 {#packaging}

`mirvm::ModulePackage` 与 `mircc` 解耦，可在 `#![no_std] + alloc` 环境中独立运行。它将通过校验的 `MRVM` 字节码与模块专属字体、RGBA 图像、动画帧序列、矢量路径/场景以及 `I18n` 多语言词表打包进单个 `.mirx` 文件，并自动维护 `BundleAssets` 索引表与容器块的对应关系：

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

在模块的 `ui!` 中引用同包资产：

- `t!("hud.banner")` 优先读取模块自带的 `I18n` 覆盖层（缺失时自动回退至宿主 `I18n`）。
- `FontToken::custom("hud_mono")` 直接解析同包字体面。
- `Image (src: "emblem_img", ...)` 与 `Image (src: "bolt_vec", ...)` 解析同包位图与矢量路径。
- `Image (src: "anim", ...)` 使用宿主 App 的时钟播放同包的 `BundleAssetKind::Frames` 动画帧序列。把 `mirx::frames::FramesEncoder` 编码的 MIRX 帧（包括紧凑的 RAW 序列）传给 `ModulePackage::with_frames`。

模块热更新或卸载时，其专属字体、纹理、矢量与词表会自动替换或回收，不会污染宿主或其他模块。

### 使用 `mircc pack` 与 `icu` 声明式打包 {#mircc-pack}

在命令行工作流中，`mircc pack` 负责编译模块源码、合并 `.toml`/`.json` 国际化词表，并将预编码的 `.mirx` 资产以零解码、零重编码方式嫁接进模块容器：

```sh
# 直接打包预编码 .mirx 资产（零外部工具依赖）：
mircc pack src/hud.rs \
  --image gauge_bg=assets/gauge_bg.mirx \
  --frames anim=assets/anim.mirx \
  --vector bolt_icon=assets/bolt.mirx \
  --font hud_mono:14=assets/hud_mono.mirx \
  --i18n en=i18n/en.toml

# 使用声明式清单打包（声明原始 .png/.svg/.ttf/.gif/.apng/.webp 时按需调用外部 `icu`）：
mircc pack mirvm.toml
```

`mirvm.toml` 清单可声明模块产物路径、i18n 词表、预编码 `mirx` 资产以及原始媒体源文件（`src`）；原始媒体通过外部 [`icu`](https://github.com/W-Mai/icu)（`cargo install icu_tool`）转码，并按内容哈希缓存在 `.mircc-cache/`：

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
charset = "auto" # 自动从编译后的 MRVM 字符串池与 i18n 词表提取字集
extra_chars = "0123456789 "
```

清单仅引用预编码 `mirx = "..."` 资产时不会探测或调用 `icu`，完全离线可用。

`assets.frames` 支持用 `mirx` 引入预编码 FRAMES 文件，也支持用 `src` 指定 GIF、APNG
或动画 WebP，由 `icu encode-frames` 转码。在 `Image (src: "anim")` 中引用资产名称。
`ModuleResourcesPlugin` 使用应用时钟推进播放，也可调用 `MirvmAppExt::advance_frames`
显式传入纳秒时长。`play_count` 为 0 时无限循环，有限次播放结束后停在末帧。

## 在 `App` 中加载、热更新与挂载 {#mounting}

在 `App` 上安装 `ModuleResourcesPlugin`，即可通过纯高级 `App` 接口统一接入 `ResourceManager<Module>`、`VmRuntime`、静态/动态 `.mirx` 加载器、文件监听与同步回调（全程无需直接触碰 `World`）：

```rust,ignore
use mirui::prelude::*;
use mirvm::{MirvmAppExt, ModuleResourcesPlugin, mount};

app.add_plugin(
    ModuleResourcesPlugin::new()
        // 静态 Flash 或内嵌 .mirx（传入 &'static [u8] 时零拷贝借用）
        .with_mirx("hud", include_bytes!("../dist/hud.mirx").as_slice())
        // 桌面开发期一行接入磁盘加载与自动热重载（std 且非 wasm32）：
        // .with_watched_file("hud", "dist/hud.mirx")
        // 磁盘文件尚未生成时回退到内嵌 .mirx，落盘后自动热重载：
        // .with_watched_file_fallback("hud", "dist/hud.mirx", include_bytes!("../dist/hud.mirx").as_slice())
        // 也可接入自定义字节加载器（网络下发、Flash 分区、虚拟文件系统）：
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

### 非 panic `mount` 与显式容错 `try_mount` {#mount-vs-try-mount}

- **`mirvm::mount(target)`** 面向声明式 `ui!` 树设计，**绝不 panic**。当目标入口缺失、校验未通过或挂载期发生运行时异常时，会记录告警并在原位渲染高对比度 `[MRVM // MOUNT FAULT]` 诊断框（可点击上方工作台的 **触发 Mount Fault** 按钮体验）。
- **`mirvm::try_mount(target)`** 返回 `Result<Entity, VmError>`，适合宿主需要自定义降级视图或向上传递错误的场景。
- 两者均支持 `"namespace::entry"`、唯一 `"entry"`、`(ModuleId, "entry")` 以及带参元组如 `("hud::card", 42_i32)`。

### 保状态的原子热重载 {#atomic-hot-reload}

触发热重载（通过 `.with_watched_file(...)`、`.watch_file(...)` 或 `app.reload_module_token("hud")`）时按原子事务执行：

1. 新 `.mirx` 字节流在触及线上状态前完成容器解析、CRC32 与单遍字节码校验。
2. 校验或挂载失败时完整回滚：旧模块字节码、UI 子树、事件监听与活跃 Model 数据保持原样，不留半销毁残片。
3. 校验通过后，按字段名与兼容类型原地迁移活跃 `#[model(export)]` 状态，在原兄弟槽位重绘 `mirvm::mount(...)` 子树，并无缝切换同包资产。

## 安全模型与嵌入式保证 {#security-embedded}

`mirvm` 面向受限 MCU 与 OTA 动态下发场景，在校验期与运行期建立多层硬边界：

| 边界 | 工程保证 |
| --- | --- |
| **Schema ABI 指纹** | 每个 `MRVM` 头部均携带 `mirui_schema::schema_abi_fingerprint()`；宿主与模块表不一致时加载前即拒绝。 |
| **单遍 Verifier 与 CRC32** | 校验头部对齐、段区间不重叠不重复、操作数栈与局部变量深度、蓝图树深度与无环性，并拒绝伪造的 `Entity` 或句柄常量。 |
| **指令推导 `CapabilityMask`** | 权限掩码（`UI_TREE`、`MODELS`、`HOST_READ`、`HOST_WRITE`、`BUNDLE_ASSETS`）由真实指令流独立推导，并与 `VerifyLimits::allowed_capabilities` 核对，绝不轻信头部声明。 |
| **跨模块强隔离** | 每个模块运行于独立命名空间；越权读写其他模块 Model 槽位立即返回 `VmError::CrossModuleAccessDenied`。 |
| **确定性执行预算** | 定点算术采用包裹语义绝不 panic；指令燃料上限（`FuelExhausted`）与嵌套宿主回调深度上限防止死循环或栈溢出。 |
| **零拷贝与零稳态堆分配** | `&'static [u8]` 静态 `.mirx` 直接从 Flash 零拷贝借用；稳态响应式更新、有界 `capacity` 文本格式化以及枚举/信号操作零堆分配。 |
| **每 `World` 独立隔离** | `VmRuntime` 全部状态归属各自 `App` 的 `World`，零全局静态可变状态，支持多窗口与并发无头测试。 |

### 桌面端本地热重载完整示例 {#native-example}

可直接运行仓库内置的桌面热重载演示（支持实时修改 `.rs` 源码、文件监听与遥测仪表盘热切换）：

```sh
cargo run -p gallery --example mirvm_hot_reload_demo --release --features wgpu
```

## 相关指南 {#related}

- [MIRX 媒体资产与编解码](/zh/mirx-media) — 容器结构、编解码方式与 `DecodeRequest` 内存契约。
- [响应式状态与样式](/zh/state-management) — `#[model]`、`#[observe]`、`${ ... }` 绑定与 `style!`。
- [组合、角色与自定义视图](/zh/composition) — `#[compose]`、`model!(...)` 角色与 `ui!` 树结构。
- [静态与托管资源池](/zh/resources) — `ModuleResourcesPlugin` 复用的 `ResourceManager<T>`、加载器与缓存预算。
