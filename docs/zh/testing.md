# 无头测试与输入仿真 {#testing}

Mirui 应用无需窗口系统或 GPU 驱动即可运行完整的集成测试：将 `App::headless(width, height)` 与确定性单调时钟、仿真输入调度（`SimulatedInput` 或 `SimTimeline`）以及像素回读（`App::snapshot` 与 `App::snapshot_widget`）组合使用，即可在标准 `cargo test` 中验证状态、布局、动画与绘制结果。

<MiruiSnippet recipe="sim-testing" label="SimTimeline 锚定回放" file="recipes.rs" height="160px">

<template #exercise>

点击 `Replay 3× Tap` 注入一段锚定在 `+1 Target` 按钮上的 `SimTimeline` 脚本。框架自带的 `sim_timeline_system` 会按节拍发出三次真实指针点击，完整走过命中测试与手势分发流水线。

</template>

</MiruiSnippet>

<ArchFlow kind="headless-testing" />

## 无头应用与确定性时钟 {#headless-app}

`App::headless(width, height)` 构建由内存软件帧缓冲驱动的 `App`（`FramebufSurface` + `SwRendererFactory`）。由于动画、弹簧、惯性滚动、定时器与输入仿真均从 `MonoClock` 读取单调时间，单元测试可直接通过 `AppBuilder::manual_clock()` 安装确定性手动时钟，并用 `app.advance_ms(ms)`（或纳秒级 `app.advance_clock_ns(delta_ns)`）实现零 `sleep` 的逐帧确定性推进：

```rust,ignore
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;

let mut app = App::builder(FramebufSurface::headless(320, 240))
    .manual_clock()
    .build();

let root = app.spawn_root().id();
// 将模型与视图挂载到 `root` 后渲染首帧：
assert!(!app.tick());
app.render().unwrap();

// 按 16 ms 步片推进一个 60 Hz 帧周期并仅重绘脏区：
app.advance_ms(16);
app.render_dirty().unwrap();
```

- `App::headless(width, height)` 默认使用 `.without_clock()`（普通 `app.tick()` 按固定 16 ms 推进）；首次调用 `app.advance_ms(ms)` 或 `app.advance_clock_ns(delta_ns)` 时会自动安装从 `0 ns` 起步的手动 `MonoClock`（如需接入外部时钟源可使用 `AppBuilder::clock(fn() -> u64)`）。
- 交互回归测试在首帧 `app.render().unwrap()` 之后应优先调用 `app.render_dirty().unwrap()`。`render_dirty()` 与真实屏幕/浏览器主循环走同一条局部脏区重绘路径，能够立刻暴露全帧 `render()` 会掩盖的漏写 `#[observe]` 或 `watch(...)` 订阅问题。
- `App::headless` 不依赖任何显示服务、SDL 动态库或浏览器环境，可直接在 CI 无头容器中运行。

## 使用 `MemoryTuiSurface` 进行无头 TUI 测试 {#headless-tui-testing}

启用 `feature = "tui"`（零终端、PTY 或 `std` 依赖）即可通过 `MemoryTuiSurface` 确定性地测试终端布局、CJK/Emoji 宽字符、亚像素图形、键盘焦点与 ANSI 差量输出：

```rust,ignore
use mirui::prelude::*;
use mirui::surface::{MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder};
use mirui::ui::widgets::Text;

let surface = MemoryTuiSurface::builder(40, 4)
    .color(TuiColor::TrueColor)
    .graphics(TuiGraphics::HalfBlock)
    .build();
let mut app = App::builder(surface).manual_clock().build();
let root = app.spawn_root().direction(FlexDirection::Column).id();
app.compose(root, |cx| {
    ui! {
        Column {
            Text ("Hello 你好 👍🏽", text_color: ColorToken::Primary)
        }
    };
});
app.advance_ms(16);
app.render().unwrap();

assert_eq!(app.backend.row_text(0), "Hello 你好 👍🏽");
assert!(!app.backend.last_ansi_frame().is_empty());

// 静止帧再次渲染输出 0 字节 ANSI 差量：
app.render().unwrap();
assert!(app.backend.last_ansi_frame().is_empty());
```

`MemoryTuiSurface` 提供 `grid()`（通过 `CellGrid::get(col, row)` 精确断言字符、前后景色、列宽与 `GlyphStyle`）、`row_text(row)`、`to_plain_text()`、`ansi_output()`、`last_ansi_frame()`、`cursor_position()`、`cursor_shape()`、`clipboard_text()` / `set_clipboard_text(...)` 以及 `insert_before(...)` / `scrollback()`。更多配置请参阅[终端（TUI）后端](tui-backend.md#headless-testing)。

## 使用 SimulatedInput 注入底层输入事件 {#simulated-input}

对于需要精确控制底层事件序列的回归测试（指针按下/移动/抬起突发序列、多指 ID、物理按键、旋钮刻度），可将 `SimCommand` 列表放入 `SimulatedInput` 资源并挂载 `sim_input_system::system()`：

```rust,ignore
use mirui::input::event::sim::{SimCommand, SimulatedInput, sim_input_system};
use mirui::surface::{InputEvent, PointerKind};

app.add_system(sim_input_system::system());
app.add_resource(SimulatedInput::new(vec![
    SimCommand::at(0, InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(40),
    }),
    SimCommand::after(40, InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(40),
    }),
]));
```

- `SimCommand::at(ms, event)` 按安装后的首个 tick 算起的绝对毫秒偏移触发；`SimCommand::after(ms, event)` 按上一条命令之后的相对延迟触发。
- 调用 `.looping(true)` 可循环回放脚本（适合长时间稳定性测试或演示录屏）；调用 `.with_root(entity)` 可指定独立的覆盖层根节点。
- `sim_input_system` 直接走与真实硬件表面相同的 `deliver_input` 和 `dispatch_pending_gestures` 分发链路。

## 使用 SimTimeline 编排高层交互脚本 {#sim-timeline}

`SimTimeline` 配合 `sim_timeline_system::system()` 用于编排多步骤交互流程（点击、带缓动拖拽、悬停移动、双指缩放、旋钮旋转、等待），并支持绑定实体矩形的百分比坐标，使脚本不受视口尺寸变化影响：

| 构造器 | 时序与生成事件 | 实体锚定行为 |
| --- | --- | --- |
| `SimAction::tap(point)` | 在 `100 ms` 内发出 `PointerDown` 与 `PointerUp` | `.on(entity)` 按 `ComputedRect` 解析 `Dimension::percent` |
| `SimAction::drag(from, to, duration_ms, ease)` | 按 `EaseFn` 插值发出 `PointerDown` → `PointerMove` → `PointerUp` | `.on(entity)` 将起止点映射在控件局部坐标内 |
| `SimAction::move_to(from, to, duration_ms, ease)` | 不按下直接移动指针，用于验证 `Hovered` 悬停态切换 | `.on(entity)` |
| `SimAction::pinch(center, from_dist, to_dist, ms, ease)` | 合成对称双指缩放手势 | `.on(entity)` 自动裁剪间距至控件边界内 |
| `SimAction::rotate_gesture(center, radius, a0, a1, ms, ease)` | 围绕 `center` 合成双指旋转手势 | `.on(entity)` 自动裁剪半径至控件边界内 |
| `SimAction::rotate(ticks, step_ms)` / `rotate_smooth(...)` | 按固定间隔或缓动分布发出编码器/表冠刻度 | 全局事件（忽略 `.on`） |
| `SimAction::rotary_click()` | 按下并抬起 `KEY_ROTARY_PRESS`（持续 `50 ms`） | 全局事件 |
| `SimAction::wait(ms)` | 暂停脚本推进，等待弹簧与补间动画自然收敛 | 全局事件 |

```rust,ignore
use mirui::anim::ease;
use mirui::input::event::sim::{SimAction, SimTimeline, sim_timeline_system};

app.add_system(sim_timeline_system::system());
app.add_resource(SimTimeline::new(vec![
    SimAction::tap((Dimension::percent(50), Dimension::percent(50))).on(button_entity),
    SimAction::wait(200),
    SimAction::drag(
        (Dimension::percent(15), Dimension::percent(50)),
        (Dimension::percent(85), Dimension::percent(50)),
        300,
        ease::ease_out_cubic,
    )
    .on(slider_entity),
]));
```

## 视觉快照与单控件像素断言 {#snapshots}

`App` 提供两个无需自定义表面样板的像素回读接口：

- **`App::snapshot(&mut self)`**：执行一帧渲染并返回 `Result<Option<Texture<'static>>, RenderError>`，包含后端原始格式（`App::headless` 下为 `RGBA8888`）的完整物理帧缓冲。未挂载根节点时返回 `Ok(None)`。
- **`App::snapshot_widget(&mut self, entity)`**：将单个控件的离屏渲染输出拷贝为独立的 `Texture<'static>`。若该实体原本未挂载 `OffscreenRender`，方法会临时附加、完成渲染、克隆纹理并自动清理临时组件；调用前需配置离屏池预算（`AppConfig::desktop()` 默认 `64 MiB`，可通过 `AppConfig::offscreen_pool_budget` 调整）。

```rust,ignore
let mut app = App::builder(surface)
    .config(AppConfig::default().offscreen_pool_budget(256 * 1024))
    .build();
let card_entity = mount_card(&mut app);
let frame = app.snapshot()?.expect("root mounted");
let pixels = frame.read_pixels()?;
let center = pixels.get_pixel(160, 120);
assert_ne!(center, Color::rgb(0, 0, 0));

// 隔离抓取单个控件快照：
let card_tex = app.snapshot_widget(card_entity)?.expect("offscreen output");
assert_eq!(card_tex.width(), 160);
```

## 交互场景验收清单 {#verification-checklist}

- **可见性与边界**：在宽屏与窄屏视口下调用 `app.render()`，断言所有交互控件的 `ComputedRect` 宽高未坍塌且完全落在 `(0..width, 0..height)` 内。
- **脏区一致性**：在仿真点击前后分别抓取 `app.snapshot()`，期间严格调用 `app.render_dirty()` 而非全量 `app.render()`，验证自定义 `#[view]` 画布内部与被点按钮之外的区域均有像素变化。
- **动效演进验证**：以 `16 ms` 步长推进 `MonoClock`，验证飞行中帧与起始帧、收敛终帧均不相同，并在飞行中途再次点击验证平滑折返（retarget）。
- **明暗双主题覆盖**：分别在 `app.set_theme("light")` 与 `app.set_theme("dark")` 下执行布局和快照测试，提前暴露硬编码颜色在暗色底板上不可见的问题。

关于 Mirui 仓库自身的四层测试金字塔、`src/` 零测试外置规范、集成测试分组及 `cargo xtask ci test-layout` 门禁，请参阅[自动化测试架构与编写规范](./test-architecture.md)。
