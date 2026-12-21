---
pageClass: tutorial-page
aside: false
title: 常用界面写法
---

# 常用界面写法

按「状态与布局 / 交互与控件 / 特效与矢量 / 排版、媒体与音频」四个主题整理的 12 个自包含实时示例。

---

## 状态与布局 {#group-state-layout}

### 状态绑定与阈值换色 {#reactive}

声明一个可观察字段，让数字读数、百分比条宽度与满载告警色在同一帧联动，无需手写同步回调。

<MiruiSnippet recipe="reactive" label="Model" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-reactive{rust}

<template #exercise>

点击 `+ 10` 把数值推到 `80 %` 以上，观察进度条填充色如何跨过阈值自动切换；点 `42` 归位。

</template>

</MiruiSnippet>

`#[observe]` 为 `level` 生成 `gauge.level()` 读取器。`${ Dimension::percent(gauge.level()) }` 与 `${ if gauge.level() >= 80 ... }` 各自订阅同一个字段；调用 `gauge.step(10)` 时，只有受影响的宽度与背景色重新计算。

---

### 弹性宽度与剩余空间分配 {#layout}

左侧主卡片在紧凑与展开宽度之间切换，右侧容器用 `grow: 1` 自动填满剩余行宽。

<MiruiSnippet recipe="layout" label="Flexbox" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-layout{rust}

<template #exercise>

点击 `Toggle width` 切换左侧卡片宽度，或拖动右下角手柄拉伸视口，观察右侧容器如何实时伸缩。

</template>

</MiruiSnippet>

固定尺寸（`Dimension::px`）与弹性分配（`grow: 1`）写在同一行里。当响应式宽度改变时，布局阶段只重算这一行的几何位置。

---

### 主题色板与多语言热切换 {#theme-i18n}

无需重建界面树，运行期实时切换 `Theme` 语义角色（`ColorToken`）与 `Locale` 文案。

<MiruiSnippet recipe="theme-i18n" label="Theme & I18n" file="recipes.rs" height="220px">

<template #exercise>

点击 `Switch theme` 在浅色与深色主题间切换，或点击本地化主按钮通过 `t!()` 在 `en-US`、`fr-FR`、`de-DE` 三套语言间循环切换。

</template>

</MiruiSnippet>

`ColorToken` 在绘制阶段按当前生效的 `Theme` 解析真实颜色；`i18n.locale_signal()` 则自动将语言变更广播给所有在 `${ ... }` 中读取 `t!()` 的 `Text` 节点。

---

## 交互与控件 {#group-interaction-controls}

### 内置表单控件联动 {#controls}

将 `Switch`、`Checkbox`、`Slider`、`ProgressBar` 与重置 `Button` 共同绑定到同一个 `#[model]`。

<MiruiSnippet recipe="controls-gallery" label="内置控件总览" file="recipes.rs" height="230px">

<template #exercise>

切换 `Switch` 与 `Checkbox` 开关、拖动 `Slider` 观察上方 `ProgressBar` 实时跟随，或点击 `Reset` 恢复初始状态。

</template>

</MiruiSnippet>

内置控件发出强类型的 `Toggled` / `ValueChanged` 事件更新模型字段，同级展示控件通过响应式读取自动刷新，无需手工管理脏标记。

---

### 弹簧跟随框 (`FollowBounds`) {#spring}

选中外框独立于按钮之外；在不同宽度的标签之间快速切换时，外框会在半途继承当前速度平滑折返并自适应目标宽度。

<MiruiSnippet recipe="spring" label="FollowBounds" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-spring{rust}

<template #exercise>

在 `MCU`、`Desktop`、`Web` 三个不同宽度的按钮间快速连点，看外框如何在半途平滑折返。

</template>

</MiruiSnippet>

外框本身只是一个不占 Flex 空间的 `View`，挂载 `FollowBounds::new(id("spring_first"))` 后，在 `#[event]` 回调里把 `follower.target` 指向刚被点击的 `entity!()`，弹簧便会自动接管位置与宽高的过渡。

---

### 滚动视口与平滑定位 (`ScrollOffset`) {#scroll}

给裁剪容器挂上滚动能力，既支持手指拖拽与滚轮，也能通过 `commands.scroll_to` 配合 `ScrollConfig::with_transition` 平滑滑向指定位置。

<MiruiSnippet recipe="scroll" label="ScrollOffset" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-scroll{rust}

<template #exercise>

点击顶部的 `Top (#1)`、`Middle (#4)` 或 `Bottom (#7)`，观察列表如何带着阻尼过渡滑向目标位置；中途连点其他按钮会从当前位置平滑折返。

</template>

</MiruiSnippet>

在 `Column(clip_children: true)` 上挂载 `ScrollOffset::default()` 与 `ScrollConfig::default().with_transition(...)` 即可启用滚动视口；直接赋值 `scroll_offset:` 属性是立即定位，而调用 `commands.scroll_to(list, offset)`（或 `scroll_into`）则会沿着 `ScrollConfig` 配置的过渡曲线平滑滚动。

---

## 特效与矢量图形 {#group-effects-vector}

### 毛玻璃、阴影与 3D 透视 (`WidgetTransform3D`) {#effects-glass}

在同一布局内组合背景模糊（`BackgroundBlur`）、投影阴影（`DropShadow`）与 Q48.16 定点透视旋转（`WidgetTransform3D`）。

<MiruiSnippet recipe="effects-glass" label="特效与 3D 倾斜" file="recipes.rs" height="230px">

<template #exercise>

点击 `Next Preset` 同步切换左侧毛玻璃模糊半径（`6px`、`12px`、`3px`）与右侧 `DropShadow` + 3D 卡片 Y 轴倾角（`+20°`、`0°`、`-20°`）。

</template>

</MiruiSnippet>

`BackgroundBlur` 应挂载在背景内容之上的独立前景层，不与 `DropShadow` 目标或 `WidgetTransform3D` 离屏隔离节点混挂；在 `WebCanvasRendererFactory` / `SdlGpuRendererFactory` 上需配置 `ProjectiveFallback` 工作区（或直接通过 `AppBuilder::projective_fallback` 传入）。

---

### 自定义矢量控件 (`#[view]`) {#vector}

当内置控件不够用时，用 `#[component]` 与 `#[view]` 定义新控件标签，直接向渲染管线提交矢量路径与描边。

<MiruiSnippet recipe="vector" label="#[view]" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-vector{rust}

<template #exercise>

点击任意一枚几何光圈，每次点击都会循环切换它的描边粗细（`2 px → 3 px → 4 px`）与色彩。

</template>

</MiruiSnippet>

`path!(...)` 在编译期构造零堆分配的静态矢量路径；`#[view(component = VectorGlyph)]` 把组件注册成可在 `ui!` 中直接书写的标签，并在绘制阶段把 `100 × 100` 的局部坐标系缩放到控件的实际布局矩形 `paint.rect()`。

---

### 填充规则、渐变与矢量图标 (`FillPath`) {#vector-paint}

实时切换 `FillRule::NonZero` 与 `FillRule::EvenOdd` 绕数规则，对比纯色与 `Paint::LinearGradient` 渐变填充并搭配编译期 `Icon`。

<MiruiSnippet recipe="vector-paint" label="FillRule 与渐变" file="recipes.rs" height="200px">

<template #exercise>

点击 `FillRule` 镂空或填满五角星中心五边形，点击 `Gradient` 在 `Paint::Color` 与 `Paint::LinearGradient` 之间切换。

</template>

</MiruiSnippet>

在绘制函数内读取模型字段的自定义 `#[view]` 必须通过 `model!(component.state, watch(even_odd, gradient))` 声明依赖字段，确保 `render_dirty()` 只重绘对应画布脏区。

---

## 排版、2.5D 媒体与音频 {#group-media-audio}

### 沿贝塞尔曲线排字 (`TextPath`) {#curve}

把整形后的字形贴合到静态或响应式的贝塞尔曲线上，动态滑动起始偏移或切换路径。

<MiruiSnippet recipe="curve" label="TextPath" file="recipes.rs" height="230px">

<<< @/examples/first-app/src/recipes.rs#recipe-curve{rust}

<template #exercise>

点击 `Slide +18` 让文字沿波浪线向前推进，或点击 `Flip wave` 在波峰与波谷两条曲线间切换。

</template>

</MiruiSnippet>

`app.paths().insert_static(...)` 注册编译期 `Path` 并返回轻量的 `PathId`。`Text` 绑定 `path: ${ route.placement() }` 后，每当偏移量或目标路径改变，字形就会沿着曲线切线重新排布。

---

### 2.5D 堆叠精灵与弹簧航向旋转 {#sprite-stack}

在固定的 `96 × 54` 离屏缓冲区中绘制 12 层像素星际战机，用 `SNAPPY` 弹簧过渡驱动偏航旋转，并应用清晰的像素描边。

<MiruiSnippet recipe="sprite-stack-demo" label="堆叠精灵与弹簧" file="recipes.rs" height="230px">

<template #exercise>

快速连续点击 `-45°` 或 `+45°`，观察 `SNAPPY` 弹簧在旋转中改变目标。点击显示角度和样式的按钮，可在 `Normal`、`Ink Outline` 和 `Woodblock` 之间切换。

</template>

</MiruiSnippet>

画布用 `#[property]` 声明 `yaw` 和 `post_style`。响应式绑定提供目标偏航角，`animate: (yaw = SNAPPY)` 插值计算显示角度。任一字段变化都会触发画布重绘。

---

### 纯整数多复音合成器与配乐 {#audio-synth}

通过 `no_std` 纯整数 `AudioMixer` 播放静态音效库（`AudioBank`）与多声部芯片音乐乐谱（`Score`）。

<MiruiSnippet recipe="audio-synth" label="AudioPlugin" file="recipes.rs" height="210px">

<template #exercise>

点击 `Chime`、`Pulse`、`Cadence` 或 `Tone` 试听多复音合成音效与乐谱，切换 `Mute` 静音，或循环调节主增益 `Gain`。

</template>

</MiruiSnippet>

`AudioPlugin` 在应用线程管理混音器与音频后端，`AudioHandle` 则为 `#[event]` 回调提供非阻塞的 `play()`、`play_with_gain()`、`tone()`、`set_master_gain()` 与 `set_muted()` 控制接口。
