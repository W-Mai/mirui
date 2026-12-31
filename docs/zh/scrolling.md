# 滚动容器与惯性控制 {#scrolling}

软件帧缓冲传输（scroll transfer）利用当前滚动偏移与上一次成功绘制偏移之间的差值直接平移已有像素。嵌套滚动传输会复用已绘制的源窗口；若裁剪区域变化或几何形状不兼容则自动转为重绘。输入处理器本身不单独维护另一套渲染差值。

<MiruiSnippet recipe="scroll" label="ScrollOffset" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-scroll{rust}

<template #exercise>

点击 `Top (#1)`、`Middle (#4)` 或 `Bottom (#7)` 调用 `commands.scroll_to` 触发平滑过渡，或直接在列表中拖拽 / 滚动滚轮。

</template>

</MiruiSnippet>

## 让已有控件滚动 {#scrollable-widgets}

给普通容器挂上 `ScrollConfig`，限定视口大小，并让内容可以超出视口。下面的第二块色板起初只露出一部分，向上拖动就能看到余下内容。

```rust
use mirui::input::event::scroll::ScrollConfig;
use mirui::prelude::*;

#[compose(export)]
pub fn swatches() -> Entity {
    ui! {
        Column (width: 120, height: 80) [ScrollConfig::default()] {
            View (width: 120, height: 64, shrink: 0.0, bg_color: Color::rgb(94, 210, 181))
            View (width: 120, height: 64, shrink: 0.0, bg_color: Color::rgb(129, 173, 249))
        }
    }
}
```

`ScrollConfig` 通过[组件依赖](composition.md#required-components)在同一控件上补齐缺失的 `ScrollOffset`。有了位置，绘制和命中测试都受视口裁剪，控件也能响应滚动。显式位置写在策略前后都能保留初值。`scroll_offset:` 属性只写已有位置。只想裁剪内容时，单独使用 `clip_children: true` 即可。

`ScrollConfig::default()` 默认纵向滚动，边缘具有弹性。`Scroll` 容器在省略策略时默认关闭弹性。移除策略后，已有位置继续生效。移除位置会停止运动并取消待处理的定位请求，再次挂载策略可以补回缺失的位置。

<ArchFlow kind="scroll-inertia" />

## 查询待绘制的脏区域 {#inspecting-pending-drawing}

`app.dirty_regions()?` 以逻辑像素为单位借用待处理的重绘矩形与滚动传输区域。`affected_regions()` 同时涵盖这两类覆盖范围；`app.dirty_region()?` 则返回它们的总外接矩形。查询操作会准备响应式状态与布局，但不会推进动画时间或消费待绘制状态；在查询之后发生的修改会在下一次调用 `render_dirty()` 生成绘制计划时一并纳入。

```rust
use mirui::prelude::*;

let mut app = App::headless(240, 120);

app.spawn_root().id();
let coverage = app.dirty_region()?;
let pending = app.dirty_regions()?;
assert_eq!(coverage, pending.bounding_rect());
app.render_dirty()?;
# Ok::<(), mirui::render::RenderError>(())
```

该查询返回的是一份只读快照，而非冻结的底层渲染命令：渲染钩子、后续状态修改以及具体后端的能力都可能改变最终刷屏计划。只有当一帧绘制成功完成时才会确认清除已准备的脏区；若准备或绘制中途失败，待处理脏区会原样保留。首帧、窗口尺寸变更以及临时后备缓冲（transient backbuffer）会自动升级为全屏重绘。

重绘矩形会被规范化为互不重叠的区域；当预备的矩形槽位充足时会保留稀疏脏区之间的空隙，碎片过多时则保守合并。透明的布局容器不会把整个自身矩形塞进脏区，而是分别测量各自的子节点。对于无法使用帧缓冲像素拷贝的滚动（例如带圆角裁剪的容器内滚动），子节点的旧位置与新位置会一并计入重绘范围。被隐藏或删除的子树在移出布局树前也会把最后一次绘制的覆盖区计入擦除范围。

## 输入物理与视口坐标 {#input-and-viewport}

滚动默认是连续的，不会强制吸附到行边界。手指拖拽与滚轮共享边界橡皮筋阻力（elastic resistance）与松手后的运动状态；持续拖拽时内容紧随手指而不产生并发回弹，松手后则根据近期移动速度进入惯性滑行（若松手前手指已停稳则不触发滑行）。在合法滚动范围内，触控板与滚轮通过亚像素余数累加器将位移量化到显示器的物理像素网格上，既保持慢速滑动跟手，又确保 2× Retina 与分数 HiDPI 下持续命中帧缓冲像素自拷贝快路径。单纯改变滚动偏移只会使绘制与命中几何失效；只有当虚拟单元格重新绑定或尺寸发生变化时才会触发重新布局。帧缓冲像素平移复用覆盖未旋转缩放的矩形视口，同时支持圆角屏 `FollowContour` 的直边中段与双缓冲 `PixelTransport::transfer_slice` 前帧拷贝（Age-1），圆角区域及其他不兼容几何则自动局部重绘。

弹性滚动只在内容超出视口的轴上生效。调整尺寸后，如果某个轴的内容已经放得下，该轴的滚动偏移会归零。嵌套列表仍可以独立滚动和回弹。

`InputEvent::Wheel` 与强类型 `Wheel` 事件载荷中的 `dx`、`dy`、`x` 与 `y` 均使用逻辑像素：正 `dx` 增加水平滚动偏移，正 `dy` 减小垂直滚动偏移。各平台后端在转换为内部定点数前已完成像素归一化：
- **Web 浏览器**：像素模式增量按画布当前的 CSS 与逻辑像素比缩放；行模式（line delta）每行折算 20 逻辑像素；页模式（page delta）按视口逻辑宽高折算；
- **WGPU**：像素增量除以窗口缩放因子（scale factor）；
- **SDL / Linux / NuttX**：精确滚轮值与整数刻度统一按每格 20 逻辑像素折算。`Rotary.delta` 则保留物理旋钮编码器的原始步数。

关于桌面端 SDL 运行环境与 macOS 触控板配置，请参阅[环境搭建与多端工程](quickstart.md#desktop-sdl)。

### 键盘滚动 (`ScrollConfig.keyboard`) {#keyboard-scrolling}

`ScrollConfig::default()` 默认将 `keyboard` 设为 `true`，当滚动容器持有键盘焦点时，自动响应内置键盘滚动（`ArrowUp` / `ArrowDown` / `ArrowLeft` / `ArrowRight`、`PageUp` / `PageDown`、`Home` / `End`）。由于普通 `Scroll` 容器默认不可聚焦，请为容器挂载 `[Focusable]` 并安装 `KeyboardFocusPlugin`（详见[手势识别与事件回调](events.md#keyboard-focus-and-keymaps)），或通过 `app.focus(entity)` 程序化聚焦：

```rust,ignore
use mirui::prelude::*;

ui! {
    Scroll (height: 200) [Focusable, Scrollbar::vertical()] {
        // 可滚动子内容...
    }
};
```

自行接管键盘导航的控件（例如 `CodeEditor`）会将 `ScrollConfig.keyboard` 设为 `false`，让方向键与翻页键优先驱动光标移动。

## 滚动条 (`Scrollbar`) {#scrollbars}

通过组件挂载方式，将 `Scrollbar` 附加到任意可滚动控件（`Scroll`、`LazyList`、`Table`、`CodeEditor` 或自定义 `ScrollConfig` + `ScrollOffset` 容器）上，支持 `Scrollbar::vertical()`、`Scrollbar::horizontal()`、`Scrollbar::both()` 与 `Scrollbar::new(ScrollbarAxes)`：

```rust,ignore
use mirui::prelude::*;

ui! {
    Scroll (height: 240) [
        Scrollbar::vertical()
            .with_placement(ScrollbarPlacement::Reserve)
            .with_visibility(ScrollbarVisibility::Auto)
    ] {
        // 可滚动子内容...
    }
};
```

- **占位策略（`ScrollbarPlacement`）**：
  - `Reserve`（默认）：在 `padding_rect` 内侧预留固定槽位，相应收缩 `content_rect`、`child_clip` 与 `ScrollBounds`，避免内容被滚动条遮挡（桌面与 TUI 布局首选）。
  - `Overlay`：悬浮绘制在子节点上方，不改变内容布局宽度/高度。
- **可见策略（`ScrollbarVisibility`）**：
  - `Auto`（默认）：当 `max_scroll <= 0` 时隐藏轨道与滑块，同时保持 `Reserve` 预留槽位稳定不抖动。
  - `Always`：只要轨道区域非零即始终绘制。
  - `Hidden`：同时关闭槽位预留与绘制（支持响应式绑定）。
- **交互与绘制**：`Scrollbar` 在 `PaintPhase::AfterChildren` 阶段绘制，内置滑块拖拽、轨道点击跳转与悬停高亮，并根据继承的 `line_height` 和 `DisplayInfo::effective_pixel_aspect()` 自动推导默认厚度与最小滑块长度（可用 `.with_thickness(...)`、`.with_min_thumb(...)`、`.with_track_color(...)`、`.with_thumb_color(...)`、`.with_active_thumb_color(...)` 覆盖）。
- **自定义绘制**：调用 `.custom_paint()` 可关闭默认绘制器，同时完整保留布局槽位预留、命中测试与滑块拖拽逻辑，随后在 `#[view(component = MyBar, phase = AfterChildren)]` 中结合 `Scrollbar::geometry(...)` 与 `ScrollbarState` 自行绘制外观。

## 程序化滚动与边界观察 {#observing-content-movement}

- **`commands.scroll_into(row)`**：以最小滚动幅度驱动各层可滚动祖先，使目标控件完整露出；若目标已在可视区内则保持当前位置与动画不变；
- **`commands.scroll_to(container, row)`**：将目标后代控件对齐到滚动容器的起始边缘；
- **`commands.scroll_to(container, ScrollOffset { x, y })`**：直接滚动到指定的内容偏移坐标（自动钳制在合法内容边界内并遵循容器启用的滚动轴）。

所有滚动命令均在布局计算完成后执行，因此同一回调内刚刚修改的尺寸或新增的行也能被准确计入：

```rust,ignore
#[event]
fn show_selected(row: Entity, commands: commands!()) {
    commands.scroll_into(row);
}
```

对于定高/定宽的 `LazyList`，甚至无需目标行当前已被实例化为实体，直接传入**数据下标（`u32`）**或**稳定条目身份（`ModelItemId`）**即可滚动到位：

```rust,ignore
commands.scroll_into((list, 50_000_u32));
commands.scroll_into((list, selected_id));
commands.scroll_to(list, selected_id);
commands.scroll_to(list, 50_000_u32);
```

### 程序化滚动过渡 (`ScrollConfig::with_transition`) {#programmatic-motion}

在容器的 `ScrollConfig` 上配置弹簧或补间过渡：

```rust
use mirui::anim::{SNAPPY, TweenConfig, ease};
use mirui::input::event::scroll::ScrollConfig;

let spring = ScrollConfig::default().with_transition(SNAPPY);
let tween = ScrollConfig::default().with_transition(TweenConfig::new(160, &ease::OUT_QUAD));
```

默认 `transition: None` 会立即跳往目标位置。配置 `with_transition` 后，`scroll_into` 与 `scroll_to` 会沿弹簧或补间曲线平滑过渡（中途再次发起滚动会平滑重定向），而手指拖拽与滚轮依然保持各自的物理惯性。

### 监听滚动通知 (`ScrollStarted` / `ScrollChanged` / `ScrollEnded`) {#scroll-notifications}

对于直接修改滚动偏移的命令式操作，可使用 `commands.set::<mirui::ui::property::prop::ScrollOffset>(node, ScrollOffset { x, y })`；在组合函数中则直接绑定 `scroll_offset: ${position}`（支持通过 `prop!(ScrollOffset)` 转发）。

使用 `on ScrollChanged` 观察实际偏移变化，使用 `on ScrollStarted` 与 `on ScrollEnded` 观察完整的滚动片段（包含程序化写入、亚像素精度与越界橡皮筋位置；`ScrollEnded` 在惯性滑行与回弹彻底静止后才触发，而非手指抬起瞬间）。三者均支持在挂载了 `ScrollOffset` 的节点上使用内联代码块、闭包或 `#[event]` 回调；详见[控件初始化、输入与通知](widget-events.md#scroll-notifications)。

若需静态读取上一次成功布局算出的视口大小、内容总长与最大可滚动偏移，可查询 `query!(ScrollBounds)`。

## 虚拟化单元格 (`LazyList`) {#virtualized-cells}

`LazyList` 在首次非空布局后按需创建单元格实体，并在滚动过程中循环复用它们。只需提供 `items`、单个单元格的尺寸 `item_extent` 以及一个返回新单元格根实体的 `on CreateCell` 回调即可。`items` 既接受纯数量（`u32`，无需创建模型），也接受已注册的 `ModelList` 或 `ModelMap` 实例。

列表会自动维护可视区起始下标 `visible_start` 以及两侧各最多 **2 个备用行槽位（spare slots）**。当视口滚动时，仍处于保留范围内的行保持原有实体不变；滚出范围的空闲单元格被隐藏并复用于新进入视口的下标。

`CreateCell` 仅在池中需要新建物理单元格实体时调用一次。其 `event.item` 是一个由框架管理的 `ListItem` 模型，当单元格被复用到新行时，其可观察的 `index()` 与 `id()` 会自动更新。请始终在响应式属性 `${...}` 与事件回调内部读取 `item.index()` 或 `item.id()`，切勿在创建单元格时把下标当成普通整数捕获死：

```rust,ignore
use mirui::ui::widgets::lazy_list::CreateCell;

#[event]
fn create_row(event: event!(CreateCell)) -> Entity {
    const LABELS: [&str; 4] = ["ALPHA", "BETA", "GAMMA", "DELTA"];
    let item = event.item.clone();
    ui! {
        Text(text: ${ LABELS[item.index() as usize % LABELS.len()] })
    }
}

#[compose]
fn rows_panel() {
    ui! {
        LazyList (height: 240, items: 100_u32, item_extent: Fixed::from_int(24))
        on CreateCell(create_row::callback())
    };
}
```

当单元格重新绑定到另一条数据时，其上未完成的指针捕获、焦点与待决输入会自动取消（不会打断外层列表正在进行的滚动拖拽）。预热完成后的日常滚动（包括隐藏与复用单元格）全程**零框架堆内存分配**。
