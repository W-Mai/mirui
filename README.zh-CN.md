<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-hero-dark.svg" />
  <img src="docs/assets/readme-hero-light.svg" alt="mirui — Iris 镜头界面在 128×160、240×240、390×844 与 1280×800 四种分辨率下同树自适应渲染" width="1280" />
</picture>

<div align="center">
  <p><strong>面向嵌入式、移动端、桌面端、Linux 与 WebAssembly 的 <code>no_std</code> ECS 驱动 Rust UI 框架</strong></p>

  <p>Q24.8 定点数布局 · 脏区局部重绘 · 可热替换 <code>no_std</code> 虚拟机 · 软件 / GPU / Web 多后端</p>

  <p>
    <a href="https://crates.io/crates/mirui"><img src="https://img.shields.io/crates/v/mirui?style=flat-square&amp;logo=rust&amp;color=ce422b" alt="Crates.io" /></a>
    <a href="https://docs.rs/mirui"><img src="https://img.shields.io/docsrs/mirui?style=flat-square&amp;color=3949b8" alt="docs.rs" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/crates/l/mirui?style=flat-square&amp;color=00a38c" alt="License: MIT" /></a>
    <a href="#feature-开关"><img src="https://img.shields.io/badge/no__std-alloc-3949b8?style=flat-square" alt="no_std + alloc" /></a>
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/MSRV-1.85-2479c4?style=flat-square" alt="MSRV 1.85" /></a>
  </p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
  </p>

  <p>
    <a href="https://mirui.rs/">在线画廊</a>
    · <a href="https://mirui.rs/playground/">Playground Studio</a>
    · <a href="https://mirui.rs/docs/zh/">中文手册</a>
    · <a href="https://mirui.rs/llm.txt">llm.txt</a>
    · <a href="#快速开始">快速开始</a>
    · <a href="#架构与目标平台">架构与后端</a>
    · <a href="#动态模块与实时预览mircc--mirvm">动态模块</a>
    · <a href="#在线画廊与示例">示例</a>
    · <a href="#feature-开关">Feature</a>
    · <a href="#文档索引">文档</a>
  </p>
</div>

> 顶部头图是 **Iris** 示例——同一棵 mirui 组件树在 `128×160`、`240×240`、`390×844` 与 `1280×800` 四种屏幕尺寸下直接自适应渲染。

---

## 快速开始

在 `Cargo.toml` 中添加 `mirui`：

```toml
[dependencies]
mirui = { version = "0.65", features = ["sdl"] }
```

```rust
use mirui::prelude::*;
use mirui::surface::sdl::SdlSurface;
use mirui::ui::widgets::{ParagraphStyle, Text};

fn main() -> Result<(), mirui::surface::sdl::SdlSurfaceError> {
    let backend = SdlSurface::new("hello mirui", 480, 320)?;
    let mut app = App::new(backend);

    // 根节点默认撑满视口、带 Surface 背景，并使用 Stack + Stretch 布局。
    let root = app.spawn_root().id();
    app.compose(root, build_root());
    app.run();
    Ok(())
}

#[compose]
fn build_root() {
    ui! {
        Column (grow: 1.0) {
            View (
                bg_color: ColorToken::Primary,
                text_color: ColorToken::OnPrimary,
                height: 40,
                border_radius: 8,
                padding: Padding::all(10)
            ) {
                Text ("Hello mirui!")
            }
            View (bg_color: ColorToken::SurfaceVariant, grow: 1.0)
            Text ("ECS + DSL", height: 30, paragraph: ParagraphStyle::label())
        }
    };
}
```

- `mirui::prelude` 导出 `App`、`FramebufSurface` / `BandSurface`、布局类型、`Color` / `Dimension` / `Fixed`、内置图标、ECS 角色、主题 Token、`KeyboardFocusPlugin` / `KeymapPlugin`、工作台控件（`CodeEditor`、`SplitPane`、`Table`、`Popover`、`Scrollbar`、`TreeGuides`、`Divider`、`Spinner`、`HelpBar`）与编写宏；平台显示后端、其余插件与基础控件（`Text`、`Button`、`Slider`、`TextInput`、`LazyList`）保持在各自的规范模块路径下。
- 使用 `App::builder(backend).config(AppConfig::mcu_standard())`（或 `AppConfig::desktop()`，在 `std` 下默认提供按需分配的 64 MiB 离屏池）统一配置渲染模式（`.affine()` / `.projective()`）、字体缓存、时钟、插件与预算；默认 UI 系统与 `std` 单调时钟会自动安装。低功耗循环可直接用 `App::try_step() -> Result<StepOutcome, RenderError>` 区分呈现与空闲帧。
- `#[compose]` 构造栈上组合体并通过 `app.compose(root, build_root())` 挂载；在 `ui!` 树内可直接调用子组合函数（如 `status_row(model, "ready")`），或在组合体函数内用 `ui!(status_row(model, "ready"))`。
- 跨线程共享纹理、像素守卫、字节源或不可变缓存句柄时启用 `sync` feature，详见 [`docs/zh/shared-textures.md`](docs/zh/shared-textures.md)。

---

## 架构与目标平台

<p align="center">
  <img src="docs/assets/readme-architecture.svg" alt="mirui 架构：保留式 ui! 组件树经由 ECS SystemSlot 调度、Q24.8 定点数 Flexbox 布局、脏区差异计算与统一 DrawCommand 输出到 MCU、NuttX、Linux、桌面、移动端与 WebAssembly" width="1200" />
</p>

- **`no_std` + `alloc` 核心** — 可运行在无 FPU 的裸机 MCU（如 ESP32-C3、STM32）上。
- **全链路 Q24.8 定点数几何** — Flexbox 布局、绝对定位、命中测试、HiDPI 缩放与脏区局部刷新共用同一套整数几何体系。
- **亚像素光栅化与排版** — 任意矢量 `Path` 扫描线覆盖率抗锯齿、3D 变换四边形 SDF / 2×2 超采样快路径，以及基于 [TextFlow](https://github.com/W-Mai/textflow) 的有界内存 Unicode / Bidi / 曲线路径排版。
- **声明式强类型应用层 API** — `ui!` DSL（由 [xrune](https://github.com/W-Mai/xrune) 驱动）、强类型 `#[model]` / `#[view]` / `#[system]` 角色与按 `SystemSlot` 有序调度的 ECS。
- **同源双模动态 UI（`mircc` + `mirvm`）** — 同一份 Rust UI 源码既可静态编译进固件（AOT），也可编译为自包含 `.mirx` 字节码包，在 `#![no_std]` 零稳态分配沙箱虚拟机中原子热替换。

### 支持的后端

| 目标平台 | 宿主 / 系统 | 后端 / Feature |
| --- | --- | --- |
| **裸机 MCU** | RISC-V（ESP32-C3）、ARM Cortex-M | `FramebufSurface` / `BandSurface`（`default-features = false`） |
| **RTOS** | NuttX（如 1.28″ 240×240 圆形表盘） | `nuttx` |
| **嵌入式 Linux** | 无桌面 fbdev / KMS-DRM | `linux-fb` / `linux-drm` |
| **桌面端** | macOS、Linux、Windows | `sdl`、`sdl-gpu`、`wgpu`、`softbuffer` |
| **移动端** | Android、iOS | `wgpu`、`wgpu-android` 或软件光栅器 |
| **浏览器** | WebAssembly | `web-canvas`（+ `web-audio`） |
| **终端（TUI）** | macOS、Linux、Windows 终端与无头测试 | `crossterm` / `tui` |

多平台工程与 ESP32-C3 / 移动端配置详见 [`docs/zh/quickstart.md`](docs/zh/quickstart.md) 与 [`docs/zh/backend-targets.md`](docs/zh/backend-targets.md)。

### 混合后端路由（`compose_backend!`）

可在共享同一输出目标的前提下，把特定绘制指令路由给硬件加速器（如 DMA2D / GPU Blitter），其余自动回退到软件渲染器：

```rust
use mirui_macros::compose_backend;

compose_backend! {
    pub struct Hybrid {
        sw: SwRenderer,
        blitter: DmaBlitEngine,
    }
    route {
        default => sw,
        blit => blitter,
    }
}

let renderer = Hybrid::new(sw_renderer, dma_blitter);
```

`default` 字段持有渲染目标，其余路由引擎实现 `RenderEngine<Target>` 并在提交前后自动插入同步屏障。详见 [`docs/zh/backend-fallback.md`](docs/zh/backend-fallback.md) 与 `gallery/examples/backends/compose_backend_dsl.rs`。

---

## 在线画廊与示例

可以直接在 [mirui.rs](https://mirui.rs/) 体验交互式浏览器示例，或在 [Playground Studio](https://mirui.rs/playground/) 里在线编辑并实时热重载多文件 `.mirx` 工程（内置自适应 **Pace** 手表、2.5D **Flight PID Deck**、Web Audio **三音琴 Chimes**、`v1 街道 ⇄ v2 赛道` **遥测仪表盘** 热替换保状态、`Format ui!` 格式化与纯协议 **Web Serial / WebHID / Web BLE Live-Link**），也可以在本地运行原生示例：

| 示例 | 展示重点 | 本地运行命令 |
| --- | --- | --- |
| **Iris** | 单棵组件树跨 4 种分辨率自适应 | `cargo run -p gallery --example iris_demo --release --features wgpu` |
| **Orbit Console** | 多面板遥测控制台 | `cargo run -p gallery --example orbit_console_demo --release --features wgpu` |
| **Workbench** | 多栏 `SplitPane`、`Table`、`TreeGuides`、`Popover`、`Scrollbar` 与 `HelpBar` | `cargo run -p gallery --example workbench_demo --release --features wgpu` |
| **Material Studio** | 系统深浅色跟随、`Disclosure`、`NumberInput`、`Select`、`ColorPicker`、`ContextMenu`、`FloatingPanel`、`Dialog`、`Tooltip`、内置撤销重做与 `View::with_intrinsic_size` | `cargo run -p gallery --example material_studio_demo --release --features softbuffer` |
| **Code Editor** | 多行 `CodeEditor`（语法高亮 `spans`、LSP 波浪线与输入法） | `cargo run -p gallery --example code_editor_demo --release --features wgpu` |
| **TUI Showcase** | 三标签页终端工作台（`HalfBlock` / `Braille` / `Kitty` / 行内视口） | `cargo run -p gallery --no-default-features --features crossterm --example tui_showcase` |
| **Glass Light Toggle** | 交互式毛玻璃着色器、拖拽与键盘控制 | `cargo run -p gallery --example glass_light_toggle_demo --release --no-default-features --features sdl-gpu` |
| **Pixel Flight** | 分层 MIRX 2.5D 体素战机飞行游戏 | `cargo run -p gallery --example pixel_flight_demo --release --no-default-features --features wgpu,pixel-flight` |
| **Flux Run** | 全定点数磁力绳港口打捞游戏 | `cargo run -p gallery --example flux_run_demo --release --no-default-features --features wgpu,flux-run` |
| **Continuum** | 零浮点程序化 12 世界公路与 8 种深度风格 | `cargo run -p gallery --example continuum_demo --release --no-default-features --features wgpu,continuum` |

### ESP32-C3 真机示例

[mirui-examples](https://github.com/W-Mai/mirui-examples) 提供可直接烧录的 ESP32-C3 硬件示例（`cargo run --release --features demo-XXX --no-default-features`）：

`demo-threebody`（默认） · `demo-particles` · `demo-subpixel` · `demo-shapes` · `demo-butterfly` · `demo-coverflow` · `demo-flipcard` · `demo-gesture` · `demo-widgets` · `demo-hidpi-downscale` · `demo-hidpi-upscale`

---

## 基于 mirui 构建

<!-- showcase:start -->
<p align="center">
  <a href="https://mirui.rs/#showcase"><img src="docs/assets/showcase/marquee-zh.svg" width="100%" alt="基于 mirui 构建 — HachimoDock（哈基米机）, Howff（R36S 联机首页）, Cardputer Zero Pixel Flight（像素飞行）, ATK-DNESP32S3（正点原子）, AIGO-RS（水冷屏控制台）, ESP32-S3 Five-UI（五框架帧率对比）, ESP32-S3 1.85C（Doro 桌钟固件）, mirui-live（真机热重载）, P0NIC（公司修罗场生存）, Reflow（排练）, The Other Knock（替我回家）, PALINODE（食言）, Su（溯）, ICU（图像转换器）" /></a>
</p>
<p align="center">
  <sub><a href="https://github.com/ai-maker-lab/HachimoDock">HachimoDock（哈基米机）</a> · <a href="https://github.com/W-Mai/howff">Howff（R36S 联机首页）</a> · <a href="https://github.com/zzxzzk115/cardputer-zero-pixel-flight">Cardputer Zero Pixel Flight（像素飞行）</a> · <a href="https://github.com/tricorelife/mirui-atk-dnesp32s3">ATK-DNESP32S3（正点原子）</a> · <a href="https://github.com/PushTracer/aigo-rs">AIGO-RS（水冷屏控制台）</a> · <a href="https://github.com/izumkineno/esp32s3-five-ui-comparison">ESP32-S3 Five-UI（五框架帧率对比）</a> · <a href="https://github.com/izumkineno/esp32-ws-driver-mirui">ESP32-S3 1.85C（Doro 桌钟固件）</a> · <a href="https://github.com/W-Mai/mirui-live">mirui-live（真机热重载）</a> · <a href="https://github.com/W-Mai/P0NIC">P0NIC（公司修罗场生存）</a> · <a href="https://github.com/W-Mai/reflow">Reflow（排练）</a> · <a href="https://github.com/W-Mai/the-other-knock">The Other Knock（替我回家）</a> · <a href="https://github.com/W-Mai/palinode">PALINODE（食言）</a> · <a href="https://github.com/FrostMiKu/su">Su（溯）</a> · <a href="https://github.com/W-Mai/icu">ICU（图像转换器）</a></sub>
</p>
<!-- showcase:end -->

---

## 界面编写：DSL、Model 与 ECS

<p align="center">
  <img src="docs/assets/readme-reactivity.svg" alt="mirui 双通道响应式机制：#[model] 与嵌套子状态驱动 $ 绑定和 #[view] 监听，@ 布局查询实时计算自适应几何，最终汇入有界脏区局部重绘" width="1200" />
</p>

### `ui!` DSL 与布局查询（`@`）

```rust
#[compose]
fn dashboard(items: &[Item], show_footer: bool) {
    ui! {
        Column (grow: 1.0) {
            Text (
                "Adaptive title",
                font_size: @parent.width {
                    if parent.width < Fixed::from_int(520) { 18_u16 } else { 30_u16 }
                },
                padding: @(parent.width, parent.height) {
                    Padding::all(parent.width.min(parent.height) / 24)
                }
            )
            // Enchants 为创建的实体挂载额外 ECS 组件
            View (width: 16, height: 16) [
                PhysicsBody { position: Fixed::ZERO },
                Velocity(Fixed::ONE),
            ]
            walk items.iter() with item {
                Text (item.name, bg_color: item.color)
            }
            if show_footer {
                Text ("visible")
            }
        }
    };
}
```

- `$` 绑定状态驱动的数据变化；`@` 绑定布局响应式几何（读取自身的 `width` / `height`、直接父节点的 `parent.width` / `parent.height`，或按 ID 查询 `id(name).width` / `@id(stage).width as stage_width { ... }`），最多内联存储 4 个依赖并在编译期校验。
- 属性中的整数字面量（如 `height: 40`）通过 `Into` 自动转为 `Fixed` / `Dimension`。

<details>
<summary>常用控件属性速查</summary>

| 属性 | 类型 | 说明 |
| --- | --- | --- |
| `bg_color` / `text_color` / `border_color` | `Color` 或 `ColorToken` | 实色或主题语义 Token |
| `outline` | `(Color / ColorToken, Fixed)` | 不触发布局重排的子树后置选中/焦点轮廓 |
| `text` / `spans` | `&str` / `TextSpan` 切片 | 纯文本或行内富文本（粗体、斜体、弱化、删除线与彩色 LSP 波浪下划线） |
| `border_radius` / `border_width` | `Fixed` | 亚像素精度 |
| `width` / `height` | `Dimension` | `Px`、`Percent`、`Em`、`Auto`、`Content` |
| `grow` / `shrink` | `Fixed` | Flex 弹性系数 |
| `direction` / `justify` / `align` | `FlexDirection` / `JustifyContent` / `AlignItems` | Flex 主轴与交叉轴对齐 |
| `padding` / `gap` | `Padding` / `Dimension` | 内边距与子项间距 |
| `position` / `left` / `top` | `Position` / `Dimension` | `Flex` 或 `Absolute` |
| `src` | `ImageSource` | 纹理 Token、`Path` 或 `IconAsset` |

</details>

### Model、View 与嵌套子状态

`#[model]` 注册响应式应用状态，`#[observe]` 标记供 `$` 表达式监听的字段，`model!(T)` 传递已注册实例而不暴露底层句柄细节：

```rust
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

#[model]
struct Counter {
    #[observe]
    value: i32,
}

#[model]
impl Counter {
    fn increment(&mut self) { self.value += 1; }
}

#[compose]
fn counter_panel(counter: model!(Counter)) {
    ui! {
        Row {
            Button (text: "+") on Tap { counter.increment(); }
            Text (text: ${ format!("count: {}", counter.value()) })
        }
    };
}

fn install_counter<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, root: Entity) {
    let counter = app.add_model(Counter { value: 0 }).finish();
    app.compose(root, counter_panel(counter));
}
```

- 通过 `#[component]` 将 Model 绑定到实体，并在强类型 `#[view(component = T)]` 中编写绘制、挂载、输入与系统钩子（`watch(...)`、`view().with_systems([...])`）。
- 使用 `child: model!(owned Child)` 声明正式嵌套子 Model：一次 `App` 注册、整树最外层变更原子发布通知与 effects，数据替换时保持字段路径身份稳定。
- 返回 `Result<T, E>` 的可变 Model 方法在返回 `Err` 时会丢弃本次待发通知与 effects。
- 深入文档：[状态管理](docs/zh/state-management.md) · [Model 集合](docs/zh/model-collections.md) · [事件与回调](docs/zh/events.md) · [组件组合](docs/zh/composition.md)。

### ECS 系统与查询

```rust
use mirui::prelude::*;

#[component]
struct PhysicsBody { position: Fixed }

#[component]
struct Velocity(Fixed);

struct MotionStep(Fixed);

#[system(order = Animation)]
fn physics_system(step: res!(MotionStep), bodies: query!(mut PhysicsBody, optional Velocity)) {
    for (body, velocity) in bodies {
        if let Some(velocity) = velocity {
            body.position += velocity.0 * step.0;
        }
    }
}
```

系统参数通过 `model!`、`res!`、`query!`、`commands!` 显式声明角色；`#[component(require(...))]` 支持同实体伴生组件声明与受约束属性的编译期环检测；`query!` 同时支持遍历与带代数校验的单点查询（`rows.get(entity)`）；`SystemSlot` 定义标准执行阶段（`SimInput`、`DeltaTime`、`InteractionState`、`Animation`、`Timer`、`ScrollInertia`、`LazyList`、`TabPages`、`Normal`、`PreRender`）。

---

## UI 基础设施与内置插件

### 主题、图片与滚动容器

```rust
// 可编辑色板，自动派生 Hovered / Pressed / Error / Disabled 交互态叠色
let theme = Theme::dark()
    .with_info(ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette"))
    .with(ColorToken::Primary, Color::rgb(72, 214, 200));
app.register_theme(theme);
app.set_theme("ocean").unwrap();
```

```rust
// 位图与矢量图标按需即时缩放，无每帧命令分配；
// Scroll 从保留式布局自动推导滚动边界，内置惯性、回弹与嵌套链式滚动。
ui! {
    Scroll (grow: 1.0) {
        Image ("avatar")
        Image (src: ICON_HOME, color: ColorToken::Primary, viewbox: 24)
        walk items.iter() with item {
            Text (item.label, height: 60, bg_color: item.color)
        }
    }
};
```

### 动画与定时器

```rust
use mirui::anim::{Spring, SpringConfig};

let mut spring = Spring::preset(
    Fixed::ZERO,
    Fixed::from_int(100),
    SpringConfig { duration_ms: 220, bounce: Fixed::from_f32(0.3) },
);
spring.retarget(Fixed::from_int(200), None);

#[animate(component = AnimateOpacity)]
fn apply_opacity(value: motion!(), opacity: component!(mut Opacity)) {
    opacity.0 = value;
}

#[timer(every = 1_000)]
fn advance(counter: model!(Counter)) {
    counter.increment();
}
```

通过 `app.add_system(AnimateOpacity::system())` 和 `app.add_timer(advance::timer(counter))` 注册。内置多点捏合/旋转手势、`StreamingStorage` 固定快照、`ResourceManager::overlay`（`ResourceLayer`）/ `SharedBytes` 零拷贝映射与脚本化 `SimAction` 无头测试，详见 [`docs/zh/scrolling.md`](docs/zh/scrolling.md)、[`docs/zh/resources.md`](docs/zh/resources.md) 与 [`docs/zh/typography.md`](docs/zh/typography.md)。

### 内置插件

| 插件 | 注入能力 |
| --- | --- |
| `AutoSuspendPlugin` | 将 `AppSuspend` / `AppResume` 桥接为 `SuspendRequest` |
| `PerfReportPlugin` | `SystemPerfSnapshot`、`PerfResetFlag` 与 `on_timing` 钩子 |
| `FpsSummaryPlugin` | `on_timing` 帧耗时统计（阶段耗时、壁钟时间、回调节奏） |
| `BudgetReportPlugin` | 周期核对平均 / p99 耗时并在超限时触发 `BudgetViolation` 回调 |
| `CacheReportPlugin` | 周期汇报缓存驻留与淘汰统计 |
| `InputFeedbackPlugin` | `InputFeedback` 资源、光标/旋钮焦点系统与事件/渲染前钩子 |
| `KeyboardFocusPlugin` | 跨交互控件的 Tab / Shift+Tab / 方向键焦点遍历 |
| `KeymapPlugin` | 作用域化 1–3 键和弦快捷键（`g g`、`Space f f`），触发 `KeymapTriggered` 并与 `HelpBar` 实时同步 |
| `GamepadPlugin`（`gamepad`） | 手柄输入归一化与按键/摇杆分发 |
| `ResourcePlugin` | 具名 `AssetProvider` 注册表与共享 `AssetCacheConfig` 块缓存 |
| `ImageResourcesPlugin` | 有界图像 `ResourceManager`、元数据探测与按需 `poll_pixels_in` 解码池 |
| `AudioPlugin`（`audio`） | `AudioHandle`、`AudioStateSignal` 及音频生命周期钩子 |

自定义插件实现 `mirui::app::plugin::Plugin` 即可接入。

---

## 动态模块与实时预览（`mircc` + `mirvm`）

<p align="center">
  <img src="docs/assets/readme-mirvm.svg" alt="mirui 同源双模动态模块：同一份带 #[model(export)]、#[compose(export)]、#[preview] 与 mirvm.toml 的 Rust 源码，既可通过 mirui-macros 静态编译进固件，也可经 miril 与 mircc 编成自包含 .mirx 包，在 no_std 沙箱虚拟机 mirvm 中原子热替换并在浏览器实时预览" width="1200" />
</p>

`mircc` 与 `mirvm` 让你在不离开 mirui Rust 编写体系的前提下，把可热更新、强沙箱隔离的动态界面带到 MCU、桌面端与浏览器：

- **同源双模，一份代码两用** — 使用 `#[model(export)]`、`#[compose(export)]`、`#[system(..., export)]`、`#[timer(..., export)]`、`style!`、`ui!` 编写的同一份源码，无需改动即可经 `mirui-macros` 静态编译进固件（AOT），或由 `mircc` 编译为 `MRVM` 字节码运行在 `mirvm` 中；两条路径共享 `miril` 前端与确定性 `mirui-schema` ABI 指纹。
- **`#![no_std]` 零稳态分配沙箱** — `mirvm` 内置单遍字节码 Verifier，在零 `unsafe` 前提下强制执行指令预算与调用栈上限，并隔离挂载故障（损坏或缺失的模块由 `mirvm::mount` 渲染安全故障框，绝不 panic 拖垮宿主固件）。
- **原子热替换并保留运行时状态** — 重载 `.mirx` 模块时原子替换其 UI 树、系统与定时器，同时按兼容的字段 schema 保留已存活的 `#[model]` 实例状态，实现 OTA 换肤与功能升级不丢用户状态。
- **自包含 `.mirx` 包与零样板扩展接口** — `mirvm.toml` 可将多文件 Rust 源码与字体、图片、矢量、多语言词表及第三方扩展资产（如 2.5D `SpriteStack` 模型）打包进单个 `.mirx` 文件，并自动生成类型安全常量模块 `mod assets;`。外部扩展通过 `#[mirui::native(commands(...))]`、`mirui::ecs::DeferredCommands` 与 `ModuleResourcesPlugin::with_asset::<A>()` 无缝接入。
- **一等 `#[preview]`、固件选表裁剪与 Live-Link** — `#[preview(name, size, theme)]` 统一服务无头仿真测试与多变体预览；`mircc link` + `ModuleResourcesPlugin::from_profile` + `VmLimits::mcu_standard()` 可将固件精确裁剪到目标模块所需的原生调用集合；[`mirui-live`](extensions/live) 则通过 USB / UART / BLE / TCP / WebHID 将真机直连 [Playground Studio](https://mirui.rs/playground/)，实现零烧录推送、2D X-Ray、设备日志回传与双向状态同步。

```rust
// 1. 一次编写（既可静态编译进固件，也可由 mircc 打包为 hud.mirx）：
#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
}

#[model]
impl Telemetry {
    pub fn rev(&mut self, delta: i32) {
        self.rpm = (self.rpm + delta).clamp(0, 9_000);
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (padding: 14, gap: 10, bg_color: ColorToken::Surface) {
            Text (font_size: 28, ${ format_args!("{} RPM", state.rpm()) })
            Button ("+400 RPM") on Tap { state.rev(400); }
        }
    }
}

#[preview(name = "HUD · Dark", size = (440, 260), theme = "dark")]
pub fn hud_preview(state: model!(Telemetry)) -> Entity {
    ui! { panel(state) }
}
```

```rust
// 2. 宿主通过 ModuleResourcesPlugin 挂载 .mirx 动态模块：
use mirvm::ModuleResourcesPlugin;

app.add_plugin(
    ModuleResourcesPlugin::new()
        .with_native_api::<SpriteStackApi>() // 自动注册 `SpriteStackAsset`（独立解码器可用 `.with_asset::<A>()`）
        .with_watched_file("hud", "hud.mirx"), // 或 `.with_mirx("hud", include_bytes!("hud.mirx").as_slice())`
);

// 在任意 #[compose] 树内挂载——hud.mirx 更新时原地热替换并保留 Telemetry::rpm：
ui! {
    Column (grow: 1.0) {
        mirvm::mount("hud::panel")
    }
};
```

<details>
<summary>动态模块 Crate 分层架构</summary>

| Crate | 职责 | 目标环境 |
| --- | --- | --- |
| **`mirui-schema`** | 控件、样式、事件、Token、图标的稳定数值 ID、`schema_abi_fingerprint()` 与原生 `ApiCatalog` 线格式 | `#![no_std]` |
| **`miril`** | 共享 `syn` + `xrune` 解析前端、HIR 名称解析、基于 `ApiCatalog` 的类型推断与 THIR 降级 | 宿主 / 构建期 |
| **`mircc`** | 安全 Rust 子集编译器（`mircc::Compiler` 与 CLI：默认编译/打包/`--check`、`fmt`、`inspect`、`link`、`previews`、`completions`） | `std` 与 `wasm32` |
| **`mirvm`** | 单遍字节码校验器、原生 API 链接器、`NativeProfile`、`ModuleResourcesPlugin`、`mirvm::mount` 与每 `World` 独立 `VmRuntime` | `#![no_std]` + `alloc` |
| **`mirx`** | 受检二进制容器，在单文件内封装 `MODULE` 字节码及 `FONT`、`IMAGE`、`FRAMES`、`VECTOR`、`META`（i18n）与扩展块 | `#![no_std]` |
| **`mirui-live`** | 传输无关 COBS/CRC 线协议、`#![no_std]` `LiveHost` / `LivePreview` 与 `std` `HostClient`，提供真机实时热重载与双向镜像 | `#![no_std]` / `std` |

</details>

完整的安全子集语法、宿主绑定与 OTA 流程详见 [`docs/zh/dynamic-modules.md`](docs/zh/dynamic-modules.md)。

---

## MIRX 资产容器与 2.5D Sprite Stack

<p align="center">
  <img src="docs/assets/readme-mirx.svg" alt="MIRX 受检媒体管线：gen-mirx 将图片、字形与分块帧动画编码进受检 MIRX 容器，按 DecodeRequest 内存与对齐契约规划，支持零拷贝 Flash 借用与调用方自有缓冲零分配播放" width="1200" />
</p>

`mirx` 同时承担静态媒体（`IMAGE`、`FONT`、`FRAMES`）与自包含动态模块包（`MODULE` + 扩展块）的受检二进制容器，支持 RAW（零拷贝借用）、原生像素、RLE、LZ4、无损频域与有损频域编码，并通过 `DecodeRequest` 显式声明内存域、对齐与 Cache 契约：

```sh
cargo xtask gen-mirx image  --in logo.png --out logo.mirx --format rgba8888 --coding frequency-quantized --quality 75
cargo xtask gen-mirx frames --in frame-000.png --in frame-001.png --out animation.mirx --format rgba8888 --tile 32x32
```

<details>
<summary>显式 Flash、DMA 对齐与 Cache 边界 CLI 选项</summary>

```sh
cargo xtask gen-mirx image --in logo.png --out logo.mirx --format rgba8888 \
  --coding frequency-quantized --quality 75 --input-memory flash \
  --output-align 64 --stride-multiple 64 --output-memory shared-noncoherent \
  --workspace-align 64 --workspace-memory shared-coherent

cargo xtask gen-mirx frames --in frame-000.png --in frame-001.png --out animation.mirx \
  --format rgba8888 --tile 32x32 --input-align 64 --input-memory flash \
  --output-align 64 --stride-multiple 64 --output-memory shared-noncoherent \
  --workspace-align 64 --workspace-memory shared-coherent
```

</details>

```rust
use mirui::render::mirx::{ByteAlignment, MirxDecodeOptions, SurfaceRequirements};
use mirui::render::texture::Texture;

let options = MirxDecodeOptions::new().with_requirements(
    SurfaceRequirements::aligned(ByteAlignment::B64).with_stride_multiple(64),
);
let texture = Texture::from_mirx_with(include_bytes!("logo.mirx"), options)?;
```

- **零分配播放与字体解码**：`Texture::plan_mirx`、`Frames::plan_mirx` / `FramesPlan::bind`（`FramesSession::{present, present_at_ticks}`）、`Frames::from_mirx`（`present_at_ms` / `advance_ms` / `into_live`）与 `MirxFontProvider::from_mirx_with_storage` 一次性绑定调用方静态缓冲并返回借用光栅切片，无隐藏每帧或每字形堆分配。
- **2.5D Sprite Stack**：[`extensions/sprite-stack`](extensions/sprite-stack) 支持分层 MIRX 与程序化 `SolidStack` 模型渲染，应用于 [`Pixel Flight`](gallery/pixel-flight)、[`Flux Run`](gallery/flux-run) 与 [`Continuum`](gallery/continuum)。
- **帧序列预览工具**：`cargo run -p gallery --no-default-features --features snapshot --example mirx_frames_snapshot -- /tmp/mirx-frames.ppm`。

---

## 性能与帧诊断

<p align="center">
  <img src="docs/assets/readme-performance.svg" alt="ESP32-S3 与 ESP32-C3 真机 mirui-bench 性能对比图：ESP32-S3 128x128 14.1 ms（70.8 FPS，评分 940），360x360 仅占 28.1 KiB SRAM 条带达 32.7 ms（30.6 FPS，评分 373），ESP32-C3 无 FPU 128x128 28.1 ms（35.6 FPS，评分 588），配合按需 Perfetto Span 追踪" width="1200" />
</p>

真机 [`mirui-bench`](benchmarks/mirui-bench) 标准实测（`RGB565Swapped`，精锐实战预设：`SwQuality::CRISP` + 1:1 多字号 `A4` 点阵 + `TextEngine::SIMPLE`，全部视觉项与宿主机参考帧逐像素 FNV-64 对齐）：

| 设备与档位 | 帧缓冲占用 | `mirui Score v1` *（基线）* | Orbit Cockpit 均耗（FPS） | 脏区 / 命中底噪（FPS） |
| --- | --- | --- | --- | --- |
| **ESP32-S31**（RV32IMAFC 320 MHz + Octal PSRAM + IRAM）— Compact `128×128` | `32 KiB` HP SRAM | **1,352** *（857）* | **9.3 ms**（`107.5 FPS`） | **1.6 ms**（`622 FPS`） |
| **ESP32-S31**（RV32IMAFC 320 MHz + 250 MHz Octal PSRAM）— Embedded `360×360` | `253 KiB` Octal PSRAM | **523** *（293）* | **21.9 ms**（`45.6 FPS`） | **1.6 ms**（`626 FPS`） |
| **ESP32-S3**（240 MHz + IRAM + PIE）— Compact `128×128` | `32 KiB` SRAM | **940** *（551）* | **14.1 ms**（`70.8 FPS`） | **3.3 ms**（`307 FPS`） |
| **ESP32-S3**（240 MHz + IRAM + PIE）— Embedded `360×360` | `28.1 KiB` SRAM（`Band-40`） | **373** *（143）* | **32.7 ms**（`30.6 FPS`） | **3.3 ms**（`306 FPS`） |
| **ESP32-C3**（RV32IMC 160 MHz，无 FPU）— Compact `128×128` | `32 KiB` SRAM | **588** *（388）* | **28.1 ms**（`35.6 FPS`） | **4.5 ms**（`224 FPS`） |
| **ESP32-C3**（零 PSRAM）— Embedded `360×360` | `11.3 KiB` SRAM（`Band-16`） | **155** *（零 PSRAM）* | **114.6 ms**（`8.7 FPS`） | **4.6 ms**（`218 FPS`） |
| **宿主机软件光栅**（单线程 `aarch64`）— `128×128` / `360×360` / `800×480` | 宿主机内存 | **207,040** / **88,920** / **43,603** | **75.7 µs** / **144.2 µs** / **233.5 µs** | **9.3 µs** / **9.9 µs** / **9.8 µs** |

- **跨平台标准基准（`mirui-bench`）**：24 项确定性 `#![no_std]` 基准生成几何加权 **`mirui Score v1`** 实机评分卡，对比标准画质与精锐实战（`SwQuality::CRISP` + 1:1 多字号 `A4` 点阵 + `TextEngine::SIMPLE`）以及 ESP32-S31 / ESP32-S3 / ESP32-C3 真机全屏 vs `BandSurface` 条带渲染表现。交互式对比面板与调优指南详见 [`docs/zh/tuning/index.md`](docs/zh/tuning/index.md)。
- **按需计时**：仅在启用 `FpsSummaryPlugin`、`BudgetReportPlugin`、活跃追踪或 `app.request_timings(true)` 时采集耗时，默认零时钟开销。
- **Perfetto Span 导出**：使用 `mirui::trace_span!("name")` 或 `#[mirui::trace_fn("name")]` 打点，经 `PerfReportPlugin` 或 `mirui::core::perf::Capture` 采集并导出 Chrome Trace JSON（`std` 下用 `PerfReportPlugin::with_perfetto_writer`，ESP32 串口抓取脚本见 [`mirui-examples`](https://github.com/W-Mai/mirui-examples)）。详见 [`docs/zh/timing-diagnostics.md`](docs/zh/timing-diagnostics.md)。

---

## Feature 开关

默认启用 `["quad-aa", "log-stderr", "complex-scripts"]`；裸机 MCU 目标请设置 `default-features = false`。

| Feature | 能力说明 |
| --- | --- |
| `quad-aa` *（默认）* | 3D 变换四边形抗锯齿（`std` 使用 Fixed64 SDF，`no_std` 使用 2×2 超采样） |
| `complex-scripts` *（默认）* | 基于 `textflow-rs` 的阿拉伯语、天城文与泰语复杂文字整形（紧缺 Flash/I-Cache 的 MCU 可关闭） |
| `std` | 标准库单调时钟与宿主集成 |
| `sdl` / `sdl-gpu` | 桌面 SDL2 CPU 帧缓冲 / SDL2 GPU + Lyon 路径三角化 |
| `wgpu` / `wgpu-android` | 跨平台 GPU 渲染器（`wgpu` + `winit`） |
| `softbuffer` | 零外部 C 库依赖的桌面 CPU 窗口（`winit` + `softbuffer` / macOS `IOSurface`） |
| `web-canvas` | WebAssembly HTML Canvas 后端 |
| `linux-fb` / `linux-drm` | 无桌面 Linux 帧缓冲 / KMS-DRM 与 `evdev` 输入 |
| `nuttx` | NuttX RTOS 帧缓冲与 syslog 后端 |
| `tui` / `crossterm` | 无头字符网格 TUI 核心（`MemoryTuiSurface`）/ 实时终端后端（`CrosstermSurface`） |
| `runtime-ttf` | 分页图集运行期 TrueType/OpenType 光栅器（`RuntimeTtfFontProvider`、`RuntimeTtfBytes::from_file_mmap`） |
| `audio` / `cpal-audio` / `sdl-audio` / `web-audio` | 全整数 PCM 混音器、静态乐谱与 `cpal`（`CpalAudioSink`）/ SDL / Web Audio 输出 |
| `gamepad` / `sdl-gamepad` / `web-gamepad` | 手柄输入抽象（`GamepadPlugin`）及 SDL2 / 浏览器 Gamepad API 后端 |
| `persistence` | 基于 `serde` + `postcard` 的状态持久化 |
| `sync` | 跨线程安全的纹理、像素守卫、字节源与缓存句柄 |
| `perf` | 框架与后端内部诊断探针（`DecisionTrace`、`AdmissionTrace`、`SwRenderer` / 响应式 / SDL-GPU 区间） |
| `preview` / `preview-registry` | `#[preview]` 元数据与可选的链接期预览注册表（`linkme`、`std`） |
| `log-stderr` *（默认）* / `log-nuttx-syslog` / `log-web-console` | 内置标准错误、NuttX syslog 与浏览器控制台日志 Sink |
| `log-max-level-*` / `log-bridge` / `tracing-bridge` | 编译期日志级别裁剪及 `log` / `tracing` 桥接 |

---

## 文档索引

| 分类 | 中文专题指南 |
| --- | --- |
| **快速上手** | [快速开始](docs/zh/quickstart.md) · [内置控件](docs/zh/widgets.md) · [组件组合](docs/zh/composition.md) · [视口与缩放](docs/zh/surface-sizing.md) |
| **状态与事件** | [状态管理](docs/zh/state-management.md) · [Model 集合](docs/zh/model-collections.md) · [事件与回调](docs/zh/events.md) · [控件事件](docs/zh/widget-events.md) · [全局资源](docs/zh/resources.md) · [状态持久化](docs/zh/persistence.md) |
| **界面、特效与文本** | [特效、模糊与 3D](docs/zh/effects-3d.md) · [矢量绘制与图标](docs/zh/vector-drawing.md) · [主题与国际化](docs/zh/theming-i18n.md) · [排版与路径文本](docs/zh/typography.md) · [文本编辑](docs/zh/text-editing.md) · [滚动容器](docs/zh/scrolling.md) · [路由导航](docs/zh/navigation.md) · [剪贴板](docs/zh/clipboard.md) |
| **媒体与扩展** | [MIRX 媒体资产](docs/zh/mirx-media.md) · [动态模块（`mirvm` 与 `mircc`）](docs/zh/dynamic-modules.md) · [2.5D Sprite Stack](docs/zh/sprite-stack.md) · [音频与 PCM 混音](docs/zh/audio.md) · [跨线程共享纹理](docs/zh/shared-textures.md) |
| **后端与工具链** | [后端目标平台](docs/zh/backend-targets.md) · [混合后端与回退](docs/zh/backend-fallback.md) · [终端（TUI）后端](docs/zh/tui-backend.md) · [移植指南](docs/zh/porting.md) · [性能调优](docs/zh/tuning/index.md) · [帧耗时诊断](docs/zh/timing-diagnostics.md) · [无头测试与仿真](docs/zh/testing.md) · [日志与 Feature 裁剪](docs/zh/logging-features.md) |
| **开发协作** | [自动化测试架构](docs/zh/test-architecture.md) · [CI 门禁与验证指南](docs/zh/ci.md) |

---

## 本地校验

```sh
cargo xtask ci --list   # 查看可选校验项
cargo xtask ci          # 运行完整验证流水线
```

各测试分组、前置依赖与并行工作流详见 [`docs/zh/ci.md`](docs/zh/ci.md)。

## 许可证

MIT
