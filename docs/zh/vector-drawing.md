# 矢量绘制、渐变着色与图标 {#vector-drawing}

Mirui 在软件光栅器（`SwRenderer`）、GPU（`wgpu`）以及硬件矢量加速器（如 VG-Lite）上原生渲染 2D 矢量图元，提供编译期 `path!` 宏、`Paint` 着色器（`Color`、`LinearGradient`、`RadialGradient`）、可配 `FillRule` 与描边样式、裁剪栈以及内置 `Icon` 控件。

<MiruiSnippet recipe="vector-paint" label="FillPath、StrokePath、渐变与 Icon" file="recipes.rs" height="200px">

<template #exercise>

点击 `FillRule` 在自相交静态 `path!` 星形上切换 `NonZero` 与 `EvenOdd` 填充规则，点击 `Gradient` 在 `Paint::Color` 纯色与 `Paint::LinearGradient` 线性渐变之间切换，并观察右侧实时缩放的 `Icon` 矢量图标。

</template>

</MiruiSnippet>

<ArchFlow kind="vector-raster" />

## 编译期路径与 `PathStore` {#paths}

静态矢量轮廓应使用 `path!` 宏在编译期展开，直接以 `Cow::Borrowed(&[PathCmd])` 形式存放在 `.rodata` / Flash 中，渲染阶段零堆分配：

```rust,ignore
use mirui::prelude::*;
use mirui::prelude::draw::path;

// 编译期直接生成静态命令切片（无运行期 SVG 解析，零堆分配）。
static STAR: Path = path!("M 44 6 L 54 32 L 82 32 L 60 48 L 68 76 L 44 58 L 20 76 L 28 48 L 6 32 L 34 32 Z");
static BOLT: Path = path!("M 13 2 L 4 14 H 11 L 10 22 L 20 10 H 13 Z");
```

`path!` 支持标准 SVG 路径指令（`M/m`、`L/l`、`H/h`、`V/v`、`Q/q`、`T/t`、`C/c`、`S/s`、`A/a`、`Z/z`），并在编译期直接降为定点数 `PathCmd` 序列。对于运行期动态变化的曲线（如实时示波器或动画样条），可复用 `PathStore` 槽位并以借用 `&Path` 传入 `DrawCommand::FillPath` 或 `DrawCommand::StrokePath`。

## 着色器、渐变与填充/描边命令 {#paints-and-strokes}

在 `#[view]` 绘制函数中使用 `DrawCommand::FillPath` 与 `DrawCommand::StrokePath`。不要在每帧为平移或缩放重新分配一份路径副本——直接将 `paint.transform()` 与 `Transform::translate` / `scale` / `rotate` 组合，由光栅器在遍历时就地变换顶点：

```rust,ignore
use std::borrow::Cow;
use mirui::prelude::*;
use mirui::render::command::DrawCommand;
use mirui::render::raster::FillRule;
use mirui::render::scene::{
    GradientStop, GradientUnits, LineCap, LineJoin, LinearGradient, MirxColor, MirxFixed, Paint,
    SpreadMode,
};
use mirui::types::Transform;

static STOPS: &[GradientStop] = &[
    GradientStop { offset: MirxFixed::ZERO, color: MirxColor::rgb(52, 82, 255) },
    GradientStop { offset: MirxFixed::ONE, color: MirxColor::rgb(207, 67, 43) },
];

let xform = paint.transform().compose(&Transform::translate(rect.x, rect.y));
let fill = Paint::LinearGradient(LinearGradient {
    start: Point::new(0, 0).into(),
    end: Point::new(88, 84).into(),
    stops: Cow::Borrowed(STOPS),
    spread: SpreadMode::Pad,
    units: GradientUnits::UserSpaceOnUse,
    transform: Transform::IDENTITY.into(),
});

paint.draw(&DrawCommand::FillPath {
    path: &STAR,
    transform: xform,
    paint: &fill,
    opa: 255,
    fill_rule: FillRule::EvenOdd,
});

let outline = Paint::Color(MirxColor::rgb(240, 244, 252));
paint.draw(&DrawCommand::StrokePath {
    path: &STAR,
    transform: xform,
    paint: &outline,
    width: Fixed::from_int(2),
    opa: 220,
    line_cap: LineCap::Round,
    line_join: LineJoin::Round,
    miter_limit: Fixed::from_int(4),
    dash: &[],
});
```

| 图元 / 选项 | 可选值 | 说明 |
| --- | --- | --- |
| **`Paint`** | `Color`、`LinearGradient`、`RadialGradient` | `stops` 字段类型为 `Cow<'static, [GradientStop]>`，静态渐变表零堆分配。 |
| **`FillRule`** | `NonZero`、`EvenOdd` | 控制自相交多边形与环形镂空区域的环绕填充规则。 |
| **`LineCap` / `LineJoin`** | `Butt`、`Round`、`Square` · `Miter`、`Round`、`Bevel` | 控制 `StrokePath` 端帽、拐角以及可选虚线 `dash: &[Fixed]` 样式。 |
| **`CompositeMode`** | `SourceOver`、`Multiply`、`Screen`、`DestinationIn` 等 | 控制纹理贴图与合成层的混合模式。 |

## 裁剪栈与 `Icon` 控件 {#clip-and-icons}

- **任意形状裁剪**：用成对的 `DrawCommand::PushClip { ... }` 与 `DrawCommand::PopClip` 包裹子绘制命令，无需申请离屏缓冲即可将绘制限制在圆角矩形或矢量路径遮罩之内。
- **`ui!` 中的矢量图标**：使用内置 `Icon` 控件渲染默认 24×24（或自定义 `viewbox`）静态矢量轮廓，并按 `ColorToken` 自动响应主题切换：

```rust,ignore
use mirui::prelude::*;
use mirui::ui::widgets::Icon;

ui! {
    Row (gap: 8, align: AlignItems::Center) {
        Icon (ICON_STAR, color: ColorToken::Primary)
        Icon (path: BOLT.clone(), frame: 20, color: ColorToken::Primary)
        Text ("绘制期就地缩放的矢量图标")
    }
};
```

`Icon` 的第一个位置参数是 `path`。图标默认占用 24 × 24 个逻辑像素。`size: 18` 提供 18 像素的自然边长，`frame` 或显式宽高决定布局框。`scale` 只影响绘制。

`Icon` 在绘制阶段通过变换矩阵直接缩放路径，不复制也不修改静态 `path!` 顶点，每帧重绘保持零分配。
