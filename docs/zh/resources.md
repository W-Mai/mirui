# 静态与托管资源池 {#resources}

`ResourceManager<T>` 在既有缓存预算下将资源令牌（token）解析为共享值。`ResourceHandle::get()` 与 `ResourceManager::resolve()` 返回已完成值或管理器回退值（fallback）的 `cache::Handle<T>`，直接共享同一缓存条目而不拷贝底层内容。已获取的值句柄在条目被替换、驱逐乃至管理器被销毁后依然可读；而通过需求句柄（`ResourceHandle`）发起的下一次读取则会自动跟随管理器的当前最新值。静态注册项与已完成句柄的读取不会触发加载器（loader）。

<MiruiSnippet recipe="resource-pool" label="有界 ResourceManager 缓存（2 槽 LRU）" file="recipes.rs" height="170px">

<template #exercise>

依次点击 `Amber` → `Cobalt` → `Emerald` → `Amber`。在 `MaxSize::Count(2)` 预算下，来回切换已驻留的两个令牌会触发 `CACHE HIT · zero decode` 零解码复用，而加载第三个令牌时会按 LRU 淘汰最久未使用的条目并在下次访问时重新解码。

</template>

</MiruiSnippet>

<ArchFlow kind="resource-pipeline" />

`Image(src: ${expression})` 通过既有响应式属性机制绑定资源令牌、矢量路径或已驻留纹理，`prop!(ImageSource)` 可在多层组合函数间转发图像源。切换图像源会保留控件原有的绘制配置、释放上一个资源的需求订阅并转而订阅新资源；相等的值不触发组件更新。强类型构建器使用 `bind_property::<prop::ImageSource>(getter)`，回调中使用 `commands.set::<prop::ImageSource>(entity, source.into())`。

`Image::new(texture)` 与 `Image::new(handle)` 接收自有 `Texture<'static>` 或既有 `cache::Handle<Texture<'static>>`，`ImageSource::from` 接受相同类型用于响应式输入。自有纹理仅产生一次共享句柄分配，移动既有句柄或克隆 `ImageSource` 均共享同一份像素存储。直接句柄独立于缓存索引驱逐或替换展示其保留值，替换图像源通过既有属性机制发布更新。直接输入走常规图像准备、变换与合成路径，保留原生后端生命周期与线程校验及其原有内存预算回执，无需资源管理器或生成令牌。未启用 `sync` 时完整 `ImageSource` 为线程本地所有权；启用 `sync` 后在既有纹理源约束下实现 `Send + Sync`。

```rust
use mirui::prelude::*;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::ui::widgets::{Image, image::ImageSource};

#[compose]
fn picture(source: prop!(ImageSource)) -> Entity {
    ui! { Image(src: ${ source }, width: 32, height: 32) }
}

let texture = Texture::owned(32, 32, ColorFormat::RGBA8888).unwrap();
let source = ImageSource::from(texture);
let mut app = App::headless(32, 32);

let root = app.spawn_root().id();
app.compose(root, picture(source));
```

`ImageSource` 字段支持在 `#[model]` 中直接标注 `#[observe]`，其生成的读取方法可直接驱动 `Image(src: ${model.source()})` 或转发给 `prop!(ImageSource)`。令牌与定点矢量命令按值比较，纹理句柄按共享缓存条目身份比较。

## 资源元数据探测 (`ProbeLoader`) {#metadata}

可选的 `sync` 特性允许跨线程移交纹理、不可变值句柄与字节源，而资源管理器与需求句柄仍留在所属 `App` 线程上（工作线程移交、源约束、设备生命周期与预算保留详见[跨线程纹理移交](shared-textures.md)）。

`Loader<T>` 产出完整资源值，`ProbeLoader<T>` 则在不解码像素的前提下额外提供元数据。使用 `manager.add_probed_loader(loader)` 注册探测加载器（普通 `add_loader` 不会隐式开启探测）；元数据也可来自静态值、已完成缓存值或 `add_probed_factory`。

```rust,ignore
app.add_plugin(
    ImageResourcesPlugin::empty().with_loader(|images| {
        images.add_probed_loader(MirxLoader::new(|token| match token {
            "cover" => Some(include_bytes!("assets/cover.mirx").as_slice()),
            _ => None,
        }));
    }),
);
```

`MirxLoader` 无需解码像素即可探测 MIRX 图像元数据。通过 `with_probes` 或 `enable_probes` 启用元数据缓存预算；即使未启用缓存，可用元数据仍会直接返回。不具备探测能力的普通加载器会截断元数据探测链（不解码就无法确认令牌归属），而已完成的缓存值依然可提供元数据。替换、移除或完成完整加载会使已缓存的探测元数据失效。

## 回调生命周期与重入防护 {#callback-lifetime}

加载器与元数据探测器回调均在不持有资源管理器借用的状态下运行。在某令牌自身的加载器内递归解析同一令牌会直接返回回退值，而非死锁或无限递归；同时仍可正常访问其他令牌。加载期间替换或移除活跃令牌会令旧调用的完成结果失效，绝不会覆盖新注册项。panic 展开会自动释放活跃调用守卫。

资源通知在完成发布并释放管理器借用之后发出。某令牌的既有订阅在令牌被移除并重新注册后仍保持挂载。缓存命中与已预热的句柄读取不会分配调用守卫，也不会调用外部加载器。

需要临时覆写常驻资源（例如动态模块版本注册专属资源而不永久覆盖宿主默认值）时，调用 `ResourceManager::overlay(token, value)` 会返回作用域守卫 `ResourceLayer<T>`；当该覆盖层丢弃或退役时，系统自动恢复其下方的原始注册与探测状态，不影响其他无关令牌。

共享存储在一个统一预算下以事务方式协调预留、分配与保留缓冲区记账。丢弃索引不会释放仍被值句柄或像素守卫持有的存储；加载器执行与令牌观察仍是属主线程操作，可移交值不会把订阅带去工作线程。

原生像素镜像与已解码图像读取状态独立于其元数据门控（metadata gate）出租；外部操作在释放门控后执行，归还租约会先恢复状态再唤醒有界等待者。共享模式下的原生准备将该控制存储与像素存储分开记账。

字节源打开与读取 Future 使用预备的固定（pinned）存储。轮询要求对会话的独占访问；完成或 panic 展开会先清理操作再复用存储，不可变读取器映射不借用该 Future 存储。

共享源字节块在打开、读取或轮询提供方操作前先释放缓存状态。已完成的读取在等待发布进缓存期间保留其缓冲；取消操作会排干同一操作并归还缓冲且不发布，panic 展开的提供方则会让缺失载荷保持不可用，直至退役流程清理在途预留。

启用共享资源存储后，`AssetSource` 可跨线程移交与共享。提供方与读取器要求 `Send + Sync`，其打开/读取 Future 仅要求 `Send`。轮询通过 `&mut AssetSource` 保持独占，而 `mapped()` 直接借用不可变读取器。在工作线程丢弃数据源会把未完成工作退回预备退役槽位；提供方的物理完成记录必须保留硬件或工作线程仍在使用的任何缓冲（即使 Future 已丢弃或 `App` 已退出）。

已解码图像准备在所有源之间共享同一套缓存与解码预算。缓存查询、准入与发布在 I/O、解码、缓冲分配或驱逐清理之前释放元数据门控。已准备好的像素守卫可跨线程共享而无需拷贝或持有缓存借用，其分配一直记账到最后一个守卫释放。静态与映射 RAW 图像继续零拷贝借用原始字节，不消耗解码存储。

## 协作式异步加载 (`Loader` 与 `poll_pending`) {#deferred-loading}

`Loader` 提供 `State`、`recognize`、`poll_load` 与 `reset`；`ProbeLoader` 复用同一状态提供 `poll_probe`。挂起调用保留当前进度并向消费方返回回退值。加载器必须向其完成机制注册 `LoadContext::waker()`，并通过 `LoadContext::consume_work()` 限制协作式解码工作量（额度用尽时自动安排下一次轮询）。简单的 `Fn(&str) -> Result<T, LoadError>` 闭包加载器沿同一协议即时完成。

属主线程执行器调用 `manager.poll_pending(&mut context)` 注册标准 `Waker`、推进就绪调用并通过既有令牌订阅发布已完成值。I/O 唤醒通知绝不会在异线程调用加载器、访问 UI 状态或发布资源。自驱动调用方可在常规 tick 中用空唤醒器轮询，事件驱动执行器则须提供能调度下一次轮询的唤醒器。

每个加载器注册时预先准备 4 个可复用调用槽位。槽位满载时新请求返回回退值并标记该值加载失败，可通过 `clear_failed(token)` 显式重试；在途调用不会被驱逐。已完成的探测状态可被值加载复用，或退役以接纳新令牌。槽位与唤醒状态在注册时预分配；令牌字符串、已完成值、元数据与第三方解码器分配独立于值缓存预算之外。纯静态管理器不分配任何调用槽位或唤醒状态。

替换或移除挂起中的令牌会拒绝其旧完成结果。已失效调用会在下一次属主线程轮询时退役，即便外部生产者未发送唤醒通知。拥有异步操作的加载器必须确保 `reset` 不会提前释放外部操作仍在访问的内存。元数据探测绝不会静默降级为完整解码。

多个需求句柄共享对同一令牌的加载需求。释放最后一个句柄会退役由句柄发起的挂起加载，但不会丢弃已缓存的成功值；已提交的源读取仍需完成并归还缓冲后才能复用存储。直接通过管理器发起的 `resolve`、`probe`、`prefetch`、`prefetch_probe` 或 `reload` 独立于句柄维持其挂起请求；将这类请求并入既有加载会保留原有进度，直至完成或显式失效。

`manager.reload(token)` 将已注册的加载器链排入下一次属主线程轮询：它不在调用点直接执行解析器或提供方，也不重放已消费的一次性工厂。对同一令牌的多次重载请求合并到最新代数，被取代的旧完成结果无法发布。无已注册加载器返回 `NotMine`，预备请求槽位耗尽返回 `Capacity`。

刷新期间旧的成功缓存值会一直保留到替换成功，刷新失败不会丢弃旧值；旧值仍受既有缓存预算与淘汰策略约束，已独立持有的值句柄保持不可变且有效。字节源绑定会重新解析并打开键，因此更改解析器捕获的目录或别名会在显式 `reload` 后生效。

## 图像控件响应式更新 {#image-updates}

图像加载器在属主线程的既有内置系统中推进，即使 `App` 尚未挂载 UI 根节点亦如此。移动端宿主将完成唤醒接入系统事件循环，而不在通知线程运行加载器；挂起的 `App` 保留就绪标记直至恢复，活跃 `App` 遵循既有 tick 截止时间。桌面、Web 与自驱动嵌入式宿主在下一个 tick 推进就绪工作。挂起加载不会额外调度动画帧，无人观察的资源完成也不会请求重绘。

`Image(src: "cover", ...)` 通过已注册 `View` 观察其资源令牌：替换或移除该令牌无需改写 `src` 即可令图像失效重绘。切换 `src`、移除 `Image` 组件或销毁实体会释放旧 `View` 订阅。资源发布走既有响应式失效队列，渲染循环不会轮询变化。

`Image` 持有自身的需求句柄。替换或移除控件时通过正常组件所有权释放加载需求；切换到其他令牌或矢量路径时在依赖协调阶段即释放旧需求（无需等到下次可见重绘），而其他仍请求同一令牌的 `Image` 会继续共享其在途工作。

## 字节源提供者与按需区域解码 (`AssetProvider` & `poll_pixels_in`) {#byte-providers}

| 预算层级 / 配置项 | 管控范围与计费对象 | 默认值 / 典型上限 | 容量耗尽与淘汰行为 |
| --- | --- | --- | --- |
| **`values` 预算** (`ResourceManager<T>`) | 已完成的资源缓存条目（`cache::Handle<T>`）、内存映射 RAW 长度及纹理控制存储 | 按 `ResourceManager` 配置（`MaxSize::Bytes` 或 `Count`） | 淘汰未被引用的冷索引条目；已被持有的 `cache::Handle<T>` 在释放前始终可读 |
| **`probes` 预算** (`with_probes` / `enable_probes`) | 仅探测不解码的元数据（`ProbeLoader<T>`、图像宽高与格式头） | 可选元数据缓存（`MaxSize::Bytes` 或 `Count`） | 令牌替换、移除或完整加载完成时自动失效；未启用缓存时仍直接返回探测结果 |
| **`AssetCacheConfig`** (`ResourcePlugin::with_cache`) | 共享源字节块、被读取器借用的已驱逐块以及在途物理读取缓冲 | `1 KiB` 块、`4 KiB` 预算、`2` 个在途读取、`4` 个会话/提供方、`1 KiB` 键长、`256 B` 识别前缀 | 拒绝无界源缓存；会话或读取槽位耗尽时返回 `Capacity` 而不隐式扩容 |
| **`with_decode_budget(bytes)`** (`ImageResourcesPlugin`) | 内置源解码器共享活动池：局部区域瓦片、在途区域读取、被锁定的已驱逐像素、编码组元数据与编解码工作区 | 默认按需准备 `128 KiB`（静态与 `mapped()` RAW 图像零占用） | 优先复用未锁定的冷瓦片；被锁定的活跃区域占满预算时返回 `ResourceLimit(Texture)` |

### `AssetProvider` 与零拷贝内存映射切片 {#asset-provider-and-mapped-slices}

基于字节源的 `Texture` 发布后，其保留的读取进度归属于该纹理值本身而非单个 `Image` 控件。移除或切换 `Image` 仅停止驱动旧像素，不会清除成功缓存值或令其他独立纹理持有者失效；缓存值保留其预算记账并在后续请求时继续推进。释放最后一个纹理持有者时，系统通过原始提供方会话退役已提交的物理读取且不再继续解码。

共享源读取为每次物理读取最多保留 8 个不同等待上下文（同一 `App` 的所有控件共享同一个槽位）。完成时通知所有已注册上下文；超出上限的等待者收到 `Capacity` 而不替换既有注册或扩容存储。该有界元数据在提供方注册时预备，独立于像素与字节块预算。

`AssetProvider` 按键打开对象，其 `AssetReader` 汇报长度、定位与内容一致性，两者均使用关联标准 Future。读取器可通过 `mapped()` 暴露完整不可变内存映射；内置 `&'static [u8]` 读取器零拷贝借用底层切片并支持即时随机读，来自任意 `StreamingStorage` 的固定快照 `mirui::core::storage::Reader<S>` 也直接实现了 `AssetReader`，可直接将映射 Flash 或文件快照作为资源源而不拷贝进堆内存。

每次读取接管一个 `AssetBuffer` 并在 `ReadComplete` 中归还（含失败路径）；移动缓冲对象不移动底层字节。挂起操作保留缓冲与源会话，取消逻辑消费者并不意味着可以提前复用设备仍在访问的内存；提供方必须先停止物理访问再释放存储，或在物理完成记录中保留该缓冲。

`ReadProgress::filled` 与 `eof` 互相独立：短读（short read）可继续推进，但在非空请求上返回零字节且未标记 EOF 属于非法响应。`SourceConsistency::Stable` 保证跨多次读取内容版本严格不可变（不仅仅是保持文件描述符打开）；`Unverified` 不可用于拼装要求一致的媒体对象。

### 块缓存与会话容量预算 {#block-cache-and-session-budgets}

`ResourcePlugin` 注册具名提供方，`ImageResourcesPlugin::with_source` 将图像令牌映射为提供方键，既有 `with_loader` 安装字节识别器与解码器。插件在全部插件资源安装完毕后的 `App` 启动阶段完成绑定。解码器识别 `LoadInput::Bytes`，通过 `FormatMatch::Need` 请求有界前缀，并通过 `LoadContext::poll_read_exact` 读取。多个识别器同时认领同一内容时直接失败，而非按注册顺序碰运气。

图像源绑定内置了面向映射 `FLAT` 与 `CHUNK` RAW 图像的 MIRX 字节解码器：`CHUNK` 通过既有读取器选择声明的主图像并校验容器与关键载荷，纹理保留已打开读取器并零拷贝借用受检单像素平面（保留行跨距）。打开操作可异步执行，完成后更新既有 `Image` 订阅；元数据探测与值加载共享同一打开源。值缓存计费完整映射长度及纹理控制存储；映射必须只读且汇报精确长度。静态 `with_mirx` 注册保持直接借用路径，不安装源会话。可通过 `with_source_options(MirxDecodeOptions)` 覆写内置源加载器的 MIRX 载荷限额。

非映射 `FLAT` 与 `CHUNK` 图像支持随机访问源：已知长度须与容器精确匹配，未知长度在发布前须校验声明的末字节与 EOF。`FLAT` 边界校验无需读取整张图像；`CHUNK` 使用有界窗口校验目录、元数据、主图像与关键载荷，并验证其 `DATA` 校验和。编码图像保留组元数据与单个可复用单元输入缓冲，复用驻留读取器的覆盖率、标量编解码与工作量限制检查；校验会扫描编码 `DATA` 但不常驻完整位图。无法处理的关键载荷类型与顺序流源会被直接拒绝而非跳过。

### 按需视口像素驻留 (`poll_pixels_in`) {#lazy-viewport-pixel-residency}

加载阶段发布图像几何尺寸与保留源。`Texture::poll_pixels_in(region, context)` 通过既有源块缓存读取 RAW 行或解码相交编码单元，短读与 `Pending` 保留进度且不暴露残缺像素；编码输入与解码单元工作区跨区域复用。受支持的主表面具备单一可直接表示的颜色平面，调色板与多平面表面不做隐式转换。返回区域保留绝对源坐标，其连续像素视图则包含紧凑局部行。`poll_read_pixels` 在同一预算下请求完整图像。`pixels` 与 `pixels_in` 仅查询驻留状态；`read_pixels` 在缺少完整视图时返回 `ResourcePending` 且不启动 I/O。映射的编码图像同样走这条有界解码路径，而非隐式整图解码。

源像素挂起期间，`Image` 自动绘制配置的资源回退图；自定义视图可调用 `paint.poll_draw(&command)` 在返回 `Poll::Pending` 时绘制替代内容（真正的准备或提交错误仍锁存在绘制上下文中）。就绪通知会在所属 `App` 线程令等待实体失效（即使此前回退帧已成功渲染）。常规 `paint.draw`、`paint.read_pixels` 与场景重放遵循严格语义：遇到挂起源返回 `ResourcePending`、保留脏区且不确认成功帧或发布半成品离屏输出；脏帧循环仅在就绪状态或脏区变化时重试，不会为空闲等待空转动画帧，保留的离屏历史仍维持上一次成功输出。

`ImageResourcesPlugin::with_decode_budget(bytes)` 限制内置源解码器的共享活动存储上限（默认按需准备 `128 KiB`，计入像素、在途区域读取、钉住的已驱逐像素、源读取状态、编码元数据、单元输入/解码工作区及缓存元数据）。静态与映射 RAW 图像不创建也不消耗此池。区域租约在缓存驱逐与 `App` 销毁后依然有效，存储一直记账到最后一个属主释放；未钉住的冷缓冲可被复用。预算耗尽在像素准备时返回 `ResourceLimit(Texture)`，既不扩容也不阻塞等待被钉住的存储。`values` 预算、`probes` 预算与 `AssetCacheConfig` 均为独立限额；自定义加载器自行管理输出分配。

```rust,ignore
app.add_plugin(
    ImageResourcesPlugin::empty()
        .with_source("assets", |token| Some(format!("images/{token}.mirx").into()))
        .with_decode_budget(64 * 1024),
);

// 在异步消费者内部，使用当前任务上下文按需拉取局部区域像素：
let region = core::task::ready!(texture.poll_pixels_in(area, cx))?;
for (source_rect, pixels) in region.tiles() {
    consume_ready_pixels(source_rect, pixels);
}
```

`LoadContext::poll_read(offset, dst)` 按与 `poll_read_exact` 相同的调用配额读取有界前缀：按返回字节数推进偏移，对非空目标返回 `0` 确认 EOF，从而在未知源长度下严格校验尾部字节而不把 I/O 错误误当 EOF（空目标读取不确立 EOF）。启动前缀读前须先完成任意挂起的精确读；两者复用同一已打开源、块缓存与取消存储。

```rust,ignore
app.add_plugin(
    ResourcePlugin::new()
        .with_source("assets", provider)
        .with_cache(AssetCacheConfig::new()
            .block_size(1024)
            .budget(MaxSize::Bytes(8 * 1024))
            .max_in_flight(2)),
);
app.add_plugin(
    ImageResourcesPlugin::empty()
        .with_source("assets", |token| {
            let id = token.strip_prefix("cover/")?;
            Some(format!("covers/{id}/thumbnail.r4").into())
        })
        .with_loader(|images| images.add_probed_loader(decoder)),
);
```

解析器仅在发起请求时运行，不会逐帧执行；返回借用键可避免分配，返回自有 `Cow` 用于动态拼接键。提供方负责路径解释、权限与内容稳定性保证；元数据探测与解码内容复用同一已打开对象与解码器状态。静态图像注册无需源插件或字节缓存。

使用 `decoder.for_source(name, resolver)` 可显式选择解码器（包括没有可识别文件头的原始格式），返回的 `BoundLoader` 仍通过 `add_loader` 或 `add_probed_loader` 注册，状态、重置与元数据行为与原解码器一致。显式绑定解码器不参与自动内容嗅探，但解码期间仍校验输入；自动与显式认领重叠或两处显式认领冲突会在打开提供方前报错，未知提供方名在 `App` 启动阶段报错。

```rust,ignore
app.add_plugin(
    ImageResourcesPlugin::empty().with_loader(|images| {
        images.add_probed_loader(decoder.for_source("assets", |token| {
            let id = token.strip_prefix("raw/")?;
            Some(format!("images/{id}.raw").into())
        }));
    }),
);
```

显式绑定无需再调用 `ImageResourcesPlugin::with_source`（提供方仍通过 `ResourcePlugin` 注册）。包装加载器仅在注册期准备一次解析器分配，不增加每次轮询的解码器状态或任务队列。

### 保留已打开的数据源 (`take_source`) {#retaining-an-opened-source}

`LoadContext::take_source()` 将已打开的 `AssetSource` 转移给解码器状态或已完成资源，不重新打开键、不拷贝源字节也不分配新会话。转移前必须完成所有精确读；重复转移或在未完成精确读期间转移会失败，转移后上下文不再提供该源。若解码器只需要不可变字节映射而非异步读取会话，可调用 `LoadContext::take_mapping()` 返回 `Result<Option<SharedBytes>, LoadError>`，让校验过的容器与有界子切片零拷贝共享同一稳定字节属主（`mirui::core::resource::SharedBytes`）。

`AssetSource::mapped()` 按数据源生命周期借用完整常驻映射，需要物理读取时返回 `Ok(None)`。它仅校验映射长度，不执行 I/O、拷贝或缓存分配；保留数据源会同时保活读取器与提供方，借用切片不能超过该属主的生命周期。

`AssetSource::poll_read(offset, destination, context)` 读取有界前缀并返回字节数。它在 `Pending` 期间不保留目标切片引用，调用方需以相同偏移恢复轮询直至就绪，再按返回字节数推进（非空请求返回 `0` 表示 EOF）。单次调用沿用与加载器轮询相同的 `4 KiB` 拷贝与 `32` 次操作上限，因此就绪的短读不一定是 EOF；循环读取的解码器仍须通过 `consume_work` 扣减自身执行配额。原始提供方、读取会话与共享缓存独立于管理器或 `App` 保持存活；保留源在丢弃前持续占用其预备提供方槽位，在途物理读取退役后槽位才可复用。

```rust,ignore
// 在 poll_load 内部，头部元数据读取完毕后转移数据源所有权：
state.source = Some(cx.take_source()?);

// 后续按需读取时，复用持有的 AssetSource 与当前任务的 waker：
let source = state.source.as_mut().unwrap();
let mut task = core::task::Context::from_waker(cx.waker());
let count = core::task::ready!(source.poll_read(offset, destination, &mut task))?;
```

`App` 内置系统在属主线程推进就绪图像加载并退役已提交源操作，即便尚未创建 UI 根节点。自驱动 `App::tick` 在后续 tick 交付完成结果，外部休眠事件循环则通过管理器轮询上下文传入唤醒器；发布走既有令 `Image` 失效的资源订阅通道。

### 块缓存与读取存储预算 (`AssetCacheConfig`) {#read-storage}

`AssetCacheConfig` 默认使用 `1 KiB` 块大小、`4 KiB` 共享载荷预算、`2` 个在途物理读取、每个提供方 `4` 个预备会话、`1 KiB` 键长与 `256` 字节格式识别前缀。`max_requests`、`max_key_bytes` 与 `probe_bytes` 调整后三项限额；`MaxSize::Count` 按块数限制载荷，`Disabled` 关闭驻留缓存但仍保留 `max_in_flight` 个工作块。无界源存储会被直接拒绝。上述设置不限制第三方解码器输出或驱动自有存储。

缓存块、被读取器持有的已驱逐块以及在途物理读取共用同一预备载荷容量。会话对象、固定打开/读取 Future 槽位、识别前缀与缓存元数据属于独立的冷路径分配。短读复用原块与原 Future 槽位，内存映射读取绕过块存储。轮询与预热映射会话复用不分配框架缓冲，动态键、资源值与解码器分配单独计费。

取消请求会停止解码与新读取。已提交的打开或读取操作会保留预备会话直至完成，退役流程归还原缓冲而不发起新的短读或发布已取消数据。会话或读取容量耗尽时直接报错而不隐式扩容；识别前缀单独保留，以便顺序解码器在完成格式选择后重读文件头。
