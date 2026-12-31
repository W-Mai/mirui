# 组合、角色与自定义视图 {#composition-roles-and-custom-views}

本文讲解 `#[compose]` 组合函数、资源借用（`res!`）、无分配属性转发（`prop!`）、ECS 系统（`#[system]`）以及自定义视图描述符（`#[view]` / `ui!(compose Name)`）如何协同工作。

关于响应式模型、信号与样式表，请参阅[响应式状态与样式](state-management.md)。关于事件载荷路由与手势识别，请参阅[手势识别与事件回调](events.md)。

<MiruiSnippet recipe="layout" label="Composition & Flexbox" file="recipes.rs" height="230px">

<template #exercise>

点击 `Toggle width` 或拖动右下角手柄缩放视口——左侧主卡片在 `96 px` 与 `156 px` 之间切换，而右侧 `grow: 1.0` 的兄弟容器自动占满剩余行宽。

</template>

</MiruiSnippet>

---

## 布局容器与尺寸简写 {#layout-containers-and-sizing-shorthands}

`ui!` 内置 6 个布局原语，覆盖横向排列、纵向排列、Z 轴叠层、滚动视口与弹性占位：

| 原语 | 默认布局行为 | 适用场景 |
| --- | --- | --- |
| `Row` | `FlexDirection::Row` | 工具栏、标签条、水平控件组（主轴自动包住子内容，并按轴向上透传子项弹性） |
| `Column` | `FlexDirection::Column` | 页面骨架、卡片、纵向表单（主轴自动包住子内容，并按轴向上透传子项弹性） |
| `Stack` | `FlexDirection::Stack` | 多层矢量图标、Tab 页面叠层、画布之上的 HUD 浮层——非绝对定位子项自动在内边距内容区内按绘制顺序叠加，无需重复写 `Position::Absolute` 与 `100%` 宽高 |
| `Grid` | 按需链接的多列网格（`columns: Track::...`、`row_gap`、`column_gap`） | 自适应卡片网格（`Track::auto_fit(240)`）、固定等分列（`Track::count(3)`）或 `Track::px`/`percent`/`fr`/`auto` 混合轨道，支持 `col_span` 且 16 列以内栈上零分配求解 |
| `Spacer` | `grow: 1`、`min_width: 0`、`min_height: 0` | `Row` 或 `Column` 中推开相邻控件的空白弹性占位。没有命中目标时点击自然穿透。可显式添加 `HitTarget`。 |
| `Scroll` | `FlexDirection::Column`、`grow: 1`、`min_width: 0`、`min_height: 0`、`clip_children: true`、附带 `ScrollOffset` + `ScrollConfig` | `Auto` 尺寸下自动吃满剩余空间的滚动视口 |
| `View` | `FlexDirection::Row` | 通用容器或自定义绘制盒 |

配套尺寸简写与自动弹性透传直接作用于现有 `LayoutStyle`，零运行期分配、零结构膨胀：
- **根节点全屏、容器包内容与弹性向上透传**：`App::spawn_root()` 默认采用 `FlexDirection::Stack` + `AlignItems::Stretch`，顶层 `Auto` 尺寸页面天然铺满视口，无需写 `grow: 1`。非空容器在主轴上自动包住子项而不再塌成 `0 px`；只要内部存在任意弹性后代（`Spacer`、`Scroll`、`LazyList`、`PageView`、`NavigationStack`、`StackViewport` 或显式 `grow > 0`），外层 `Auto` 容器会自动沿对应轴向上透传弹性。仅在需要不等权分栏（`grow: 2` vs `grow: 1`）或等宽按钮条时显式写 `grow`。
- **尺寸、内边距、边框与绝对定位简写**：
  - `frame: 24` 同时设置宽高为 `24`；`frame: (Dimension::FULL, 32)` 通过二元组分别设置宽和高。`Button::size` 继续专用于按钮密度档位（`ButtonSize::Compact` / `Regular` / `Custom`）。
  - `padding: 12` 设置四边等距像素内边距；`padding: (16, 8)` 设置水平/垂直对称内边距（等价于 `Padding::hv(16, 8)`）。`Padding` 同时提供编译期常量构造 `Padding::ZERO`、`Padding::px(v)`、`Padding::hv_px(h, v)`、`Padding::from_dim(d)`、`Padding::hv_dim(h, v)`，以及 `Padding::all(v)`、`Padding::hv(h, v)`、`Padding::horizontal(h)`、`Padding::vertical(v)`。
  - `border: (color, width)` 同时设置边框颜色与宽度（`ui!` 与 `style!` 均支持）；单独写 `border_color` 与 `border_width` 时书写顺序无关，不会互相覆盖。`mirui` 遵循 CSS `border-box` 盒模型：`border_width` 是向内扣减的结构性布局内缩（触发 `Layout` 失效），`padding` 从边框内侧起算，`clip_children` 与 `Position::Absolute` 均以 `padding-box` 为基准。
  - `outline: (color, width)` / `outline_color` / `outline_width` 挂载稀疏的 `Outline` 组件（`Outline::new(color, width)` / `Outline::NONE`），在子元素之后沿 CSS border-box 向内叠加绘制描边（仅触发 `VisualDirty`、零布局重排、不影响裁剪与命中测试，且在 TUI 下不与相邻边框拼合）。响应式选中框、悬停高亮和强调框请优先使用 `outline`；键盘获得焦点时会临时接管同一 outline 通道，失焦后自动恢复。
  - 单向 `Column`、`Scroll`、`Row` 直接使用 `gap: 8` 即可设置主轴间距（仅在 `FlexWrap::Wrap` 或 `Grid` 需要行列不同间距时分别写 `row_gap` 与 `column_gap`）。
  - 声明 `left`、`top`、`right`、`bottom` 或 `inset` 且未显式指定 `position` 时，自动设为 `Position::Absolute`（若需关闭可显式写 `position: Position::Flex`）；单项交叉轴对齐使用 `align_self`，固定宽高比使用稀疏组件 `AspectRatio`。
  - **响应式布局查询（`@`）与异形屏适配**：`@width` / `@height` 读取控件自身布局尺寸，`@parent.width` / `@parent.height` 读取直接父容器尺寸，`@id(name).width` 读取任意具名节点尺寸（无需 `container: true`）。在圆角或圆形屏幕上，通过 `DisplayContour`、`FollowContour`、`ConcentricRadius`、`IgnoreSafeArea` 与物理 `screen_insets` 自动贴合屏幕轮廓。
- **`Dimension` 单位、常量与 `Fixed` 整数比较**：`Dimension` 支持像素（`Dimension::Px` / `Dimension::px(n)` / `16.px()`）、百分比（`Dimension::Percent` / `Dimension::percent(n)` / `50.pct()`）、相对字体排版的 **`Dimension::Em`**（`Dimension::em(n)` / `Dimension::em_f32(f)` / 通过 `DimensionExt` 书写 `1.em()`，经 `resolve_em` 按节点继承的 `line_height` 解析，使跨后端布局在 GUI 字号、HiDPI 与 1×1 TUI `Native` 格间自然缩放），以及 `Auto`、`Content` 和常量 `Dimension::ZERO`、`Dimension::FULL`（`100%`）、`Dimension::HALF`（`50%`）。`Fixed` 支持直接与 `i32` 比较（例如在 `@id(...)` 响应式表达式中直接写 `node.width < 400`）。
- **整数弹性系数与交叉轴拉伸**：`grow: 1` 与 `shrink: 0` 同时支持整数与浮点字面量。在 `Column`、`Row` 或 `Stack` 上显式声明 `align: AlignItems::Stretch` 时，`Auto` 尺寸的子项（包括 `Text` 与 `Button`）会受 `min_*`/`max_*` 约束地拉伸至容器交叉轴宽度，从而把子项重复写的 `width: Dimension::FULL` 统一收口到父级 `Column`。
- **文本尺寸与段落简写**：`Text` 自带两趟自动测量（先测固有宽高，再按实际盒宽折行重测高度），常规标签与多行段落无需硬编码像素 `height`。需要在 `Column` 内占满宽度换行或对齐时，给父级设 `align: AlignItems::Stretch`（或单条文本写 `style: StylePreset::FILL_W`）；在 `Row` 内推开或吃剩余空间时使用 `Spacer ()` 或 `style: StylePreset::EXPAND`；仅在需要防抖/对齐的固定槽位显式锁定 `width` 或 `frame`。`ParagraphStyle` 提供编译期常量预设（`ParagraphStyle::label()`、`label_start()`、`label_end()`）与链式构造（`with_align`、`with_wrap`、`with_overflow`、`with_max_lines`、`with_direction`）；`ui!` 与 `style!` 也支持零运行时开销的 `text_align`、`text_wrap`、`overflow`、`max_lines`、`line_height` 简写（编译期直接折叠进 `ParagraphStyle`）。

```rust,ignore
ui! {
    Column (align: AlignItems::Stretch, padding: (12, 8), gap: 8) {
        Row (align: AlignItems::Center) {
            Text ("Layers", font_size: 14)
            Spacer ()
            Button ("Reset", size: ButtonSize::Compact, style: StylePreset::FIXED)
        }
        Scroll {
            // 自动吃满剩余纵向空间——整页 0 个 `grow: 1`
            Stack (style: StylePreset::CENTER, border: (ColorToken::Outline, 1), border_radius: 10) {
                Image (src: path!(M 0 0 H 32 V 32 H 0 Z), viewbox: 32, color: ColorToken::SurfaceVariant)
                Text ("Centered badge", font_size: 12)
            }
        }
    }
};
```

---

## 选择状态与渲染角色 {#choosing-state-and-rendering-roles}

<ArchFlow kind="uml-ecs-roles" />

| 角色 | 适用场景 | 更新链路 |
| --- | --- | --- |
| `#[model]` | 已注册的业务状态（支持同一类型注册多个实例） | 生成的句柄方法比对 `#[observe]` 前后值、发布具名修订号并派发强类型副作用 |
| `Signal<T>` | 独立的小型响应式值，或由其他所有者发布的值 | `set` / `update` 直接通知响应式读取者 |
| `#[component]` | 挂载在实体上的数据 | World 插入与替换驱动组件生命周期；`model!(T)` 字段持有已注册模型的身份 |
| `#[compose]` | 构建一棵控件子树 | `model!(T)` 参数共享实例；`prop!(T)` 输入把静态值或读取器零拷贝转发给最终消费的绑定 |
| `com!(entity, T)` | 在组合期间读取实体组件 | 返回短暂的 `Option<&T>` 借用（不建立订阅）；事件回调中请改用 `query!` 参数 |
| `View` / `#[view]` | 注册一种控件类型（非空函数体提供绘制逻辑，空函数体仅注册行为） | 独立的钩子提供绘制、挂载初始化、手势、观察与系统；强类型角色声明模型投影与资源 |
| `#[system]` | 按帧调度的批量更新 | `model!(T)` 捕获已注册模型实例；`res!`、`query!` 与 `commands!` 声明其余运行时访问 |
| `on Event { ... }` | 处理手势与控件业务事件 | `event` 借用强类型事件载荷；`commands!()` 推迟结构变更；回调参数提供资源与查询访问 |
| `#[timer]` | 按时间计划运行回调 | `model!`、`entity!` 与 `commands!` 声明回调所需的运行时访问 |
| `#[animate]` | 将标量过渡运动（`Motion`）应用到组件字段 | `motion!`、`component!`、`model!`、`entity!` 与 `commands!` 声明逐帧访问 |
| `AudioHandle` | 启用 `audio` 特性时的共享音频输出控制 | 宿主 UI 与演示控件读取同一输出状态并提交至同一个有界音频总线 |
| `World` | 底层实体、组件与资源存储 | 供后端与框架底层集成使用；应用状态与 UI 回调使用 `#[model]`、`query!` 与 `commands!` |

`#[model]` 并非用来替代 ECS 组件：模型拥有应用级业务身份，而组件将行为与模型绑定挂载到具体的控件实体上。`#[view]` 也并非用来替代 `#[compose]`：`#[view]` 声明一种控件的行为与可选绘制回调，而 `#[compose]` 负责拼装外围的控件树。`Signal<T>` 对于独立的轻量状态依然顺手，不必为了一个布尔值强行包装一层模型。

`#[system]`、`#[event]`、`#[timer]`、`#[view]` 与 `#[animate]` 共享统一的回调属性路由规则：条件编译属性（`#[cfg]`）会应用到宏生成的每一个条目；`#[inline]` 等函数属性应用到回调本体；文档注释则应用到生成的注册模块或动画组件上。`cfg_attr` 会按此规则自动拆分，非法或嵌套错误的属性会在编译期直接报错。

系统、事件、定时器与视图工厂在生成注册模块时会完整保留源码中书写的 `self::` 与 `super::` 相对路径（包括角色类型、访问计划、视图泛型约束与钩子以及定时器计划表达式），而函数体保留在原声明作用域内。泛型视图会显式转发类型参数与常量泛型参数。

### 组件依赖 {#required-components}

组件需要同一控件上的其他数据时，在定义处用一个 `#[component(requires(...))]` 列出直接依赖。每个目标类型都要实现 `Component + Default`。

```rust
use mirui::input::event::scroll::ScrollConfig;
use mirui::prelude::*;

#[component]
#[derive(Default)]
pub struct Selection(pub u32);

#[component(requires(ScrollConfig, Selection))]
pub struct Playlist;

#[compose(export)]
pub fn playlist() -> Entity {
    ui! { Column (height: 80) [Playlist, Selection(3)] }
}
```

挂载 `Playlist` 会补上缺失的滚动策略，策略再补上[滚动位置](scrolling.md#scrollable-widgets)。把 `Selection(3)` 写在 `Playlist` 前后都能保留值 3。`ui!` 和 `UiScope::spawn` 先写入一个节点上的全部显式值，再补默认值。多条路径需要同一个目标时只构造一次。遇到已有目标就停止展开这条路径，有限环也会在这里结束。

`UiScope::attach` 在本次挂载结束前补齐依赖。`commands.insert` 在对应命令提交时补齐，然后才执行下一条命令。移除源组件会留下已补齐的数据。移除目标后，只有重新挂载它的直接来源或显式插入该目标才会恢复。

绘制、交互和系统由 `#[view]` 声明。单纯查询组件不会创建数据。底层 ECS 的 `World` 插入和 bundle 只写入调用方提供的值。

---

## 组合函数与 `prop!(T)` 输入 {#compositions-and-prop-inputs}

调用 `#[compose]` 函数只会在栈上准备一个待执行的组合值，此时函数体尚未运行；所有传入的参数都由该栈上值持有或借用，直到交给 `App::compose` 执行或直接丢弃。模型校验、资源访问、属性绑定与实体创建均在 `App::compose` 内部执行；因此，单纯构造一个组合值并不要求当前线程已经持有活动的应用上下文。组合函数可以返回任意具体的 Rust 类型（包括泛型与借用调用方传入参数的引用，但不能逃逸出构建作用域本身的临时资源借用）。

`App::compose` 执行完毕后返回组合函数的返回值（如根实体 `Entity` 或自定义结构体）。在该次调用中创建的 `Computed` 与 `Effect` 均归属于该 `App` 实例。构建作用域在返回前即告结束，响应式所有权随之恢复并备好脏队列存储。

建议将视觉背景与内边距设置在组合函数自己创建的根节点上，避免篡改调用方父容器的样式。

### 零分配属性转发 (`Prop<T>` 与 `prop!(T)`) {#zero-allocation-prop-forwarding-prop-t-prop-t}

`Prop<T>` 可以携带一个静态值或一个共享的只读读取器（getter）。`Prop::from(value)` 直接存储静态值；`Prop::new(move || source.get())` 则保留读取闭包而不立即求值。调用 `get()` 时会在当前调用方的响应式作用域内求值，因此最底层控件的绑定会直接订阅到最原始的信号或模型字段。克隆动态 `Prop` 只会共享同一个读取闭包，不会额外分配内存或注册中间层的观察消费者。每次读取都会运行一次 getter；若计算开销较大且需要缓存，请配合 `Computed` 使用。

在 `#[compose]` 参数中使用 `prop!(T)` 声明属性输入。调用方既可以传入普通静态值，也可以传入 `${expression}` 响应式读取器。中间层组合函数可以直接把 `text` 原样向下转发给子组合函数，直到最内层的 `Text(text: ${text})` 在其属性绑定中真正读取它——中间层不注册任何多余的 `Effect`，且当数据源变化时只更新最内层文本，绝不会重建整棵子树。静态值与 `${expression}` 的结果都会自动通过 `Into` 转换为目标类型（因此 `prop!(String)` 同时接受 `&str` 与 `String`）：

```rust
use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[compose]
fn caption(text: prop!(String)) -> Entity {
    ui! { Text(text: ${text}) }
}

#[compose]
fn header(text: prop!(String)) -> Entity {
    ui! { caption(text) }
}

#[compose]
fn panel(title: model!(Signal<String>)) {
    ui! {
        Column {
            header("Static subtitle")
            header(${title.get()})
        }
    };
}
```

---

## 应用级资源 (`res!`) {#application-resources}

`App::add_resource(value)` 将全局资源直接存入应用的 `World` 存储中。资源值直接移动（move）进入存储，不要求实现 `Clone` 或 `Copy`；重复插入同一类型会替换并释放旧值。各类回调通过 `res!(T)` 或 `res!(mut T)` 借用当前资源；若需在回调期间插入或移除资源，请使用 `commands.insert_resource(value)` 与 `commands.remove_resource::<T>()` 在参数借用结束后延迟执行。

在 `#[compose]` 函数的 Rust 代码块中，可直接使用 `res!(...)` 表达式访问当前应用的资源存储。每次 `.with(...)` 闭包仅在调用期间借用资源，并返回脱离资源引用的独立值：

| 操作 | 表达式 | 结果 |
| --- | --- | --- |
| 读取必需资源 | `res!(T).with(read)` | `read` 接收 `ResourceRef<'_, T>` |
| 读取可选资源 | `res!(optional T).with(read)` | `read` 接收 `Option<ResourceRef<'_, T>>` |
| 修改必需资源 | `res!(mut T).with(write)` | `write` 接收 `ResourceMut<'_, T>` |
| 插入或替换资源 | `res!().insert(value)` | 立即替换并释放旧值 |
| 移除资源 | `res!().remove::<T>()` | 返回 `Option<T>` |

```rust,ignore
struct PanelConfig {
    gap: i32,
}

#[compose]
fn configured_panel() {
    let gap = res!(PanelConfig).with(|config| config.gap);
    ui! {
        Column (gap: gap) {}
    };
}

app.add_resource(PanelConfig { gap: 8 });
app.compose(root, configured_panel());
```

只有 `res!(optional T)` 允许目标资源不存在。对于应用初始化阶段必定安装的依赖，请使用必需资源角色；当“资源尚未安装”本身属于正常分支逻辑（例如检查时钟插件是否启用）时，再使用 `optional`。解引用资源绝不会隐式构造默认值。

请先在局部变量中通过 `res!(...).with(...)` 算出所需值，再传给 `ui!`、`format!` 等其他宏——`#[compose]` 不会深入改写其他外部宏内部的标记。

---

## 具名控件身份 (`id`) {#named-widget-identities}

`App` 在创建时自带具名控件 ID 注册表。在 `ui!` 中声明 `id: "name"` 即可登记实体身份，且已登记的名称对后续的 `compose` 调用持续可见。

框架只在控件挂载时计算一次 `id`。字符串字面量和 `&'static str` 直接借用，按数据生成的名称可以传入 `String`。多次创建同一个组合时，给每个实例传入唯一名称。

```rust,ignore
#[compose]
fn session_tile(name: String) -> Entity {
    ui! {
        View (id: name)
    }
}

ui! {
    Column () {
        session_tile (format!("run-{}", 7))
        session_tile (format!("run-{}", 8))
    }
}
```

需要前向引用时，目标控件的 `id` 请使用字面量。计算得到的名称在控件挂载后可用，在这次挂载期间保持不变。

在同一个静态兄弟节点序列中，`id("source")` 或 `id(source)` 支持**前向引用**排在后面的具名控件（包括在排在前面的兄弟节点的子树或子组合参数中引用它）。宏会在执行该序列前先行预留目标控件的 `Entity` ID，随后按声明顺序依次初始化组件、挂载视图并追加子节点。注意：前向引用拿到的是 `Entity` 标识，此时目标控件上的组件尚未完成初始化。在条件分支（`if` / `match`）、循环体（`walk`）、子组合函数或插槽内部声明的 `id` 不会跨越各自的作用域向外预留。控件具名 ID 在整个应用内必须保持唯一。

```rust,ignore
ui! {
    View () {
        View () [DropShadow::new(id("source"))]
        View (id: "source", width: 80, height: 40)
    }
}
```

---

## 命令式构建闭包 (`App::compose` closures) {#programmatic-builders}

如果不使用 `ui!` 宏，也可以直接向 `App::compose` 传入闭包来命令式构建界面树。其作用域支持直接挂载组件、强类型控件构建器（builder）以及两者的元组。`children` 方法返回容器实体以及闭包的返回值：

```rust,ignore
let (panel, slider) = app.compose(root, |tree| {
    tree.children(panel_style(), |column| {
        column.spawn(Text::build("Level").style(label_style()));
        let source = controls.clone();
        let slider = column.spawn(
            Slider::build(0, 100)
                .bind_property::<prop::SliderValue>(move || source.level())
                .fill_color(ColorToken::Primary)
                .style(slider_style())
                .on_event(Slider::ValueChanged, level_changed::callback(controls.clone())),
        );
        column.spawn((
            Button::build().on_event(Tap::EVENT, reset::callback(controls.clone())),
            Text::label("Reset"),
        ));
        slider
    })
});
```

强类型构建器在链式调用 `bind_property`、`on_event` 与 `style` 时全程保留具体控件类型。`tree.on_event(entity, key, callback)` 可在已创建的实体节点上挂载事件回调并校验其事件源类型。

---

### 在 UI 作用域中挂载组件 {#scope-components}

在 `App::compose` 中调用 `scope.attach(entity, component)`，可将组件挂载到仍然存活的控件上，或替换已有组件。使用 `scope.detach::<ComponentType>(entity)` 移除组件，并在组件存在时取回其值。作用域负责标记控件失效，并同步框架管理的挂载状态。

### 集中配置应用 {#application-setup}

安装函数通过 `&mut Setup<'_>` 集中完成注册。绑定好安装函数的输入后，将其传给 `App::install`。在应用或安装上下文中调用 `with_style_sheet` 可应用样式表。

```rust,ignore
#[install]
fn setup(app: &mut Setup<'_>) {
    app.add_system(AnimateOpacity::system());
}

app.install(setup);
app.with_style_sheet(sheet);
```

## 系统、查询与定时器 (`#[system]`、`#[timer]`、`#[animate]`) {#systems-queries-and-timers}

`#[system]` 函数通过强类型参数角色显式声明所需的模型、资源、组件查询与延迟命令：

```rust,ignore
#[system(order = Animation)]
fn advance(
    counter: model!(Counter),
    delta: res!(mirui::ecs::DeltaTimeMs),
) {
    for _ in 0..delta.0 {
        counter.increment();
    }
}

app.add_system(advance::system(counter.clone()));
```

查询参数（`query!`）除了支持遍历之外，还支持通过 `rows.get(entity)` 按实体 ID 定点读取：

```rust,ignore
#[system]
fn update_selected(
    selected: res!(SelectedEntity),
    rows: query!(mut Position, optional Velocity),
) {
    if let Some((mut position, velocity)) = rows.get(selected.0) {
        if let Some(velocity) = velocity {
            position.x += velocity.x;
        }
    }
}
```

### 定时器 (`#[timer]`) {#timers-timer}

`#[timer]` 声明触发计划（`after = ms`、`every = ms`、`repeat = (count, ms)` 或 `until = (deadline, ms)`）以及回调参数角色：

```rust,ignore
#[timer(every = 1_000)]
fn tick(
    counter: model!(Counter),
    timer: entity!(),
    commands: commands!(),
) {
    counter.increment();
    commands.insert(timer, Selected);
}

app.add_timer(tick::timer(counter));
```

### 标量动效应用器 (`#[animate]`) {#scalar-motion-applicators-animate}

`#[animate]` 定义如何将一段标量 `Motion`（弹簧或补间）写入目标组件字段，并自动生成具名动画组件与对应的系统构造器：

```rust,ignore
use mirui::anim::{Motion, Tween};

#[component]
struct Opacity(Fixed);

#[animate(component = AnimateOpacity)]
fn apply_opacity(value: motion!(), opacity: component!(mut Opacity)) {
    opacity.0 = value;
}

app.add_system(AnimateOpacity::system());
```

---

## 自定义视图 (`#[view]`) {#custom-views}

`#[view]` 根据指定的组件类型生成自定义控件视图，并根据参数角色自动建立模型观察订阅：

```rust,ignore
#[view(component = CounterTile, priority = 60, invalidation = Visual)]
fn paint_counter(
    counter: model!(component.counter, watch(count)),
    entity: entity!(),
    paint: paint!(),
) {
    let _ = (counter.count, entity, paint.rect());
}

app.with_widget(paint_counter::view());
```

- `model!(component.field, watch(selector, ...))` 在绘制期间借用组件中持有的模型，并订阅一个或多个以逗号分隔的 `#[observe]` 字段、派生方法或具名修订号，使局部脏区刷新（`render_dirty`）在状态变化时自动标脏并重绘该节点。仅通过 `component!()` 读取模型句柄不会建立脏区重绘订阅。
- 持有 `model!(...)` 字段的 `#[component]` 结构体使用具名字段声明（例如 `struct Canvas { state: model!(MyState) }`）。
- `invalidation = Layout` 将所观察的变更提升为布局级失效（默认 `Visual` 仅触发视觉重绘）。
- `phase = AfterChildren` 指定 `PaintPhase::AfterChildren`（默认为 `PaintPhase::BeforeChildren`），使绘制回调在当前实体的全部子节点绘制完成后、`Outline` 与焦点环覆盖层之前执行。内置的 `Scrollbar`、`Table` 固定表头以及 `SplitPane` 分割条手柄均使用该阶段以叠加在子内容之上：

```rust,ignore
#[view(component = CustomBar, phase = AfterChildren, priority = 80)]
fn paint_bar(paint: paint!()) {
    let _ = paint.rect();
}
```

- `attach = initialize::callback()`、`input = (tap::callback(), key::callback())` 与 `systems = [...]` 用于声明控件挂载钩子、输入处理能力与伴随系统。
- 自定义控件还可以在组件字段上标注 `#[property(P)]`（其中 `P: Property`），使其在 `ui!` 中直接支持 `$` 响应式属性绑定。
- 空函数体的 `#[view]`（如 `TabPages` 或 `LazyList`）只注册挂载钩子、观察与系统，不注册绘制回调。

### 关联属性 {#constrained-properties}

在目标字段上写出约束函数的完整调用。目标字段名传入请求值，其他参数取同一组件中对应字段的本轮有效值。若 `level` 受 `cap` 限制，`cap` 又受 `ceiling` 限制，框架先算 `cap`，再算 `level`。字段间的循环依赖在编译时报告。框架在一次初始绑定或响应式刷新结束时统一计算有效值，书写顺序不影响结果。

```rust
#[derive(Default)]
#[component]
struct Gauge {
    #[property]
    cap: u8,
    #[property(constrain = Self::limit(level, cap))]
    level: u8,
}

impl Gauge {
    fn limit(requested: u8, cap: u8) -> u8 {
        requested.min(cap)
    }
}
```

例如绑定请求 80，上限从 100 降至 50 再恢复到 100，显示值依次为 80、50、80。仅提供静态初值时，最后仍为 50。对目标字段显式赋值后，以新值为准，直到该绑定再次发布。

参与计算的字段需支持复制和相等比较。约束函数只计算返回值。参数仅接受字段名，计算表达式写在函数体中。可用 `#[property(layout, constrain = Self::limit(level, cap))]` 指定布局失效。自定义 `Property` 自行控制写入，不能用作约束输入。

导出控件时，`#[native(widget)]` 与 `#[component]` 可以互换顺序。原生调用与编译后的模块调用都由宿主执行同一份约束。模块内声明的控件在模块中执行约束函数，先读齐同组绑定，再一起写回组件。绑定表达式应避免副作用。

控件描述由声明生成。`#[property]`、显式属性类型和转发的 `Prop<T>` 字段提供具名输入，`pub` 只控制 Rust 可见性。`#[native(skip)]` 排除该属性的动态调用。通用布局字段名保留给布局。默认样式可以写在 `#[component(default_style = StylePreset::EXPAND)]` 中。

在模块里，`use meters::Meter as Dial;` 让 `Dial(...)` 的构造、属性和事件都指向同一个导出。只有 `#[native(widget)]` 的类型可以具名构造。方括号附件需要独立的组件导出及可构造的值。用 `mircc inspect meters.mrapi` 检查实际提供的操作。

---

## 可复用插槽组件 (`ui!(compose Name)`) {#reusable-niches}

`ui!(compose Name { ... })` 声明一个带子树结构与具名插槽（`@@slot_name` 声明槽位 / `@slot_name { ... }` 填充槽位）但无需自定义绘制钩子的插槽组件（Niche）。通过 `app.with_widget(ui!(compose Name))` 注册后即可在 `ui!` 中像原生控件一样使用：

<MiruiSnippet recipe="compose-niche" label="ui!(compose Name)" file="recipes.rs" height="190px">

<template #exercise>

点击 `@body` 插槽内的 `Toggle` 按钮——`StatusCard` 更新顶部的 `title: prop!(String)`，同时在 `@@body` 位置承载调用方传入的插槽子树。

</template>

</MiruiSnippet>
