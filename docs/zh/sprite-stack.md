# 2.5D 堆叠精灵扩展（Sprite Stack） {#sprite-stack}

`mirui-sprite-stack`（`extensions/sprite-stack`）是一个面向 `no_std + alloc` 的 2.5D 分层渲染扩展，可直接嵌入任意 `ui!` 树中。它同时支持 MIRX 图集资产（`SpriteStackAsset`）与零外部资源的程序化体素堆叠（`SolidStack`），支撑了 `Pixel Flight`、`Flux Run` 与 `Continuum` 等示例从桌面窗口到 `128×128` 嵌入式小屏的同构渲染。

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 260" role="img" aria-label="Sprite Stack 渲染管线">
  <defs>
    <linearGradient id="ss-in" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ef8a68"/><stop offset="1" stop-color="#ce422b"/></linearGradient>
    <linearGradient id="ss-out" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2479c4"/><stop offset="1" stop-color="#00a38c"/></linearGradient>
  </defs>
  <rect x="1" y="1" width="1118" height="258" rx="22" fill="var(--vp-c-bg-soft)" stroke="var(--vp-c-divider)"/>
  <text x="32" y="38" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600" letter-spacing="1.2">MIRUI-SPRITE-STACK 渲染管线</text>
  <text x="32" y="64" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="20" font-weight="700">图集切片与程序化 SolidStack 共享同一受界深度场景</text>
  <rect x="32" y="92" width="196" height="132" rx="14" fill="url(#ss-in)"/>
  <text x="48" y="122" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">MODELS</text>
  <text x="48" y="148" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">堆叠模型源</text>
  <text x="48" y="172" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">MIRX 分层图集</text>
  <text x="48" y="192" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">程序化 SolidStack</text>
  <path d="M228 158H264" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="266" y="92" width="218" height="132" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="282" y="122" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">STAGE + CAMERA</text>
  <text x="282" y="148" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">StackViewport</text>
  <text x="282" y="172" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">FrameContent · Pose</text>
  <text x="282" y="192" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">HeightField · RollMapping</text>
  <path d="M484 158H520" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="522" y="92" width="240" height="132" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="538" y="122" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">TILE RASTER + PASS</text>
  <text x="538" y="148" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">SceneLayers</text>
  <text x="538" y="172" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">色彩 + Fixed 深度缓冲</text>
  <text x="538" y="192" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">post_tile 深度后处理钩子</text>
  <path d="M762 158H798" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="800" y="92" width="288" height="132" rx="14" fill="url(#ss-out)"/>
  <text x="816" y="122" fill="#d9fff6" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">OUTPUT</text>
  <text x="816" y="148" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">桌面与 Compact 输出</text>
  <text x="816" y="172" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">2× 整数倍率像素风渲染</text>
  <text x="816" y="192" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">32×32 分块扫描 · 零帧分配</text>
</svg>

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
