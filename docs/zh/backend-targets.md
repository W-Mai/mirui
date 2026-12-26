# 各平台渲染目标存储 {#backend-target-storage}

`mirui::render::BackendTarget` 描述原生离屏输出存储（native output storage）与数据源持有的 CPU 回读（readback）能力。它是面向渲染后端开发者的扩展接口；上层应用与自定义控件统一通过 `Texture` 与 `Outputs` 消费离屏输出。

| 渲染后端 | 底层存储 (`Backing Storage`) | 线程归属 (`Thread Ownership`) | 回读支持 (`Readback Support`) | 目标预算范围 (`Target Budget Scope`) |
| --- | --- | --- | --- | --- |
| `Software (CPU)` | 经校验的 CPU 字节平面（直通 RGBA 或指定格式） | 跨线程可移交（启用 `sync` 时实现 `Send + Sync`） | 零拷贝常驻像素借用（`Texture::pixels`） | 共享 `Outputs` 离屏池账本（含像素与绘制工作区） |
| `SDL-GPU` | 单重采样紧凑排列的预乘（`Premultiplied`）RGBA8 纹理 | 绑定创建线程（`ThreadOwner` + `ThreadResource<T>` 令牌） | 局部或整图直接回读入目标切片（`readback_bytes = 0`） | `Outputs` 离屏池 + 工厂 `projective_fallback` 工作区 |
| `WGPU` | 解析视图（resolved view）+ 可选多重采样附件（`RGBA8`） | 便携式 `Device` / `Queue` 上下文（`Send + Sync`） | 原生宿主通过按行对齐的 staging buffer 回读（WASM 不提供同步回读） | `Outputs` 离屏池（含 `readback_bytes`）+ 工厂 `target_edit_budget` |
| `Web Canvas` | 离屏 `<canvas>` / 2D 上下文与 `ImageData` 缓存 | 浏览器主线程 / Worker 线程本地持有 | 2D 上下文同步 `getImageData`（浏览器 WGPU 不提供同步回读） | 共享 `Outputs` 离屏池 + 纹理上传缓存上限 |

启用可选的 `sync` 特性后，目标载荷必须实现 `Send + Sync`。该约束作用于可跨线程移交的表示层；受创建线程限制的底层原生对象仍留在其线程属主中，默认特性集则保留线程本地载荷。应用层跨线程移交规则见[跨线程纹理移交](shared-textures.md)。

## 存储规划与生命周期 {#storage-and-lifetime}

<ArchFlow kind="target-admission" />

`TargetDescriptor` 将经过校验的 `PlaneLayout` 与通道透明度编码（`TargetAlpha::Straight` 直通 Alpha 或 `Premultiplied` 预乘 Alpha）组合在一起。`TargetAlpha` 仅描述纹理内存中的通道编码，独立于目标合成时的混合策略 `AlphaMode`。

`TargetPlan` 汇报原生存储字节数、绘制工作区字节数以及 `readback_bytes`（完整回读源目标所需的后端自有中转缓冲大小，不含最终存放结果的 CPU 像素切片）。存储字节数包含多重采样附件与解析附件。SDL 直接写入目标 CPU 切片，因此汇报 `0`；WGPU 汇报按行对齐的 staging buffer 大小，并在分配前校验设备缓冲区上限。CPU 拷贝需要单独准入；规划通过不代表实际分配必然成功。`allocated_bytes()` 汇报目标实际占用的存储字节数。

控件离屏输出准入（admission）在优先为原生消费者选择原生目标之前，会先在既有字节预算内保护其余待决输出的保守像素需求与共享绘制工作区；可复用的原生目标同样保留其所需的共享绑定工作区。依赖失效与 `View` 执行始终保持生产者优先（producer-first），且每个存储槽位都在 `View` 运行前完成准入；已完成输出与冻结的历史帧继续保留各自存储。若保守工作集保护或原生规划元数据无法准备，准入自动回退到生产者优先的存储选择。原生专用规划元数据在当前捕获树内复用容量，并在结构缩容、退出离屏输出或内存裁剪时释放；纯软件路径不会分配该元数据，且它独立于像素预算之外。

当待决源存在 CPU 消费者（包括同时被原生消费者共享的场景）时，准入优先选择 CPU 生产，原生消费者再通过既有上传缓存消费这些 CPU 像素；已完成的原生源直接复用，不会重新执行其 `View`。若要用 CPU 像素替换可复用的原生存储，必须在剩余工作集预留之外具备充足空闲预算；无法证明时保留原生存储，并继续提供必要的源回读能力。该决策完全基于当前输出依赖关系，而非硬编码的控件或设备特例。

共享存储要求生产者实现 `BackendTarget::retain_storage(TargetStorage)`：在分配完成且发布之前附加一张回执（receipt），外层包装器将其转发给真正的资源属主。回执同时保留存储配额与回读预留，克隆句柄共享同一份记账而不重复预留；回执必须在关联原生资源与中转缓冲（含延迟到属主线程的销毁）全部释放后才归还。重复附加回执属于错误。原生规划已计入回执保留字段，输出预算也会为共享回执所有权记账。

### 线程绑定资源 (`ThreadOwner` 与 `ThreadResource<T>`) {#thread-bound-resources}

同时启用共享存储与 `std` 时，受线程约束的后端可使用 `render::target::ThreadOwner` 与 `ThreadResource<T>`。即使底层 `T` 是线程本地类型，包装令牌依然可跨线程传递：`with` 仅在创建线程解析原生资源；跨线程访问返回 `WrongThread`，所有者已关闭返回 `InvalidTexture`，递归重入返回 `InvalidScope`。返回值不得借用原生资源，且不会向远端线程排队设备调用。

规划阶段需纳入 `owner.metadata_bytes::<T>()?`，实际分配后通过 `token.metadata_bytes()?` 复核。`retain_storage` 将已准入的配额拆分给原生存储、令牌控制块与属主元数据。`collect` 在注册表借用之外零分配地销毁已退役对象（无退役项时立即返回），应在安全维护边界调用。`close` 会先令全部令牌失效，再销毁空闲对象；正在执行中的回调在返回时自行释放。已关闭的令牌在释放前仍保留其元数据记账。未发布即在属主线程释放的资源会先销毁底层对象再退还创建预留；已准入资源则沿正常延迟退役路径回收。默认本地存储路径不会编译此辅助模块。

每个渲染目标必须自持有用于采样、回读与释放存储所需的全部设备资源，不得借用临时渲染器，也不得依赖窗口帧保持存活。使用原生句柄前必须同时校验设备身份与资源代数（generation），不能仅靠具体载荷类型匹配。

### SDL-GPU 原生渲染目标 {#sdl-gpu-targets}

SDL-GPU 表面与上传缓存共享同一个渲染器/窗口属主与资源代数。临时渲染器仅在上传、绘制或回读期间短暂借用底层驱动状态；源像素准备、CPU 字形光栅化、软件回退与区域编辑回调均在驱动借用之外执行。冲突的驱动借用返回 `RenderError::InvalidScope`；驻留缓存会保持底层渲染器存活，直至所有纹理释放。

SDL-GPU 原生目标采用单重采样、紧凑排列的预乘 RGBA8 存储，窗口级 MSAA 不会为离屏目标附加多重采样附件。本地存储模式下，即使窗口表面与工厂已销毁，目标仍持有渲染器属主；共享存储模式下，原生纹理留在创建线程，跨线程仅移交元数据与令牌，异线程回读直接返回 `WrongThread`。关闭共享表面会先令原生源失效并销毁空闲原生目标，再释放渲染器；已准备好的 CPU 像素守卫继续可读，令牌通过延迟销毁保留控制块记账。创建目标、准备渲染器与空闲帧维护都会在安全属主边界调用回收。`Rebuild` 清空整张目标，`Incremental` 保留有效内容。绑定时保存父目标、视口、裁剪区、缩放比、逻辑尺寸、绘制色与混合模式；失败、遗弃、乱序或过期恢复将阻止后续设备提交。

SDL 源回读与区域编辑回调统一暴露直通 Alpha（straight-alpha）像素。软件回退在绘制前将受影响区域转换为直通 Alpha，写回前再转回预乘格式，全程复用既有工作区；透明原生目标上的非 `SourceOver` 合成也走该路径。源回读接受带行填充（stride）的目标切片，也支持最后一行不带尾部填充的紧凑缓冲。已准备好的嵌套绑定与源回读不额外分配 Rust 堆存储；目标创建与显式快照会分配存储。

当驱动支持预乘混合且合成模式为 `SourceOver` 时，同一设备上的 SDL 消费者可直接采样已完成的原生目标纹理（矩形与仿射四边形采样同时将透明度应用到预乘颜色与 Alpha 通道）。跨设备、不支持的混合模式或其他合成模式则改用源端持有的 CPU 像素与既有上传缓存。活跃或未完成的目标源会在查缓存前被直接拒绝。采样在短暂借用纹理的回调内执行，原生纹理引用不得逃逸回调；驱动借用仅覆盖绘制本身，源回读在借用外完成。

### WGPU 原生渲染目标 {#wgpu-targets}

WGPU 帧附件决定渲染管线格式、多重采样数、裁剪边界与回读格式。解析视图（resolved view）持有底层纹理，多重采样视图持有供后续 pass 加载的附件；命令编码、uniform 存储与管线缓存在渲染器间共享。

原生 WGPU 目标独立于窗口表面与工厂持有原始设备上下文（`Device` / `Queue`）。紧凑 RGBA8 目标在增量作用域之间保留多重采样附件与解析附件。`Rebuild` 仅清空为透明一次，写入失败后必须重建。嵌套作用域自动恢复父附件与视口缩放比（包括小于 `1` 的缩放）。未绑定窗口附件时帧工作区仍可复用，因此纯离屏工作不会初始化或清空窗口。

同一设备上的 WGPU 消费者直接通过解析视图采样已完成目标，不产生 CPU 像素或上传缓存条目；其他来源走源端回读与既有上传缓存。源校验先于缓存查找，即使存在缓存像素也不允许采样活跃或未完成的目标；设备身份独立于纹理句柄校验。矩形与透视贴图保持源 Alpha 编码，且透明度与圆角覆盖率仅应用一次。

设备丢失、遗弃或乱序恢复会使原生资源失效并阻断后续渲染与呈现。源回读拒绝活跃或未完成目标，并通过共享回读实现返回直通 Alpha 像素；透明原生目标上的非 `SourceOver` 合成走既有软件回退。WGPU 原生目标仅在原生宿主上提供完整回读，WASM 后端不提供同步源回读。

原生 WGPU 回读复用设备级 staging buffer 与映射完成状态。共享目标通过共享存储持有可移植设备上下文、以原子方式发布完成/活跃状态，并在执行驱动调用前将回读工作区移出元数据锁；返回或 panic 展开时自动归还租约，冲突的即时后端读取返回 `InvalidScope`。常规 `Texture` 轮询沿既有镜像状态协调并发读者。规划已计入共享回读控制存储；工厂内存裁剪会释放该存储，扩容时替换，映射失败时先丢弃再重试。源字节直接转入经校验的像素存储并保留目标跨距与行填充。显式快照仍分配独立 CPU 像素，GPU 命令编码与映射保留驱动自身开销。

## 源目标回读 (`Source reads`) {#source-reads}

`Renderer::route` 对绘制请求分类，`prepare(request, route, cx)` 准备并保留就绪的源存储，`submit(&PreparedDraw)` 消费该存储；准备阶段不会跨返回值借用渲染器。`RenderEngine<T>` 暴露相同的准备步骤。`compose_backend!` 按声明的命令路由转发分类、准备、普通提交与字形段提交（含嵌套组合）。若准备阶段改变了命令种类，提交将改走新命令路由。引擎的 `begin` 仅在准备成功后调用；`begin` 失败不调用 `end`，而提交失败仍会调用 `end`。

`poll_draw_request(request, text_run, cx)` 使用调用方任务上下文与可选 `TextRunIdentity` 串联同一套路由、准备与提交流程；处于 `Pending` 的准备绝不提交。其默认实现复用后端既有方法，第三方渲染器无需额外实现。独立的 `prepare` 接口仍保留给持有源租约与场景重放（复用保存路由）的调用方。

`draw_request(&request)` 与 `draw_text_run(&request, identity)` 以空唤醒器进入上述流程，准备未就绪时返回 `ResourcePending`。需要源就绪时主动唤醒调用方的场景应调用 `poll_draw_request`。区域与透视包装器在转发轮询请求前仅归一化一次（连同字形身份与唤醒器）；单独调用 `route` 与 `prepare` 时各自归一化输入，提交阶段绝不二次叠加变换。

软件提交使用原始图像尺寸采样保留的源区域，保持整数行拷贝与分数采样两条路径。SDL-GPU 与 WGPU 直接采样兼容的原生源。上传缓存未命中时仅消费已驻留像素，绝不主动发起源回读；源预算与目标预算互相独立。

SDL-GPU、WGPU 与 Web Canvas 均将准备好的源矩形上传至全尺寸缓存纹理而不改写 UV 坐标。覆盖范围仅在上传成功后记录，每个缓存条目只维护单个有界矩形，绝不把带空洞的并集当作有效覆盖；覆盖元数据计入既有缓存上限。整数对齐绘制保留包含滤波邻域的保守采样足迹；分数坐标放置或任意变换则准备整张源图。

WGPU 队列写入会在 CPU 租约结束前将局部源字节拷贝至驱动持有的暂存区：RGBA 行保持原始跨距无需打包分配，其他像素格式仅对请求区域做既有格式转换。即使上传缓存驱逐了索引，GPU 视图在已排队绘制期间仍保留底层存储。

Web Canvas 按原始源偏移将准备好的局部区域写入离屏纹理缓存：局部或非 RGBA 行走既有紧凑 RGBA 转换，完整紧凑 RGBA 源在上传准备期间直接零拷贝借用；命中热覆盖时不发生上传或转换。字形缓存与预算独立不受影响。

第三方 CPU 渲染器可直接沿用默认 `prepare` 实现并读取 `draw.texture_region()`。原生渲染器可覆写 `prepare` 检查源设备兼容性并返回 `PreparedDraw::native`，或准备 CPU 像素后走上传路径。渲染器在提交前必须复核目标状态并拒绝发生变化的输出缩放比；已准备好的源不会为目标预留工作区。专门优化字形段的引擎可覆写 `submit_text_run`（默认回退到普通 `submit`）。

第三方上传后端可调用 `PreparedDraw::poll_upload(request, route, scale, cx)` 获取保守的最近邻/双线性源覆盖，或在其缓存要求整图时调用 `poll_complete`；两者均保留原始绘制请求并在提交前维持源租约，无需启用内置 GPU 后端即可使用。上传时请直接遍历 `draw.texture_region().tiles()`，不要二次查询源缓存（即便后续准备替换了缓存索引，已持有的租约依然有效）。设备纹理保留原始尺寸，局部覆盖绝不可当作完整原生输出暴露。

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

### 局部区域回读与 CPU 缓存 {#region-readback-and-cpu-cache}

`PreparedDraw::poll_cpu(request, route, output_scale, cx)` 仅保留本次绘制所需的源像素。直接 CPU 存储（含内存映射 RAW 图像）直接保留完整借用视图，无需计算局部足迹，也不会触发整图解码或回读。需要准备的源在轴对齐绘制时沿用软件光栅化器的整数/分数采样范围，任意变换则保守保留完整源图。`texture_region()` 直接暴露就绪租约而不触发二次读取。`PreparedDraw::native` 保留命令与源身份而不做 CPU 回读，将设备兼容与反馈环检查交由后端。该令牌拷贝命令描述、借用源资源但不借用目标渲染器；`request()` 返回原始保留几何而非裁剪后的区域尺寸。

`Texture::backend_target()` 为后端提供经校验的只读原生载荷，不提交命令也不读取像素。返回 `Some` 时可通过 `as_any` 检查，但消费者仍需核对目标设备身份并拒绝自引用活跃目标。CPU 纹理与不可用的原生存储返回 `None`，随后准备路径校验并钉住请求的 CPU 区域（包括源设备销毁后仍存活的缓存区域）。缺失区域保留原始错误，未完成内容或访问冲突直接报错；该方法不可用于获取可写目标。

`read_pixels_into(region, destination)` 接收源像素 `Region` 与匹配尺寸和格式的 `TexturePixelsMut`。`TargetDescriptor::readback_region` 校验请求并返回受检后端矩形，非法、空或越界请求在写入前即失败。目标使用局部坐标与自身跨距；完整读取传入 `target.descriptor().region()`。无论底层原生存储是否为预乘格式，源读取统一写入直通 Alpha 像素。源实现必须冲刷必要的待决写入，并在成功与失败两条路径下恢复修改过的设备状态；恢复失败必须阻断后续提交。

后端不得另建第二套常驻 CPU 缓存或持有目标借用，像素缓存与发布统一由公共资源层负责。新分配的原生存储在完成初始化与成功生产前不是有效图像，严禁提前发布。

`Texture::pixels()` 仅零拷贝借用已驻留像素：`Ok(None)` 表示需要回读的有效源；`Texture::read_pixels()` 准备 CPU 拷贝并返回 `TexturePixels` 守卫，多个守卫共享同一字节块。未修改的驻留像素无需重复回读；重写源纹理会使旧拷贝失效并复用其分配。失败或中断的写入不得暴露陈旧像素，失败的读取不得发布半成品拷贝；有效 CPU 拷贝在源设备丢失后仍可读。

缓存像素视图通过缓存句柄持有不可变存储，而不持有缓存管理器借用。设备校验与回读均在管理器借用外执行；对同一在途拷贝的递归读取返回 `InvalidScope`。失败或 panic 展开的读取归还可复用存储且不发布字节。缓存属主在首次读取时分配，后续视图与预备回读重试不再额外分配 Rust 存储，像素配额记账直到最后一个存储句柄释放才归还。

`Texture::pixels_in(Region)` 零分配借用已驻留源区域，不拷贝也不触碰设备。`Region` 与 `TextureRegion::get_pixel` 使用源图绝对像素坐标；`pixels()` 或 `tiles()` 返回的 `TexturePixels` 使用视图局部坐标。子视图保留源行跨距，仅包含至最后一个像素所需的字节（不含末行尾部填充）。非法范围返回错误；范围内的空区域直接就绪且瓦片为空，`Ok(None)` 仅表示缺少驻留数据。使用借用视图期间需保持 `TextureRegion` 存活。

`poll_pixels_in(region, cx)` 准备请求的源区域，`poll_read_pixels(cx)` 准备完整连续视图。已驻留视图立即零分配完成。原生设备回读仍是同步操作并可能等待 GPU 完成，轮询不会把驱动调用变成真正的异步硬件任务；原生局部读取仅分配区域大小的目标切片而非整图回读。

### 离屏输出准入与发布 {#output-admission-and-publication}

原生 CPU 缓存准入预留一整张像素平面及缓存属主元数据。局部区域分配（含独立钉住的属主）均从该同一预留扣减，未用字节仍归属该源；容量不足返回 `ResourceLimit(Texture)` 且不破坏现有视图。未钉住的缓冲可被复用，已驻留的完整图像可直接供应局部子视图而无需再次分配或回读；部分缓存区域在设备丢失后仍可读，但不能冒充完整图像。默认预算上限保持不变。

原生离屏输出准入在共享输出预算中同时预留目标存储、完整 CPU 拷贝及后端回读 staging 缓冲。CPU 拷贝按需分配并按实际容量记账；staging 预留维持到原生资源彻底退役（作为准入边界，而非驱动内部显存精确测量）。像素守卫与上传键不会另建像素缓存，上传键仅保存身份令牌而不延长源设备生命周期；冷路径目标元数据分配独立于图像平面字节记账。

输出发布在当前发布修订号下保留已有的有效 CPU 拷贝（含用于历史帧对比的读取拷贝），当前帧与上一帧历史占用独立槽位。原生写入通过既有渲染器作用域的 `TargetUpdate::Rebuild` 执行，无需额外发布状态或渲染器。共享存储使只读像素守卫可跨线程移交同时保留借用生命周期；纯 CPU 构造本身不分配设备所有权或原生缓存。

原生输出预留会针对生产者与 `TargetPlan` 校验选中的可写槽位：兼容存储原地复用，不兼容存储在预算内释放重建且不替换已冻结历史帧；校验出错直接传播而不重建存储。新建目标同样须满足生产者复用校验。已缓存的有效输出无需重分配源即可供其他设备使用；就绪校验仅验证源可用性而不触发回读（含设备丢失后已存在的 CPU 拷贝）。

读取输出时会钉住其存储，内存裁剪会保留被借用的输出像素、记录与预算记账，待读取释放后的下一次裁剪再回收；活跃写入与工作区租约保持返回即释放的语义。

当后端规划与全部存储/工作区预算满足条件时，离屏生产自动选用原生目标；否则在调用 `View` 之前切换为软件像素生产。原生绑定工作区与 `View` 绘制工作区同属输出预算但彼此独立，串行目标复用所需的最大绑定缓冲。原生准入被拒时保留可复用的 CPU 存储与冻结历史帧；后端错误直接传播且不重放 `View`。内存裁剪通过输出计划一并释放两类工作区。

绑定工作区仅在待决原生写入期间需要，已完成源与保留历史不再占用它。在预算吃紧时，软件生产可回收未使用的绑定存储，同时保护同一批次中更早准入的原生写入所需存储；空闲批次则保留可复用容量。

## 渲染器目标作用域 (`Renderer scopes`) {#renderer-scopes}

SDL-GPU 与原生 WGPU 规划原生目标时，要求工厂已配置足以容纳整张目标尺寸回退的目标工作区：SDL 检查既有 `ProjectiveFallback` 容量（含行对齐），WGPU 检查 `target_edit_budget` 与设备回读上限。容量不足在绘制前即返回 `None`。绑定阶段会再次复核工作区；WGPU 在进入回调前准备好可复用的编辑字节与 staging 缓冲。增量绑定绝不会为满足检查而替换目标存储。输出存储、历史帧、源 CPU 拷贝、源 staging 与共享绘制/绑定工作区计入输出预算；目标回退缓冲与上传缓存保留各自工厂上限，输出预算不是后端总内存上限。

为 SDL-GPU 原生输出配置共享目标工作区（也可直接通过 `App::builder(surface).projective_fallback(...)` 传入）：

```rust
use mirui::render::{PlaneLayout, ProjectiveFallback};
use mirui::render::texture::ColorFormat;
use mirui::surface::sdl_gpu::SdlGpuRendererFactory;

let layout = PlaneLayout::packed(640, 480, ColorFormat::RGBA8888).unwrap();
let factory = SdlGpuRendererFactory::new().projective_fallback(
    ProjectiveFallback::new(vec![0; layout.required_bytes()])
);
// 或直接写：App::builder(surface).projective_fallback(ProjectiveFallback::new(...)).build()。
```

上例在初始化时为 `640×480` 紧凑 RGBA 目标预留了 `1,228,800` 字节工作区。请按预期最大的物理绘制足迹（含输出缩放比与溢出）设置容量；若窗口缩放或目标更大导致该固定容量不足，系统会自动回退到软件生产。同时并发存活的离屏槽位与源回读预留需通过 `AppConfig::offscreen_pool_budget` 单独配置，调大输出池本身不会补足 SDL 目标工作区。可通过 `sdl.target.workspace` 与 `output.target` 追踪决策区分这两项容量检查。

每个 `Renderer` 声明 `type TargetState`（不支持原生目标的渲染器设为 `()`）。原生后端实现 `plan_target`、`can_reuse_target`、`create_target`、`bind_target` 与 `restore_target`；不支持原生存储时规划返回 `None`，绑定状态不得借用渲染器或传入的工作区。

`can_reuse_target(target, plan)` 在不绑定、不分配、不提交且不回读像素的前提下检查可写存储兼容性：不同设备、过期代数或不兼容附件返回 `Ok(false)`，目标故障或活跃目标冲突返回错误；未完成内容不影响 `Rebuild` 复用该存储。绑定阶段会重复公共后端检查，并对 `Incremental` 额外要求目标内容已完成；增量操作绝不会替换不匹配存储或偷偷改写为重建。可读源纹理独立走既有源校验与转换路径。

默认的 `with_target` 执行器会先刷出父目标待决工作、校验并绑定子目标、调用绘制回调一次、刷出成功的子工作，最后恢复父目标。回调直接收到原始渲染器（含全部组合引擎）。即使回调或提交出错仍会尝试恢复父目标，并返回最早发生的错误；panic 展开时会尝试恢复，但进程 abort 不会运行清理。

`with_target(target, viewport, update, workspace, body)` 将 `TargetUpdate` 传入 `bind_target`：`Rebuild` 独立于父裁剪、变换或混合模式将整张目标清零初始化（带 Alpha 格式清为全透明，不透明格式清为全黑），空回调也必须完成初始化；中间 flush 与嵌套作用域返回均保留当前作用域内容。`Incremental` 保留上次成功完成的内容，并在调用回调前拒绝新分配或曾写入失败的目标。背景填充使用常规绘制命令，不另设初始化颜色参数。

后端在绑定时校验内容有效性，并在失败时令局部改写过的内容失效；失败写入不提供事务回滚，受影响目标在下次增量绘制或源读取前必须重建。若要保留多重采样内容，必须保留后续绘制实际加载的附件（而不只是解析后的图像），并将这些附件计入存储规划。共享输出纹理与历史帧不是可写目标句柄。

`restore_target(state, completed)` 仅在回调与子 flush 均成功时收到 `true`；只有恢复本身也成功才接纳子内容，否则令其失效。该函数不负责发布输出或窗口上屏。失败时必须先丢弃或在原目标上安全结束待决子命令，再恢复父目标。绑定失败须恢复部分状态或使设备失效，恢复失败须阻断后续提交；恢复父目标不得重新清零父目标。

### 组合后端一致性契约 (`Conformance`) {#conformance}

`compose_backend!` 将目标规划、复用检查、创建、绑定与恢复转发给 `default` 字段，并复用默认作用域执行器，完整保留所有原始引擎与具体渲染器类型（含嵌套组合与借用引擎），后端作者无需编写额外的 DSL、投影类型或回调适配器。

独立离屏目标使用自身视口与局部坐标系。父渲染器上的区域偏移与透视变换不会在离屏生产期间扭曲图像，而是在将成品图像合成回父目标时才生效。坐标包装器转发目标作用域而不叠加父变换；软件 `render_scope` 保持既有的父区域坐标映射。

外部契约测试[组合目标测试](../../tests/compose_backend_basic/native_targets.rs)覆盖了目标规划、分配、双层嵌套具体引擎、独立目标内容、失败生产、异设备拒绝以及渲染器销毁后的源回读；其 `NativeFactory` 实现 `FullFrameFactory`（通过关联 `Renderer<'a>` 生命周期按帧借用两个引擎）与 `RendererFactory`，验证目标在表面与工厂销毁后仍可读，且全程用内存模拟原生设备，无需物理 GPU。

[增量更新契约测试](../../tests/compose_backend_basic/native_targets/updates.rs)验证绑定失败、提交失败、回调失败与嵌套展开后的失效语义，以及恢复失败对后续提交的阻断；嵌套增量作用域在中间 flush 间保留双目标且准备后零分配。上述测试验证共享执行器与宏路由本身，不依赖真实 GPU 驱动。

## SDL 帧追踪探针 (`SDL frame tracing`) {#sdl-frame-tracing}

启用 `perf` 特性后，`output.target` 记录每次离屏输出的原生/CPU 选型、存储复用与准入失败；`sdl.target.workspace` 独立于输出池标出缺失或不足的 SDL 目标回退工作区。它们属于有界决策事件而非 GPU 耗时，标识、字节数与归因规则见[帧耗时剖析与追踪](timing-diagnostics.md#backend-evidence)。

离屏生产耗时段（span）明确区分软件渲染与原生渲染。SDL 图像源上传、目标回读与目标写回记录暴露逻辑像素载荷字节数及原生调用结果（不含驱动内部格式转换、字形图集上传或生成渐变上传；调用成功不代表 GPU 已执行完毕，行填充与短末行补齐亦不计入）。

开启性能追踪后，`sdl.target.select` 与 `sdl.target.restore` 包含切换目标时 SDL 的隐式提交，`sdl.state.select` 与 `sdl.state.restore` 测量其余渲染状态更新，`sdl.frame.compose` 包含将保留图像拷贝至窗口。在完整帧边界处，`sdl.queue.submit` 先提交排队命令，随后 `sdl.present` 上屏呈现；提交错误走既有帧失败路径且不确认待决脏区。

上述耗时段均测量调用线程上的墙钟时间。提交与呈现都可能在驱动内阻塞，均不单独等同于 GPU 执行时长；追踪也不会插入任何 GPU 空闲等待同步。
