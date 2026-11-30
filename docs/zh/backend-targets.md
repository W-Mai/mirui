# 各平台渲染目标存储 {#backend-target-storage}

`mirui::render::BackendTarget` 描述原生离屏输出存储（native output storage）与数据源持有的 CPU 回读（readback）能力。它是面向渲染后端开发者的扩展接口；上层应用与自定义控件则统一通过 `Texture` 与 `Outputs` 消费离屏输出。

<div class="arch-diagram" role="img" aria-label="从 TargetPlan 经由工作集预算准入与 BackendTarget 存储到 ThreadOwner::collect() 退役回收的渲染目标管线">
  <svg viewBox="0 0 940 184" xmlns="http://www.w3.org/2000/svg">
    <defs>
      <marker id="bt-arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
        <path d="M0 0L8 4L0 8Z" fill="var(--site-blue-ink)" />
      </marker>
    </defs>
    <rect x="16" y="20" width="208" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="30" y="46" fill="var(--site-blue-ink)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">01 · TARGETPLAN</text>
    <text x="30" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">存储与回读规划</text>
    <text x="30" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">PlaneLayout · TargetAlpha</text>
    <text x="30" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">storage + readback_bytes</text>
    <text x="30" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">界定工作区与中转缓冲上限</text>
    <path d="M224 92H244" stroke="var(--site-blue-ink)" stroke-width="1.5" marker-end="url(#bt-arrow)" />
    <rect x="250" y="20" width="208" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="264" y="46" fill="var(--site-blue-ink)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">02 · BUDGET ADMISSION</text>
    <text x="264" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">工作集预算准入</text>
    <text x="264" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">保护待决输出保守工作集</text>
    <text x="264" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">retain_storage(receipt)</text>
    <text x="264" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">CPU 与原生目标择优准入</text>
    <path d="M458 92H478" stroke="var(--site-blue-ink)" stroke-width="1.5" marker-end="url(#bt-arrow)" />
    <rect x="484" y="20" width="208" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="498" y="46" fill="var(--site-blue-ink)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">03 · BACKENDTARGET</text>
    <text x="498" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">Software / SDL-GPU / WGPU</text>
    <text x="498" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">Rebuild / Incremental</text>
    <text x="498" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">同设备直采或按需回读</text>
    <text x="498" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">校验设备身份与资源代数</text>
    <path d="M692 92H712" stroke="var(--site-blue-ink)" stroke-width="1.5" marker-end="url(#bt-arrow)" />
    <rect x="718" y="20" width="206" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="732" y="46" fill="var(--logo-see)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">04 · RETIREMENT</text>
    <text x="732" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">ThreadOwner 回收</text>
    <text x="732" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">ThreadOwner::collect()</text>
    <text x="732" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">安全所属线程边界销毁</text>
    <text x="732" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">释放底层资源与回执配额</text>
  </svg>
</div>

| 渲染后端 | 底层存储 (`Backing Storage`) | 线程归属 (`Thread Ownership`) | 回读支持 (`Readback Support`) | 目标预算范围 (`Target Budget Scope`) |
| --- | --- | --- | --- | --- |
| `Software (CPU)` | 经校验的 CPU 字节平面（直通 RGBA 或指定格式） | 跨线程可移交（启用 `sync` 时实现 `Send + Sync`） | 零拷贝常驻像素借用（`Texture::pixels`） | 共享 `Outputs` 离屏池账本（含像素与绘制工作区） |
| `SDL-GPU` | 单重采样紧凑排列的预乘（`Premultiplied`）RGBA8 纹理 | 绑定创建线程（`ThreadOwner` + `ThreadResource<T>` 令牌） | 局部或整图直接回读入目标切片（`readback_bytes = 0`） | `Outputs` 离屏池 + 工厂 `with_projective_fallback` 工作区 |
| `WGPU` | 解析视图（resolved view）+ 可选多重采样附件（`RGBA8`） | 便携式 `Device` / `Queue` 上下文（`Send + Sync`） | 原生宿主通过按行对齐的 staging buffer 回读（WASM 不提供同步回读） | `Outputs` 离屏池（含 `readback_bytes`）+ 工厂 `with_target_edit_budget` |
| `Web Canvas` | 离屏 `<canvas>` / 2D 上下文与 `ImageData` 缓存 | 浏览器主线程 / Worker 线程本地持有 | 2D 上下文同步 `getImageData`（浏览器 WGPU 不提供同步回读） | 共享 `Outputs` 离屏池 + 纹理上传缓存上限 |

当启用可选的 `sync` 特性时，目标载荷必须实现 `Send + Sync`。对于受创建线程约束的原生图形对象（如 SDL 纹理），后端将其保留在所属线程所有者内部，仅跨线程传递轻量令牌与元数据；默认特性集则直接保留线程本地载荷。关于应用层的跨线程传递，请参阅[跨线程纹理移交](shared-textures.md)。

## 存储规划与生命周期 {#storage-and-lifetime}

<ArchFlow kind="target-admission" />

`TargetDescriptor` 将经过校验的 `PlaneLayout` 与通道透明度编码（`TargetAlpha::Straight` 直通 Alpha 或 `Premultiplied` 预乘 Alpha）组合在一起。`TargetAlpha` 描述存储在纹理中的通道编码，独立于绘制目标合成时使用的 `AlphaMode`。

`TargetPlan` 汇报原生存储字节数、绘制工作区字节数以及 `readback_bytes`（用于完整回读源目标所需的后端中转缓冲大小，不含最终存放结果的 CPU 像素切片）。SDL 直接写入目标切片，因此汇报 `0`；WGPU 则汇报按行对齐的 staging buffer 大小并在分配前校验设备缓冲区上限。`allocated_bytes()` 汇报目标实际占用的字节数。

控件离屏输出准入（admission）在优先尝试为原生消费者分配原生目标之前，会先在现有字节预算内保护其余待决输出的保守像素需求与共享绘制工作区。当某个待决源同时存在 CPU 消费者时，框架会优先选择直接生产 CPU 像素，再由原生消费者走既有的纹理上传缓存路径消费该像素，从而避免无谓的 GPU 回读。

在启用共享存储时，生产者会在分配完成且发布之前调用 `BackendTarget::retain_storage(TargetStorage)` 挂载一张存储回执（receipt），用于统一追踪存储配额与回读预留，直到关联的底层资源与延迟销毁全部完成才释放回执。

### 线程绑定资源 (`ThreadOwner` 与 `ThreadResource<T>`) {#thread-bound-resources}

同时启用共享存储与 `std` 时，受线程约束的后端可以使用 `render::target::ThreadOwner` 与 `ThreadResource<T>`。哪怕底层原生句柄 `T` 不是线程安全的，`ThreadResource<T>` 令牌依然可以跨线程传递：
- 在创建线程上调用 `with` 可解析出原生资源引用；
- 在其他线程上调用返回 `RenderError::WrongThread`（绝不会向远端线程隐式排队设备调用）；
- 若所有者已关闭则返回 `InvalidTexture`；递归重入访问则返回 `InvalidScope`。

`collect` 在注册表借用之外无分配地销毁已退役的原生对象，通常在帧维护等安全边界处调用；`close` 则先使所有令牌失效，再销毁空闲资源。

### SDL-GPU 原生渲染目标 {#sdl-gpu-targets}

SDL-GPU 表面与上传缓存共享同一个渲染器/窗口所有者与资源代数（generation）。临时渲染器仅在实际上传、绘制或回读期间短暂借用底层驱动状态；源像素准备、CPU 字形光栅化、软件回退与区域编辑回调均在该借用之外运行。

SDL-GPU 原生目标采用单重采样、紧凑排列的预乘 RGBA8 存储（窗口级 MSAA 不会给离屏目标纹理附加多重采样附件）。`Rebuild` 重建会清空整张目标；`Incremental` 增量作用域则保留已有的有效内容。当驱动支持预乘混合且合成模式为 `SourceOver` 时，同一设备上的 SDL 消费者可以直接采样已完成的原生目标纹理；跨设备、不支持的混合模式或其他合成模式则通过源端回读像素与上传缓存完成绘制。

### WGPU 原生渲染目标 {#wgpu-targets}

WGPU 帧附件决定渲染管线格式、采样数、裁剪边界与回读格式。原生 WGPU 目标独立于窗口表面与工厂持有原始设备上下文（Device / Queue），并在增量作用域之间保留多重采样附件与解析视图（resolved view）。

同一设备上的 WGPU 消费者直接通过解析视图采样已完成的原生目标，无需生成 CPU 像素或占用上传缓存。跨设备或需要 CPU 访问的消费者则复用设备专属的 staging buffer 与映射状态执行回读，将源字节直接转换为经过校验的直通 Alpha 像素存储。

## 源目标回读 (`Source reads`) {#source-reads}

`Renderer::route` 对绘制请求分类，`prepare(request, route, cx)` 准备并保留就绪的源像素存储，随后 `submit(&PreparedDraw)` 消费该存储（`prepare` 不会跨返回值借用渲染器）。`RenderEngine<T>` 暴露相同的准备步骤，`compose_backend!` 会按声明路由转发分类、准备与提交，且仅在准备成功后才调用引擎的 `begin`。

`poll_draw_request(request, text_run, cx)` 用调用方的任务上下文与可选 `TextRunIdentity` 串联同一套流程；处于 `Pending` 的准备绝不会提交。`draw_request` 与 `draw_text_run` 使用空唤醒器调用该入口，并在源未就绪时返回 `ResourcePending`。

```rust
use core::task::{Context, Poll};
use mirui::render::{DrawRequest, RenderError, Renderer};

fn poll_draw(
    renderer: &mut dyn Renderer,
    request: DrawRequest<'_, '_>,
    cx: &mut Context<'_>,
) -> Poll<Result<(), RenderError>> {
    let route = renderer.route(&request)?;
    let draw = core::task::ready!(renderer.prepare(request, route, cx))?;
    Poll::Ready(renderer.submit(&draw))
}
```

SDL-GPU、WGPU 与 Web Canvas 均按准备好的局部矩形上传到全尺寸缓存纹理而不改写 UV 坐标（每个缓存条目仅在上传成功后记录单个无空洞的覆盖矩形）。第三方上传后端可调用 `PreparedDraw::poll_upload(request, route, scale, cx)` 或 `poll_complete`，并直接从 `draw.texture_region().tiles()` 读取租约像素，避免二次查询缓存。

### 局部区域回读与 CPU 缓存 {#region-readback-and-cpu-cache}

- `PreparedDraw::poll_cpu(request, route, output_scale, cx)` 仅保留本次绘制所需的源像素区域；直接借用的 CPU/映射 RAW 纹理直接返回完整视图而不触发整图解码或拷贝；`PreparedDraw::native` 保留命令与源身份，跳过 CPU 回读并将设备兼容性校验交给原生后端。
- `Texture::backend_target()` 为后端提供经校验的只读原生载荷（通过 `as_any` 检查）；不可用或 CPU 纹理返回 `None`，随后准备路径回退到受检的 CPU 区域租约。
- `read_pixels_into(region, destination)` 按 `TargetDescriptor::readback_region` 校验局部矩形并写入直通 Alpha（straight-alpha）像素，即便底层原生存储是预乘格式；源端在成功或失败时均需恢复设备状态。
- `Texture::pixels()` 与 `Texture::pixels_in(Region)` 仅零分配借用已驻留像素（缺失返回 `Ok(None)`）；`Texture::read_pixels()`、`poll_pixels_in(region, cx)` 与 `poll_read_pixels(cx)` 负责准备共享的不可变 CPU 拷贝（多个 `TexturePixels` 守卫共享同一缓冲，源设备丢失后已缓存拷贝仍可读，重新写入源纹理会使旧拷贝失效并复用其存储）。

### 离屏输出准入与发布 {#output-admission-and-publication}

- **预算预留**：原生 CPU 缓存准入预留一整张像素平面及缓存属主元数据；原生离屏输出在共享输出预算中一并计入目标存储、按需分配的 CPU 拷贝及后端回读 staging 预留，容量不足时返回 `ResourceLimit(Texture)` 而不破坏已有视图。
- **槽位复用与钉住**：离屏输出预留针对生产者与 `TargetPlan` 校验待写入槽位：兼容存储原地复用，不兼容存储在预算内释放重建且不覆写已冻结的历史帧槽位。正在被读取的输出会钉住底层存储，`trim_memory()` 会跳过活跃租约并在释放后回收。
- **自动原生/软件选择**：当后端计划与全部存储/工作区预算满足条件时，离屏生产自动选用原生目标；否则在进入 `View` 回调前即切换为软件像素生产（回调失败不会在软件路径重放，历史帧保持上一次成功结果）。

## 渲染器目标作用域 (`Renderer scopes`) {#renderer-scopes}

SDL-GPU 与原生 WGPU 在规划原生目标时，要求工厂已配置足够容纳整张目标尺寸回退的目标工作区（SDL 检查 `with_projective_fallback` 容量，WGPU 检查 `with_target_edit_budget` 与设备回读上限）。例如为 `640×480` 的紧凑 RGBA8 目标预留 SDL-GPU 工作区：

```rust
use mirui::render::{PlaneLayout, ProjectiveFallback};
use mirui::render::texture::ColorFormat;
use mirui::surface::sdl_gpu::SdlGpuFactory;

let layout = PlaneLayout::packed(640, 480, ColorFormat::RGBA8888).unwrap();
let factory = SdlGpuFactory::new().with_projective_fallback(
    ProjectiveFallback::new(vec![0; layout.required_bytes()])
);
// 随后将 factory 传给 App::with_factory(surface, factory)。
```

每个 `Renderer` 声明关联类型 `type TargetState`（不支持原生离屏目标的渲染器设为 `()`），并实现 `plan_target`、`can_reuse_target`、`create_target`、`bind_target` 与 `restore_target`。默认的 `with_target(target, viewport, update, workspace, body)` 执行器会先刷出父目标的待决绘制、校验并绑定子目标、执行一次绘制闭包、刷出子目标命令，最后恢复父目标状态（即使回调报错或展开也会确保父目标恢复或将设备标记为失效）。

### 组合后端一致性契约 (`Conformance`) {#conformance}

`compose_backend!` 将目标规划、复用检查、创建、绑定与恢复自动转发给其 `default` 字段，并复用统一的作用域执行器。独立的离屏目标使用各自的局部视口与局部坐标系；父渲染器上的区域偏移与透视变换不会在生产离屏图像期间扭曲子目标，而是在将该成品图像合成回父目标时才应用。

仓库中的[组合目标契约测试](../../tests/compose_backend_basic/native_targets.rs)与[增量更新契约测试](../../tests/compose_backend_basic/native_targets/updates.rs)使用内存模拟的原生设备完整验证了目标规划、双层嵌套引擎、失败回滚与跨帧存活读取，无需依赖物理 GPU 硬件即可在 CI 中运行。

## SDL 帧追踪探针 (`SDL frame tracing`) {#sdl-frame-tracing}

启用 `perf` 特性后：
- `output.target` 记录每次离屏输出是选择了原生目标还是 CPU 软件生产、是否复用了已有存储以及准入被拒的具体原因；
- `sdl.target.workspace` 独立标识因 SDL 目标回退工作区缺失或容量不足而导致的回退；
- `sdl.target.select`、`sdl.target.restore`、`sdl.frame.compose`、`sdl.queue.submit` 与 `sdl.present` 分别测量目标切换、窗口合成、命令提交与上屏呈现的调用线程墙钟耗时（关于字段含义与归因规则，请参阅[帧耗时剖析与追踪](timing-diagnostics.md#backend-evidence)）。
