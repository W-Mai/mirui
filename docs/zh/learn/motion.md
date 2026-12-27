---
pageClass: tutorial-page
aside: false
---

# 加上过渡动画

界面里的过渡动画经常会在中途被打断：进度条滑到一半时用户又点了一下，或者在宽度不同的筛选标签之间快速切换。这一章给顶部进度条加上可中途折返的补间（`Tween`），并用弹簧（`Spring`）驱动筛选栏的选中外框。

## 属性过渡 {#property-transitions}

把目标值保存在模型里，通过 `animate:` 声明控件如何过渡到目标。响应式属性首次挂载时立即取初始值，以后的更新从当前显示值出发。动画尚未结束时，也可以平滑转向新目标。

常用的弹簧预设有 `SMOOTH`、`SNAPPY`、`BOUNCY` 和 `INTERACTIVE`。用 `Transition::tween(180, &ease::OUT_CUBIC)` 指定时长与缓动曲线，或用 `Transition::spring(300, Fixed::from_ratio(38, 256))` 指定弹簧的毫秒时长与回弹系数。

```rust,ignore
const CARD: StylePreset = style! {
    bg_color: ColorToken::Surface,
    border_radius: 8,
    animate: (bg_color = SNAPPY, border_radius = INTERACTIVE),
};

#[compose]
fn card(model: model!(CardModel)) -> Entity {
    ui! {
        View (
            style: CARD,
            bg_color: ${ if model.active() { ColorToken::Primary } else { ColorToken::Surface } },
            scale: ${ if model.active() { 1.0 } else { 0.95 } },
            animate: (scale = BOUNCY),
        )
    }
}
```

`StyleSheet` 的类可以通过 `style!` 预设或 `ClassRule` 提供过渡规则。用 `sheet.set("card", CARD)` 注册，再通过 `class: "card"` 或响应式 `class:` 绑定选用。对同一属性，元素上的 `animate:` 优先级最高，其次是内联 `style:`，再其次是最后一个为该属性声明过渡的匹配类。没有过渡规则时，属性立即取目标值。

`translate: (x, y)` 同时设置两轴的平移。`scale` 接受统一倍数或 `(x, y)` 倍数对。需要单独设置某个轴时，使用 `translate_x`、`translate_y`、`scale_x`、`scale_y`。`rotate` 和 `rotate_deg` 都用角度制。局部变换矩阵为 `Translate * Rotate * Scale`。默认以中心为轴心，也可以设为 `origin: TransformOrigin::TOP_LEFT`，或用 `TransformOrigin::new(x, y)` 指定归一化坐标。原始 `transform:` 与分解变换通道应择一使用。任意控件都可以直接用 0 到 255 的 `opacity` 控制透明度（由 `NodeOpacity` 沿子树透传，无需离屏缓冲）；搭配 `OffscreenRender` 时会在过渡期间复用离屏纹理做组级隔离合成。

颜色、边框宽度和圆角只更新绘制。变换通道更新几何，不会重算布局。对 `width`、`height` 等布局属性声明过渡时，每次更新都会触发布局工作。`Dimension` 只在相同单位的像素值或百分比值之间插值，单位变化时立即取目标值。容器上可继承的 `text_color` 和 `font_size` 也可能使后代失效。

自定义控件可以在 `#[component]` 上声明裸 `#[property]` 字段。字段类型实现 `Animatable` 后，即可用相同语法声明过渡，例如对 `yaw: Fixed` 使用 `Turntable (yaw: ${ model.yaw() }, animate: (yaw = SNAPPY))`。裸属性默认使绘制失效。需要更新布局或变换时，使用 `#[property(layout)]` 或 `#[property(transform)]`。

## 共享动画值 {#animated-values}

多个控件需要同一个显示值时，在 `#[compose]` 开头使用 `animated!`。它返回可复制的 `AnimatedValue<T>`，多个绑定可以同时捕获这个句柄，让滚动数字与进度条使用同一条动画。

```rust,ignore
#[compose]
fn gauge(model: model!(GaugeModel)) -> Entity {
    let smooth = animated!(SNAPPY, model.percent());
    ui! {
        Column () {
            Text ("{:04}", capacity: 8, smooth.get())
            ProgressBar (value: ${ Fixed::from_ratio(smooth.get(), 100) })
        }
    }
}
```

## 单节点进退场 {#presence}

用 `enter:` 声明节点进场时的起始姿态，用 `exit:` 声明节点隐藏或移除前的目标姿态。在 `Transition` 上链式调用方法，组合平移、缩放、旋转或透明度，得到 `Presence` 姿态。首次挂载立即呈现初始状态。

```rust,ignore
use mirui::anim::{INTERACTIVE, SNAPPY};

const ALERT: StylePreset = style! {
    padding: 12,
    bg_color: ColorToken::SurfaceVariant,
    enter: SNAPPY.slide_px(0, 12).scale(Fixed::from_f32(0.94)).fade(),
    exit: INTERACTIVE.scale(Fixed::from_f32(0.92)).fade(),
};

ui! {
    if ${ model.alert_open() } {
        View (style: ALERT) {
            Text ("Alert")
        }
    }
}
```

每个姿态可以直接写在节点上、放入常量 `style!` 预设，或由 `StyleSheet` 的类提供。平移、缩放、旋转和透明度（包括 `.fade()`）全部无需离屏缓冲即可直接生效；仅当需要消除重叠子节点互相透色时，再按需挂载 `[OffscreenRender::new()]`。

响应式 `visible:`、缓存的 `if` 和 `match` 分支、动态 `match`，以及按索引或键跟踪的 `walk` 都可声明进退场。退场子树仍参与绘制，指针输入立即传给后方内容，子树也停止接收焦点和键盘输入。缓存节点在退场期间重新显示时，恢复输入并从当前姿态反向过渡。弹簧保留当前速度。

退场的 flex 子节点通过 `Position::Absolute` 固定在最后一次布局的位置与尺寸，兄弟节点可立即重新排布。设置了 `clip_children: true` 的自动尺寸父节点可能随剩余内容缩小，裁掉一部分或全部退场画面。需要保留完整退场画面时，为父节点设定稳定的尺寸。

## 页面转场 {#page-transitions}

在 `PageView` 或 `NavigationStack` 上设置 `transition:`，协调退出和进入的页面。用 `PageTransition::slide(SMOOTH)` 实现定向滑动，用 `PageTransition::fade(SMOOTH)` 实现交叉淡化，或通过 `PageTransition::custom(enter, exit)` 设置独立的 `Presence` 姿态。页面转场配置负责页面之间的切换。单节点进退场控制页面内节点自身的显隐或增删。参见[导航中的页面转场](../navigation#page-transitions)。

## 动效策略与操作范围 {#motion-policy}

单次操作中，用 `without_animation(|| { ... })` 包住模型修改可立即应用目标值，用 `with_transition(BOUNCY, || { ... })` 可以覆盖已声明的过渡。范围内产生的响应式更新会保留该设置，即使在闭包返回后才执行。嵌套时以内层设置为准。调用 `app.set_motion_policy(MotionPolicy::Reduced)` 可让整个应用的属性过渡和动画值立即到达目标，已经开始的过渡也会结束。用 `without_animation` 跳过单次操作的进退场，或用 `with_transition` 覆盖其曲线。减少动效策略跳过进退场动画并立即完成页面切换。

持续循环或协调多个组件的程序化动效适合使用函数级的 `#[animate(component = ...)]`。

## 1. 最小演示：`FollowBounds` 弹簧跟随框 {#concept}

先单独看筛选栏的跟随框是怎么工作的。下面这个例子里，三枚按钮宽度各不相同，最后一个 `View` 挂上了 `FollowBounds::new(id("spring_first")).with_transition(...)`。点击任意按钮时，`pick_tab` 事件只需把 `follower.target` 指向被点击的实体，临界阻尼弹簧就会自动算好位置与宽度的过渡：

<MiruiSnippet recipe="mini-motion" label="最小演示" file="recipes.rs" height="220px">

<template #exercise>

在 `MCU`、`Desktop`、`Web` 之间快速来回连点——观察蓝色外框如何在半空中继承当前速度平滑折返，同时自动贴合目标按钮的宽度。

</template>

</MiruiSnippet>

---

## 2. 带入任务清单：可折返进度条 + 筛选跟随框 {#task-list}

任务清单的筛选栏使用弹簧跟随框（见 `interface.rs`）。顶部的完成进度条由 `motion.rs` 中的 `#[system]` 和 `#[animate]` 驱动：

<ArchFlow kind="uml-ch5-motion" />

<TutorialWorkspace :chapter="5" file="motion.rs">

<template #exercise>

趁顶部进度条还在滑动时快速连点同一行两次，看它如何从半途平滑折返；再点选 `Open` 与 `Done`，观察筛选栏外框的弹簧跟随。

</template>

</TutorialWorkspace>

### 任务清单里的程序化动效 {#source}

1. **从当前显示值起跳（Retargeting）**：在 `motion.rs` 的 `aim_progress` 系统里，每当 `goal` 改变，新的补间都是从**当前已经画在屏幕上的 `progress.0`** 出发（`settings.0.motion(progress.0, goal)`）。
2. **动画结束即卸载**：`#[animate(component = AnimateProgress)]` 在每一帧更新 `Progress`，一旦抵达终点就会自动从实体上移除 `AnimateProgress` 组件，静止帧零额外开销。

### 动态模块中的程序化动效 {#dynamic-procedural-motion}

`animate:` 用于属性过渡，`animated!` 用于共享动画值，`enter:` / `exit:` 用于进退场。程序化动效可声明 `#[animate(component = Pulse, export)]`，再将 `Pulse(motion)` 挂载到控件。原生代码注册 `Pulse::system()`，[动态模块宿主](../dynamic-modules#registering-systems) 则使用 `app.add_system` 注册 `app.module_system((module_id, "Pulse"))?` 返回的系统。

## 在本机运行 {#run}

```sh
cargo run -p mirui-first-app --features desktop --example desktop -- 5
```
