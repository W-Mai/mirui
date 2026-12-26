# 混合后端与软件回退 {#exact-backend-fallback}

`mirui` 在任何绘制命令修改目标像素之前，都会先行分类并校验其渲染路由（`RenderRoute`）。只有当硬件后端的原生路径能够完整保留本次请求的几何形状、画刷（paint）、裁剪、混合模式、滤波与透视投影时，才会走原生硬件路径；其余超出原生能力的操作，要么进入有界局部软件回退（exact bounded fallback），要么返回强类型 `RenderError`。

<ArchFlow kind="compose-backend-route" />

| 主题 | 直达章节 |
| --- | --- |
| `Native` 与 `ExactFallback` 判定及最多三步传输契约 | [路由判定契约](#route-contract) |
| 坐标量化边界与 `PhysicalRect` / `PlaneRequirements` | [几何与内存边界类型](#geometry-and-memory-types) |
| 提供按行对齐的调用方回退工作区 | [对齐的调用方工作区存储](#aligned-caller-storage) |
| 各后端原生能力边界与脏区局部刷新行为 | [渲染后端行为与脏区局部刷新](#backend-behavior) |
| 控件离屏输出缓存与失效策略 | [保留的控件离屏输出](#retained-widget-outputs) |

## 路由判定契约 (`RenderRoute`) {#route-contract}

### ExactFallback 与 Native 路由边界 {#exactfallback-vs-native-routing}

`RenderRoute::Native` 不产生任何回退分配、回读或上传。`RenderRoute::ExactFallback(FallbackRegion)` 携带局部软件重放所需的物理目标矩形与按行对齐的字节跨距（row stride）。规划在触碰目标之前完成，因此存储缺失、对齐非法或容量不足均不会留下部分更新的残缺画面。

回退路径最多包含三步数据传输：

1. 当操作依赖已有目标像素时，读取裁剪后的目标区域；
2. 在同一局部 RGBA 平面内用软件光栅化器重放不支持的作用域；
3. 将该局部区域一次性写回或合成回目标。

当不透明隔离内容的混合语义不依赖目标像素时，可跳过第一步；共享绘制顺序与裁剪状态的连续操作会合并在同一个回退作用域内完成，避免每条命令反复跨越后端边界。

SDL-GPU 与原生 WGPU 对仿射及透视投影线条与圆弧采用有界目标区域回退，规划阶段在访问设备前即纳入描边外扩与裁剪范围。仿射请求保持软件仿射光栅路径；透视描边则在物理坐标下重新定基（rebase），避免对分数区域偏移做二次缩放。

`PaintCtx::with_clip_path` 在后端支持原生路径裁剪时走原生路径，否则通过 `plan_scope` 与 `render_scope` 执行完整闭包。规划失败直接跳过闭包；进入成功后仅执行一次、保留嵌套裁剪顺序与绘制上下文，并在同时出现绘制错误与写回错误时优先保留绘制错误。区域重定基会将纯平移的仿射命令维持为仿射操作，而不会误选透视投影光栅路径。

### 软件光栅化快速路径 {#software-rasterizer-fast-paths}

当命令在纯软件后端或有界 `ExactFallback` 局部区域内执行时，软件光栅化器会针对不同几何与着色特征启用专门的扫描线、定点数与跨度（span）混合快速路径，同时严格保持精确覆盖率、整数舍入与零单次绘制堆分配：

| 子系统 / 操作类型 | 快速路径与特化策略 | 精度与内存分配契约 |
| --- | --- | --- |
| **仿射圆角与普通矩形填充** | 仿射圆角填充走四边形（quad）光栅路径（保留局部圆角半径、不透明度、视口缩放与裁剪掩码）；普通仿射填充保持矩形路径。 | 直接绘制与局部区域作用域保持完全一致的几何语义。 |
| **扫描线恒定颜色线性渐变** | 当物理颜色沿扫描线保持恒定时，每行仅求值一次颜色。 | 绘制局部采样器在命令结束后不保留状态；分数与透视采样保留原始坐标求值。 |
| **居中与轴对齐径向渐变** | 在每个整数扫描线内复用纵向距离平方，每条命令一次性准备常量 `Pad` 截断边界，并在整数像素坐标下直接求值而不升格为宽分数乘法。 | 完全容纳于通用采样器存储内；居中参数使用带精确截断的有界定点除法；启用 `std` 时宽定点平方根仅在精确整数下取整校验通过后才接受浮点候选值。 |
| **渐变色标步进与插值** | 将每个已转换的区间边界传递至下一色标区间，并利用选定的归一化区间界定定点分数以使用 32 位算术求出精确商。 | 保留完整 `Q48.16` 定点分数与精确整数通道舍入；归一化 MIRX 偏移使用精确单精度转换。 |
| **路径光栅化与跨度着色** | 在既有行暂存区记录加权区间边界，借用像素前先裁剪扫描线边界，并在不透明字节通道目标上对纯色/扫描线恒定渐变按恒定覆盖率跨度（span）批量计算。 | 有效写入 Alpha 为 0 的样本直接跳过偏移计算与混合；不新增展开覆盖率数组、中间图像或单次绘制分配。 |
| **最近邻 RGBA 整数/分数放大** | 在不透明目标上通过有理数采样器与固定颜色跨度混合器合并重复源下标；当源行与命令完全不透明时，通过互不重叠的行切片直接复用已完成的目标行。 | 有效不透明度无法达到 `1` 的行在查表前即跳过；带透明通道目标、缩小采样与掩码保留逐点采样。 |
| **目标像素写入与通道混合** | 不透明目标上的软件混合在独立整数通道（lanes）中并行求值 R/B 通道；`RGBA8888`、`BGRA8888` 与 `RGB888` 直接按序写入有界字节切片。 | `AlphaMode::Blend` 保留直通 Alpha 合成；`RGB565` 变体保留共享整数打包与量化规则。 |

## 几何与内存边界类型 {#geometry-and-memory-types}

各类型分别刻画不同边界，采用组合关系而非彼此别名：

```text
Rect<Fixed>                     带亚像素精度的逻辑几何矩形
└─ Viewport::physical_rect()
   └─ PhysicalRect<u16>         裁剪后的整数物理目标像素矩形
      └─ FallbackRegion         物理目标像素 + RGBA 行跨距 (stride)
         └─ PlaneLayout         局部像素格式、跨距、总字节数与对齐要求
            └─ AlignedPlane     经过校验的调用方自有字节切片
```

`PhysicalRect` 被表面、脏区刷新、目标回读、镜像拷贝、滚动平移与回退路由共同使用；`FallbackRegion` 保持独立，因为只有回退路由才承诺行布局与字节预算。若把完整的 `PlaneLayout` 塞进每条保留路由，会在小目标场景重放中重复存储格式、字节数与对齐字段。

数值转换严格遵循单向收敛流水线：

| 数值阶段 | 类型 | 生命周期 |
| --- | --- | --- |
| 布局、字形、路径、裁剪与仿射变换 | `Fixed` | 直至进入光栅化或视口转换 |
| 单应性矩阵（Homography）与透视投影中间值 | `Fixed64` | 直至完成投影校验 |
| 未裁剪的像素边缘与有符号位移 | `i32` | 目标边界裁剪之前 |
| 裁剪后的物理起点与宽高 | `PhysicalRect` 中的 `u16` | 目标边界裁剪之后 |
| 行跨距、容量、所需字节数与切片偏移 | `usize` | 仅限运行时内存寻址 |
| MIRX 图像宽高、偏移与跨距 | `u32` | 稳定的跨平台序列化表示 |
| SDL / WGPU / Web 宿主 API 坐标 | 后端要求的 `u32` 或 `f64` | 仅在最终调用宿主 API 的边界处转换 |

逻辑矩形在 `Fixed` 下缩放：左上向下取整（floor），右下向上取整（ceil），有符号边缘裁剪到目标范围，最后才转为 `u16`。空逻辑边界保持为空；后端直接消费 `PhysicalRect` 而不做二次舍入。Web Canvas 按物理像素应用矩形 scissor，路径裁剪保持其几何覆盖率。

## 对齐的调用方工作区存储 (`PlaneRequirements`) {#aligned-caller-storage}

`PlaneRequirements` 声明起始地址对齐与行跨距对齐。CPU 默认使用紧凑对齐 `1`；DMA、固件或 GPU 上传路径可显式请求对齐存储：

```rust
use mirui::render::{PlaneRequirements, ProjectiveFallback};

let requirements = PlaneRequirements::new(64, 64)?;
let fallback = ProjectiveFallback::borrowed_with(&mut bytes, requirements)?;
```

规划阶段将最小 RGBA 行字节数向上取整到所请求的跨距对齐倍数；绑定阶段校验实际切片起始地址、对齐跨距、受检 `stride_bytes * height` 以及可用容量，并在回读、软件重放与回写上传全程复用该同一跨距。普通原生路由不会检查或携带此存储。

## 渲染后端行为与脏区局部刷新 {#backend-behavior}

### 混合后端回退与脏区渲染流水线 {#backend-fallback-and-dirty-region-rendering}

<ArchFlow kind="dirty-fallback-layers" />

`Canvas::clear(&PhysicalRect, &Color)` 直接替换目标矩形内像素，不做混合、抗锯齿或逻辑缩放。区域会裁剪到当前目标，区域外像素保持不变；接口边界颜色为直通 RGBA，内部按目标 Alpha 编码写入。该方法须在成对 `push_clip`/`pop_clip` 作用域之外调用，保留其他绘制状态，后端错误通过 `flush()` 汇报。`Painter::clear` 与组合后端遵循相同物理坐标契约。

`DrawRequest::with_physical_clip(area)` 将写入限定在当前目标的整数像素内，不移动几何位置也不改写纹理坐标；后端将该边界与命令有效裁剪区求交。组合引擎转发完整请求，区域渲染则按区域物理起点平移该边界；独立离屏目标生产不继承父目标边界。原地模糊要求其完整采样区域位于边界内部；不支持局部滤波时在修改任何像素前返回 `RenderError::Unsupported(RenderFeature::Blur)`，需先产出离屏滤波结果再裁剪绘制。

帧写入作用域保留目标回读与背景采样能力：写入边界不会缩小采样请求，采样结果在写回帧目标时才按写入边界裁剪。

### 脏区计算与局部刷新 (`Dirty regions and partial flush`) {#dirty-regions-and-partial-flush}

`App` 拥有其重构的帧像素：重绘区域在带 Alpha 目标上从全透明零开始、在无 Alpha 目标上从黑色开始，随后正常绘制根节点背景。滚动平移最先执行，可复用的平移像素不会被清空。宿主背景应与 `App` 输出合成，而非隐式残留在其可写目标中；显式 `TargetUpdate::Incremental` 离屏编辑则保留原有内容。

`RendererFactory::mirror_buffers(backend, plan, redraw, viewport)` 接收本帧实际重绘的精确物理区域。多缓冲工厂先对非活动缓冲区应用 `plan.shifts` 平移，再将 `redraw` 拷贝过去，绝不可从逻辑 `plan.rects` 反向拼凑写入覆盖范围。查询脏区本身不清空像素也不确认帧；绘制或提交失败会保留整帧重绘需求。

`Surface::persistence()` 描述局部绘制能否复用既有像素，但不请求持续重绘：`Persistent` 跨帧保留完整后备缓冲；`DoubleBuffered`（buffer age = 2，`FramebufSurface::ping_pong` 的默认策略）会自动向新获取的槽位重绘“上一帧 + 本帧”的脏区并集，让双槽 DMA/扫描流水线重叠 CPU 渲染与硬件传输且无需 `mirror_buffers` 槽间拷贝；`Transient` 在有脏区时扩展为整帧重绘。`Surface::needs_redraw()` 汇报内容丢失且不消费该请求。`App` 在出现脏区或失效时重绘，将需要重构的瞬态帧扩展为全覆盖，并仅在提交成功后确认清除该请求。窗口暴露事件可直接重新呈现保留的软件上传纹理，无需再次光栅化场景。

`Surface::redraw_strategy()` 在不消费或修改逻辑脏区查询的前提下选择物理脏区分组策略：默认 `Adaptive` 保留稀疏独立区域并合并密集覆盖；`BoundingBox` 取非空脏区的外接矩形以减少树遍历次数，且不会把空闲帧强行升级为绘制。表面包装器随帧生命周期转发该策略。

### 各后端特性与配置 (`Backend capabilities`) {#backend-capabilities}

支持目标纹理的单重采样 SDL-GPU 窗口保留一张物理尺寸 RGBA 目标纹理并采用 `BoundingBox` 策略：像素存储为每物理像素 4 字节另加驱动开销，在初始化、缩放与渲染器重置时重建；稳定帧复用存储，提交成功后一次性拷贝至窗口上屏（该存储独立于图像上传缓存与 `Outputs` 预算，且不分配 CPU 帧缓冲）。多重采样窗口（含默认 OpenGL 4× 配置）因 SDL 纹理目标不保留窗口 MSAA，故保持直接窗口目标并在脏时整帧重绘；不支持或无法查询目标能力的驱动同样保持直接窗口路径，目标分配失败直接报错而不当作有效帧接受。

保留目标与多重采样窗口帧均在既有帧边界内保留命令裁剪，完成或中止帧都会恢复原始驱动状态；独立渲染器调用保留命令级清理，嵌套目标保留各自独立状态恢复。

保留 SDL 目标遵循原生目标 Alpha 与回退规则：非 `SourceOver` 合成需要已配置的 `SdlGpuRendererFactory::projective_fallback`（或 `AppBuilder::projective_fallback`）工作区，容量不足返回错误且不接受该帧。在输入事件之前探测到的窗口尺寸变化会在绘制前返回 `SurfaceUnavailable`、更新视口，并在重试时要求完整重构。

通过 `AppBuilder::max_fps(...)`、`App::set_max_fps(...)` 或 `FpsLimit` 资源设置的帧率上限会在平台维护后限制逻辑 tick 频率（含空闲 tick 与失败绘制），依赖 `MonoClock`（`std` 下自动启用休眠节拍，`no_std` 下通过 `AppBuilder::sleep(...)` 提供延时；未设上限或未安装时钟时无隐式帧率上限）。移动端宿主将其截止时间用于事件循环等待，并独立于窗口重绘请求运行系统，平台重绘不会让系统多跑一轮；Web 端沿用浏览器动画帧调度并在超频回调时跳过多余帧。

SDL 与 WGPU 的设备、呈现、多重采样与上传缓存配置见[环境搭建与多端工程](quickstart.md#desktop-sdl)。软件上传宿主通过 `PresentationSurfaceBuilder`（`.scale_policy(...)` 与 `.present_filter(...)`）配置光栅分辨率与呈现过滤，通过 `.framebuffer_budget(...)` 限制 CPU 像素存储，两者独立于 GPU 呈现延迟与上传缓存。

Linux DRM 通过 `LinuxDrmSurfaceBuilder::mode` 选择连接器模式，通过 `buffers` 分配扫描输出缓冲（默认 2 块；单缓冲直写扫描帧易撕裂，更多缓冲占用额外像素内存且不提升面板刷新率）。Gallery 支持通过 `MIRUI_DRM_MODE=640x480` 与 `MIRUI_DRM_BUFFERS=2` 调整。帧缓冲与嵌入式表面保持各自传输与同步行为，逻辑 tick 上限不会改变显示总线时钟。

对比处理耗时时须统一场景、物理尺寸、构建配置、呈现模式与缓存预热，并将平均帧耗时、尾延迟与呈现节拍分开汇报；回读、追踪与同步日志会给被测路径引入额外开销，衡量常规交互性能时应排除诊断采集。

### 局部区域编辑与刷新生命周期 (`Region edits and flush lifecycle`) {#region-edits-and-flush-lifecycle}

`App` 绘制或提交失败后，上一次确认的控件边界保持不变，且在帧缓冲滚动平移恢复前必须先完成一次全帧重绘；绘制前发生的布局或表面获取失败保留现有帧缓冲。完整帧与局部帧都在 `Surface::end_flush` 成功后调用 `RendererFactory::mirror_buffers` 同步可写轮换缓冲区。

`Renderer::flush()` 显式提交待决绘制并返回 `Result<(), RenderError>`（`Canvas::flush()` 通过适配器与组合后端延续相同契约）。`App` 在绘制及可选帧回读完成后、刷新表面前调用它；提交失败不确认帧基线。丢弃渲染器会释放资源而不提交待决绘制。

软件 `Blit` 执行在采样前获取一次经校验的源像素借用（覆盖仿射、四边形与透视绘制）。直接 `Canvas` 调用将源读取失败暂存至 `flush()`，`Renderer` 提交则即时返回；软件回退会把这类错误透传给外层后端，而不会掩盖为成功或改写为不支持几何错误。

软件目标区域编辑、回读目标、帧缓冲镜像与滚动平移均使用独占可写像素借用；每次可写借用推进一次目标上传修订号（即使区域回调改写像素后返回错误）。只读存储会被直接拒绝而不分配可写副本；区域视图保留行跨距、不含末行尾部填充，且作为瞬态上传源使用。

SDL-GPU 与原生 WGPU 目标回读直接写入传入的目标区域切片而无需中间 CPU 纹理，共享区域映射自动裁剪到目标范围并保留未覆盖像素与行填充；WGPU 保留 staging 复用与 Alpha 转换，显式快照仍持有独立像素，驱动传输本身可能产生同步与内部分配。

SDL-GPU 区域编辑借用既有的 `SdlGpuRendererFactory::projective_fallback` 存储（含对齐与硬容量上限），缺失或不足会在进入回调前拒绝编辑。透视绘制与区域编辑共享同一套读取/转换/编辑/写回路径；进入回调期间释放设备访问锁，以便回调读取同一设备上的其他源，回调失败不会上传部分改动。显式快照仍分配独立像素，GPU 上传资源不计入 CPU 工作区复用保证。

原生 WGPU 区域编辑与合成回退共享由渲染器工厂保留的 CPU 平面，`target_edit_budget`（在 `WgpuSurfaceBuilder` 或 `WgpuRendererFactory` 上配置）限定该平面容量，缺失或不足会在进入回调前被拒。存储在首次使用或扩容时准备、小编辑原地复用、调用 `trim_memory` 释放；回读映射在进入回调前结束，回调失败不上传半成品。GPU 回读 staging 与上传资源保持各自生命周期。

`Surface::begin_flush()` 在绘制前准备目标，`flush(area)` 传输每个物理脏区，`end_flush()` 接受已完成帧，三者均返回 `Result<(), RenderError>`。帧失败时 `App` 调用 `abort_flush()` 并保留待处理脏区。`SurfaceUnavailable` 表示可重试获取，由显式渲染返回且不刷屏 tick 警告。`frame_end()` 在包括空闲与失败 tick 在内的每轮维护平台完成状态与呈现重试。提交成功通常不代表屏幕已扫描完像素；DRM 会等待内核 flip 事件后才将释放的缓冲重新暴露给镜像拷贝，超时不会提前释放。

- **Software（纯软件后端）**：直接写入自有帧缓冲，通常无需 RGBA 回退平面。`SwRasterizer` 将 7 组可选软件光栅操作（`projection`、`path`、`arc`、`gradient`、`transformed`、`blur`、`sdf_font`）拆分为静态分发表（`BASIC` / `AFFINE` / `PROJECTIVE` 及 `.with_*()` / `.without_*()`），未启用能力显式返回 `RenderError::Unsupported` 并可由 LTO 裁切；基于 `BandAccess` 的条带渲染表面（`BandSurface` + `SwBandRendererFactory` / `present_band_frame`）则将每个物理脏区切分为有界条带逐条提交（`supports_scroll_blit() == false`、`supports_snapshot() == false`），无需分配全屏 CPU 帧缓冲；
- **WGPU**：受支持的透视几何与字形采样保持原生 GPU 执行；桌面端依赖目标像素的精确操作使用裁剪目标编辑平面；
- **SDL-GPU**：将裁剪后的单个区域读入配置的对齐平面，在本地完成软件重放后以相同跨距上传回纹理；
- **Web Canvas**：将紧凑 `ImageData` 行拷入配置平面重放，仅在浏览器 API 边界压缩并写回单个 `ImageData` 区域。

公开路由结果表达的是语义分类而非预测性性能指标。原生路径优先；回退开销与裁剪后的物理区域面积及跨后端次数成正比，而非与整张表面或字形总数成正比。

## 保留的控件离屏输出 (`Retained widget outputs`) {#retained-widget-outputs}

`App::snapshot()` 在渲染并呈现完整一帧的同时，在渲染器释放目标前拷贝其像素；它走常规帧准备与完成路径，不推进系统也不轮询输入。返回的 `Texture` 拥有独立像素并保留渲染器的原始像素格式与跨距（编码器必须检查二者而非假定为 RGBA）。无根节点返回 `Ok(None)`；不支持同步回读返回 `RenderError::Unsupported(RenderFeature::Readback)` 且不改用替代后端重绘。即使回读失败，已绘制成功的帧仍正常呈现并记录绘制基线。

像素构造器（`Texture::new`、`from_ref`、`from_static`、`owned` 与 `from_vec`）均返回 `Result<Texture, RenderError>`：空尺寸、布局溢出或缓冲过短返回 `InvalidTexture`，`owned` 分配失败返回 `ResourceLimit(Texture)`，`from_vec` 零拷贝接管所有权，`from_static` 支持受检常量构造。渲染器向上传播构造失败，绝不暴露残缺回读纹理。

`Texture` 不实现 `Clone`：共享已有资源请克隆缓存句柄，即时消费请借用输出，需要独立自有拷贝时请请求帧或控件快照。

MIRX 加载与内置静态资产沿用与 CPU 构造器相同的受检纹理布局：借用图像平面保留原始行跨距与存储，对齐解码缓冲零拷贝移交所有权；绑定的 `AlignedPlane` 通过 `texture()` 零分配暴露经校验布局。像素存储变体对外部私有，渲染器、控件、快照与测试均通过像素借用接口访问。

控件输出预算在同一账本中同时记录预留与存活分配：当前像素、历史槽位与绘制工作区在借用或摘出渲染期间保持记账，释放后自动归还。零预算不分配账本；自有纹理缓存大小计入 `Vec` 未使用容量与对齐存储，而不仅是可见像素字节数。

控件快照借用已完成源并将其有效行拷贝至独立 CPU 纹理，保留格式与 Alpha 模式。软件输出准备通过受检像素访问清空可写槽位，原生生产则使用渲染器的重建目标作用域；写入失败直接归还槽位而不发布。历史对比会传播读取错误，不把不可用像素误判为内容未变。底层纹理存储无写时复制（CoW）变异路径。

使用 `texture.width()`、`height()` 与 `format()` 读取元数据；`texture.pixels()` 零设备开销返回 `Result<Option<TexturePixels>, RenderError>`，`read_pixels()` 返回可读像素借用（暴露 `bytes()`、`stride()` 与 `get_pixel()`）。可写 CPU 存储使用 `pixels_mut()` 及 `bytes_mut()`/`set_pixel()`，只读存储会被直接拒绝而不拷贝。每次可写借用递增一次上传修订号，修订号耗尽后自动关闭缓存。带行填充的 CPU 源使用受检 `with_stride(stride)` 构造。

软件光栅化在每个光栅批次前获取一次可写借用，而非逐像素获取。模糊辅助函数接收同一借用：`iir_blur_inplace(&mut pixels, alpha, region)`。直接 `Canvas` 调用通过 `flush()` 汇报写入失败，`Renderer::submit` 则即时返回。`mix_inplace(&mut destination, &source, amount)` 同样接收像素借用，需在借用可写目标前先准备源读取；目标回读拷贝推进目标修订号，软件作用域在进入闭包前校验可写存储并在返回成功前 flush。

### 纹理上传与几何网格缓存 (`Upload and geometry caches`) {#upload-and-geometry-caches}

SDL、WGPU 与 Web Canvas 在上传缓存未命中时通过经校验的像素借用读取源纹理（紧凑 RGBA 直接借用字节，其他格式或带填充行走共享转换）。上传失败会保留至提交与 `flush`，不会被后续绘制覆盖；Web Canvas 与其他 GPU 上传缓存共用纹理身份与修订号键。

SDL 与 WGPU 标量字形表面共用包含字面、修订号、表面身份、尺寸、跨距与采样布局的缓存键，但后端上传格式与字节预算独立（SDL 用 RGBA 覆盖纹理，WGPU 用单通道覆盖存储）。定位文本与沿路径文本共享表示缩放与字承（bearing）计算：定位段计入首字形原点、整形偏移与字体上升部，路径排字提供自身基线帧；WGPU 定位字形直接使用该几何而不改变采样或批处理。

SDL-GPU 与 WGPU 共享受检路径三角化（tessellation）：非法几何、顶点超限与三角化失败沿既有渲染错误路径传播，均不会在失败后提交残缺网格，暂存缓冲保留容量复用。SDL-GPU 三角化暂存空间归属 `SdlGpuRendererFactory`，`trim_memory()` 将其连同其他工厂绘制缓存一并释放，后续绘制按需重建。

SDL-GPU 使用原生顶点色填充最多 16 个严格递增色标的仿射线性渐变（三角形在色标边界拆分，填充区保持端点色，单批次上限 768 顶点）。重复/镜像渐变、重复色标、渐变描边及不支持的画刷映射走配置的精确回退；渐变绘制失败直接传播而不重放已提交几何。

内径为零的居中径向填充使用归一化、线性滤波 GPU 调色板纹理（分辨率随色标斜率自适应，过陡或强量化场回退精确软件路径；几何在调色板边界拆分使填充区保持恒定端点色）。调色板与图像上传共享 `SdlGpuRendererFactory::texture_cache_budget`（亦可在 `SdlGpuSurfaceBuilder::texture_cache_budget` 配置，默认 16 MiB）、设备代数、LRU 淘汰与裁剪；调色板键自持有完整色标、半径与分辨率，不引用提交时的画刷值。调色板直接写入 SDL 纹理锁内存而不另建框架像素缓冲，初始化利用坐标对称与精确量化反射复用相同径向采样且不改变像素；驱动 staging 与显存后端不计入缓存字节估算。普通图像保持既有采样策略。

SDL-GPU 字形段、字形表面与文本暂存缓冲同样归属 `SdlGpuRendererFactory`，仅在同一设备与代数下复用，设备重置或重绑后替换，调用 `trim_memory()` 释放。工厂 `visit_caches` 暴露 `sdl_gpu/label` 与 `sdl_gpu/glyph_surface`（默认各 4 MiB 上限，暂存容量独立）。覆盖文本使用已上传字体表面与保留段几何：段条目校验完整整形字形签名、保持字形顺序，并跨平移、颜色与不透明度复用几何（几何存储与光栅化 SDF 段纹理共用 label 预算，覆盖表面用独立 surface 预算）。超出限制或不支持表示走光栅化段纹理；常规字形保留软件光栅舍入，路径文本用连续字形帧，两条路径均将采样裁剪至单个字形区。

`Surface` 与 `RendererFactory` 提供默认空的 `visit_caches` 钩子以按需暴露内部缓存。`App` 帧统计在既有 `CacheRegistry` 中刷新表面与工厂快照并在容量足够时复用存储，空列表时释放快照存储。

`SdlGpuRendererFactory::geometry_cache_budget(bytes)`（亦可在 `SdlGpuSurfaceBuilder::geometry_cache_budget` 配置）限制保留路径签名与三角化网格容量（默认 1 MiB，`0` 关闭缓存）。物理路径内容、填充规则与描边参数决定复用，平移、颜色与裁剪不影响命中；命中时校验完整签名并直接复用网格，跳过三角化与虚线展开。圆角矩形、四边形与线段使用栈上命令避免临时堆路径；超大条目经暂存区绘制但不入缓存。`visit_caches` 暴露 `sdl_gpu/geometry`，裁剪释放网格与暂存同时保留配置上限。

在 `View` 内，`paint.read_pixels(texture)` 借用源像素并将读取错误锁存给渲染遍历器；返回 `None` 表示绘制已出错而非输出缺失（输出是否存在应单独查 `outputs.get(entity)`）。该像素借用不占用 `paint` 上下文借用，回调可在读取期间继续提交绘制；残影、倒影与投影特效均走此路径。

```rust
use mirui::render::renderer::RenderError;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::types::Color;

fn marker() -> Result<Texture<'static>, RenderError> {
    let mut texture = Texture::owned(16, 16, ColorFormat::RGBA8888)?;
    {
        let mut pixels = texture.pixels_mut()?;
        for y in 0..16 {
            pixels.set_pixel(8, y, &Color::rgb(32, 160, 224));
        }
    }
    Ok(texture)
}
```

Software、SDL-GPU、原生 WGPU 与 Web Canvas 均支持目标回读；浏览器 WGPU 不提供同步回读。帧快照读取实际渲染目标，不含宿主窗口边框或桌面合成器内容；显式回读可能触发分配与 GPU 同步，其耗时不代表常规渲染性能。

`OffscreenRender` 将控件子树渲染至纹理并通过外层后端合成。构造输出消费者前可通过 `AppConfig::offscreen_pool_budget` 配置预算（`AppConfig::desktop()` 默认为按需分配的 `64 MiB`，`AppConfig::mcu_standard()` 默认为 `0`，禁用输出存储并让显式离屏节点退回内联绘制）。`OffscreenRender::with_scale(scale)` 控制输出分辨率；搭配 `opacity:` 或 `NodeOpacity` 可进行组级隔离透明合成。生产在存储与回退工作区均满足时选原生目标，否则在绘制前选软件像素；两条路径共享同一输出图与历史，失败回调不会在软件路径重放。[原生目标预算](backend-targets.md#renderer-scopes)独立于后端上传与回退上限。

强类型回调可声明 `textures: res!(Outputs<WidgetTexture>)`（两类型均从 `mirui::ui` 导入）。`textures.get(source)` 返回借用结果，其 `texture()` 暴露可能驻留设备的已完成纹理，未就绪或失败返回 `None`；读取本身不会主动生产源、订阅变更或打破 `query!` 仅查组件的契约，源请求须由声明式依赖、显式 `OffscreenRender` 或特效控件建立。像素需超出回调借用期存活时使用 `App::snapshot_widget(entity)`。

`App::take_widget_output(entity)` 将独立的已完成输出移交为 `WidgetTextureOwned`（含发布时的 `layout_rect()` 与 `local_bounds()`），`into_texture()` 转移原始存储与预算所有权。存在活跃消费者、历史帧、在途批次或存储访问冲突时阻止移交。该操作同步观察并消费最新已发布输出而不主动触发渲染（若需包含最新应用改动请先渲染）。源上的 `OffscreenRender` 仍由应用控制，后续绘制可重新产出；移交后的存储持续计入原输出池直至属主释放，原生访问沿用创建后端的生命周期与线程规则。

### 无需 CPU 回读的跨控件输出合成 {#composing-an-output-without-cpu-access}

直接将源纹理传给绘制命令即可：`View` 无需请求 CPU 像素、分配目标或挑选设备。注册带该组件过滤的 `View` 会激活声明依赖，确保源在消费者之前产出；同设备原生采样与跨设备转换沿用当前后端既有纹理路径。

<MiruiSnippet recipe="offscreen-preview" label="#[depends_on(WidgetTexture)]" file="recipes.rs" height="210px">

<template #exercise>

点击左侧卡片上的 `Mutate Source`；右侧的 `MirrorPreview` 声明了 `#[depends_on(WidgetTexture)]`，直接通过 `res!(Outputs<WidgetTexture>)` 将已发布的离屏纹理合成上屏，全程无需 CPU 回读。

</template>

</MiruiSnippet>

```rust
use mirui::prelude::*;
use mirui::render::RenderError;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::ui::{Outputs, WidgetTexture};

#[component]
struct Preview {
    #[depends_on(WidgetTexture)]
    source: Entity,
}

#[view(component = Preview)]
fn preview(item: component!(), outputs: res!(Outputs<WidgetTexture>), paint: paint!()) {
    let Some(source) = outputs.get(item.source) else {
        return;
    };
    let rect = paint.rect();
    paint.draw(&DrawCommand::Blit {
        pos: Point::new(rect.x, rect.y),
        size: Point::new(rect.w, rect.h),
        transform: paint.transform(),
        quad: paint.quad(),
        texture: source.texture(),
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    });
}

#[compose]
fn panel() {
    ui! {
        Row (width: 32, height: 16) {
            View (
                id: "source",
                width: 16,
                height: 16,
                bg_color: Color::rgb(32, 160, 224)
            )
            View (width: 16, height: 16) [Preview { source: id("source") }]
        }
    };
}

fn main() -> Result<(), RenderError> {
    let surface = mirui::surface::framebuf::FramebufSurface::headless(32, 16);
    let mut app = App::builder(surface)
        .config(mirui::app::AppConfig::default().offscreen_pool_budget(64 * 1024))
        .build();
    app.with_widget(preview::view());
    let root = app.spawn_root().id();
    app.compose(root, panel());
    app.render()
}
```

上例在软件帧缓冲上可直接执行；同一组件、`View` 与组合代码同样适用于 SDL-GPU、WGPU 或 Web Canvas（原生输出选择会额外校验工厂回退容量）。`outputs` 参数由 `res!` 角色自动注入，不是全局变量或手传参数。

若特效确实需要像素内容，在 `View` 内调用 `paint.read_pixels(source.texture())` 并在读取期间保持借用（该调用可能同步并填充源的可复用 CPU 拷贝；单纯合成贴图不会触发）。`#[retain_previous(WidgetTexture)]` 保留的是消费者自身上一次成功的输出，而非其 `source` 字段的历史；读取自身历史请用 `outputs.previous(owner)`（`owner` 通过 `entity!()` 注入）。

### 离屏输出几何边界与历史帧 (`#[retain_previous]`) {#output-geometry-and-history}

| 输出类型 | 访问器 / 属性 | 坐标系与载荷内容 | 存储与失效契约 |
| --- | --- | --- | --- |
| `WidgetTexture` | `layout_rect()` | 根布局坐标系下的 `(x, y, w, h)`（不含祖先滚动偏移与外部变换）。 | 随已完成的离屏纹理槽位一同在 `Outputs` 池中发布。 |
| `WidgetTexture` | `local_bounds()` | 相对于 `layout_rect` 原点的逻辑外接边界（包含边框、阴影、发光与未裁剪子节点）。 | 缩放后向外取整；改变逻辑尺寸、局部外接范围或输出缩放比例会清空不兼容的历史帧。 |
| `WidgetTexture` | `#[retain_previous(WidgetTexture)]` | 通过 `outputs.previous(owner)` 读取的上一帧成功产出的冻结纹理。 | 为 `owner` 额外分配第二个历史槽位；失败的绘制不会推进历史；仅平移源控件位置会保留历史。 |
| `LayoutGeometry` | `border_rect()` / `content_rect()` | 控件局部逻辑坐标（`content_rect` 已扣除布局内边距与安全区内边距）。 | 纯几何快照（`#[depends_on(LayoutGeometry)]`），零像素缓冲分配、零逐帧存储增长。 |
| `LayoutGeometry` | `transform()` / `clip()` | `transform()` 将局部边界映射到屏幕（含祖先滚动与 2D/3D 变换）；`clip()` 为祖先裁剪区与视口的屏幕空间交集。 | 在输入与绘制阶段之前准备就绪；隐藏、卸载或已删除的源控件返回 `None`。 |

每份已发布纹理均同时暴露根布局坐标 `layout_rect()` 与相对该原点的逻辑外接范围 `local_bounds()`（含边框、阴影、发光与未裁剪子节点；显式子裁剪与滚动视口仍取布局矩形）。捕获尺寸在缩放后向外取整，合成时沿用同一足迹且不移动基于布局的变换枢轴。这两个矩形不含祖先滚动与外部变换，与像素同属一次成功输出。平移源节点会保留局部历史；改变其逻辑尺寸、局部足迹或输出缩放比会清空不兼容历史（即使像素尺寸恰好相同）。

普通输出复用单个像素槽；`TemporalMix` 为自身历史额外申请第二个槽位，并读取在绘制批次开始时冻结的 `textures.previous(owner)`。同帧多个脏区共享该历史，失败生产不会推进历史；首次使用或无历史属主返回 `None`。历史追踪的是成功输出而非相邻输入代数。

`paint.request_frame()` 在绘制成功后安排下一帧视觉更新：捕获子树内的请求随该输出提交，常规绘制在整个主目标批次（含全部脏区）完成后提交；绘制失败会丢弃待决请求而不取消其他已成功发布的输出。普通状态与已声明输出依赖会自动令 `View` 失效，无需手动调用此方法。

`TemporalMix` 仅在混合结果与最终合成像素仍在变化时调度后续帧，整数舍入不会留下永久残差；首次使用、源不可用、已收敛、`mix=0`（纯当前源）以及 `mix=255`（冻结输出）均不会再请求下一帧。

输出消费者在组件字段上声明依赖，注册按该组件过滤的 `View` 即激活声明；修改源字段自动重绑，移除组件立即释放。同一实体上的多个特效各自保留独立源声明；隐式依赖请求不会插入 `OffscreenRender` 或替换消费者变换。

源变更与新发布按消费者 `View` 的 `invalidation` 策略触发失效：`Visual` 请求重绘，`Layout` 额外请求布局；已存在的视觉失效不会阻挡布局消费者收到更强的布局失效。

```rust
use mirui::{component, ecs::Entity, ui::WidgetTexture};

#[component]
struct Reflection {
    #[depends_on(WidgetTexture)]
    source: Entity,
}

#[component]
#[retain_previous(WidgetTexture)]
struct Feedback {
    #[depends_on(WidgetTexture)]
    source: Option<Entity>,
}
```

字段声明接受 `Entity` 或 `Option<Entity>`。类型级 `#[depends_on(T)]` 请求属主自身当前输出，`#[retain_previous(T)]` 请求属主自身历史且不构成自依赖；每个属性可声明多个输出类型。带条件编译门控的具名字段保留其 `cfg` 属性；元组结构体中受标注字段不可排在条件移除字段之后（其数字位置不固定）。

`LayoutGeometry` 在不分配纹理的前提下发布控件边界：声明 `#[depends_on(LayoutGeometry)]` 并读取 `res!(Outputs<LayoutGeometry>)`（两类型来自 `mirui::ui`）。`get(source)` 返回可拷贝快照：`border_rect()` 与 `content_rect()` 采用控件局部逻辑坐标（含解析后的布局内边距与安全区内边距）；`transform()` 将其映射至屏幕（含祖先滚动与 2D/3D 变换）；`clip()` 为祖先裁剪区与视口的屏幕空间交集。几何信息在输入与绘制之前准备好而非读取时现算；隐藏、卸载、删除或未就绪源返回 `None`，祖先交集为空时保留几何并给出空裁剪区。未变化的几何保持发布版本号；仅为被请求的实体建账，零像素缓冲且无逐帧存储增长。

输出预算计入当前与历史像素槽、在途写入、源 CPU 拷贝与回读预留以及共享绘制/绑定工作区。准入在进入绘制回调前预留完整工作集，被拒时保护独立输出不受影响。在软件路径上，一张 `128×64` RGBA 源及其倒影工作区共需 `64 KiB`（不含单独捕获的消费者输出）；原生存储与 staging 另行计费。串行特效复用所需的最大绘制工作区（含模糊扩边），无特效需要时自动释放；离屏捕获还共享软件路径与裁剪暂存区，捕获需求结束或收到内存警告时释放（该光栅暂存区、帧缓冲与元数据不计入输出字节预算，工厂自有目标回退缓冲与上传缓存保留各自限额）。未变输入直接复用已完成纹理，同尺寸变动输出复用兼容槽位。

控件纹理始终只含局部透明 RGBA 像素，从不捕获父帧缓冲内容。当前依赖图与嵌套输出边界决定生产顺序，独立于兄弟顺序或脏区裁剪。合成阶段应用节点位置、变换、缩放与整体透明度，而不生产纹理。存在循环依赖的输出保持不可用且不执行受影响回调；即使下游消费者或主目标绘制失败，已完成的源输出仍保持有效。
