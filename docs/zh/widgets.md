# 内置控件总览 {#widgets}

用 `ui!`、`UiScope::spawn` 或 `UiScope::attach` 构造界面时，框架会自动安装用到的内置 View。App 初始化时只安装 Children 和 Style。即使组件首次出现在动态分支中，同一份声明也只会自动注册一次，后续实例共享这份注册。

自定义 View 或替换默认系统列表时，先调用 `app.with_widget(custom::view())`，再构造第一个实例。每次显式注册都会添加一份描述和对应系统。在已有组件上叠加额外的 View，也可以用 `cx.spawn(custom::bind(value))` 在构造时请求该声明。注册对整个 App 中所有匹配的实体生效。通过底层 `World::insert` 写入数据时需要显式注册所用的 View。

对于泛型路由，[`ui!` 的导航语法](./navigation.md) 会按路由类型安装 View。直接把 `PageView<Route>` 或 `NavigationStack<Route>` 数据传给 `cx.spawn` 时，需先分别调用 `app.with_widget(page_view::view::<Route>())` 或 `app.with_widget(navigation::view::<Route>())`。这两个模块都位于 `mirui::ui::widgets` 下。

## 构造和默认样式 {#construction}

创建节点的组件可以声明一个通用预设。通过泛型函数把值转交给 `cx.spawn` 时，同一份声明也会生效。

```rust
#[mirui::component(default_style = StylePreset::EXPAND)]
#[derive(Default)]
struct Meter {
    #[property]
    pub level: i32,
}

// 在组合函数中
let meter = cx.spawn(Meter { level: 7 });
let panel = ui! { View(height: 24) [Meter { level: 7 }] };
```

这里的 `meter` 会占满剩余空间。`panel` 的高度保持 24，附加数据和 `#[component(requires(...))]` 补齐的依赖都会沿用宿主的布局规则。一个元组最多提供一个 Builder。没有 Builder 时，直接传入的数据中至多有一种可以声明默认样式。

每个字段按直接属性、内联样式、样式类、构造默认值的顺序取值。显式的零也算一次声明。多个预设可以组成元组交给一次 `.style(...)`。传入完整的 `Style` 会声明全部普通样式字段，包含值恰好等于默认值的字段。撤掉样式类后，各字段恢复为下一层有效的值。

**布局构造**

在普通 Rust 代码里，`mirui::ui::widgets` 下的 `View`、`Row`、`Column`、`Stack`、`Scroll` 和 `Spacer` 都提供 `build()`。占位用的 `Spacer` 沿父容器主轴分配剩余空间，无须子节点或专属组件。`Scroll` 保留元组中显式给出的 `ScrollConfig` 和 `ScrollOffset`，不受排列顺序影响。

```rust
use mirui::ui::widgets::{Row, Spacer, View};

cx.children(Row::build(), |cx| {
    cx.spawn(View::build().style(style!(width: 32)));
    cx.spawn(Spacer::build());
    cx.spawn(View::build().style(style!(width: 24)));
});
```

所有内置控件默认使用 `ColorToken` 语义配色，支持在 `ui!` 中直接绑定 `${ ... }` 响应式属性，并无缝嵌套于 Flexbox 布局容器内。

<MiruiSnippet recipe="controls-gallery" label="Button、Switch、Checkbox、Slider 与 ProgressBar" file="recipes.rs" height="230px">

<template #exercise>

切换 `Switch` 与 `Checkbox`、拖动 `Slider` 并点击 `Button`，观察内置交互控件如何发出强类型事件（`Toggled`、`ValueChanged`、`Tap`）并实时驱动 `ProgressBar` 与 `Text`。

</template>

</MiruiSnippet>

<ArchFlow kind="widget-catalog" />

## 布局容器 {#layout-containers}

| 控件 | 默认布局行为 | 常见用途 |
| --- | --- | --- |
| **`View`** | `FlexDirection::Row` | 通用容器、卡片背景或自定义 `#[view]` 宿主。 |
| **`Column`** | `FlexDirection::Column` | 纵向列表、表单与页面主体，支持 `gap`、`padding`、`justify`、`align`。 |
| **`Row`** | `FlexDirection::Row` | 工具栏、水平操作条与状态栏。 |
| **`Stack`** | `FlexDirection::Stack`，子节点按声明顺序层叠 | 角标、叠层卡片、`DropShadow` + 前景面板与悬浮 HUD 覆盖层。 |
| **`Grid`** | 按需链接的多列网格（`columns: Track::...`、`row_gap`、`column_gap`、`col_span`） | 自适应卡片网格（`Track::auto_fit(240)`）、固定等分列（`Track::count(3)`）与 `Track::px` / `percent` / `fr` / `auto` 混合轨道，16 列以内栈上求解零稳态分配。 |
| **`Spacer`** | `grow: 1`、`min_width: 0`、`min_height: 0` | 在 `Row` 或 `Column` 中撑开相邻控件间距。没有命中目标时点击自然穿透。可显式添加 `HitTarget`。 |
| **`Scroll`** | `FlexDirection::Column`、`grow: 1`、`min_width: 0`、`min_height: 0`、`clip_children: true`、`ScrollOffset` + `ScrollConfig { elastic: false }` | 带惯性的可滚视口（详见 [滚动容器与惯性控制](scrolling.md)）。 |

注：`App::spawn_root()` 默认采用 `FlexDirection::Stack` + `AlignItems::Stretch`，便于顶层页面与弹窗层共用完整视口；若需根节点直接纵排子控件，可调用 `app.spawn_root().direction(FlexDirection::Column).id()`。

## 展示类控件 {#display-widgets}

| 控件 | 常用属性 / 组件 | 说明 |
| --- | --- | --- |
| **`Text`** | `text`、`capacity`、`spans`、`font_size`、`text_color`、`text_align`、`overflow`、`max_lines`、`paragraph` | 双向段落整形、行内富样式 `TextSpan`、省略号截断、CJK 字体回退以及 `TextPath` 曲线排字（详见 [字体栈与曲线排字](typography.md)）。 |
| **`Icon`** | `path`、`frame` / `size`、`color`、`viewbox`、`scale` | 绘制期直接通过变换矩阵缩放编译期 `path!` 图标，零逐帧分配（详见 [矢量绘制、渐变着色与图标](vector-drawing.md)）。 |
| **`Image`** | `ImageSource`（纹理标识、矢量 `Path` 或 `Handle<Texture>`）、`composite`、`radius` | 纹理拉伸到控件矩形，支持圆角裁剪及终端 Kitty Graphics / Sixel 图像协议直通（详见 [MIRX 媒体资产与编解码](mirx-media.md)）。 |
| **`ProgressBar`** | `value: Fixed`（`0..=1`）、`border_radius`、`frame`、主题配色 | 线性进度指示条，支持绑定状态或补间动画驱动。 |
| **`Divider`** | `orientation`、`label`、`color`、`thickness` | 水平或垂直分割线，支持居中标签；在终端网格中自动与相邻边框融合为 `├┤┬┴┼` 连接符。 |
| **`Spinner`** | `active`、`color`、`track_color`、`thickness`、`frames`、`interval_ms` | 由 `MonoClock` 驱动的活动指示器：像素后端绘制旋转弧线，终端网格渲染盲文/ASCII 帧动画。 |
| **`HelpBar`** | `hints`、`max_items`、`separator`、`key_color`、`label_color` | 紧凑快捷键提示条，自动读取 `KeymapPlugin` 当前作用域及多键和弦前缀下的生效绑定，并可追加静态 `HelpHint`。 |
| **`Canvas`** | `clear`、`view_box`、`fit`、`fill_rect`、`fill_rounded_rect`、`stroke_rect`、`fill_circle`、`stroke_circle`、`line`、`arc` | 保留式 `#![no_std]` 2D 绘图画布，支持等比 `view_box` 缩放、自动裁剪到控件边界并遵循 `WidgetTransform`；通过 `clear()` 复用内部操作缓冲实现稳态零分配，原生 Rust、TUI 子像素渲染与 `mirvm` 动态模块使用同一套 API。 |

```rust,ignore
use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::Canvas;

#[component]
struct RadarStage;

#[system(order = Animation)]
fn paint_radar(rows: query!(mut Canvas, optional ComputedRect; with RadarStage;)) {
    for (mut canvas, rect) in rows {
        let (w, h) = rect.map_or((Fixed::from_int(200), Fixed::from_int(120)), |r| {
            (r.0.w, r.0.h)
        });
        let cx = w / Fixed::from_int(2);
        let cy = h / Fixed::from_int(2);
        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, ColorToken::SurfaceVariant);
        canvas.stroke_circle(cx, cy, 28, 2, ColorToken::Primary);
        canvas.arc(cx, cy, 28, 0, 120, 3, ColorToken::Secondary);
    }
}
```

## 交互类控件 {#interactive-controls}

| 控件 | 核心事件 | 常用属性 |
| --- | --- | --- |
| **`Button`** | `on Tap` | 文本或子节点内容、`normal_color`、`pressed_color`、`text_color`、`ButtonSize`、`StylePreset<Button>`。 |
| **`Switch`** | `on Toggled`（`event.now`） | 带滑动动画的二态拨动开关，接受 `on: bool`。 |
| **`Checkbox`** | `on Toggled`（`event.now`） | 方形复选框，接受 `checked: bool`。 |
| **`Slider`** | `on ValueChanged`（`event.new`） | 连续 `Fixed` 区间（`min`、`max`、`value`），同时响应指针拖拽、旋钮与方向键步进。 |
| **`NumberInput`** | `on NumberChanged`（`event.new`、`event.old`） | 支持水平拖曳微调（`HoverCursor` 东西向光标）、方向键步进与点击直接输入的数值框，支持响应式 `value` / `min` / `max` / `step` / `precision` / `unit`。 |
| **`Select`** | `on SelectChanged`（`event.index`） | 锚定下拉选择器（静态 `SelectOption` 切片、键盘导航、滚动视窗、视口边缘自动翻转、`FontToken::FALLBACK` 中文回退、响应式 `selected` / `open` / `placeholder`）。 |
| **`ColorPicker`** | `on ColorChanged`（`event.color`、`event.hsva`） | 支持 `Inline` 内联与 `Popover` 色块弹层两种模式的 HSVA 取色器，内置明度/饱和度面板、色相/透明度滑条与 `#RRGGBB`/`#RRGGBBAA` 十六进制输入，支持响应式 `color` / `hsva` / `mode` / `open`。 |
| **`Disclosure`** | `on DisclosureToggled`（`event.open`） | 面向检查器分组的可折叠标题与内容区，支持响应式 `title` / `open` 绑定。 |
| **`TextInput`** | `TextEditing`、`on Key`、剪贴板请求 | 由 `TextDocument` 与 `Placeholder` 驱动的单行或自动增高多行输入框（`lines`、`max_rows` / `.with_auto_grow`、解耦的 `focus_border_color` / `selection_color` / `preedit_underline_color`、`TabKey`、`TabSize`、`TextInputCaret`，开启历史后内置 Primary 撤销/重做，详见 [文本编辑与输入法](text-editing.md)）。 |
| **`CodeEditor`** | `CodeEditor::Changed`、`CodeEditor::CursorMoved`、`on Key`、剪贴板请求 | 跨后端虚拟化代码编辑器，内置 `IndexedTextBuffer`、软换行（`CodeWrap`）、8 种内置 `SyntaxLanguage` 词法器与 `SyntaxHighlighter`、`CodeDiagnostic` 波浪线、`GutterConfig`/`GutterMark`、多光标 `SelectionSet`、`SearchQuery` 与 `CodeEditorCommand`（详见 [内置代码编辑器](text-editing.md#code-editor)）。 |

```rust,ignore
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Checkbox, ProgressBar, Slider, Switch};

ui! {
    Column (padding: 14, gap: 10) {
        Row (gap: 10, align: AlignItems::Center) {
            Switch (on: ${ state.enabled() }) on Toggled { state.set_enabled(event.now); }
            Checkbox (checked: ${ state.agree() }) on Toggled { state.set_agree(event.now); }
        }
        Slider (
            frame: (Dimension::FULL, 24),
            min: Fixed::ZERO,
            max: Fixed::from_int(100),
            value: ${ state.level() }
        ) on ValueChanged {
            state.set_level(event.new);
        }
        ProgressBar (frame: (Dimension::FULL, 8), value: ${ state.level() / Fixed::from_int(100) })
        Button ("Reset") on Tap { state.reset(); }
    }
};
```

### 内置代码编辑器 (`CodeEditor`) {#code-editor}

`CodeEditor` 是跨 GUI、Web、嵌入式（`no_std + alloc`）与 TUI 的虚拟化多行代码编辑器，按需注册，未使用的应用零 Flash/RAM 开销：

- **共享文档与分屏编辑**：`CodeEditor::new()` / `CodeEditor::from_text(...)` 持有本地 `IndexedTextBuffer` 与有界撤销/重做历史（`HistoryLimits::EDITOR_DEFAULT`）；`CodeEditor::with_document(doc)` / `CodeEditor (document: doc.clone(), ...)` 绑定共享 `TextDocument` 模型，可在 `SplitPane` 分屏中以各自独立的滚动偏移、多光标与换行模式同步编辑同一份源码。
- **配置项（`CodeEditorConfig`）**：软换行（`CodeWrap::{None, Viewport, Column}`）、左侧固定边栏（`GutterConfig`，含 `LineNumberMode::{None, Absolute, Relative, Hybrid}`、诊断图标与 `GutterMark` 差异条）、`IndentStyle`、`TabSize`、`EditorInputMode::{Standard, ReadOnly, Custom}`、当前行高亮、括号匹配、缩进引导线与可选列标尺 `ruler_column`。
- **语法高亮、诊断、多光标与搜索**：内置 8 种零依赖 `SyntaxLanguage` 词法器（`Plain`、`Rust`、`CLike`、`Python`、`Json`、`Toml`、`Markdown`、`Diff`）配 64 行 `LexState` 检查点，支持自定义 `SyntaxHighlighter`、跟随主题的 `SyntaxTheme`、`CodeDiagnostic`（`DiagnosticSeverity`）波浪线、多光标 `SelectionSet`、`SearchQuery`，以及通过 `commands.code_editor(target, CodeEditorCommand::...)` 派发的强类型语义命令。

完整配置、语法接口、命令与示例请参阅 [内置代码编辑器](text-editing.md#code-editor)。

## 集合与导航控件 {#collections-and-navigation}

| 控件 | 适用场景 | 专题指南 |
| --- | --- | --- |
| **`TabBar` 与 `TabContent`** | 分段标签栏与索引切换面板，可配合 `FollowBounds` 实现滑块指示条。 | [页面导航与物理动效](navigation.md) |
| **`NavigationStack`** | 由 `NavigationPath` 驱动的入栈/出栈式页面导航与 `PageTransition` 转场动画。 | [页面导航与物理动效](navigation.md) |
| **`PageView`** | 支持横向滑动吸附物理效果的分页视口。 | [页面导航与物理动效](navigation.md) |
| **`LazyList`** | 基于 `ListItems` / `ListItem` 的窗口化虚拟列表，仅实例化当前可见行；列表自身即滚动视口。 | [虚拟化行列表](model-collections.md#virtualized-rows) |
| **`ListSelection`** | 挂载于 `LazyList` 或 `Table` 的单选/多选光标与选区能力（`ListKey`、`ListActiveChanged`、`ListSelectionChanged`、`ListActivated`），内置键盘导航、自动滚动与双击激活。 | [列表选区](model-collections.md#list-selection) |
| **`Table`** | 虚拟化多列数据表格（`TableColumn`、`ColumnWidth::{Px, Percent, Fill}`、固定可排序表头 `SortChanged`、水平滚同步与 `CreateRow` 行复用）。 | [虚拟化多列数据表](model-collections.md#table) |
| **`TreeProjection`、`TreeGuides` 与 `TreeNavigation`** | 构建在 `LazyList` + `ListSelection` 之上的扁平可见行树适配层，自动绘制 GUI 缩进引导线或 TUI `├─`/`└─`/`│` 连接符，并支持左右键展开/收起/跳转父节点。 | [虚拟化树视图](model-collections.md#tree-views) |

## 浮层、分栏、滚动条与高阶组合 {#overlays-panes-recipes}

| 组件 / 工具 | 用途 |
| --- | --- |
| **`Scrollbar`** | 可动态挂载的纵/横向滚动条（`ScrollbarPlacement::{Reserve, Overlay}`、`ScrollbarVisibility::{Auto, Always, Hidden}`），支持拖拽滑块、轨道跳转及基于 `Scrollbar::geometry()` 的 `PaintPhase::AfterChildren` 自定义绘制（详见 [滚动条](scrolling.md#scrollbars)）。 |
| **`SplitPane`** | 水平或垂直双栏可调分栏容器（`ratio`、`min_first`、`min_second`、`handle_size`），支持拖拽调节、双击复位、键盘步进，以及一侧 `Hidden` 时自动折叠。 |
| **`Popover`** | 跨层锚定浮层（`AnchorTarget::{Entity, Caret, Point}`、12 方位 `Placement`、视口边缘自动翻转裁剪、滚动/裁剪联动追踪、`DismissPolicy` 与 `PopoverDismissed`）。 |
| **`Tooltip`** | 可挂载悬停提示（`Tooltip::const_new("...")` / `Tooltip::new(...)`、响应式 `text` / `placement` / `delay_ms` / `offset`），接入桌面空闲循环悬停倒计时唤醒（`App::tick_wait_ns`）并自动继承目标字体与 `FontToken::FALLBACK`。 |
| **`Dialog`** | 模态对话框浮层（`AppLayer::Top`、半透明遮罩、`Escape`/外部点击 `DismissPolicy`、`DialogDismissed`，`open` 通过 `BindingRole::Maintenance` 绑定，关闭状态下也能响应式重新打开）。 |
| **`FloatingPanel`** | 可拖拽标题栏的非模态浮动工具窗（`title`、`closable`、`FloatingPanelClosed`、视口边界钳制、响应式 `open` / `pos_x` / `pos_y`）。 |
| **`ContextMenu`** | 右键与程序化锚定上下文菜单（`ContextMenuItem::{action, action_with_shortcut, divider}`、禁用项、键盘导航、`ContextMenuSelected`、`ContextMenuOpened`、响应式 `open` / `anchor_point`）。 |
| **`SuppressFocusRing`** | 零字节标记组件，为自定义可聚焦画布或无边框编辑器隐藏框架自动焦点框，同时保留完整键盘焦点路由。 |
| **`mirui-asset-viewport`**（独立扩展 Crate） | 按需引入的独立扩展（`AssetViewport`、`SharedCanvasCamera`、`AssetViewportPlugin`），提供缩放/平移、棋盘格与网格背景、像素标尺及框选交互，未使用的应用零体积开销。 |
| **`KeymapPlugin`** | 安装在 App 兜底键盘通道的作用域多键和弦识别插件（`KeyStroke`、`KeyChord`、`KeyBinding`、`KeymapTriggered`，支持前缀遮蔽精确绑定的超时与失配回退；详见 [键盘焦点与作用域快捷键](events.md#keyboard-focus-and-keymaps)）。 |
| **`PickerFilter` 与 `ToastQueue`** | 稳态零堆抖动的 `no_std + alloc` 模糊子序列筛选器（`PickerFilter`、`fuzzy_score`，适配 `LazyList` 命令面板）及由 `MonoClock` 驱动的有界提示队列（`ToastQueue`、`ToastEntry`、`ToastTone::{Info, Success, Warning, Error}`）。 |

如需从零封装带强类型事件与自定义 `#[view]` 绘制逻辑的新控件，请参考 [自定义控件与绘制](widget-events.md)。
