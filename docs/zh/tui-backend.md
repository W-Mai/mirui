# 终端（TUI）后端 {#tui-backend}

<script setup>
import TerminalExample from '../.vitepress/theme/manual/TerminalExample.vue';
</script>

用 `ui!` 写表格、编辑器和命令面板。mirui 把组件画到字符格上，处理键盘和鼠标输入，并且只向终端发送变化的内容。

<details>
<summary>后端接口与支持的控件</summary>

`mirui` 将终端作为一等 [`Surface`](https://docs.rs/mirui/latest/mirui/surface/trait.Surface.html) + [`Renderer`](https://docs.rs/mirui/latest/mirui/render/trait.Renderer.html) 后端实现。应用作者照常使用高层 `ui!`、`#[model]`、`#[system]`、`Canvas`、`TextInput`、`CodeEditor`、`Scroll` + `Scrollbar`、`Table`、`SplitPane`、`Popover`、`TreeProjection`、`Spinner`、`Divider`、`TabBar`、`HelpBar` 与 `AppLayer::Top` 模态层编写界面——无需直接操作 `World` 或手拼 ANSI 转义序列。

</details>

<TerminalExample />

## Feature 与 Surface {#features-and-surfaces}

| Cargo Feature | 额外依赖 | Surface | 适用场景 |
| --- | --- | --- | --- |
| `tui` | 无（`no_std + alloc`；`TuiColor::Auto` 仅在启用 `std` 时读取 `std::env`，`no_std` 下默认 `TrueColor`） | `MemoryTuiSurface` | 无头确定性字符网格、ANSI 差量输出、快照测试、SSH / 虚拟终端桥接 |
| `crossterm` | `crossterm`（`0.29`）+ `std` + `tui` | `CrosstermSurface` | 实机终端（macOS / Linux / Windows），支持 Raw Mode、SGR 鼠标、Kitty 键盘协议、DEC Mode 2027、OSC 52 与 Panic 安全恢复 |

两个 Surface 均通过 `DefaultRenderer` 自动配对 `TuiRendererFactory`，其 `default_fonts()` 会自动安装 `TerminalFontProvider`（由 `textflow::unicode` 驱动，零外部字体文件）。

## 快速上手 {#quick-start}

```rust,no_run
use mirui::app::App;
use mirui::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
use mirui::prelude::*;
use mirui::surface::{CrosstermSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder};
use mirui::ui::layout::FlexDirection;
use mirui::ui::theme::{ColorToken, Theme};
use mirui::ui::widgets::Text;

fn main() -> std::io::Result<()> {
    let surface = CrosstermSurface::builder()
        .color(TuiColor::Auto)
        .graphics(TuiGraphics::HalfBlock)
        .open()?;

    let mut app = App::builder(surface)
        .theme(Theme::dark())
        .max_fps(60)
        .build();
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    let root = app.spawn_root().direction(FlexDirection::Column).id();
    app.compose(root, |cx| {
        ui! {
            Column (padding: (1, 0), border_width: 1, border_color: ColorToken::Outline, gap: 1) {
                Text ("mirui TUI", text_color: ColorToken::Primary)
                Text ("你好世界 👍🏽 · 按 Ctrl+C 退出")
            }
        };
    });
    app.run();
    Ok(())
}
```

运行内置的 3 页签交互式 Workbench 示例——**Telemetry**（60 FPS 实时多通道波形、1:1 正圆 Donut 仪表盘、延迟直方图与交互控件）、**Code**（可编辑 `CodeEditor`，内置 Rust 语法高亮、软换行、撤销/重做、实时 Rust 迷你分析器驱动的诊断波浪线与左侧变更条、通过 `Popover::at_caret` 光标锚定的自动补全与 LSP 悬停卡片、`TreeGuides` 资源树及共享文档 `TextInput`），以及 **Tasks & Logs**（响应式任务清单、滚动日志与 `AppLayer::Top` `FocusScope::modal()` 模态命令面板）：

```sh
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --braille
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --kitty
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --inline 24
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --tab 1 --fps 60
```

## 坐标系统与像素纵横比 {#coordinate-systems-and-aspect-ratio}

`TuiOptions::metrics` 控制逻辑坐标与终端字符格的映射方式：

- **`CellMetrics::Native`（默认）**：`1×1` 逻辑单位即 `1` 个终端字符格。`padding`、`gap`、`frame` 和 `height` 直接以列数/行数书写（`1` 行文本 = `1` 行高度）。
- **`CellMetrics::VIRTUAL_8X16`**：每格映射为 `8×16` 逻辑像素，便于现有像素布局不改代码直接运行。
- **相对字体排版单位（`Dimension::Em`）**：`1.em()` / `Dimension::em(n)` / `Dimension::em_f32(f)` 按节点继承的 `line_height` 解析（TUI `Native` 下为 `1` 行，GUI 下为 `font_size * line_height`），让跨后端共享布局自然缩放而无需区分后端写死像素。

由于终端字符格通常高大于宽（约 `1:2`），`CrosstermSurface` 会通过非阻塞 `TIOCGWINSZ` 探测实机字符格纵横比（`xpixel / ypixel`，探测不到时回退 `0.5`）并发布到 `DisplayInfo::pixel_aspect`。带 `view_box` 的 `Canvas`、`Icon` 和矢量 `Image` 会自动按 `DisplayInfo::effective_pixel_aspect()` 补偿，使圆形、圆弧和图标在 GUI、HalfBlock 和 Braille 下都保持 1:1 正圆：

```rust,ignore
Canvas (frame: (32, 5), view_box: (240, 100), fit: CanvasFit::Contain)
```

> [!NOTE]
> `mirui` 采用 CSS `border-box` 盒模型：`border_width: 1` 会自动向内预留 1 格边框。由于终端字符格约为 `1:2` 高窄比例且框线居中（水平线下方已自带半行留白），带 1 格边框的常规面板使用 `padding: (1, 0)` 即可获得视觉 1:1 均匀的内边距（宽松弹窗可用 `padding: (2, 1)`）。需要零布局重排的选中高亮框，或在 `CellMetrics::Native` 下使用不挤占内容、不与邻框拼合的粗线/双线强调框（`outline_width: 2` / `3`）时，请使用 `outline: (color, width)`（详见[组合与样式](./composition.md#layout-containers-and-sizing-shorthands)）。同时 `Switch`、`Checkbox`、`Slider`、`ProgressBar` 会按继承的 `line_height` 与 `DisplayInfo::effective_pixel_aspect()` 自动推导默认固有尺寸，无需手写 `frame` 也能在 GUI 与 1×1 TUI 下保持合理比例。

## 亚像素图形与色彩分级 {#subcell-graphics-and-color-tiers}

| `TuiGraphics` 模式 | 单格分辨率 | 适用场景 |
| --- | --- | --- |
| `HalfBlock`（默认） | `1×2` TrueColor（`▀`） | 彩色图表、平滑仪表盘、柱状图、矢量徽章 |
| `Braille` | `2×4` 单前景点阵（`⠀`–`⣿`） | 高密度折线/波形图、精细曲线、极低 ANSI 带宽 |
| `Kitty` | 原生像素 APC（`ESC _ G`） | Kitty / Ghostty / WezTerm 下高清 RGBA `Image` 透传（不支持终端与矢量绘制自动回退至 `HalfBlock`） |
| `Sixel` | 原生像素 DCS（`ESC P q`） | Sixel 终端下 216 色 RLE 位图 `Image` 透传（不支持终端与矢量绘制自动回退至 `HalfBlock`） |
| `Placeholder` | 线框 + `IMG` 占位 | 不支持块元素或盲文字符的纯文本终端 |
| `Off` | 跳过矢量绘制 | 纯文本监控面板 |

未缩放的常规 UI 控件（`ProgressBar`、`Slider`、`TabBar`、`Button`、`Switch`、`Checkbox`）即便在 `Braille` 模式下也保持整格纯色渲染；缩放的 `Canvas::view_box` 与圆角矢量图形则走常驻 `<= 64 KB` 缓冲区的亚像素光栅化管线（稳态零堆分配）。

`TuiColor` 支持 `Auto`（自动识别 `$COLORTERM`、`$TERM`、`$NO_COLOR`）、`TrueColor`、`Ansi256`、`Ansi16` 与 `Monochrome`，受限终端可配合 `Theme::ansi16()` 或 `Theme::monochrome()` 使用。

## 视口模式与 Shell 挂起 {#viewport-modes-and-shell-handoff}

- **`TuiViewport::Fullscreen`（默认）**：进入备用屏幕缓冲区，退出或发生 Panic 时自动恢复原终端状态。
- **`TuiViewport::inline(rows)`**：直接在当前命令提示符下方预留 `rows` 行绘制，不清空终端历史 scrollback，退出时自动将光标停靠在内联区域下方。
  - **`resize_inline(rows)`**：运行期动态伸缩内联视口高度（如随自动增高 `TextInput` 或临时选择器展开/收起），收缩时自动清除释放的尾部行。
  - **`insert_before(&[&str])`**：将已完成的历史行（对话回复、构建日志、Diff）永久刷入内联视口上方的终端原生 scrollback（无头测试可通过 `MemoryTuiSurface::scrollback()` 断言）。
- **外部子进程交接**：`CrosstermSurface` 实现了 `Surface::{on_suspend, on_resume}` 并接管 `SIGTSTP`/`SIGCONT`。调用外部交互程序（如 `$EDITOR`、`git diff`）时用 `app.while_suspended(|| ...)` 包裹即可安全释放 Raw Mode 并在返回后恢复重绘。

## 跨后端工作台组件与能力 {#cross-backend-widgets}

所有高层工作台组件在 GUI、Web、嵌入式（`no_std + alloc`）与 TUI（`CellMetrics::Native` 框线/盲文渲染）间共用同一套声明式语义：

- **`Scrollbar`**：通过组件挂载到任意 `Scroll`（`Scroll [Scrollbar::vertical()]`），由 `PaintPhase::AfterChildren` 绘制；默认采用布局零抖动的 `Reserve` 预留槽位（也支持 `Overlay` 悬浮模式），开放 `.custom_paint()` 钩子与纯几何函数 `Scrollbar::geometry(...)`。
- **`Divider` 与 `SplitPane`**：带可选居中标签的水平/垂直分隔线（`Divider`），以及防溢出双栏可调分割容器（`SplitPane`），支持鼠标拖拽、双击复位、键盘方向键调整及单侧 `Hidden` 自动折叠。
- **`ListSelection` 与 `Table`**：挂载在 `LazyList` 和虚拟化多列 `Table` 上的单/多选能力（`ListSelection`），具备 O(1) 槽位局部失效、键盘导航与自动滚动可见；`Table` 支持固定表头、排序状态和与滚动条对齐的列宽解析。
- **`Popover`**：跨层（`AppLayer::Top`）锚定浮层，支持锚定到 `Entity`、`Caret(Entity)`（配合 `TextEditing::caret_rect()`）或 `Point`，内置 12 方向定位、视口翻转/钳位与可配置 `DismissPolicy`。
- **`TreeProjection`、`TreeGuides`、`TreeNavigation` 与 `Spinner`**：基于 `LazyList` 的扁平虚拟化树投影与连接线（TUI 下绘制 `├─`/`└─`/`│ `），以及由 `MonoClock` 驱动的紧凑活动指示器 `Spinner`（GUI 旋转圆弧 / TUI 盲文点阵 `⠋⠙⠹…`）。
- **`TextInput` 自动增高、`CodeEditor` 与高层配方**：`TextInput` 支持 `max_rows` / `.with_auto_grow(min, max)` 随内容自动扩展后再切换滚动；`CodeEditor` 提供虚拟化语法高亮、软换行、多光标编辑与诊断波浪线（详见[文本编辑与输入法](text-editing.md#code-editor)）。`mirui::ui::widgets::recipes` 中的纯状态配方（`PickerFilter`、`fuzzy_score`、`ToastQueue`、`ToastEntry`、`ToastTone`）以稳态零堆抖动保持模糊命令面板与定时轻提示的声明式状态。
- **`KeymapPlugin` 与 `HelpBar`**：支持作用域隔离的 1–3 键和弦（如 `g g`、`Space f f`）、超时与 `Escape` 取消，发出 `KeymapTriggered` 通知并与底栏 `HelpBar` 实时联动。

## 输入、CJK/Emoji、剪贴板与 60 FPS 帧控 {#input-unicode-clipboard-and-pacing}

- **CJK / Emoji 宽字符防漂移**：`TerminalFontProvider` 与 `DoubleCellGrid`（每格仅 20 字节）基于 `textflow::unicode::CellWidth` 精确计算中文、全角标点、肤色修饰、ZWJ 组合、国旗和键帽宽度；在支持的终端（Kitty、WezTerm、Ghostty、Foot、Contour）自动启用 DEC Mode 2027，同时 `AnsiDiffEncoder` 内置列漂移防火墙，在终端相关簇之后强制重定位光标，避免老终端错位。
- **双轨输入与协议**：自动协商 Kitty 键盘协议、Bracketed Paste、窗口焦点事件与 SGR 鼠标点击/拖拽/滚轮。可打印 ASCII 同步发出 `Key`（快捷键/Vim 组合键）与零分配 `TextCommitted`；中文输入法与组合 Emoji 突发序列自动原子合并。
- **富文本与 LSP 波浪线**：`TextSpan` 样式直接映射至 SGR 粗体、暗淡、斜体、删除线以及彩色下划线/波浪线（`CSI 4:3 m` + `CSI 58:2:r:g:b m`）。
- **剪贴板**：`write_clipboard` 发送 OSC 52（自动识别 `$TMUX` 并包裹 DCS 透传）并在进程内缓存纯文本，使 `read_clipboard` 在终端禁用 OSC 52 读取时仍能完成应用内复制/粘贴闭环。
- **60/120 FPS 与空闲零功耗**：`AnsiDiffEncoder` 用 DEC 2026 同步帧包裹非空更新，静止帧输出 0 字节；`CrosstermSurface` 配合 `AppBuilder::max_fps(60)` 可稳定跑满 60–120 FPS，连续两帧无变化后自动切入可中断空闲休眠（~0% CPU，按键毫秒级唤醒）。

## 无头测试 {#headless-testing}

`MemoryTuiSurface` 仅需 `feature = "tui"`（无终端/PTY 依赖），提供 `grid()`、`row_text(row)`、`to_plain_text()`、`ansi_output()`、`last_ansi_frame()`、`cursor_position()` 与 `clipboard_text()`：

```rust,ignore
use mirui::app::App;
use mirui::surface::MemoryTuiSurface;
use mirui::ui;
use mirui::ui::widgets::Text;

let mut app = App::new(MemoryTuiSurface::new(40, 4));
let root = app.spawn_root().id();
app.compose(root, |cx| {
    ui! { Text ("Hello 你好 👍🏽") };
});
app.render().unwrap();
assert_eq!(app.backend.row_text(0), "Hello 你好 👍🏽");
```
