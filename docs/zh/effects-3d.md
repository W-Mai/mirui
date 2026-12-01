# 视觉特效、离屏缓存与 3D 透视变换 {#effects-and-3d}

在 mirui 中，视觉特效以普通组件形式直接挂载到 `ui!` 节点上：毛玻璃背景模糊（`BackgroundBlur`）、阴影与发光（`DropShadow`、`DropGlow`）、离屏像素缓存（`OffscreenRender`）、倒影（`MirrorOf`）、帧间残影混合（`TemporalMix`）以及基于 Q48.16 定点数的 3D 透视单应矩阵（`WidgetTransform3D`）。

<MiruiSnippet recipe="effects-glass" label="BackgroundBlur、DropShadow 与 3D 倾斜" file="recipes.rs" height="230px">

<template #exercise>

点击 `Next Preset` 在不同模糊半径（`6px`、`10px`、`4px`）与透视 Y 轴倾角（`+18°`、`0°`、`-18°`）之间切换，观察毛玻璃面板与配套 `DropShadow` 阴影层的实时合成效果。

</template>

</MiruiSnippet>

<ArchFlow kind="effects-pipeline" />

## 内置特效组件 {#effect-components}

| 组件 | 挂载目标 | 关键参数与渲染行为 |
| --- | --- | --- |
| **`BackgroundBlur`** | 直接挂载在半透明面板节点上 | `BackgroundBlur::new(radius)`（可选 `.with_spread(px)`）。在绘制面板底色与子节点前对裁剪区背后的像素采样模糊。 |
| **`DropShadow`** | 挂载在源节点下方的兄弟 `View` 上 | `DropShadow::new(id("source")).with_blur_radius(r).with_offset(x, y).with_color(token).with_opacity(a)`。自动向外扩展脏区覆盖模糊半径与偏移。 |
| **`DropGlow`** | 挂载在源节点下方的兄弟 `View` 上 | `DropGlow::new(id("source")).with_blur_radius(r).with_color(token).with_opacity(a)`。围绕源节点轮廓绘制零偏移彩色光晕。 |
| **`OffscreenRender`** | 挂载在需缓存或整体透明的子树上 | `OffscreenRender::new().with_scale(Fixed::HALF).with_opacity(180)`。将局部像素缓存到 `Outputs<WidgetTexture>`，子树未变化时直接复用。 |
| **`MirrorOf`** | 挂载在倒影承载 `View` 上 | `MirrorOf::new(id("source")).with_fade(120)`。读取源节点离屏输出并垂直翻转，叠加底部渐隐。 |
| **`TemporalMix`** | 挂载在残影 / 拖尾 `View` 上 | `TemporalMix::new(id("source")).with_mix(160)`。使用双槽乒乓历史缓冲（`previous(entity)`）将上一帧结果与当前帧混合。 |
| **`WidgetTransform3D`** | 挂载在任意需要 2.5D 透视变形的子树上 | `WidgetTransform3D(Transform3D::rotate_y_perspective(deg, dist))`，可搭配 `TransformOrigin`。同时驱动透视渲染与指针逆投影命中测试。 |

## 毛玻璃与投影阴影 {#backdrop-and-shadows}

`DropShadow` 与 `DropGlow` 通过 `id("...")` 引用兄弟源节点。在 `Stack` 中把阴影 `View` 放在源 `View` 之前使其绘制在下层，再将 `BackgroundBlur` 直接挂在前景卡片上：

```rust,ignore
use mirui::prelude::*;
use mirui::ui::widgets::{BackgroundBlur, DropShadow};

ui! {
    Stack (align: AlignItems::Center, justify: JustifyContent::Center) {
        View (frame: (180, 72)) [
            DropShadow::new(id("glass_card"))
                .with_blur_radius(8)
                .with_offset(0, 5)
                .with_color(ColorToken::Shadow)
                .with_opacity(96),
        ]
        View (
            id: "glass_card",
            frame: (180, 72),
            bg_color: Color::rgba(255, 255, 255, 44),
            border: (ColorToken::Outline, 1),
            border_radius: 12
        ) [
            BackgroundBlur::new(8),
        ] {
            Text ("Frosted surface", font_size: 13)
        }
    }
};
```

## 离屏缓存与显存预算 {#offscreen-render}

`OffscreenRender`、`DropShadow`、`MirrorOf` 与 `TemporalMix` 均从 `Outputs<WidgetTexture>` 申请离屏像素槽。默认离屏池预算为 `0`，确保嵌入式目标不会产生隐式帧缓冲内存占用；在组合特效节点前先于 `App` 上配置上限：

```rust,ignore
use mirui::prelude::*;
use mirui::ui::OffscreenRender;

app.with_offscreen_pool_budget(512 * 1024); // 所有并发槽位的总字节预算

ui! {
    View (width: 160, height: 80) [
        OffscreenRender::new()
            .with_scale(Fixed::HALF)
            .with_opacity(220),
    ] {
        Text ("Half-res cached group")
    }
};
```

- 当离屏子树的布局矩形、缩放比、像素格式与脏代数均未变化时，mirui 直接复用缓存纹理贴图，跳过整棵子树重绘。
- 业务回调与自定义视图可通过 `res!(Outputs<WidgetTexture>)` 只读访问已发布的离屏纹理。
- 当离屏预算不足时，显式 `OffscreenRender` 节点会平滑回退为内联渲染，不会中断当前帧。

## 3D 透视变换与命中测试 {#transform-3d}

`Transform3D` 采用 `Fixed64`（Q48.16 定点数）存储 3×3 单应矩阵，使 `1 / 320` 这类微小透视分量在无浮点硬件上依然保持高精度。将 `WidgetTransform3D`（以及可选的 `TransformOrigin`）挂载到任意容器即可实现 2.5D 倾斜卡片或轮盘：

```rust,ignore
use mirui::prelude::*;
use mirui::types::Transform3D;
use mirui::ui::widgets::{TransformOrigin, WidgetTransform3D};

let tilt = Transform3D::rotate_y_perspective(
    Fixed::from_int(18),
    Fixed::from_int(320),
);

ui! {
    View (frame: (160, 96), border_radius: 12, bg_color: ColorToken::SurfaceVariant) [
        TransformOrigin::CENTER,
        WidgetTransform3D(tilt),
    ] {
        Button ("点击倾斜目标") on Tap { /* 命中测试自动执行逆透视投影 */ }
    }
};
```

- 布局阶段仍在标准 2D 坐标系下完成；`WidgetTransform3D` 仅变换绘制四边形并自动扩大物理脏区包围盒。
- 指针事件在匹配子控件前会先经过逆单应矩阵变换，倾斜后的按钮与滑块仍保持精准点击。
