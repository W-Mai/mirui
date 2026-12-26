# 手势识别与事件回调 {#events-and-callbacks}

本文说明如何声明强类型事件载荷、绑定手势与控件回调，以及配置有界通知与延迟命令存储。控件自身的输入钩子与通知见[控件初始化、输入与通知](widget-events.md)；文档编辑与输入法见[文本编辑与输入法](text-editing.md)；选区快照与平台剪贴板读写见[跨平台剪贴板](clipboard.md)。

<MiruiSnippet recipe="events-playground" label="Tap, Double-Tap & Drag" file="recipes.rs" height="220px">

<template #exercise>

点击 `Tap or Double-Tap` 按钮体验单击 `on Tap` 与双击 `on Tap(2)` 回调，切换顶部的 `Bubble: Allow (false) / Stop (true)` 观察父容器 `Row` 是否收到冒泡点击，并左右拖动右侧滑块观察 `DragMove` 实时增量。

</template>

</MiruiSnippet>

<ArchFlow kind="event-routing" />

## 事件类型契约 (`Event` 与 `EventKey`) {#event-type-contracts}

| 路由类型 | 典型事件载荷 | 派发路径 | 返回值与冒泡控制契约 |
| --- | --- | --- | --- |
| **`EntityBubble`** | `Tap`、`LongPress`、`DragStart/Move/End`、`Pinch`、`Rotate` | 命中节点 → `Parent` 祖先链 → 根节点 | 返回 `false` / `BubbleControl::Allow` 继续冒泡；返回 `()` / `true` / `Stop` 消费并停止 |
| **`EntityNotification`** | `Slider::ValueChanged`、`Switch::Toggled`、`ClipboardFinished` | 直接送达发出通知的实体监听器（双缓冲 FIFO） | 固定返回 `()`（不可消费，扇出广播） |
| **`EntityRequest<R>`** | `SelectAll`、`InspectSelection`、`Copy/Cut/PasteSelection` | 在目标实体上同步调用唯一提供者 | 返回强类型 `R`（如 `Result<..., RequestError>`） |
| **`InputFallback`** | `Key`、`TextCommitted`、`Wheel`、`Rotary` | 焦点 / 滚动目标 → 祖先链 → `App::on_event` | 被焦点编辑器或滚动容器消费的输入不会落入全局快捷键 |
| **`AppNotification`** | `Started`、`Suspended`、`Resumed`、`MemoryWarning`、`Quit` | 生命周期钩子完成后直接送达 `App::on_event` | 固定返回 `()` |

### 选区请求与 `Event` 特征 {#selection-requests-and-event-traits}

选区请求使用 `ui::selection::SelectAll` 并返回 `Result<(), RequestError>`。`commands.selection().select_all(entity)` 在目标节点上调用单个提供者，不冒泡、不走 `App` 回退也不占用通知存储。`TextEditing` 默认注册提供者；自定义组件可在 `View` 的 `input` 元组中注册 `#[event]` 回调，或使用任意 `on SelectAll` 形式在具体节点上覆盖默认实现。若多个 `View` 提供者同时匹配且没有显式节点处理器消除歧义，请求会在调用前被拒绝。纯请求类绑定不会给节点增加指针反馈或命中目标。命令在回调参数借用结束后、下一条命令之前执行；不可用、冲突或递归请求会记录警告并跳过。

请求会保留解析出的提供者并在执行前后校验身份：替换提供者、其 `View` 组件或声明的 `WidgetSource` 组件都会令请求失效（普通字段改写不算替换挂载），虚拟化列表行重绑同样会令原请求失效。被拒绝的结果不会回滚回调体已经做出的修改。

`input::event::contract::Event` 声明载荷的路由、来源约束与选项。`EventKey<E>` 仅存放选项并保留载荷类型，不持有载荷、模型或回调；`Options = ()` 的键不占内存。

控件通知类型使用 `EntityNotification` 与 `WidgetSource<W>`：

```rust
use mirui::input::event::contract::{EntityNotification, Event, WidgetSource};

#[mirui::component]
struct Pad;

struct Hit {
    strength: u8,
}

impl Event for Hit {
    type Route = EntityNotification;
    type Source = WidgetSource<Pad>;
    type Options = ();
}
```

该来源能力仅接受挂载了 `Pad` 的节点，不允许挂到其他控件或 `App` 监听器上。`EntityBubble` 描述目标到祖先的冒泡手势，`InputFallback` 描述经焦点或滚动处理后落到 `App` 的回退输入，`AppNotification` 描述不可消费的应用通知；来源/路由组合在实现 `Event` 时由类型系统校验。

`EventResult<R>` 编码路由返回值策略：可消费路由接受 `()`、`bool` 或 `BubbleControl`，通知路由只接受 `()`。`EventOptions` 校验强类型参数并在存入事件键前返回显式错误；声明新载荷无需专用定义宏，也无需改动 `ui!` 宏事件目录。

内置控件通知载荷位于各控件模块中：`slider::{ValueChanged, DragStarted, DragEnded, DragCancelled}`、`switch::Toggled`、`checkbox::Toggled`、`progress_bar::ValueChanged`、`tabbar::SelectionChanged`、`text_editing::{Changed, SelectionChanged, Submitted}`、`code_editor::{Changed, CursorMoved}`、`list_selection::{ActiveChanged, SelectionChanged, Activated}`、`table::SortChanged`、`split_pane::RatioChanged`、`popover::Dismissed` 与 `tree_view::{TreeExpandRequested, TreeCollapseRequested}`（完整对照见[通知派发](widget-events.md#notification-delivery)），对应常量（如 `Slider::ValueChanged` 或 `CodeEditor::Changed`）即为强类型事件键。限定选择器不能跨控件混装通知，`Switch::Toggled` 依然强制要求 `WidgetSource<Switch>`。

常规 `prelude` 导出 `Tap`、`LongPress`、`DragStart`、`DragMove`、`DragEnd`、`DragCancel`、`Pinch`、`Rotate` 以及 `Event`、`EventKey`，字段与手势识别器数据（含原始命中目标）一一对应；`GestureSelectors` 为任意组件提供对应常量。默认 `Tap` 键匹配任意点击次数，显式计次仅匹配对应连击数（因此 `Tap::EVENT.configure((1,))` 与 `Tap::EVENT` 不同），超出 `1..=255` 返回 `TapCountError`；其余手势键无选项。

事件代码块、内联闭包、普通 Rust 载荷函数与具名 `#[event]` 回调工厂共用同一套安装器与预备执行器：代码块通过 `event` 读取载荷，单参数无标注闭包由选择器推断载荷类型，直接传入的函数接收 `&E` 并返回路由允许的结果；回调参数可使用 `event!(E)`、`entity!()`、`res!(...)`、`query!(...)` 与 `commands!()` 进行调用期注入，模型通过外层组合或具名工厂绑定：

```rust,ignore
Button(text: "DROP") on Tap { game.drop_ball(); }

View () on Tap(|input| { game.select_at(input.x, input.y); })

View () on DragMove(|input: event!(DragMove), node: entity!(), items: query!(mut Draggable)| {
    if let Some(mut item) = items.get(node) {
        item.move_by(input.dx, input.dy);
    }
})

View () on DragMove(moved::callback(game, step))

View () on Tap(handle_tap)
```

事件代码块把圆括号内所有参数视为选择器选项；不带代码块时最后一个参数是回调、前面参数为选项（如 `on Tap(2, callback)`）。节点子节点写在尾随 `on` 绑定之前：`View () { child_panel() } on Tap(callback)`。

`on Tap(n) { ... }` 在安装处理器时仅求值一次 `u32` 配置并走与 `Tap` 键相同的校验：非法次数记录警告并跳过该绑定，不中断界面构建也不压制其他合法处理器；无任何合法手势绑定的节点不会增加手势处理器或额外命中目标。派发时直接比对观测连击数与已存选项，不再重求 `n` 或重复打警告。

同一节点上的普通 `Tap` 与计次 `Tap(n)` 按声明顺序执行并在首个消费处理器处停止；普通 `Tap` 不是计次处理器的兜底分支。冒泡链上所有节点共享原始命中目标的连击计数（在任何内部或业务回调执行前冻结）：

```rust,ignore
View ()
    on Tap { game.record_tap(); false }
    on Tap(2) { game.record_double_tap(); }
```

第一个处理器在每次点击时执行并返回 `false`，允许双击时继续执行第二个处理器；若返回 `()` 或 `true` 则直接截断。

`Key` 携带键盘元数据：`physical: Option<PhysicalKey>` 独立于当前键盘布局标识物理键位（如美式键盘 W 键位的 `PhysicalKey::KeyW`）；`code` 携带逻辑编辑或硬件按键码（不可用时为 `KEY_UNKNOWN`）；无物理键位信息的来源设为 `physical: None`。`TextCommitted::text()` 借用完整 UTF-8 文本片段。两者均支持实体与 `App` 来源能力，`InputSelectors` 提供组件节点键，聚焦节点及其祖先优先于 `App` 回退。`Wheel` 携带坐标与增量，`Rotary` 携带设备 ID 与刻度增量（不伪造指针坐标），滚轮与旋钮回调源仅限 `App`。

SDL、WGPU 与 Web 将 `Ctrl/Command+A/C/X/V` 作为携带 `KEY_A`/`KEY_C`/`KEY_X`/`KEY_V` 的 `Key` 转发。物理按键不直接插入文本，字符由文本输入源单独提交。允许 `Key` 传播后，界面调用聚焦组件的选区或剪贴板能力；返回 `()` 或 `true` 会消费该按键并阻止默认行为。原生剪贴板菜单动作以 `InputEvent::ClipboardInput` 抵达并直接走聚焦组件剪贴板请求，不触发 `Key` 监听器。

SDL、WGPU 与 Web 无需文本框即可保留按键按下、抬起与长按重复元数据。在终端表面（`CrosstermSurface`）上，宿主支持时会自动协商 Kitty 键盘协议以保留修饰键、长按重复与抬起状态；可打印 ASCII 采用双轨投递——依次发出 `Key`（供快捷键、Vim/Helix 和弦与 `KeyboardState`）与零分配 `TextCommitted`（供文本编辑器）——而非 ASCII 输入法突发与多码点组合/Emoji 簇会原子合并为单条 `TextCommitted`，Bracketed Paste 也经由 `TextCommitted` 规范化交付。`Escape` 是普通 `Key`，不直接等同于关窗请求。`TextEditing` 聚焦时会消费文本键位按键而不重复插入字符，活跃原生输入法组合期间拼写键不会泄露给 `App` 回退；Web 编辑器字符 `Key` 不会取消 DOM 文本输入。字符输入源自文本提交或按键按下，不源自按键抬起；硬件按钮源独立于键盘物理键位。

`Started`、`Suspended`、`Resumed`、`MemoryWarning`、`HostInteraction` 与 `Quit` 是选项与返回值均为单元类型的 `App` 通知载荷，不实现平台输入投影：原始挂起/恢复/退出请求绝不能直接当作已完成的生命周期通知处理。

活跃的输入仿真会在控件与插件输入处理器之前屏蔽竞争性的真实指针、滚轮、旋钮、键盘与字符输入；挂起、恢复与退出生命周期请求仍保持可用。

## 布局尺寸变更事件 (`SizeChanged`) {#layout-size-events}

`SizeChanged` 在节点首次算出可用逻辑尺寸以及后续宽或高变化时触发。首次投递 `event.old` 为 `None`，`event.new` 为含 `width` 与 `height` 的 `LayoutSize`。位置平移、滚动偏移、输出缩放与视觉变换不触发尺寸事件；隐藏或未挂载节点不参与测量。

<MiruiSnippet recipe="state-at" label="Container Size & @width" file="recipes.rs" height="200px">

<template #exercise>

拖动预览画布右下角的尺寸调节手柄跨过 `320 px` 宽度阈值，观察容器几何变化如何实时驱动字号与子视图宽度更新。

</template>

</MiruiSnippet>

```rust,ignore
View(width: Dimension::percent(100), height: 360) on SizeChanged {
    model.set_stage_size(event.new.width, event.new.height);
}

View() on SizeChanged(|change: event!(SizeChanged)| {
    model.set_stage_size(change.new.width, change.new.height);
})

#[event]
fn resized(model: model!(PanelModel), change: event!(SizeChanged)) {
    model.set_stage_size(change.new.width, change.new.height);
}

View() on SizeChanged(resized::callback(model.clone()))
```

`SizeChanged`、`LayoutSize` 与 `LayoutSelectors` 均由 `prelude` 导出；强类型构建器使用 `on_event(SizeChanged::EVENT, callback)`。尺寸通知固定返回 `()`，不冒泡、不增加命中目标或交互反馈，仅由布局阶段产出，不可通过 `commands.emit` 发送，也不可安装在 `App` 上。

单轮布局的尺寸在写入 `ComputedRect` 后统一捕获，再按安装顺序经共享事件执行器投递回调。查询与资源参数沿用既有访问规则，命令在借用结束后应用，响应式变更直接参与同一帧的布局收敛。因此单个监听器在一帧内可能收到多次不同尺寸（它不是“最终布局”事件）。布局反馈循环次数有上限：未收敛时记录警告并保留待处理布局工作，渲染与命中测试继续使用上一次完成快照，回调已做的修改不会回滚。

尺寸观测存储按实际安装的监听器数量准备并在捕获与投递间复用，不占用业务通知载荷配额（但回调内发出的业务通知仍计入 `EventCapacity`）。Curve Text 使用尺寸事件同步 `CurveModel.stage_size` 以在暂停动画时缩放也能刷新曲线文字范围；跨节点几何引用请优先使用 `@` 响应式属性，需要将几何写入业务 `Model` 时再使用 `SizeChanged`。

## 应用级回调与事件容量预算 (`EventCapacity`) {#app-callbacks-and-event-capacity}

`App::on_event(E::EVENT, callback)` 为应用生命周期通知或输入回退安装具名回调。回调工厂自动推导安装上下文，作者无需书写内部上下文类型或直接操作 `World`：

```rust
use mirui::prelude::*;

#[model]
struct Shortcuts {
    enabled: bool,
}

#[model]
impl Shortcuts {
    fn toggle(&mut self) {
        self.enabled = !self.enabled;
    }
}

#[event]
fn handle_key(input: event!(Key), shortcuts: model!(Shortcuts)) -> bool {
    if input.pressed && input.code == mirui::input::event::input::KEY_RETURN {
        shortcuts.toggle();
        true
    } else {
        false
    }
}

let mut app = App::headless(320, 240);
let shortcuts = app.add_model(Shortcuts { enabled: false }).finish();
app.on_event(Key::EVENT, handle_key::callback(shortcuts));
```

聚焦键盘处理器与默认文本编辑优先于 `App` 按键/字符回退；滚轮与旋钮事件优先尝试滚动路由；已被消费的输入不会再落入第二条路由。`App` 回退在没有 UI 根节点时同样可用。插件消费可阻断用户输入，但不会阻断生命周期请求流向其他插件或绕过取消逻辑。

### 键盘焦点与作用域快捷键 (`KeyboardFocusPlugin`、`KeymapPlugin`、`HelpBar`) {#keyboard-focus-and-keymaps}

两个内置插件直接挂载在 App 的 `InputFallback` `Key` 通道上（而非原始 `Plugin::on_event`），确保聚焦控件（带 `TabKey::Insert` 的 `TextInput`、`CodeEditor`、`Slider`、`ListSelection` 或启用 `keyboard: true` 的 `Scroll`）始终优先处理按键：

- **`KeyboardFocusPlugin`**：在 `[Focusable]` 控件间提供 `Tab` / `Shift+Tab` 焦点循环（遵循 `FocusScope` 陷阱与 `InitialFocus`）、由 `.with_arrows(mode)` 控制的二维方向键空间导航——**`ArrowFocus::Fallback`**（默认，未被消费的无修饰方向键移动焦点）、**`ArrowFocus::AltOnly`**（仅 `Alt+方向键` 移动焦点）或 **`ArrowFocus::Off`**（方向键不移动焦点）——以及可选的 `.with_escape_blur(true)`（先让可关闭的 `Popover` 处理 `Escape`，再清除焦点）。
- **`KeymapPlugin` 与 `HelpBar`**：在热路径零堆分配地识别作用域 1–3 键和弦（`KeyStroke::{key, char, ctrl, alt, shift, meta, with_modifiers}`、`KeyChord::{single, pair, triple}`、`KeyBinding::{global, scoped}`、`.bind(...)`、`.with_scope(...)`、`.with_timeout_ms(...)`）。实时状态存放在 `KeymapState` 资源中，运行期可通过 `res!(mut KeymapState)` 调用 `state.set_scope("editor")` 切换作用域；支持前缀遮蔽超时与 `Escape` 取消，匹配完成时发出 `KeymapTriggered { action, scope }`（`AppNotification`，通过 `App::on_event(KeymapTriggered::EVENT, ...)` 监听），并自动与底栏 `HelpBar`（支持静态 `HelpHint` 补充）实时联动，在和弦输入中途动态收窄候选提示。若多键和弦与单键全局快捷键共享前缀，请先注册 `KeymapPlugin`，再注册单键回调与 `KeyboardFocusPlugin`。

```rust,ignore
use mirui::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin,
    KeymapTriggered,
};
use mirui::input::event::input::PhysicalKey;
use mirui::prelude::*;

app.add_plugin(
    KeymapPlugin::new()
        .bind(KeyBinding::global(
            KeyChord::pair(
                KeyStroke::key(PhysicalKey::KeyG),
                KeyStroke::key(PhysicalKey::KeyG),
            ),
            "nav.top",
            "Top",
        ))
        .bind(KeyBinding::scoped(
            "editor",
            KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyS)),
            "file.save",
            "Save",
        )),
);
app.add_plugin(
    KeyboardFocusPlugin::new()
        .with_arrows(ArrowFocus::Fallback)
        .with_escape_blur(true),
);
app.on_event(KeymapTriggered::EVENT, handle_action::callback(state));
```

关于交互式滚动条、固定表头与分栏手柄使用的子节点后置绘制阶段（`PaintPhase::AfterChildren`），请参阅[自定义视图](composition.md#custom-views)。

Gallery 中的 Atlas Restoration、Echo Walker、Pocket Post、Twin Beacons 与 Folding Ark 均使用 `#[event]`、`event!(Key)` 与 `model!` 绑定键盘操作，并通过 `PhysicalKey` 按美式键盘物理位置识别 WASD（不受当前输入法布局影响）；仅响应按下与重复按下，忽略抬起与 Ctrl/Command/Alt 组合及提交/粘贴文本，聚焦编辑器消费的输入也不会触发游戏操作。Web 端聚焦画布将非组合字符键（含空格）作为 `TextCommitted` 投递，聚焦文本编辑器则改走 DOM 输入避免重复提交。WGPU 在无活跃原生编辑会话时把平台键盘文本投递给 `App` 回调；编辑器失焦后迟到的 IME 提交仍绑定原会话，不会误触 `App` 快捷键。

`Started` 紧随启动钩子发出一次（含直接由 `tick` 驱动的应用）。挂起与恢复仅在状态真正切换且插件钩子完成后通知，挂起与退出会自动取消活跃指针、滚动与手势状态。内存警告与宿主交互在各自钩子后通知；退出钩子与通知即使再次调用 `tick` 也只执行一次，并排入与既有控件通知相同的 FIFO 队列。

`App` 自动提供有界事件预设，常见控件通知与简短延迟回调无需手工配置：每块缓冲预留 8 条业务通知、每个延迟回调预留 5 条命令、单次外层刷新最多投递 16 条通知；通知载荷缓冲按 8 个 `ClipboardFinished`（含焦点通知空间）定尺寸与对齐；命令载荷预算按 1 次主题切换、1 次变换更新、`TextEditing`/`TextInput` 插入与 1 次文本输入请求推算（具体大小与对齐随目标平台组件布局确定）。

自动预设仅在安装确实需要时才准备存储：仅用直接输入与模型回调而不带 `commands!()` 的应用不分配业务通知存储或命令队列；带 `commands!()` 的延迟回调会顺带准备通知存储。通知缓冲由 `App` 共享，每个延迟回调拥有各自独立的可复用命令队列（命令配额按单次回调调用计，而非整帧累加）。

`EventCapacity::default()` 选用上述预设，`EventCapacity::new()` 从空白声明开始。若应用需要更大载荷、更长通知链或批量命令，构造应用时用 `AppConfig::event_capacity` 指定容量。prelude 已导出这两个类型。

```rust,ignore
let events = EventCapacity::new()
    .notifications::<PadHit>(MAX_PENDING_HITS)
    .commands(CommandCapacity::new().emit::<PadHit>(MAX_HITS_PER_CALLBACK))
    .flush_limit(MAX_DELIVERIES);
let mut app = App::builder(surface)
    .config(AppConfig::default().event_capacity(events))
    .try_build()?;
```

显式通知数量描述的是所有待决载荷的合计存储空间而非按类型拆分的独立配额；非零通知声明必须同时指定显式 `flush_limit`，未声明的通知或命令存储不会继承预设，显式声明 `0` 表示不为该操作提供存储。

容量在构造后保持不变。若声明无效，`try_build()` 返回 `AppConfigError::Event`，`build()` 会 panic。超出已设容量的回调绑定会被跳过并记录警告。派发期绝不扩容已备缓冲；运行期提交与刷新错误在内部保留结构化错误并由 `App` 记录日志，已完成的数据修改不回滚、失败工作不自动重试，中断的通知刷新会丢弃剩余通知与回调写入。

`App` 通知监听器会独立于业务存储额外预留 1 条记录及按最大已注册 `App` 事件定尺寸的载荷槽位，业务通知不能借用该槽位。监听器与路由暂存区按实际安装数量在结构边界准备好，稳定派发零增长。

## 通知载荷双缓冲存储 {#notification-payload-storage}

通知服务及其内部句柄对外部私有，运行期准备会原地预留既有服务而不替换，普通资源命令无法移除或替换该服务。在活跃刷新期间调用容量准备返回 `Busy`，常规发送则继续写入独立写缓冲。

内部通知存储以两块显式预留缓冲承载载荷：回调稳定读取其中一块只读窗口时，新发出的通知追加至另一块写缓冲，并在当前批次剩余记录全部执行完后按 FIFO 顺序排空，既保证严格先进先出又杜绝递归投递。记录数、载荷字节数与对齐均为逻辑硬上限（分配器多余容量不会放宽上限）；限额内写入零分配，超限写入原样退回载荷，中断或达到反馈上限的刷新会销毁待决值并恢复缓冲复用。通知引用仅限只读且不可逃逸调用。

排空回调返回 `Result`，存储错误与监听器错误保持区分且原样返回监听器错误；失败会丢弃未读与新发通知并保留缓冲可复用，已执行的模型与资源变更不回滚。

## 回调参数校验与延迟命令执行 {#prepared-callback-execution}

`CommandCapacity` 从 `mirui::ecs` 与 `mirui::prelude` 导出，支持无分配 `const` 声明，通过强类型操作计数描述延迟存储而不暴露底层字节与对齐细节（`insert`、`remove`、`despawn`、`insert_resource`、`remove_resource` 以及包含载荷的 `set`、`set_theme`、`emit`、`text_input`）：

```rust
use mirui::prelude::*;

#[component]
struct Marker;

const COMMANDS: CommandCapacity = CommandCapacity::new()
    .insert::<Marker>(1)
    .despawn(2);
```

`commands.despawn(entity)` 在回调借用释放后移除目标实体及其 `Parent`/`Children` 子树，解除父节点关联、清理节点级 ID 与响应式绑定并标脏腾出区域。无子节点实体单独移除，普通实体引用与共享模型不扩大删除范围，已注册 View 系统保持安装。尝试删除当前 `App` 根节点或其祖先会记录警告并跳过；对过期实体重复删除不会误删复用槽位的新实体。

各操作计数预留的是组合容量而非按类型限额：声明的组合在任意记录顺序、混合对齐与空操作下均可容纳，但记录更大组合仍可能触发记录数、字节或对齐上限；算术溢出在准备阶段即报错返回。

具名事件工厂从同一套有序参数计划推导安装输入、调用参数、访问元数据与函数体实参，相对路径保持在原声明模块作用域。内部强类型回调复用系统参数提取与访问校验器：组件/资源别名冲突及外部、混用或已退役的声明式模型绑定会在安装期被拦截并记录日志。事件工厂支持与组合相同的共享绑定值（`Option<Model>` 递归贡献归属校验，`None` 不贡献；`Signal`、`Computed` 与音频句柄保持各自访问规则）。普通手动构造的 Rust 捕获值保留值语义，框架不扫描也不拒绝其内部容器，但运行期仍执行注册归属与生命周期守卫且失败不回滚已做修改。

调用前校验 `App` 身份与实体代数，实体上下文注入 `Entity`，`App` 上下文无实体；载荷为只读借用，资源与查询行不可逃逸函数体，预留容量内执行零回调分配。

延迟回调通过安装期定容的命令门面记录命令，所有参数借用结束后再按源码顺序提交。记录超限丢弃当批并返回错误（不回滚已修改的模型/资源），panic 展开会释放待决载荷并恢复存储复用；重入占用中的命令缓冲返回错误，普通回调无命令缓冲。提交期失败以 `CommandError::Commit` 区分，遇首个错误即停、丢弃未执行载荷并保留已提交操作。

内置系统暴露 `name::system()` 描述符，`SystemScheduler::run_all` 返回 `Result<(), SystemRunError>`，标出失败系统与 `CommandError`、中止当批剩余系统并保留已完成更新（已装时钟时失败调用计入耗时，未执行调用不计入），`App` 记录日志后仍完成渲染与本帧。定时器回调在函数体结束后消费本次触发：命令提交失败仍会推进周期调度、扣减重复次数并移除已完成的一次性/截止定时器，随后通过 `run_all` 返回错误且不回滚或自动重试，命令存储仍可复用。

## 监听器选择与路由快照 {#listener-selection-and-notification-delivery}

内部监听器池为实体与 `App` 目标安装预备回调，控件通知安装时校验源组件与实体代数，跨 `App` 模型句柄在安装或派发前即被拒绝。强类型控件上下文在编译期约束通知源类型，泛型节点上下文则在挂载完成后校验组件存在性（事件限定符本身不证明组件已存在）；`App` 专用源无法获取节点上下文。

监听器条目与快照步数有各自独立上限。匹配按安装顺序生成快照而不借用 `World` 或条目列表；中途增删监听器不影响当前快照，每步执行前均复核实体代数。安装与新路由选择前会先回收已退役实体代数的监听器（保留存储与活体顺序），捕获值在借用外析构；仅移除源组件不算实体退役。通知排空复用同一池与执行器，零拷贝借用载荷，成功、出错与展开均清理暂存，重入返回错误。

手势选择在执行任何函数体前冻结完整 `Parent` 链：每个节点先收集按注册序排列的内部 `View` 钩子，再收集按安装序排列的业务监听器。途中修改父子关系、过滤组件或监听器不改写当前快照；隐藏或禁用节点及其祖先在选路前即被屏蔽（业务通知不受输入可用性限制，仍可送达存活的隐藏/禁用控件）。父链成环或步数容量不足在执行前即报错。

键盘选择在执行前冻结聚焦节点、祖先链与默认编辑钩子：每个节点先跑业务监听器，再跑默认编辑器，最后落到 `App` 回退；默认编辑器接受输入即停止路由（即使内容或光标未变）。隐藏、禁用、缺失或代数过期的焦点跳过实体输入但仍允许 `App` 回退。按键与字符共享此路由（滚轮与旋钮不可用）。

内部滚动处理器将滚轮/旋钮“已接受”与偏移量是否变化分开汇报：匹配轴上的滚轮弹簧即使顶到边界仍算已接受；旋钮输入要求存活且带 `ScrollOffset` 的保留目标。监听器池先运行滚动路由，仅在未被接受时选择 `App` 回退监听器。内部钩子与业务监听器共享预备步数存储与清理守卫。

## 延迟发送自定义控件通知 (`commands.emit`) {#deferred-widget-notification-submission}

`commands.emit` 仅在命令提交时刻目标实体存在对应精确载荷类型的监听器时才将通知入队，无人监听时直接丢弃且不消耗业务通知容量或保留历史；`commands.emit_always` 无论是否有监听器都执行实体、源与存储校验。两者共用 `CommandCapacity::emit` 预留延迟命令存储；程序化属性更新不会触发用户通知，容量不足从不隐式扩容且不回滚已完成状态变更（详见[控件初始化、输入与通知](widget-events.md)）。

记录 `emit(entity, payload)` 时不读 `World` 也不借用通知存储，且载荷必须声明实体通知路由（输入与 `App` 生命周期载荷不可借此发送）。回调借用结束后，提交阶段校验实体代数、源组件与存储属主，并将载荷零拷贝移入待决通知区；同批较早的源组件移除对后续提交可见。`App` 在输入、系统、渲染钩子与生命周期边界按 FIFO 排空待决队列。

## 已识别的手势批次与状态机 {#recognized-gesture-batches}

`App` 输入、`SimulatedInput` 与 `SimTimeline` 均携当前时钟时间派发已识别手势。点击焦点更新早于内部与业务处理器，隐藏目标不改变焦点；仿真识别输入与连击计次复用同一 tick 时间戳，确保连续点击保持正确重数。

`App` 输入与两类仿真共享保留的手势批次交接：`GestureSystem` 维护独立的写缓冲与读缓冲，派发时交换两者并在不借用 `World` 资源、不收集临时 `Vec` 的前提下排空读批次；回调期间新入队的事件留在写缓冲中。递归排空同一读缓冲返回 `Busy`；派发错误与展开清空未读事件同时保留容量与新写事件；移除或替换 `GestureSystem` 不影响已选批次。

每条完整手势路由会在释放监听器快照后再刷新控件通知，随后才运行批次中的下一条手势，避免单次平台轮询突发把所有控件通知堆爆同一业务缓冲；内层通知仍保持 FIFO 与显式反馈上限。该交接派发期零分配，不额外设定输入突发限额。

## 具名事件回调声明 (`#[event]`) {#named-event-callback-declarations}

`#[event]` 生成带有 `callback(...)` 工厂函数的同名模块：工厂按声明顺序接收已注册模型实例与普通 `Copy + 'static` 值；资源、查询、事件载荷、当前实体与延迟命令属于调用期参数，不传给工厂。使用 `self::` 或 `super::` 的类型与常量参数在生成工厂中保留原模块作用域。

```rust,ignore
#[event]
fn moved(
    game: model!(Game),
    step: u16,
    input: event!(DragMove),
    node: entity!(),
    positions: query!(mut Position),
) -> bool {
    let Some(mut position) = positions.get(node) else {
        return false;
    };
    game.move_to(&mut position, input.x, input.y, step);
    true
}
```

`moved::callback(game, step)` 无需暴露 `World` 或生成句柄类型即可描述回调。`event!(E)` 借用具体载荷，省略时由绑定处推断事件类型；`entity!()` 排除仅限 `App` 的绑定。通知回调返回 `()`，可消费路由另接受 `bool` 或 `BubbleControl`；具名工厂与内联 `on` 回调共享系统资源/查询降级与预备执行器。
