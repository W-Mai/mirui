# UI、布局与渲染优化 {#ui-and-rendering}

这部分优化与具体芯片无关，直接作用在 `mirui` 的应用声明、自定义 `#[view]`、资产加载与脏区规划上。在去调链接脚本或超频总线之前，先把这几处打干净，往往就能省掉一半以上的无效工作。

---

## 1. 高频动画控件改用纯绘制属性，避免每帧触发 Flex 布局 {#paint-only-hot-props}

在 `mirui` 中，改动 `width`、`height`、`padding`、`gap` 等布局属性会标记 `Dirty` 并进入布局求解；而仅影响绘制的属性只标记 `VisualDirty`，走 O(dirty) 的 `PaintOnly` 快速通道。

对于每秒更新 30–60 次的进度条、音频电平表或仪表指针，不要每帧改 `View` 的布局宽度——将其封成一个固定外框的自定义 `#[component]`，把进度值作为普通绘制属性传入 `#[view]`，在 `paint.rect()` 内直接算出前景矩形：

```rust
#[component]
#[derive(Default)]
struct SmoothBar {
    #[property]
    pub frac: Fixed,
}

#[view(component = SmoothBar, name = "SmoothBar", priority = 60)]
fn smooth_bar_render(
    bar: component!(),
    theme: res!(mirui::ui::Theme),
    paint: paint!(),
) {
    let rect = paint.rect();
    let state = paint.state();
    let track = ThemedColor::Token(ColorToken::SurfaceVariant).resolve_in(&theme, state);
    let fill = ThemedColor::Token(ColorToken::Primary).resolve_in(&theme, state);
    let radius = rect.h / Fixed::from_int(2);

    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: track,
        radius,
        opa: 255,
    });
    let w = rect.w * bar.frac.clamp(Fixed::ZERO, Fixed::ONE);
    if w > Fixed::ZERO {
        paint.draw(&DrawCommand::Fill {
            area: Rect { w, ..rect },
            transform: paint.transform(),
            quad: paint.quad(),
            color: fill,
            radius: radius.min(w / Fixed::from_int(2)),
            opa: 255,
        });
    }
}
```

> [!TIP]
> 对于固定尺寸盒子里变化的普通矩形叶子（如单行进度条）或宽高未变的 `Text` 更新（如固定位数计数器 `"45"` → `"46"`），`mirui` 已内置局部叶子原地更新快路径，也会留在 `PaintOnly`；但如果外框宽度会随字符变宽/变窄跳动，仍会回退全树布局——给高频跳动的数字加上固定宽度并使用零堆格式化 `Text(text: ${ format_args!("{:02}", fps) }, capacity: 4)` 可稳定命中原地快路径。

---

## 2. 优先用零堆解析原语，避免在 `#[view]` 中每帧构造 `Path` {#prefer-analytic-draw-commands}

在自定义 `#[view]` 里每帧 `Path::new()` + 循环算 `cos_deg`/`sin_deg` 拼多边形再提交 `DrawCommand::FillPath`，会同时带来三笔开销：堆上分配顶点 `Vec`、路径展平、以及多边形扫描线边表（AET）排序。

只要几何形态能被内置解析原语覆盖，优先直接发对应命令：

| 常见图形 | 推荐做法 | 原因 |
| --- | --- | --- |
| 圆弧 / 环形进度条 / 仪表盘刻度 | `DrawCommand::Arc` | 零堆分配整数解析光栅化，无 `Path` 顶点缓冲与扫描线排序 |
| 卡片 / 胶囊 / 进度条 / 圆角按钮 | `DrawCommand::Fill` + `radius` / `DrawCommand::Border` | 走专用圆角解析行填充与 RGB565 span 快路径 |
| 固定不变的矢量图标与装饰线 | 编译期 `path!` 宏或预烘焙 `MIRX` 资产 | 常量切片驻留 `.rodata`，运行期零堆分配 |
| 必须使用任意贝塞尔路径时 | 仅在参数变化时重建并复用，避免无变化帧重复采点 | 减少每帧堆抖动与展平计算 |

---

## 3. 严守有界缓存与零堆静态资产 {#bounded-caches-and-assets}

嵌入式主战场（100–200 KiB 堆）上，堆碎片和隐式扩容是帧抖动与 OOM 的首要来源：

- **构建期明确有界配置**：使用 `AppConfig::mcu_standard()`（默认 32 条活路径、32 KiB 文本排版缓存、关闭离屏像素池），必要时再用 `.text_layout_limits(...)`、`.path_capacity(...)`、`.offscreen_pool_budget(...)` 按实测微调；
- **字体池显式限额**：不要在 MCU 上用 `MaxSize::Unbound`，显式传入 `FontManager::new(MaxSize::Bytes(32 * 1024), Font::default())`（按实际字号数量调整）；
- **静态资产零拷贝驻留 Flash `.rodata`**：字体、位图与动图通过 `include_mirx!`（详见[MIRX 媒体资产与编解码](../mirx-media.md)）直接借用只读字节切片，启动期零堆拷贝；
- **提前预留文本容量**：高频更新的 `Text` 声明合理的 `capacity: N` 并配合 `format_args!`（如 `Text(text: ${ format_args!("{:03}", val) }, capacity: 8)`），避免运行期反复分配和扩容字符串缓冲。

---

## 4. 像素格式在渲染源头对齐屏幕总线 {#pixel-format-alignment}

绝不要在 `Surface::flush()` 中写逐像素字节翻转或 R/B 通道互换循环。直接为 `DisplayInfo::format` 选定与目标硬件字节序一致的 `ColorFormat`：

| 目标显示链路 | 推荐 `ColorFormat` | 收益 |
| --- | --- | --- |
| 小端 MCU + SPI / QSPI TFT（`ST7789`、`ST7735`、`GC9A01`、`ILI9341`） | `RGB565Swapped` | 软件光栅直接写出大端 565，SPI DMA 零拷贝直发；二进制字形与 1:1/2:2 `Blit` 均走对称快路径 |
| 并口 RGB / LTDC / MIPI DSI 16-bpp | `RGB565` | 匹配小端 16 位总线，零字节交换 |
| Linux DRM / `fbdev` / NuttX 32-bpp（内存序 BGRX/BGRA） | `BGRA8888` | 直接写入内存序 B-G-R-A，消除整帧 R↔B 通道互换 |
| 桌面 WGPU / Web Canvas / OpenGL 纹理 | `RGBA8888` | 对齐图形 API 默认上传格式 |

---

## 5. 选对脏区合并策略与双缓冲镜像 {#dirty-and-redraw-strategy}

`mirui` 默认仅重绘发生视觉变化的局部物理脏矩形（`PhysicalRect`）。根据你的屏幕总线特性选择 `Surface::redraw_strategy()`：

- **`RedrawStrategy::Adaptive`（默认）**：保留多个互不重叠的小脏矩形分别刷屏。适合局部 1–3 个控件独立跳动的场景（如时钟秒数 + 顶部状态图标），显著减少传输像素总数；
- **`RedrawStrategy::BoundingBox`**：把同帧多块脏区合并为一个外接矩形一次提交。适合 SPI/QSPI 片选与 `CASET`/`RASET` 命令建立开销大、且同帧有 5+ 个邻近控件一起变动的仪表盘场景；
- **双缓冲不要每帧全屏 `memcpy`**：在双缓冲 `Surface` 上实现 `FramebufferAccess::all_buffers`（详见[双缓冲扫描输出与自动脏区镜像](../porting.md#double-buffered-scanout-and-mirroring)），`SwRendererFactory` 会自动只镜像上一帧的局部脏区。

> [!NOTE]
> 在大树上，尽量避免给整棵页面根容器挂不必要的运行期变换（`WidgetTransform`）或整页 `OffscreenRender`，否则会让局部小更新失去 `PaintOnly` 快速覆盖更新资格，扩大每帧 `seed_prev` 扫描范围。

---

## 6. 嵌入式「精锐实战」画质档：1:1 多字号点阵 + `SwQuality::CRISP` {#embedded-crisp}

默认标准档（`SwQuality::STANDARD` + 单字号字体缩放 + `quad-aa`）为所有图元保留完整亚像素抗锯齿与任意字号缩放。但在嵌入式小/中屏（`128×128`～`360×360`）上，通过以下低视觉损失开关组合（并在单标量 LTR 文本场景下搭配 `TextEngine::SIMPLE`），可在**观感基本无损、甚至小号文字更锐利**的前提下将整套基准再提速 **+26%～+55%**：

```rust
use mirui::prelude::*;
use mirui::render::{SwQuality, SwRendererFactory};

// 直接在 AppBuilder 上启用 SwQuality::CRISP（同时支持 FramebufSurface 与 BandSurface）：
let app = App::builder(surface)
    .sw_quality(SwQuality::CRISP)
    .build();

// 或显式配置软件渲染器工厂：
let renderer_factory = SwRendererFactory::default().with_quality(SwQuality::CRISP);
```

1. **按实际 UI 字号打包 1:1 多字号 `A4` 点阵字体（收益最大且画质反向提升）**：
   - 当字体只打包单一字号（例如 `16 px`）却以 `9–14 px` 渲染时，软件光栅每像素都要做双线性缩放，既慢又发糊；
   - 将常用字号（如 `8..=16 px`）直接打包为 4-bit 抗锯齿（`A4`）多字号 `MIRX` 字体，命中 `SwRenderer` 的 `RGB565`/`RGB565Swapped` 1:1 直写快路径，在 ESP32-S3 上让文本与滚动列表提速 **`2.17×`～`2.24×`**，总分单项拉升 **`+16.3%`**，同时文字比缩放版更清晰；
   - **不建议盲目退回 1-bit（`A1`）点阵**：实测 `A1` 相对 1:1 `A4` 总分仅多 `+1.9%`，但在 `8–11 px` 小字号上自动二值化容易出现竖画断裂与笔画粘连，性价比极低。
2. **启用 `SwQuality::CRISP`（`snap_pixels = true`, `path_aa = false`, `arc_aa = true`, `fast_blend_565 = true`, `analytic_circle_border = true`）**：
   - `snap_pixels = true` 将轴对齐矩形与贴图对齐物理整数像素，绕开亚像素双线性重采样，图标边缘更利落（整套约 `+3.3%`）；
   - `path_aa = false` 将多边形 AET 扫描线由 4× 子扫描线切换为 1× 中心采样直填（无累加缓冲），直线与矢量路径提速 **`+43%`～`+59%`**；
   - `fast_blend_565 = true` 将不透明 `RGB565`/`RGB565Swapped` 半透明混合切换为 5-bit SWAR（经形式化证明与 565 域精确解误差 `<= 1 LSB`），并与板级 SIMD 加速核保持 0 LSB 逐比特一致；
   - `analytic_circle_border = true` 将轴对齐正圆边框直接交由解析圆环光栅化，省去 4×4 超采样；
   - **保留 `arc_aa = true`**：实测关闭圆弧抗锯齿整套仅增 `+1.1%`，但仪表盘 `1–2 px` 细圆环会出现明显锯齿断口。
3. **无斜向贴图边缘柔化需求时关闭 `quad-aa` 特性（`default-features = false`）**：
   - 在 ESP32-S3 上让 2D 任意角度旋转贴图提速 **`1.94×`**（`3.4 → 6.6 FPS`），对所有常规卡片、文字与图标完全零视觉影响。

> [!TIP]
> 在基准面板中切换 **标准画质 / 精锐实战** 即可查看各芯片开启该组合后的完整实机成绩（ESP32-S3 `E-240 → E-373` `+55.4%` / `C-693 → C-940` `+35.6%`，ESP32-C3 `C-467 → C-588` `+25.9%` / `E-118 → E-155` `+31.4%`），切换 **CPU / 内存** 视图或展开任意行还可一键对比目标帧率 CPU 占用、片上/外置堆峰值与「标准图 / 精锐图」真实帧缓冲截图。
