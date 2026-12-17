# 2.5D 堆叠精灵扩展（Sprite Stack） {#sprite-stack}

`mirui-sprite-stack`（`extensions/sprite-stack`）是一个面向 `no_std + alloc` 的 2.5D 分层渲染扩展，可直接嵌入任意 `ui!` 树中。它同时支持 MIRX 图集资产（`SpriteStackAsset`）与零外部资源的程序化体素堆叠（`SolidStack`），支撑了 [Pixel Flight](https://mirui.rs/?demo=pixel_flight)、[Flux Run](https://mirui.rs/?demo=flux_run) 与 [Continuum](https://mirui.rs/?demo=continuum) 等示例从桌面窗口到 `128×128` 嵌入式小屏的同构渲染。

<MiruiSnippet recipe="sprite-stack-demo" label="2.5D 体素切片堆叠与后处理" file="recipes.rs" height="230px">

<template #exercise>

点击 `-45°` / `+45°` 旋转 12 层 2.5D 体素飞船，并切换后处理通道（`Normal` / `Ink Outline` / `Woodblock`）观察分层切片旋转与屏幕空间轮廓风格化在普通 `ui!` 树中的组合方式。完整的 `mirui-sprite-stack` 应用可在主站在线画廊打开 [Pixel Flight](https://mirui.rs/?demo=pixel_flight)、[Flux Run](https://mirui.rs/?demo=flux_run) 与 [Continuum](https://mirui.rs/?demo=continuum)。

</template>

</MiruiSnippet>

<ArchFlow kind="sprite-stack-layers" />

## 插件注册与视口挂载 {#plugin-registration}

在 `App` 上一次性安装 `SpriteStackPlugin` 以注册 `SpriteStack` 与 `StackViewport` 视图，随后即可在 `ui!` 树中直接使用 `StackViewport`，并将普通 mirui HUD 控件作为子节点叠加在 2.5D 视口之上：

```rust,ignore
use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui_sprite_stack::{
    Resolution, SpriteStackPlugin, StackViewport, ViewportContent, ViewportOverlay,
};

app.add_plugin(SpriteStackPlugin);

let resolution = Resolution::Integer {
    limit: [480, 280].map(|side| NonZeroU16::new(side).unwrap()),
    minimum: [160, 120],
    scale: NonZeroU16::new(2).unwrap(),
};

ui! {
    StackViewport (
        stage: stage_handle,
        resolution: resolution,
        grow: 1.0,
        width: Dimension::percent(100),
        clip_children: true
    ) [
        content,
        overlay,
    ] {
        // 普通 mirui HUD 控件直接叠加在 2.5D 视口之上。
    }
}
```

## MIRX 图集与程序化 `SolidStack` {#stack-sources}

两种模型来源共享同一套带深度缓冲的光栅化管线：

- **MIRX 堆叠图集（`SpriteStackAsset`）**：将水平排列的切片图集打包进 `.mirx` 图像块，并在加载期预处理为稀疏层游程（`PreparedSpriteStack`），适合美术绘制的像素载具、建筑与道具（见 `gallery/pixel-flight` 与 `gallery/flux-run`）。
- **程序化体素堆叠（`SolidStack`）**：在启动期直接用整数坐标与 RGBA 颜色代码构建，不依赖任何外部图片资产（见 `gallery/continuum`）。模型可拆分为多个独立关节部件（例如车身与可翻折轮舱），每帧通过 `Pose` 就地变换，不分配中间顶点缓冲。

## 深度后处理与 `SceneLayers::post_tile` {#post-tile}

`FrameContent::prepare` 接收当前帧尺寸与生效的 `Camera`（包含 `RollMapping` 提供的翻滚视角偏移），在 `SceneLayers` 中编排天空背景、地形/路面、堆叠模型与前景装饰。

若需要基于颜色与深度做画面风格化（例如水墨描边、赛璐璐分阶、木版画、像素量化或 Bayer 抖动），又不想分配整屏离屏缓冲，可在 `SceneLayers` 上挂载 `post_tile` 回调：

- `post_tile` 在每个 `SceneCanvas` 分块（含 `color` 与 `Fixed` 深度缓冲）完成全部图层与模型光栅化后、进入 `RollMapping` 旋转或表面位块搬运前就地执行。
- 由于钩子按分块运行，同一套风格化代码既适用于桌面全屏视口，也能无缝跑在 `128×128` MCU 屏幕的 `32×32` 分块扫描上，全程零每帧堆分配。

## 分辨率策略与 Compact 模式 {#compact-mode}

`Resolution` 将内部光栅开销与逻辑控件尺寸解耦：

| 策略 | 行为 | 典型目标 |
| --- | --- | --- |
| `Resolution::Integer { limit, minimum, scale }` | 按整数倍率（如 `2×`）渲染并钳位在 `limit` 以内 | 桌面与 Web Gallery（`480×280` 内部渲染 → `960×560` 锐利像素风） |
| `Resolution::Native` | 1:1 逻辑像素配合分块输出 | 嵌入式小屏（`128×128` ST7735S、`240×240` 圆屏手表） |

将 `SolidStack` / `SpriteStackAsset` 保持在启动期构建并复用阶段缓冲，即可保证稳态帧零堆分配。

## 社区案例 {#in-the-wild}

- **[HachimoDock（哈基米机）](https://github.com/ai-maker-lab/HachimoDock)** 将 `mirui-sprite-stack` 交叉编译为 `no_std` RISC-V 静态库（`riscv32imafc-unknown-none-elf`）链接进 ESP32-P4 固件的 WAMR 宿主，为设备端 C/C++ WASM 小组件与小游戏提供原生 2.5D/3D Sprite Stack、高度场地形、贴图墙网格、广告牌与程序化太空背景的 RGB565 渲染。
- **[Cardputer Zero Pixel Flight（像素飞行）](https://github.com/zzxzzk115/cardputer-zero-pixel-flight)** 通过 mirui 的 Linux DRM 单缓冲后端在 M5Stack Cardputer Zero 的 `320×170` 内屏上直接运行体感像素空战游戏，支持三视角切换、空战拦截与 SDL2 芯片音乐。

<!-- showcase:start -->
<p>
  <a href="https://github.com/ai-maker-lab/HachimoDock" target="_blank" rel="noopener"><img src="../assets/showcase/hachimodock-zh.svg" width="49%" alt="HachimoDock（哈基米机） — ESP32-P4 AI Agent 桌面伴侣（480×640 屏 · 按键与摇杆）。" /></a>
  <a href="https://github.com/zzxzzk115/cardputer-zero-pixel-flight" target="_blank" rel="noopener"><img src="../assets/showcase/cardputer-zero-pixel-flight-zh.svg" width="49%" alt="Cardputer Zero Pixel Flight（像素飞行） — M5Stack Cardputer Zero（320×170 屏）上的体感像素空战游戏。" /></a>
  <a href="https://github.com/W-Mai/P0NIC" target="_blank" rel="noopener"><img src="../assets/showcase/p0nic-zh.svg" width="49%" alt="P0NIC（公司修罗场生存） — 纯 Rust + mirui 打造的 3D 立体像素肉鸽弹幕射击生存游戏。" /></a>
</p>
<!-- showcase:end -->
