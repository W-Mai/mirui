# 动态模块（`mirvm` 与 `mircc`） {#dynamic-modules}

`mircc` 与 `mirvm` 让你在不离开 Rust 生态的前提下，把可热更新、强沙箱隔离的 mirui 界面封装进自包含的 `.mirx` 容器。同一份包含 `#[model(export)]`、`#[compose(export)]`、`style!` 与 `ui!` 的源码，既可以由 `mirui-macros` 静态编译进固件，也可以由 `mircc` 编译为 `MRVM` 字节码，在桌面、WebAssembly 与 MCU 上运行于 `#![no_std]` 零稳态堆分配虚拟机 `mirvm` 中。

<MirvmPlayground />

<ArchFlow kind="dynamic-modules-pipeline" />

## Crate 分层架构 {#architecture}

动态模块栈与静态编译路径共用同一套解析前端与 Schema ABI 表，从结构上保证 AOT 与 VM 行为一致：

| Crate | 职责 | 目标环境 |
| --- | --- | --- |
| **`mirui-schema`** | 定义内置控件、样式、属性、事件、缓动、色板 Token 与图标的稳定数值 ID、确定性 64 位 `schema_abi_fingerprint()`，以及原生 API 描述契约 `ApiDescription` / `ApiCatalog`（`.mrapi` 线格式与按命名空间指纹） | `#![no_std]` |
| **`miril`** | 共享 `syn` + `xrune` 解析前端，以及面向 `#[model]`、`#[compose]`、`#[view]`、`style!`、`ui!` 的 HIR/名称解析、基于 `ApiCatalog` 的类型推断与 THIR 降级 | 宿主 / 构建期 / proc-macro |
| **`mircc`** | 强类型安全 Rust 子集编译器（`mircc::Compiler` 与 `mircc` CLI），将 THIR 降级为通过校验的 `MRVM` 字节码，并生成强类型 `.bind.rs` 宿主胶水 | `std` 与 `wasm32` |
| **`mirvm`** | `#![no_std]` 单遍字节码 Verifier、原生 API 链接器、`ModulePackage` `.mirx` 打包器、`ModuleResourcesPlugin`、`mirvm::mount` / `try_mount` 与每 `World` 独立的 `VmRuntime` | `#![no_std]` + `alloc`（可选 `std`） |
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

模块的 Model `new()` 初始化函数会在模块实例化时执行（热重载时也会为新增或改类型的字段重新初始化）。Model 支持 `#[observe]` 字段、`#[model(persistence(key = "..."))]` 与 `#[persist]` 持久化、`#[model(change = C, watch(...))]` 具名变更修订号、`#[effects]` 方法、拥有型子模型（`model!(owned Child)`）、`ModelList<M>`、`ModelMap<K, M>` 与 `ModelSet<K>`（集合操作、响应式 `walk`、逐字节兼容的 `#[persist]` 持久化与热重载保状态）、`TextDocument` 以及泛型框架模型（如 `NavigationPath<R>`）。

### 响应式布局、进退场与导航 {#responsive-motion}

使用 `@width` / `@height` 读取控件自身尺寸、`@parent.width` / `@parent.height` 读取直接父容器尺寸，或 `@id(name).width` / `@id(name).height` 读取具名控件尺寸。原生和动态模块均支持响应式 `style: @(...)`、`class: @(...)`、`frame:`/`gap:`、`direction:`、`padding:` 以及全部布局与边框属性。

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

`enter:` 和 `exit:` 接受由过渡方法链构造的 `Presence` 姿态。透明度和 `.fade()` 直接通过 `NodeOpacity` 在任意节点上生效，无需离屏缓冲；仅当需要消除重叠子节点透色时再显式挂载 `[OffscreenRender::new()]`。`PageView` 和 `NavigationStack` 接受 `PageTransition::custom(enter, exit)`，用于一对页面的转场。参见[单节点进退场](./learn/motion#presence)和[页面转场](./navigation#page-transitions)。

嵌套的 `#[compose]` 若要在根节点上声明进退场或挂载 `animated!` 投影，请写出明确的控件根节点。带局部变量声明或运行时值参数的嵌套组合会作为独立蓝图挂载，最多接受四个值参数。组合调用不带子节点块；需要由调用方提供子节点时使用插槽声明。

与原生代码一致，`prop!(T)` 参数用 `.get()` 或 `${ name }` 读取，带 `$` 的实参持续跟随调用方状态。通过 `NativeApi` 暴露的已描述原生 `#[compose(export)]` 函数可直接在 `ui!` 中调用，支持按值、引用、`Into`、`model!` 与响应式 `prop!(T)` 参数转发，并在调用前强制检查 `Caps::IO` 权限。动态模块拒绝向声明了 `let` 绑定的本地组合传递 `$` 实参，也显式拒绝跨动态模块的组合调用并给出可操作 `help` 建议。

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

文档提供 `read`、`len`、`is_empty`、`revision`、`capacity`、`set_text`、`set_capacity` 和 `replace`。只有 `revision` 与 `capacity` 会让当前 effect 订阅。`set_capacity` 受 `VerifyLimits::max_text_capacity` 限制；编辑失败返回 `Result<_, TextEditError>`。事件通过 `query!(TextEditing)` 访问编辑器，支持 `read`、`len`、`is_empty`、`capacity`，`set_text` 需要 `query!(mut TextEditing)`。

`TextEditing::Changed` 携带 `len`，`TextEditing::Submitted` 不带数据。`TextInput` 没有 `text` 或 `value` 属性。热重载时，字段名不变的文档保留内容。导出模型的宿主绑定不包含文档字段。

### 支持的 Rust 语言与 UI 能力边界 {#subset-denylist}

`mircc` 依据 `mirui` 的 `ApiCatalog` 对动态模块执行完整静态类型检查，并在产出字节码前落实确定性安全边界：

- **Rust 语言能力**：完整值模型（`bool`、`char`、`i8`–`i64`、`u8`–`u64`、`isize`/`usize`、`f32`/`f64`、`Fixed`、`Fixed64`、`Color`、`ColorToken`、`String`/`&str`、`Cow<'static, [T]>`、元组、定长数组 `[T; N]`、切片 `&[T]`/`&mut [T]`、`BoundedVec<T, N>`、受 `VmLimits::heap_bytes` 约束的模块堆 `Vec<T>`、结构体、带载荷枚举、`Option`、`Result`）、泛型、Trait、固有与已描述 Trait 的 `impl` 块（如 `ModelCodec`）、参数与返回值 `impl Trait`、面向任意用户值类型的类型擦除泛型 `Signal<T>`、非逃逸闭包、零分配迭代器管道（`iter`、`iter_mut`、`enumerate`、`map`、`filter`、`zip`、`chain`、`flatten`、`Option` 遍历以及返回 `impl Iterator`）、`const` 项、`macro_rules!` 展开、`include_bytes!`、`format!` / `format_args!` / `t!` / `tr!`（含响应式 `Phrase::get()` 与 `locale()`）、自动剥离 `#[cfg(test)]` 以及多文件 `mod sub;` 模块图。
- **UI 与内置控件**：`#[compose(export)]`（含经由 `NativeApi` 暴露的已描述原生 `#[compose(export)]` 调用）、`const style! { ... }` 预设、覆盖全部内置控件的 `ui!` 树（`View`、`Row`、`Column`、`Scroll`、`Stack`、`Spacer`、`Text`、`Button`、`Image`、`Icon` 与 `mirui::ui::icons::ICON_*` 矢量图标、`ProgressBar`、`Slider`、`Switch`、`Checkbox`、`TextInput`、`TabBar`、`Canvas`、`MirrorOf`、`Divider`、`Spinner`、`SplitPane`、`Table`、`HelpBar`、`TreeGuides`、`CodeEditor`、带 `on CreateCell` + `ListItem` 的 `LazyList`、带 `on CreatePage` 的 `PageView` 与 `NavigationStack`）、直接在 `ui!` 中使用的模块局部 `#[component]` + `#[view]` 自定义控件、`id("...")`、`style:`、`class:`、`animate:`、`enter:`/`exit:`、`${ ... }` / `$ sig` 响应式绑定、`@width` / `@height` 响应式布局查询、带模式绑定的 `if` / `match`、`walk` 以及 `ui!(compose Name)` 插槽声明。
- **Model、自定义视图、系统、资源与事件**：`#[model(export)]`（含 `#[observe]`、`#[model(persistence(key = "..."))]` / `#[persist]`、`#[model(change = C, watch(...))]`、`#[effects]`、拥有型子模型、`ModelList<M>`、`ModelMap<K, M>`、`ModelSet<K>`、`TextDocument` 与泛型框架模型如 `NavigationPath<R>`）、`#[view(component = C, ...)]` 自定义视图（`paint!()`、`component!()`、`entity!()`、`res!()`、只读 `query!()`、模型/watch 订阅与接收 `&Style` / `&Component` / `&mut Component` 行的零分配辅助函数）、`#[system]`、`#[timer]`、`#[animate(component = ...)]`、`#[component]`、`#[install]`、暂存式 `commands.set::<prop::P>(entity, val)`、带参数命令链、借用型非 `Clone` 资源（`FontManager`、`PathStore`）、`mirx` 字体 API、`ModulePackage` 中的索引色（`I1`/`I2`/`I4`/`I8`）MIRX 图像、`#[event]` 处理器（具名函数、内联闭包、模块声明的 `#[event] struct` 通知、`LayoutNotification` 如 `on SizeChanged`，以及可消费的 `InputFallback` 事件如 `on Key` 与 `on TextCommitted`），以及基于 `NativeApi` 的宿主扩展。
- **编译期直接拒绝与边界**：`unsafe` 代码块/函数/Trait、裸指针、`extern` / FFI、`static` 项、`async` / `await`、`std::fs` / `std::net` / `std::process` / `std::env` / `std::thread`、`dyn Trait` 特征对象、在结构体中存放引用或返回局部引用、直接访问 `World`、跨动态模块组合调用以及未支持的过程宏。命中后立即报出带行列号与可操作 `help` 建议的诊断，绝不产出字节码。
- **原生一致的拼写与完整类型检查**：所有属性、事件、字段、方法、资源与宿主模型签名均对照已注册的 `ApiCatalog` 静态类型检查，与原生 `mirui-macros` 保持完全一致。
- **宿主模型**：与原生代码一样，模块没有声明的 `model!(Name)` 要用 `use` 引入。

### 附加组件 {#enchants}

在 UI 节点的方括号列表中挂载内置、模块局部或扩展注册的组件。原生和动态模块共用内置附加组件的 schema。

| 类别 | 内置附加组件 |
| --- | --- |
| 输入、焦点和状态 | `IgnoreHitTest`、`HitTarget`、`Focusable`、`FocusScope`、`InitialFocus`、`PointerFocus`、`UserState`、`TouchAction`、`Draggable`、`DropTarget`、`InteractionFeedback`、`Hidden`、`InputBlocked`、`Dirty` |
| 布局、滚动和导航 | `IgnoreSafeArea`、`SafeAreaPadding`、`ConcentricRadius`、`FollowContour`、`TabContent`、`ScrollConfig`、`ScrollOffset`、`Scrollbar`、`ListSelection`、`Popover`、`TreeNavigation` |
| 文本 | `Text`、`Placeholder`、`TextEditing` |
| 合成和特效 | `NodeOpacity`、`Outline`、`OffscreenRender`、`DropShadow`、`DropGlow`、`BackgroundBlur`、`FollowBounds`、`MirrorOf`、`TemporalMix` |
| 变换 | `TransformOrigin`、`WidgetTransform`、`WidgetTransform3D` |

`DropShadow`、`DropGlow`、`FollowBounds`、`MirrorOf`、`TemporalMix` 和 `TabContent` 的目标字段可用 `id("name")` 引用树中稍后声明的控件。运行时在树完成 ID 注册后解析目标。

### 原生 API 扩展 {#native-extensions}

使用与 `mirui` 自身相同的 `NativeApi` 契约，即可向动态模块暴露自定义值类型、函数、Trait、组件、控件、原生 `#[compose(export)]` 函数、事件、资源或命令：

1. 用 `#[mirui::native(...)]` 标注扩展项，并在 `mirui::native_manifest!` 中汇总：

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

2. 在启用 `mirui/std` 的宿主工具中导出扩展描述。`.mrapi` 保存类型和函数签名，函数实现留在扩展 crate 中。

```rust
fn main() -> std::io::Result<()> {
    std::fs::create_dir_all("dist")?;
    mirui::api::write_description_file::<MyExt>("dist/my_ext.mrapi")
}
```

3. 将下面的动态界面保存为 `panel.rs`。宿主执行 `boost(21)` 后，标签显示 `42`。

```rust
use mirui::prelude::*;
use my_ext::boost;

#[compose(export)]
pub fn panel() -> Entity {
    let value = boost(21u32);
    ui! { Text(format!("{}", value)) }
}
```

用 `mircc inspect` 查看扩展导出的接口，再用 `--extension` 让编译器识别 `my_ext::boost`。

```sh
mircc inspect dist/my_ext.mrapi
mircc --check panel.rs -e dist/my_ext.mrapi
mircc panel.rs -e dist/my_ext.mrapi -o dist/panel.mirx --no-bind
```

4. 在宿主中通过 `ModuleResourcesPlugin::new().with_native_api::<MyExt>()` 或 `VmRuntime::new().with_native_api::<MyExt>()?` 注册实现。模块记录了每个依赖的命名空间、版本、指纹和所用的调用编号。缺少实现或接口不匹配时，VM 会在执行前拒绝加载。

#### 对照扩展和固件中的调用 {#inspect-native-api}

直接检查 `.mrapi` 时，工具先核验文件和指纹，再列出声明与全部调用。若模块只使用扩展中的 `boost`，可以用同一份描述查看[固件配置](#native-profile)选中的那一项。

```sh
mircc link dist/panel.mirx --api my_ext=::my_ext::MyExt -o device.rs
mircc inspect device.rs -e dist/my_ext.mrapi
```

两个报告中的 `my_ext#5` 都指向这个示例的 `boost(x: u32) -> u32`。编号由当前声明的顺序决定。扩展发生变化后，应使用匹配的描述重新生成配置。

如果编译器和扩展在同一个 Rust 程序中，可直接使用 `Compiler::new().with_api(MyExt::description())`，也可以通过 `with_api_file("dist/my_ext.mrapi")?` 读取文件。Playground 的 Flight PID 示例采用前一种方式。编译器和编辑器补全读取 `SpriteStackApi::description()`，预览 VM 通过 `with_native_api::<SpriteStackApi>()` 注册实现。

### 模块局部 ECS {#module-ecs}

使用 `#[component]` 声明模块局部的单元组件、元组组件或具名字段组件。可在节点的方括号列表中初始化组件，也可通过 `commands!()` 插入组件。`query!(Entity, mut Counter)` 读取实体和组件行，`res!(DeltaTimeMs)` 读取内置资源，`entity!()` 在相应声明中绑定当前实体，`com!` 在 `#[compose]` 函数的 `let` 语句中读取组件。普通函数只接收值，不声明角色。插入、移除和销毁命令在回调成功后提交。

模块局部的 `#[component]` 可以用 [`#[component(requires(...))]`](composition.md#required-components) 声明其他局部组件或宿主描述的原生组件。`mircc` 为缺失的局部数据生成初始化代码。宿主负责补齐原生组件自身的依赖。例如脚本只挂载 `ScrollConfig` 时，设备自动提供位置，脚本无需额外导入 `ScrollOffset` 的构造或挂载函数。

只有能通过延迟插入触发的局部规则才需要写入模块的依赖表。每条直接依赖占 4 字节，同一目标共享初始化函数。初始化受 VM 调用深度和指令预算约束。回调失败而取消的命令、目标已失效的命令都不会构造默认值。

参数角色与原生声明一致：`#[system]` 接受 `model!`、`res!`、`query!` 和 `commands!`；`#[timer]` 接受 `model!`、`entity!` 和 `commands!`。`res!` 是参数角色，不能作表达式使用。系统和定时器没有普通值参数，状态放在模型里。

通过 `res!(Theme)` 读取当前调色板，用 `commands.set_theme(...)` 切换：参数可以是 `"light"` 这样的主题 id，或 `Theme::dark().with(token, color).with_info(ThemeInfo::new(id, name, description))` 构造的调色板。变更在本次派发结束后生效。与原生代码一致，调色板值按自己的 id 登记进 App 的 `ThemeCatalog`，同 id 的主题会被替换，因此之后 `commands.set_theme("<id>")` 能切回它，宿主应用读到同一个 id、名称和描述。没有 `with_info` 时调色板沿用基础 id，替换 `"dark"` 或 `"light"` 条目。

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
use mirui::api::NativeApi;

let cc = Compiler::new()
    .with_module_name("hud");
    // .with_api(MyExt::description()) // 或 .with_api_file("dist/my_ext.mrapi")?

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

可通过 Homebrew（`brew install W-Mai/cellar/mircc`）、Scoop（`scoop bucket add w-mai https://github.com/W-Mai/scoop-bucket && scoop install w-mai/mircc`）、npm（`npm i -g mircc` / `npm i -g @mirui-rs/mircc`）、PyPI（`pip install mircc` / `uvx mircc`）、Docker（`ghcr.io/w-mai/mircc`）、`cargo binstall mircc`、`cargo install mircc` 或 GitHub Release 附带的各平台安装器安装 `mircc`。编译与打包是默认入口（与 `gcc` / `rustc` 一致）：

```sh
# 编译为 .mirx 容器并生成强类型 .bind.rs 宿主绑定
mircc modules/hud.rs \
  --name hud \
  -o dist/hud.mirx \
  --bind src/generated/hud.bind.rs
  # -e dist/my_ext.mrapi

# 仅执行类型与安全子集校验，不写出产物（同时支持 .rs 与 mirvm.toml）
mircc --check modules/hud.rs # -e dist/my_ext.mrapi

# 格式化模块源码中的 `ui!` 块（CI 可加 `--check`，编辑器可用 `--stdin`）
mircc fmt --check modules/

# 本地实时预览 .rs 动态模块、mirvm.toml 项目、.mrvm 字节码或 .mirx 资产
mircc preview modules/hud.rs
mircc preview modules/hud.rs --size 240x320 --format rgb565 --snapshot hud.png

# 扫描模块文件或目录中的所有 `#[preview]` 入口
mircc preview --list modules/ --json

# 检视 ABI 指纹、推导权限掩码、可执行/指令/各段体积与导出符号
mircc inspect dist/hud.mirx

# 生成终端自动补全脚本（bash、zsh、fish、powershell、elvish）
mircc completions zsh
```

### 按模块裁剪固件中的原生调用 {#native-profile}

如果设备要运行的模块已经确定，把这些模块的编译产物一起交给 `mircc link`。
它会读取导入表，合并重复的调用，生成一份 Rust 表达式。
例如，一台控制器需要在仪表盘和设置页之间切换，可以这样生成配置。

```sh
mircc link dist/hud.mirx dist/settings.mirx -o firmware/src/device.rs
mircc inspect firmware/src/device.rs
```

`inspect` 直接读取生成的配置，不执行 Rust 代码。它会按命名空间统计保留的调用数量，
并列出原始编号、操作和名称。例如，搜索 `Canvas` 可以区分绘图方法和组件挂载。
编号与 Live 诊断中的 `命名空间#编号` 一致。

使用[原生扩展](#native-extensions)时，给检查命令加上 `--extension dist/my_ext.mrapi`。
缺少描述文件时，工具会保留扩展的原始编号并标明未解析。版本或指纹不匹配时，检查会报错。

在固件入口首次加载模块前装入配置。下面把两个模块都嵌进固件并注册各自的名称。

```rust
let profile = include!("device.rs");
app.add_plugin(
    mirvm::ModuleResourcesPlugin::from_profile(profile)
        .with_mirx("hud", include_bytes!("../../dist/hud.mirx").as_slice())
        .with_mirx("settings", include_bytes!("../../dist/settings.mirx").as_slice()),
);
```

使用 Live 时，直接调用 `live.attach_with_profile(&mut app, include!("device.rs"))`，
由 Live 安装插件。需要随时编写新脚本、使用已启用命名空间中全部调用的通用编辑器，
保留 `live.attach(&mut app)` 即可。

- `mircc` 支持混用 `.mirx` 和 `.mrvm`。使用[原生扩展](#native-extensions)时，
  添加 `--api my_ext=::my_ext::MyExt` 指定固件中的清单类型。语言内建函数由 VM 提供。
- 设备保留原始调用编号、访问检查和命名空间指纹。清单版本或指纹变化时，Rust 编译会报错。
  引入新调用或修改清单后，需要重新生成配置并构建固件。
- 新脚本用到的调用都在配置内就可以复用固件。遇到缺失调用，Live 会在替换当前预览前拒绝模块，
  并报告命名空间和原始编号。设备会分别检查传输大小、资源和运行时预算。

### 发送前检查目标设备 {#device-preflight}

在 Playground 或 Studio 中连接设备后，本地画布仍能预览完整界面。若目标固件缺少某个原生调用，编辑器会标出能定位的表达式，并在传输开始前拦下这个包。切换目标时会用已有编译结果重新检查。

编辑器记录当前预览实际提交的绘制请求，并与设备上报的绘制能力比对。同一份包里的两个预览可以得到不同的结果。比如两个预览都挂载了 `WidgetTransform3D`，只有实际提交投影绘制的预览会触发对应检查。设备明确不支持或未上报这项能力时，编辑器会暂停发送该模块或切换预览，并在设备面板列出原因。

局部重绘会补充本次预览的记录。重新编译或切换预览会从完整一帧重新收集。之后的交互可能触发新的绘制路径，设备在执行时检查每次绘制。

| 要回答的问题 | 查看什么 |
| --- | --- |
| 编译器认识扩展里的哪些类型和函数？ | `mircc inspect my_ext.mrapi` 查看扩展声明 |
| 构建固件时选了哪些调用？ | `mircc inspect device.rs` 查看[编译期选表](#native-profile) |
| 连上的这块板实际安装了哪些调用？ | Live 返回的 `DeviceManifest`，包括原始编号和可查询的组件 |

同一命名空间的两份选表可以有相同的版本和指纹。比如两块板都能显示按钮，其中一块却可能缺少设置边框的调用。应当用最终打包的 `.mirx` 检查大小、依赖、调用编号和组件查询。

自建 Rust 工具时，给 `mirui-live` 启用 `host` 和 `preflight`，并直接依赖 `mirvm`。下面的函数接收完整包，检查成功后可用 `module.raw_bytes()` 取得原始包并发送。

<<< @/../extensions/live/tests/live_host/loopback_mirror.rs#live-package-check{rust}

对已打开传输的 `HostClient`，每次握手后重新获取清单。

```rust
use mirui_live::manifest::DeviceManifest;
use std::time::Duration;

let timeout = Duration::from_secs(2);
let info = client.hello(timeout)?;
let snapshot = client.query_caps(timeout)?;
let device = DeviceManifest::decode(&snapshot).ok_or("Invalid device manifest")?;
let module = check_package(&device, info.max_module_bytes, mirx)?;
```

如果查询不受支持或超时，当前设备的原生调用能力尚未确认。丢弃上次连接的结果，暂停自动发送。设备加载时会检查可用堆、资源和权限。

编写编辑器时可启用 `Compiler::new().with_native_uses(true)`。用 `CompileOutput::native_uses` 的 `import` 匹配缺失调用的导入编号，同一次导入可以对应多处源码。行号和 Unicode 标量列号从 1 开始，结束位置不包含在范围内。没有可靠位置时，在模块级显示问题。位置记录只随编译结果返回，固件和模块包无需保存它。

## 使用 `ModulePackage` 同包封装资产 {#packaging}

`mirvm::ModulePackage` 与 `mircc` 解耦，可在 `#![no_std] + alloc` 环境中独立运行。它将通过校验的 `MRVM` 字节码与模块专属字体、RGBA 与索引色（`I1`/`I2`/`I4`/`I8`）MIRX 图像、动画帧序列、矢量路径/场景以及 `I18n` 多语言词表打包进单个 `.mirx` 文件，并自动维护 `BundleAssets` 索引表与容器块的对应关系：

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

### 使用 `mircc` 与 `icu` 声明式打包 {#mircc-pack}

在命令行工作流中，直接向 `mircc` 传入资产参数或 `mirvm.toml` 清单即可编译模块源码、合并 `.toml`/`.json` 国际化词表，并将预编码的 `.mirx` 资产以零解码、零重编码方式嫁接进模块容器：

```sh
# 直接打包预编码 .mirx 资产（零外部工具依赖）：
mircc src/hud.rs \
  --image gauge_bg=assets/gauge_bg.mirx \
  --frames anim=assets/anim.mirx \
  --vector bolt_icon=assets/bolt.mirx \
  --font hud_mono:14=assets/hud_mono.mirx \
  --i18n en=i18n/en.toml

# 使用声明式清单打包（在项目目录内也可直接执行 `mircc .`）：
mircc mirvm.toml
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

在 `App` 上安装 `ModuleResourcesPlugin`，即可直接通过 `App` 统一接入 `ResourceManager<Module>`、`VmRuntime`、静态/动态 `.mirx` 加载器、文件监听与热重载通知：

```rust,ignore
use mirui::prelude::*;
use mirvm::{MirvmAppExt, ModuleResourcesPlugin, mount};

app.add_plugin(
    ModuleResourcesPlugin::new()
        // 可选：在模块链接前注册宿主扩展 API
        // .with_native_api::<MyExt>()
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

1. 新 `.mirx` 字节流（`Module::from_mirx(impl Into<SharedBytes>)`，支持静态切片、`Vec<u8>` 或映射 `SharedBytes` 快照）在触及线上状态前完成容器解析、CRC32 与单遍字节码校验；实时源码编译路径同样由 `SourceModuleLoader` 与 `ModuleResourcesPlugin::with_max_source_bytes` 约束源码体积。
2. 校验或挂载失败时完整回滚：旧模块字节码、UI 子树、事件监听与活跃 Model 数据保持原样，不留半销毁残片。对于需要等待候选预览首帧成功呈现后才释放旧版本的设备宿主，可通过 `VmRuntime::activate_reload` 保留旧修订直至确认提交。
3. 校验通过后，按字段名与兼容类型原地迁移活跃 `#[model(export)]` 状态，在原兄弟槽位重绘 `mirvm::mount(...)` 子树，并无缝切换同包资产。在 USB/BLE/Web Live-Link（`mirui-live`）场景下，`LiveHost::with_module_storage` 可将大模块流式写入映射 Flash 槽，`LivePreview` 负责隔离管理预览生命周期。

### 执行预算与 Crate 特性裁剪 {#execution-budgets}

`VmLimits::mcu_standard()` 允许 12 层调用，共享值栈有 512 个槽（首次执行分配 4 KiB），每个模块的字符串和向量各限 8 KiB，预解码指令上限 `predecode_instructions` 为 2,048 条，模块内解码资产上限 `asset_bytes` 为 64 KiB。
`VmLimits::desktop()` 允许 16 层调用，共享值栈有 1,536 个槽（12 KiB），每个模块最多用 32 KiB 字符串和 16 KiB 向量，默认全量预解码（`u32::MAX`），`asset_bytes` 为 2 MiB。所有目标上的 VM 均默认采用这组值。两档的燃料、模型数量和条目代数限制相同。

`ram_bytes()` 只计算共享值栈和一个模块的两项预算，分别是 20 KiB 和 60 KiB。其他模块、代码、模型存储、热更期间的新旧数据、原生资源与传输缓冲还需另留空间。执行档位独立于校验器限制和上传大小限制。

面向 MCU 固件的 Crate 特性裁剪：

- **`mirvm`** 默认特性为 `["builtins", "mirx-api", "native-catalog"]`。若动态模块不调用 `mirx` 脚本接口，可用 `default-features = false, features = ["builtins"]` 裁剪 `mirx-api`（在 ESP32-C3 上可省约 228 KiB Flash，仍可正常加载 `.mirx` 包）；启用 `mirvm/audio`（以及 `mircc/audio`）可向动态模块开放 `mirui_audio`。
- **`mirui-live`**（`extensions/live`）默认特性为 `["device", "mirvm?/mirx-api"]`；资源紧张的 MCU 可传 `default-features = false, features = ["device"]` 按需关闭 `mirx-api`。

```rust
use mirvm::{VmLimits, VmRuntime};

let vm = VmRuntime::new().with_vm_limits(VmLimits::mcu_standard());
assert_eq!(vm.vm_limits().ram_bytes(), 20 * 1024);
```

## 安全模型与嵌入式保证 {#security-embedded}

`mirvm` 面向受限 MCU 与 OTA 动态下发场景，在校验期与运行期建立多层硬边界：

| 边界 | 工程保证 |
| --- | --- |
| **Schema 与原生 API 指纹** | 每个 `MRVM` 头部均携带 `mirui_schema::schema_abi_fingerprint()`，且每条原生 API 依赖均记录 `(namespace, version, fingerprint)`；宿主与模块表不一致时加载前即拒绝。 |
| **单遍 Verifier 与 CRC32** | 校验头部对齐、段区间不重叠不重复、操作数栈与局部变量深度、蓝图树深度与无环性，并拒绝伪造的 `Entity` 或句柄常量。 |
| **指令推导 `CapabilityMask`** | 权限掩码（`UI_TREE`、`MODELS`、`HOST_READ`、`HOST_WRITE`、`BUNDLE_ASSETS`、`ECS_SYSTEMS`）由真实指令流独立推导，并与 `VerifyLimits::allowed_capabilities` 核对，绝不轻信头部声明。 |
| **跨模块强隔离** | 每个模块运行于独立命名空间；越权读写其他模块 Model 槽位立即返回 `VmError::CrossModuleAccessDenied`。 |
| **确定性执行预算与 Trap 隔离** | `VmLimits` 约束单次回调燃料（`fuel_per_callback`）、调用深度（`max_call_depth`）、值栈槽数、`string_bytes`、`heap_bytes` 与 `model_slots`。越界下标、除零、`unwrap(None)` 与溢出的 `Fixed` 方法均以干净的 Trap 中止当前回调并丢弃暂存命令，绝不导致宿主 panic。 |
| **零拷贝与零稳态堆分配** | `&'static [u8]` 静态 `.mirx` 直接从 Flash 零拷贝借用；稳态响应式更新、有界 `capacity` 文本格式化、迭代器管道以及 `&Component`/`&Style` 视图辅助函数零堆分配。 |
| **每 `World` 独立隔离** | `VmRuntime` 全部状态归属各自 `App` 的 `World`，零全局可变运行时状态，支持多窗口与并发无头测试。 |

### 桌面端本地热重载完整示例 {#native-example}

可直接运行仓库内置的桌面热重载演示（支持实时修改 `.rs` 源码、文件监听与遥测仪表盘热切换）：

```sh
cargo run -p gallery --example mirvm_hot_reload_demo --release --features wgpu
```

### 性能与压力基准（9 维实测） {#vm-benchmarks}

`mircc/examples/vm_perf_bench.rs` 对编译器、单遍字节码校验器、零分配迭代器、动态列表/映射、响应式 UI 挂载、状态保留热重载与 Trap 恢复进行 9 维连续压测，并通过 `mirui-test-support` 精确核对稳态零堆分配不变量（实机 MCU 上的 Native vs `mirvm` 同源帧耗时对照见 [ESP32-S3](/zh/tuning/esp32/esp32-s3#profile-esp32-s3) 与 [ESP32-C3](/zh/tuning/esp32/esp32-c3#profile-esp32-c3) 基准中的 **存储墙与 VM** 标签页）：

<TuningBenchmark profile="mirvm-host" />

## 相关指南 {#related}

- [MIRX 媒体资产与编解码](/zh/mirx-media) — 容器结构、编解码方式与 `DecodeRequest` 内存契约。
- [响应式状态与样式](/zh/state-management) — `#[model]`、`#[observe]`、`${ ... }` 绑定与 `style!`。
- [组合、角色与自定义视图](/zh/composition) — `#[compose]`、`model!(...)` 角色与 `ui!` 树结构。
- [静态与托管资源池](/zh/resources) — `ModuleResourcesPlugin` 复用的 `ResourceManager<T>`、加载器与缓存预算。
