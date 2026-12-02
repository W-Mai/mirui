# 页面导航与物理动效 {#navigation-paths}

<ArchFlow kind="navigation-motion" />

## 跟随控件几何边界 (`FollowBounds`) {#following-widget-bounds}

将 `FollowBounds` 挂载到任意控件上，即可让它自动环绕定位到另一个目标控件周围。它使用布局阶段准备好的 `LayoutGeometry` 输出（含滚动偏移与几何变换），将目标矩形映射至跟随者父容器的局部坐标系。跟随者自身不占用 Flex 空间，其内部子节点仍保留常规布局与内边距。

<MiruiSnippet recipe="spring" label="FollowBounds" file="recipes.rs" height="240px">

<template #exercise>

在 `MCU`、`Desktop` 与 `Web` 三个不同宽度的按钮间快速连点，观察 `FollowBounds` 如何在半途带着当前速度平滑折返并自适应目标宽度。

</template>

</MiruiSnippet>

```rust
use mirui::prelude::*;
use mirui::ui::widgets::FollowBounds;

#[compose]
fn selection() {
    ui! {
        View (width: 240, height: 120) {
            View (id: "selected", width: 80, height: 40, bg_color: Color::rgb(30, 70, 120))
            View (border_width: 2, border_color: Color::rgb(80, 160, 240)) [
                FollowBounds::new(id("selected")).with_outset(3),
            ]
        }
    };
}

let mut app = App::headless(240, 120);
app.with_default_widgets();
let root = app.spawn_root().id();
app.compose(root, selection());
app.render().unwrap();
```

`with_content(true)` 选取目标扣除已解析内边距后的内容框；`with_outset(value)` 向外扩张映射矩形（负数向内收缩）；`with_offset(x, y)` 在跟随者父容器逻辑坐标系中附加平移偏移。若目标存在旋转，会映射为轴对齐外接矩形而非贴合任意旋转轮廓。

跟随者同时遵循自身祖先裁剪区与目标祖先裁剪区。当目标隐藏、已删除、未挂载、成环或无法映射时，跟随者在关系恢复合法前对绘制、输入与输出读取保持不可用（指向自身或自身子树内的目标均视为成环）。移除 `FollowBounds` 会恢复原本书写的 `Style`，该组件从不覆写原始样式。按需注册控件时使用 `follow_bounds::view()`，或通过 `with_default_widgets()` 自动包含。

默认情况下边界立即更新；加上 `.with_transition(mirui::anim::SNAPPY)` 或传入 `TweenConfig` 即可为位置与尺寸变化启用动画。首次有效定位与从不可用目标恢复时均立即到位。途中切换目标（retargeting）保留各轴当前显示位置，弹簧过渡还会保留当前速度。渲染与命中测试均使用当前显示边界并裁剪至源视口。`transition: None` 或零时长立即切换。仅启用动画的跟随者才在开启动画时分配运动组件存储，后续推进与重定向原地复用。

### 在测试中模拟近场联机 {#simulating-proximity-in-tests}

Gallery 的 **Nearby**（`nearby_demo`）在一个本地掌机游戏启动器中综合展示了 `FollowBounds`、方向性 `PageView` 卡组滑动与保留式模态浮层，并配套确定性近场/联机状态模拟检查器（按 `F2` 或点击 Web 画布上方的 **Simulate** 展开）：

| 模拟控制 / 联机流程 | 快捷键 / 触发入口 | 行为与状态契约 |
| --- | --- | --- |
| **展开/收起模拟检查器** | `F2` / Web `Simulate` | 在 640×480 启动器左侧展开 300 px 宽的可滚动检查器面板，不改变应用业务状态 |
| **联机流程与 9 组预设用例** | 按 `J` 或长按 `X` / 检查器 | 覆盖创建/加入房间、本地匹配、局域网与直连等 9 组预设（成功、连接/恢复失败、有/无房间、重连中、远端关闭、无匹配、不支持） |
| **单步推进与本地确认** | `Deliver reply` / `Local A` / `Local B` | `Deliver reply` 附带预期结果提示推进单步远端响应；`Local A` / `Local B` 驱动房主审批与开始确认 |
| **状态门控故障注入** | 故障按钮 / `Repeat case` / `Stop case` | 按当前阶段注入失败、超时、房主拒绝、远端离开、断线或恢复结果；`Repeat case` 重跑当前用例，`Stop case` 恢复原启动器位置 |
| **目录与卡组导航快捷键** | `Tab` / `K` / `Y` / `X` | `Tab` 切换收藏夹与保留目录；`K` 打开设置与搜索软键盘；`Y` 排序/搜索/切换主题；`X` 松手启动、长按进入联机（途中导航则取消） |

Nearby 默认启用森林色板（可在设置中切换森林、日落与夜色），在导航与联机状态切换时播放十种内置音效；联机弹窗覆盖在下方保留的浏览器之上并在共享离屏预算内缓存模态背景，退出工具或结束模拟后会精确恢复目录滚动位置与选中项。

## 交互式演示 (`page_studio` 与 `nearby`) {#interactive-example}

Page Studio 作为 `page_studio` 收录于 Gallery 的 Showcase 展区：其收藏夹、地点详情与笔记编辑器演示栈式导航与保留控件，场景面板演示 `PageView`。工具栏将 `None`/`Slide`/`Fade` 效果与 `Tween`/`Spring` 运动解耦：`Tween` 提供 300 ms 的 `Linear`、`Ease out` 与 `Ease in-out`，`Spring` 提供 `Smooth`、`Snappy`、`Bouncy` 与 `Interactive`。Follow Bounds 面板利用 `FollowBounds` 在三枚不同宽度的按钮间移动独立外框，每次点击都应用工具栏当前的运动算法与预设：

```sh
cargo run -p gallery --example page_studio_demo
cargo run -p gallery --example page_studio_demo --no-default-features --features wgpu
```

使用 SDL、SDL-GPU 或 WGPU 运行 Nearby：

```sh
cargo run -p gallery --example nearby_demo
cargo run -p gallery --example nearby_demo --no-default-features --features sdl-gpu
cargo run -p gallery --example nearby_demo --no-default-features --features wgpu
```

## 导航路径状态 (`NavigationPath<R>`) {#navigation-state}

`NavigationPath<R>` 是保存已压入路由目标（pushed destinations）的可观察模型。根页面本身不计入路径栈；可通过 `App::add_model` 独立注册，或作为拥有子模型字段嵌入父模型：

```rust
use mirui::app::App;
use mirui::ui::widgets::navigation::NavigationPath;

#[derive(Clone)]
enum Route {
    Devices,
    Device(u32),
}

let mut app = App::headless(320, 240);
let path = app
    .add_model(NavigationPath::<Route>::with_capacity(8))
    .finish();

path.push(Route::Devices).unwrap();
path.push(Route::Device(7)).unwrap();
assert_eq!(path.len(), 2);
path.pop().unwrap();
assert_eq!(path.len(), 1);
path.clear().unwrap();
assert!(path.is_empty());
```

`len()`、`is_empty()` 与 `revision()` 均可被观察。成功的结构变更会发布模型观察通知（含所属父模型上的派生值）；从空路径移除不发布变更。`with_capacity(n)` 预先准备最多 `n` 个路由槽位，`push` 将路由移入预备存储而不扩容或克隆（相等的目标视作独立条目），`pop` 与 `clear` 保留既有容量；被拒绝的变更保持路径原样不变。

## 保留状态的导航栈 (`NavigationStack`) {#retained-navigation-stacks}

`NavigationStack` 将路径绑定到页面工厂：其直接子节点即为根页面，工厂负责构造每个压入目标。每种路由类型只需调用一次 `navigation::view::<Route>()`（无需按页面重复注册）；多个独立导航区使用各自独立的路径实例：

<MiruiSnippet recipe="nav-stack" label="NavigationStack" file="recipes.rs" height="220px">

<template #exercise>

点击 `Push Devices →` 与 `Inspect #7 →` 连续压入两层路由，再点 `← Pop one` 或 `Clear root` 滑回上一层。

</template>

</MiruiSnippet>

```rust
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};
use mirui::ui::widgets::navigation::{self, CreatePage, NavigationPath, NavigationStack, PageTransition};
use mirui::anim::SMOOTH;

#[derive(Clone, Copy)]
enum Route { Devices, Device(u32), Settings }

#[compose]
fn shell(path: model!(NavigationPath<Route>)) -> Entity {
    ui! {
        NavigationStack(path: path.clone(), grow: 1.0,
            transition: PageTransition::slide(SMOOTH)) {
            Column(grow: 1.0) {
                Text("Home")
                Button(height: 40) [Text::label("Devices")]
                on Tap { path.push(Route::Devices).unwrap(); }
                Button(height: 40) [Text::label("Settings")]
                on Tap { path.push(Route::Settings).unwrap(); }
            }
        } on CreatePage(create_page::callback(path))
    }
}

#[event]
fn create_page(event: event!(CreatePage<Route>), path: model!(NavigationPath<Route>)) -> Entity {
    match *event.route() {
        Route::Devices => ui! { devices(path) },
        Route::Device(id) => ui! { detail(path, id) },
        Route::Settings => ui! { settings(path) },
    }
}

#[compose]
fn devices(path: model!(NavigationPath<Route>)) -> Entity {
    ui! {
        Column(grow: 1.0) {
            Text("Devices")
            Button(height: 40) [Text::label("Device 7")]
            on Tap { path.push(Route::Device(7)).unwrap(); }
            back(path)
        }
    }
}

#[compose]
fn detail(path: model!(NavigationPath<Route>), id: u32) -> Entity {
    ui! {
        Column(grow: 1.0) {
            Text(text: format!("Device {id}"))
            back(path)
        }
    }
}

#[compose]
fn settings(path: model!(NavigationPath<Route>)) -> Entity {
    ui! { Column(grow: 1.0) { Text("Settings") back(path) } }
}

#[compose]
fn back(path: model!(NavigationPath<Route>)) -> Entity {
    ui! {
        Button(height: 40) [Text::label("Back")]
        on Tap { path.pop().unwrap(); }
    }
}

fn main() {
    let mut app = App::headless(320, 240);
    app.with_default_widgets();
    app.with_widget(navigation::view::<Route>());
    let root = app.spawn_root().id();
    let path = app.add_model(NavigationPath::with_capacity(8)).finish();
    app.compose(root, shell(path.clone()));
    app.render().unwrap();
    path.push(Route::Devices).unwrap();
    app.render().unwrap();
    path.push(Route::Device(7)).unwrap();
    app.render().unwrap();
    path.pop().unwrap();
    app.render().unwrap();
}
```

返回已访问条目时会原样恢复其既有控件与滚动位置。隐藏页面不接收输入，重新显示后自动恢复响应式效果；应用级系统保持安装，已弹出条目会释放其页面子树。初始即包含多层深路径时仅构造当前可见目标，未访问的祖先页面直到首次露出时才惰性构造。单个路径实例只能驱动一个活跃导航栈，重复绑定会记录警告并停留在根页面。

页面构造允许分配（含克隆自有路由载荷），而路径变更与未变页面协调复用预备框架存储。页面工厂失败时保留当前显示页面且不会每帧盲目重试，待下一次路径修订或替换工厂后再允许重试；导航不会替换应用根节点或共享模型。

## 受应用状态直接驱动的单页视图 (`PageView`) {#pages-selected-by-application-state}

`PageView` 直接跟随应用状态值切换页面而不维护历史栈。为每种路由类型注册一次 `page_view::view::<Page>()` 并提供返回新页面根实体的 `CreatePage` 回调：路由值相等时保留现有子树，值变化时先构造新子树再退役旧子树；构造失败保留当前页面，直到选中值或工厂变更前不再重试：

<MiruiSnippet recipe="nav-pageview" label="PageView" file="recipes.rs" height="210px">

<template #exercise>

点击 `Overview`、`Metrics` 或 `Logs` 修改 `session.page()`，驱动 `PageView` 切换当前子页面。

</template>

</MiruiSnippet>

```rust
use mirui::prelude::*;
use mirui::ui::widgets::Text;
use mirui::ui::widgets::page_view::{self, CreatePage, PageView};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page { Home, Settings }

#[model]
struct Session {
    #[observe]
    page: Page,
}

#[model]
impl Session {
    fn show_settings(&mut self) { self.page = Page::Settings; }
}

#[event]
fn create_page(event: event!(CreatePage<Page>)) -> Entity {
    match event.route() {
        Page::Home => ui! { Text("Home", grow: 1.0) },
        Page::Settings => ui! { Text("Settings", grow: 1.0) },
    }
}

#[compose]
fn panel(session: model!(Session)) -> Entity {
    ui! {
        PageView(page: ${ session.page() }, grow: 1.0)
        on CreatePage(create_page::callback())
    }
}

fn main() {
    let mut app = App::headless(320, 240);
    app.with_default_widgets();
    app.with_widget(page_view::view::<Page>());
    let root = app.spawn_root().id();
    let session = app.add_model(Session { page: Page::Home }).finish();
    app.compose(root, panel(session.clone()));
    app.render().unwrap();
    session.show_settings();
    app.render().unwrap();
}
```

非宏组合可使用 `PageView::new(page)`；其 `page` 字段存储 `Option<R>`（`None` 表示不选页面，DSL 中可直接传入 `R`）。路由类型仅需实现 `Clone + PartialEq`，无需 `Default`。页面构造允许分配，选中值未变时不克隆路由也不重建控件；工厂同样支持内联闭包与 `on CreatePage { ... }` 形式。

## 页面转场动画 (`PageTransition`) {#page-transitions}

```rust
use mirui::anim::{BOUNCY, Easing, INTERACTIVE, SNAPPY, Transition, TweenConfig, ease};
use mirui::types::Fixed;
use mirui::ui::widgets::navigation::{PageDirection, PageTransition};

const MOVE: TweenConfig = TweenConfig::new(300, &ease::OUT_CUBIC);
let slide = PageTransition::slide(MOVE);
let returning = PageTransition::slide(MOVE).with_direction(PageDirection::Backward);
let fade = PageTransition::fade(BOUNCY);
let custom = PageTransition::custom(
    SNAPPY.slide_px(0, 24).scale(Fixed::from_f32(0.96)).fade(),
    INTERACTIVE.scale(Fixed::from_f32(0.96)).fade(),
);

fn custom_progress(t: Fixed) -> Fixed { t * t }
static CUSTOM: Easing = Easing::new(custom_progress);
let config: Transition = TweenConfig::new(240, &CUSTOM).into();
let mut motion = config.motion(Fixed::ZERO, Fixed::ONE);
motion.tick(16);
config.retarget(&mut motion, Fixed::from_int(2));
```

两种容器均支持通过 `transition: ${ expression }` 响应式绑定转场配置：改动作用于后续转场，正在运行中的运动保留原有配置与速度。

`FollowBounds::with_transition` 与 `PageTransition::slide` / `fade` 共用 `anim::Transition` 配置（`Transition::Tween(TweenConfig)` 或 `Transition::Spring(SpringConfig)`，两者均可直接 `.into()` 转换）。`TweenConfig::new(300, &ease::OUT_CUBIC)` 指定 300 ms 补间，`SMOOTH`、`SNAPPY`、`BOUNCY`、`INTERACTIVE` 为内置弹簧预设。配置负责创建与重定向底层 `Motion` 状态，页面效果决定如何将其值应用到子树上。

`FollowBounds` 在绘制与输入前的布局准备阶段通过已注册 `View` 协调更新：位置与裁剪变化复用既有布局，尺寸变化经有界布局循环收敛；非活跃关系计划释放存储，隐藏关系保留空计划且不反复分配。

`PageView` 和 `NavigationStack` 均接受 `PageTransition::slide(config)`、`PageTransition::fade(config)` 和 `PageTransition::custom(enter, exit)`。滑动与淡化为页面对共用同一条补间或弹簧曲线。自定义转场有独立的 `Presence` 姿态与曲线：进场页面从起始姿态回到静止姿态，退场页面从静止姿态移到退场姿态。默认配置是 `PageTransition::None`。首次挂载、即时转场配置和 `MotionPolicy::Reduced` 都会立即切换页面。转场期间启用减少动效策略会立即结束当前切换。

使用 `PageTransition::slide(config).with_direction(PageDirection::Backward)` 可令新页从左滑入、旧页向右滑出（`Forward` 相反），显式方向覆盖容器自动方向。建议将完整配置绑定在 `transition: ${state.transition()}` 中，并在同一模型操作里同步更新页面与方向。仅改变方向不会替换页面或扰动活跃转场对；折返活跃对中的任一页会重定向现有运动，排队中的第三页在开始转场时读取最新配置；方向设置只用于滑动转场。默认情况下，导航栈压栈与返回时的滑动方向相反，`PageView` 默认向前滑动。

配置未变且目标重复时不会重启运动。补间重定向从当前显示值出发重新走完完整时长且不继承速度；弹簧重定向同时保留位置与速度；切换算法则从当前显示值启动新运动。页面容器在折返期间保持活跃转场配置（属性变动对下一次转场生效），`FollowBounds` 则将配置改动直接应用到当前运动。循环与乒乓模式保留给普通动画，不用于有限转场。

滑动与淡化在共享运动结束时完成，自定义转场则等两条运动都结束。切回正在退场的页面时，两个页面从当前显示姿态反向过渡，页面子树保持挂载。期间的其他目标变更仅保留最新目标待当前对结束后启动。转场中的两页均拒绝输入，完成后由当前页恢复接收。页面局部变换保持完好，滑动偏移随当前容器尺寸自适应；`slide` 在裁剪视口内保留过冲，`fade` 仅裁剪合成不透明度。

滑动和仅含变换的自定义姿态无需像素缓冲。淡化自动合成两棵页面子树，自定义转场则自动合成姿态中声明了透明度的页面。离屏池预算由 `app.with_offscreen_pool_budget(bytes)` 配置。以 1 倍缩放捕获两张 `W × H` 的 RGBA 纹理需要 `8 × W × H` 像素字节，另计元数据与其他保留的输出。预算不足或后端不支持合成时，立即切换页面并记录警告。

滑动页面会保留未变化的局部离屏内容；在另一离屏捕获内移动缓存子节点会使外层捕获失效，修改子节点内容则同时使内外两者失效；脏区查询保留待决脏区而不重建未变纹理。
