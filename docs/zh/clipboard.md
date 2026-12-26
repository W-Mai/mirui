# 跨平台剪贴板 {#clipboard}

`commands.clipboard().copy(editor)` 复制指定实体所属的选区。`TextInput` 以及挂载了 `TextEditing` 的自定义控件会自动提供该能力。反向的 UTF-8 选区（游标在锚点之前）会被规范化为正向范围；若选区为空，平台剪贴板保持原样不变。复制操作不会改变焦点、选区、文档内容或正在进行的输入法预编辑（composition）。

<MiruiSnippet recipe="clipboard-lab" label="Select All, Copy, Cut & Paste" file="recipes.rs" height="220px">

<template #exercise>

依次点击 `Select All` 与 `Copy`、`Cut` 或 `Paste`（每个按钮均挂载了 `PointerFocus::Preserve` 以保持编辑器焦点），观察下方 `ClipboardFinished` 完成状态的实时更新。

</template>

</MiruiSnippet>

```rust,ignore
Button () [PointerFocus::Preserve, Text::label("Copy")]
on Tap {
    commands!().clipboard().copy(editor);
}
```

剪贴板命令按入队顺序串行执行。先调用 `select_all(editor)` 再调用 `copy(editor)` 会复制全选后的全部文本；若顺序颠倒，则会复制全选之前的旧选区。`copy` 命令在返回前即捕获不可变的数据快照，因此后续对文档的修改不会篡改正在排队写入平台剪贴板的内容。

`commands.clipboard().cut(editor)` 捕获相同的选区快照，并等待平台剪贴板确认写入成功之后才从源编辑器中删除选区文本。空选区不执行任何操作。写入失败会原样保留文档内容、选区与预编辑状态。若平台写入尚在挂起期间，源实体、选区、数据提供者或输入法预编辑状态发生变化（即使随后又改回原样），剪贴板仍保留已捕获的快照，但编辑器内容不会被修改。`TextEditing` 接受删除后会将光标折叠到被删范围的起点，在修改文档前退役旧输入法会话，并在修改后发出预编辑结束通知。

`commands.clipboard().paste(editor)` 读取平台剪贴板数据并替换目标编辑器的当前选区（无选区时在光标处插入），插入后光标移至新文本末尾。命令在发起平台读取前即锁定目标实体与编辑上下文快照；若等待期间源实体、选区、提供者或预编辑状态变化，挂起的粘贴操作将被拒绝，绝不会把旧偏移量套用到新内容上。容量不足、格式不支持或文本校验失败均原样保留文档、选区与预编辑状态；被接受的编辑采用与剪切相同的输入法中断与原子替换流程。

默认快捷键绑定（`Ctrl/Command+A` 全选、`C` 复制、`X` 剪切、`V` 粘贴）作用于当前聚焦控件。这些默认动作在按键回调允许继续冒泡之后运行；若 `Key` 回调已消费该按键，则不触发默认剪贴板动作。目标实体与能力提供者在运行回调前即已锁定，因此回调内转移焦点无法重定向该操作。已移除、隐藏、替换或重绑定的目标会被拒绝。按键抬起（release）、自动重复（auto-repeat）以及带 `Alt` / `Shift` 的组合键不会触发默认快捷键。输入法预编辑期间按复制会读取正式文档选区，不提交也不取消预编辑；剪切与粘贴仅在接受编辑后打断预编辑会话。

软件输入法可通过 `commands.text_input().key(session, key)` 发送相同按键，直接复用会话所属编辑器的选区默认动作，而不会重入输入法自身的 `Key` 拦截器。

## 完成通知 (`ClipboardFinished`) {#completion}

请在目标编辑器（而非工具栏按钮）上监听 `mirui::ui::clipboard::ClipboardFinished`。其操作 ID 唯一标识一次请求，`result` 区分 `Copied`、`Cut`、`CopiedWithoutCut`、`Pasted`、`EmptySelection` 与 `ClipboardError`：

| `ClipboardFinished.result` | 平台剪贴板状态 | 编辑器 / 组件状态 | 典型触发场景 |
| --- | --- | --- | --- |
| `Ok(ClipboardOutcome::Copied)` | 已更新为导出的不可变快照 | 保持不变（选区、焦点与预编辑原样保留） | 非空选区 `copy` 经平台确认写入成功 |
| `Ok(ClipboardOutcome::Cut)` | 已更新为导出的不可变快照 | 收到写入回执后删除选区；光标折叠至起点并退役旧 IME 会话 | `cut` 平台写入成功，且等待期间选区上下文未发生任何变化 |
| `Ok(ClipboardOutcome::CopiedWithoutCut)` | 已更新为导出的不可变快照 | 保持不变（安全跳过删除操作） | `cut` 平台写入成功，但等待期间源实体/选区/预编辑已变或 `CutSelection` 拒绝删除 |
| `Ok(ClipboardOutcome::Pasted)` | 仅读取，不修改系统剪贴板 | 替换选区（或在光标处插入）；光标移至新文本末尾并退役旧 IME 会话 | `paste` 平台读取成功、上下文校验一致且 `PasteSelection` 接受载荷 |
| `Ok(ClipboardOutcome::EmptySelection)` | 保持不变 | 保持不变 | 调用 `copy` 或 `cut` 时 `InspectSelection` 汇报 `has_selection == false` |
| `Err(ClipboardError)` | 写入被拒或读取失败 | 保持不变（文档、选区与预编辑原样保留） | 权限被拒、`Unsupported` 格式或多条目、`Capacity` 容量超限、上下文过期或宿主 `Unavailable` |

权限拒绝、不支持的数据与平台错误均不属于成功。完成通知绝不会自动重试写入或编辑；重复确认或来自其他 `App` 实例的跨界确认会被忽略。

```rust,ignore
TextInput () on ClipboardFinished(|event: event!(ClipboardFinished)| {
    model.clipboard_finished(event.result);
})
```

常规有界事件预设默认支持剪贴板完成通知。显式配置预算时可预留 `CommandCapacity::clipboard(count)` 与 `EventCapacity::notifications::<ClipboardFinished>(count)`。未注册监听器时成功通知不会入队，但失败仍会记录日志。

完成通知严格绑定到发起操作时的实体与列表行身份（retained item binding）：已删除目标或被复用的列表单元格不会收到旧条目的结果。已捕获快照的 `copy` 在原条目移除后仍可完成平台写入；挂起的 `cut` 与 `paste` 绝不会修改新换上的条目。

## 自定义可选中与可粘贴组件 {#custom-selectable-components}

自定义组件通过既有 `#[event]` 回调与 `View` 的 `input` 列表（或节点显式 `on` 绑定）注册 `InspectSelection` 与 `CopySelection`。它们是同步的单提供者请求，而非冒泡手势或队列通知：

<ArchFlow kind="clipboard-protocol" />

- **`InspectSelection`**：返回 `Result<SelectionState, ClipboardError>`。使用 `SelectionState::new(has_selection, context)` 构造状态，其中 `context: Eq + 'static` 持有源身份以及内容/选区修订号的值快照；即使变更随后被撤销，修订号也必须改变，切勿在其中存放动态查询闭包。
- **`CopySelection`**：返回 `Result<ClipboardData, ClipboardError>`，且不得修改源数据。框架在导出前后比对选区上下文，并独立校验节点、提供者、组件挂载状态与列表行身份。被拒绝的回调不会回滚业务代码中已经执行的任意副作用。
- **`CutSelection`**（支持剪切删除时注册）：返回 `Result<(), ClipboardError>`。剪贴板服务仅在平台写入成功且选区上下文完全未变时调用它。务必把所有可变编辑上下文（如输入法组合状态，而不仅是内容长度或当前选中值）纳入 `InspectSelection`，并在修改源数据前完成全部校验。即使回调主体返回 `Ok`，其入队的延迟命令若被拒绝也会作为请求错误向外传播；业务侧任意修改不会回滚，内置文本编辑遇到通知容量不足时会记录日志而不重试已提交的编辑。
- **`PasteSelection`**（支持粘贴导入时注册）：返回 `Result<(), ClipboardError>`。通过 `event.data()` 读取不可变载荷；事件对象拥有平台读取结果，回调及其延迟命令仅在执行结束前借用它。`TextEditing` 仅接受单个条目并选择其中的 `text/plain` 表示（即便同条目还提供 HTML 或其他格式），遇到多条目时直接拒绝而非静默选一个。自定义组件可自行定义多条目与 MIME 选择规则。

Gallery 中的 Pixel Loom 在 `PixelSurface` 上注册了上述请求：其选区为当前编辑的像素帧（独立于动画预览），工具栏通过 `application/x-mirui-pixel-frame` 复制、剪切与粘贴含尺寸与调色板的 12×12 索引帧。导入前会校验整份快照再修改像素并记录一步撤销；切换帧、编辑、撤销或替换组件会使挂起操作失效，而预览播放不会。二进制传输需要平台桥接支持自定义格式（例如 Web 自定义剪贴板格式）。

## 数据表示与内存分配 (`ClipboardData`) {#data-and-allocation}

`ClipboardData` 包含若干 `ClipboardItem`，每个条目包含由 `ClipboardFormat` 描述的 MIME 表示。静态条目、格式、MIME 字符串与字节切片可在整个生命周期内保持借用。动态 `with_capacity` 构建器预留显式条目数、格式数与总字节上限，追加数据时既不扩容也不截断。重复 MIME 表示（大小写不敏感）会被拒绝。`ClipboardData::text(text)` 创建独立的 UTF-8 快照。

显式剪贴板操作允许分配快照、上下文值与平台格式转换缓冲，不会为常规逐帧绘制或模型/视图更新引入任何分配。在途操作复用首次剪贴板命令时准备好的存储槽位，受 `App` 配置的命令记录数限制（单个在途平台读写占一个名额）。平台读取会为返回的条目、表示与字节预留存储（并非对平台载荷设死固定上限，分配失败返回 `Capacity`）；仅为了投递回调不会额外复制载荷。

## 各平台后端实现 {#platforms}

| 平台 / 宿主桥接 | 执行模型 | 条目与 MIME 格式支持 | 文件 / 图像转换与菜单集成 |
| --- | --- | --- | --- |
| **Web** (`navigator.clipboard` + DOM 事件) | 异步读写；纯文本粘贴同步，`File` 粘贴异步 | 写入支持单条目多 MIME；读取与 `File` 粘贴支持多条目 | 标准 `text/plain`、`text/html`、`image/png` + Web 自定义格式；原生 DOM `copy`/`cut`/`paste` |
| **macOS 11+** (`NSPasteboard` + `UniformTypeIdentifiers`) | 主线程同步完成 | 多条目、多 MIME（纯文本、HTML、RTF、PNG、URI、二进制） | 每个条目单个 `text/uri-list`；TIFF → PNG；AppKit 响应链原生菜单路由 |
| **Windows** (Win32 + WIC) | 绑定窗口句柄同步完成 | 单条目多 MIME（文本、HTML、RTF、PNG、URI 列表、注册 MIME） | 通过 WIC 双向转换 PNG ↔ BGRA 位图；直接提供原生文件路径而不打开文件 |
| **Linux X11** (`x11rb` + `XFixes` / 时间戳) | 独立显示连接上的异步工作线程 | 单条目多 MIME（含二进制载荷与增量分块传输） | 选区所有权（selection ownership）跟踪；超大载荷 `INCR` 增量流式传输 |
| **Linux Wayland** (`wl_data_device`) | 宿主事件循环驱动的非阻塞管道 | 单条目多 MIME（含二进制载荷） | 要求窗口持有键盘焦点与真实输入序列号；服务端同步回执 |
| **iOS 14+** (`UIPasteboard`) | 主线程同步提交 | 多条目、多 MIME（纯文本、HTML、RTF、PNG、URI、二进制） | `UIImage` 自动应用朝向并转为 PNG；每个条目单个 URI |
| **Android** (`ClipData` + `platform/android` 提供方) | 异步 Java 工作线程 + `CancellationSignal` | 多条目、多 MIME（通过私有快照文件 URI 流式传输） | 跨进程重建保留快照；应用挂起时安全取消在途任务 |
| **终端 (`CrosstermSurface`)**（OSC 52 + 进程内缓存） | 同步 `Complete` | 单条目 `text/plain` | 发送 OSC 52（`ESC ] 52 ; c ; <b64> BEL`）并自动包裹 `$TMUX` DCS 透传；读取走进程内缓存 |
| **无头终端 (`MemoryTuiSurface`)** | 同步 `Complete` | 单条目 `text/plain` | 内存缓冲区，可通过 `clipboard_text()` / `set_clipboard_text(...)` 读写断言 |
| **回退 / 自定义 `Surface`** | 同步 `Complete` 或异步 `Pending` | SDL 回退仅支持单条目 `text/plain`；自定义由 `Surface` 决定 | `write_clipboard` / `read_clipboard` + `InputEvent::ClipboardInput` |

### Web Clipboard API {#web-clipboard-api}

Web 使用异步 Clipboard API 并回报浏览器的确认或拒绝。写入支持包含多种 MIME 表示的单个条目，多条目写入直接返回 `Unsupported` 而不静默丢弃。纯文本、HTML 与 PNG 使用标准浏览器格式；其他 MIME 类型在浏览器支持时使用 Web 自定义格式，导入时自动移除平台前缀。读取保留浏览器返回的全部条目与表示供目标组件检查。浏览器剪贴板访问仍受用户激活状态（user activation）、格式支持与平台权限约束。

Web 原生 `copy`、`cut` 与 `paste` DOM 事件直接调用聚焦组件的同一套能力，不合成虚拟按键。复制与剪切要求异步写入得到确认。原生粘贴在事件过期前接管事件中的字符串表示与 `File` 对象，不会二次读取系统剪贴板或插入隐藏 `<textarea>` 内容；属于其他 DOM 控件的事件保持原样不拦截。

纯字符串原生粘贴保持同步；包含文件载荷时进入既有有序传输队列，并在输入投递瞬间、任何文件读取开始前冻结目标选区。必须等所有文件全部读取完毕后才交付给组件；若中途选区改变则拒绝编辑，任一文件读取失败也不会部分粘贴其余文件或文本。关闭或丢弃未处理的粘贴会自动释放其挂起源。

DOM 事件不暴露 `ClipboardItem` 分组：其中所有字符串表示组成一个条目，每个 `File` 各自组成一个含文件字节与 MIME 类型的独立条目（缺失 MIME 时回退为 `application/octet-stream`）。同名文件不会合并，文件路径与文件名不会被转成文本或作为外部 URL 加载；不可访问的文件直接拒绝操作而非静默跳过。异步 Clipboard API 则保留浏览器提供的原始条目分组。

### macOS NSPasteboard {#macos-nspasteboard}

在 macOS 11 及以上版本中，SDL 软件、SDL-GPU 与 WGPU 表面共享原生 `NSPasteboard` 桥接，保留多条目与多 MIME 表示（含纯文本、HTML、RTF、PNG、文件/URL 条目与自定义二进制数据），并通过 `UniformTypeIdentifiers` 转换系统类型标识。导入 TIFF 时在保留原始表示的同时提供 PNG，系统也可能附加衍生表示（如 RTF 附带纯文本）。读取中途检测到粘贴板代数变化时拒绝本次读取，避免混入不同快照。

macOS 原生文件传输采用每条目单个 URI：多个文件表示为多个各自携带 `text/uri-list` 的 `ClipboardItem`；单个条目包含多个 URI 在写入前直接返回 `Unsupported`，桥接不会静默改写分组。非法 UTF-8、非法 PNG、相对 URI 与冲突的原生类型映射在清空粘贴板前即被拒绝。原生写入中途失败会保留剪切的源数据，但无法保证回滚系统剪贴板。

macOS 粘贴板操作在窗口主线程执行并返回同步 `Surface` 完成结果，异线程调用返回 `Unavailable`。不安装额外工作线程、剪贴板监听器或每表面队列。原生调用可能等待另一应用的数据提供者，因此同步完成不代表延迟有界；快照与图像转换存储仅在显式剪贴板操作时分配。

macOS 下的 SDL 软件、SDL-GPU 与 WGPU 窗口通过 AppKit 响应链与既有宿主事件循环路由原生 Copy、Cut、Paste 与 Select All 动作。注册生命周期跟随原生窗口，退役窗口的动作不会重定向到替代窗口。桥接不安装或替换应用菜单、不合成按键，也不会在动作送达前预读剪贴板。SDL 非 Cocoa 驱动不安装原生菜单桥接。

### Windows、X11 与 Wayland {#windows-x11-and-wayland}

在 Windows 上，SDL 软件、SDL-GPU 与 WGPU 共享原生剪贴板桥接。单个条目可包含 Unicode 文本、HTML 片段、RTF、PNG、文件 URI 列表与注册 MIME 数据；多条目写入在修改剪贴板前返回 `Unsupported`。PNG 同时提供原生 BGRA 位图，原生位图通过 Windows Imaging Component (WIC) 导入为 PNG；文件 URI 列表同时提供原生文件路径而不打开文件，非文件 URI 保留其 MIME 表示。系统编解码器无法保留的 Alpha 或色彩配置直接报错而非静默丢弃。

Windows 写入使用表面自带的窗口句柄，在清空剪贴板前先准备好全部格式与内存块；读取在单次打开剪贴板期间拷贝完整快照并立即关闭，再执行图像转换。剪贴板被占用时直接返回 `Unavailable` 而不循环重试。显式操作按需分配转换存储，不安装工作线程或监听器；同步原生调用可能等待其他应用的数据提供者。写入或关闭失败会拒绝操作并保留剪切源内容，系统剪贴板不做事务回滚。

Windows 注册的不透明格式使用系统全局内存块大小：写入在改动剪贴板前拒绝空不透明载荷或大小不匹配的分配；读取完整保留原生块长度，绝不通过裁掉末尾零字节猜测长度。自定界原生格式（Unicode 文本、HTML、PNG、RTF、文件列表）按格式边界排除分配填充。Unicode 文本拒绝内嵌 NUL，不透明二进制数据允许内嵌 NUL。

在 Linux X11 上，SDL 软件、SDL-GPU 与 WGPU 共享异步选区桥接。单条目支持多种 MIME 表示及二进制数据，多条目在替换选区前返回 `Unsupported`。支持 `XFixes` 时，读取通过最终服务端事件跟踪所有权声明（同一所有者重新声明同样令读取失效）；无 `XFixes` 时要求匹配源时间戳。大载荷采用增量（`INCR`）传输。两条路径都要求源在替换内容时重新声明选区所有权。复制数据在源控件移除后仍保持有效，直至失去所有权或 `Surface` 关闭；进程退出后是否持久保留取决于桌面剪贴板管理器。

X11 桥接按需延迟打开指向窗口显示服务的独立连接，使用单请求槽与单完成槽，工作线程不借用窗口。关闭 `Surface` 会取消已连接套接字等待，而不在 UI 线程 join 工作线程；地址解析、初始建连与认证文件读取属于该取消边界之外的系统调用。选区跟踪仅在读取生命周期内存在，不安装常驻监听或逐帧轮询。

在 Linux Wayland 上，SDL 软件、SDL-GPU 与 WGPU 使用窗口原生的 display 与 seat。单条目支持多 MIME 表示。输入订阅随窗口启动，操作要求窗口具备键盘焦点与真实输入序列号（serial）。读取绑定到单个 selection offer，焦点或选区变化即失败。源传输保留已捕获快照，通过宿主事件循环推进有界非阻塞管道进度，不另启显示读取线程，也无需 data-control 权限。

Wayland 写入在服务端同步后即确认完成（除非源被取消或操作失败），该回执确认的是协议处理而非未来消费方的读取。私有队列与订阅先于原生窗口退役；窗口挂起保留失败回执并丢弃过期输入。真实合成器与跨应用互操作仍需原生环境验证，私有协议测试不能替代该验证。

### 移动端与嵌入式目标 {#mobile-and-embedded-targets}

在 iOS 14 及以上版本中，移动端 WGPU、软件上传与 SDL 表面共用 UIKit `UIPasteboard` 桥接：单次原生写入前先准备好全部条目与表示；读取一次性捕获所有条目，保留 UTF-8 文本、HTML、RTF、PNG、URI 条目与自定义二进制数据，原生 `UIImage` 会先应用显示朝向再转为 PNG。URI 传输每条目仅含一个 URI 且不打开文件。原生访问始终在主线程运行并受系统隐私权限约束；写入完成表示同步 UIKit 提交已返回，而非其他应用已读取。UIKit 在事件循环末尾才更新 `changeCount`，不能当作即时写入回执。

Android 端 WGPU、软件上传、SDL 与 SDL-GPU 共享同一异步桥接。每个 `Surface` 保留原始请求直至收到单次回执；宿主工作在基于 Application Context 按需启动的 Java 工作线程上执行。挂起时取消在途任务，既不 join 工作线程也不持有 `Activity` 引用。被取消的写入绝不能授权剪切删除源选区（尽管已启动的系统写入可能已经拷贝了快照）。JNI 传输仅在显式剪贴板操作时分配，空闲轮询不读取系统剪贴板。

Java 宿主桥接在单个 `ClipData` 中发布直接文本/HTML 与带类型的快照流。读取保持一份 `ClipData` 快照，并逐条枚举每个条目的真实 URI 表示（而非误用整个 clip 的 MIME 并集）；内容传输 URI 不会被当作源数据导入。取消依托 Android `CancellationSignal`，流读取使用共享传输截止时间轮询，但提供方发现与系统 IPC 仍受平台延迟制约。

`platform/android` 宿主库提供非导出（non-exported）且启用 URI 临时授权的剪贴板提供方，其私有快照文件可在进程重建后保留每个条目的 MIME 表示。替换操作退役旧文件而不影响已打开的流；发布失败或中断会保留准备好的数据直到成功替换。该提供方不暴露应用目录也不允许外部写入。Android 应用包必须引入对应 Mirui 依赖中的该宿主库；缺少宿主类会直接返回 `Unsupported` 而非退化为纯文本。

在其他平台上，SDL 软件与 GPU 表面通过 SDL 剪贴板读写纯文本：写入仅接受恰好一个 `text/plain` 表示，遇到其他条目或表示时显式拒绝而不静默丢弃（同时拒绝内嵌 NUL 字节）。除 macOS、iOS、Android、Windows 与 Linux X11/Wayland 之外的 WGPU 表面及其他无剪贴板桥接的表面统一返回 `Unsupported`。

在终端后端上，`CrosstermSurface` 通过 OSC 52（`ESC ] 52 ; c ; <base64> BEL`）写入单条目 `text/plain` 快照，并在检测到 `$TMUX` 时自动包裹 DCS 透传（`ESC P tmux; ... ESC \`）。由于多数终端模拟器出于安全原因默认禁用 OSC 52 读取，`CrosstermSurface` 同时在进程内缓存已写入的纯文本，使 `read_clipboard` 在不等待终端应答的前提下完成应用内复制/粘贴闭环（首次应用内复制前返回 `ClipboardError::Unsupported`，外部粘贴仍通过终端 Bracketed Paste 以 `TextCommitted` 送达）。`MemoryTuiSurface` 在内存中提供完全一致的同步单条目 `text/plain` 协议，并通过 `clipboard_text()` 与 `set_clipboard_text(...)` 支持确定性无头测试。

自定义 `Surface` 实现 `write_clipboard(ClipboardWrite)` 与 `read_clipboard(ClipboardRead)`。写请求拥有不可变数据，读完成接管 `Result<ClipboardData, ClipboardError>`。同步实现返回 `ClipboardDispatch::Complete(request.complete(result))`；异步实现保留请求、返回 `Pending`，完成后向输入队列推入 `InputEvent::Clipboard(request.complete(result))`。每个挂起请求（包括失败）都必须恰好产生一次完成回执。`App` 串行化平台读写，并在挂起状态下仍接收完成回执。

自定义 `Surface` 通过 `InputEvent::ClipboardInput` 投递原生菜单动作：无载荷动作使用 `ClipboardInput::copy()`、`cut()`、`select_all()` 或 `paste_requested()`，均作用于聚焦组件；`paste_requested()` 在进入 `Surface` 读取协议前先捕获编辑上下文，随后改变焦点不会重定向结果。`select_all()` 调用组件选区能力，不访问剪贴板存储也不发出 `ClipboardFinished`。这些输入不合成键盘事件，也不安装菜单。

对于直接携带完整粘贴载荷的平台，`ClipboardInput::paste(data)` 接收 `Result<ClipboardData, ClipboardError>` 并在原生事件过期前接管快照，无需二次读取宿主即按相同校验与 `ClipboardFinished` 通知导入。该路径同步执行且不等待无关平台传输；改变选区仍可令更早的挂起剪切或粘贴失效。

## 原生契约测试 {#native-contract-checks}

将 Android 宿主库作为 Gradle 应用依赖接入，即可把其清单与混淆规则合并进 APK（应用工程负责提供 Android Gradle 插件，宿主库的独立配置仅用于单独构建）。源码级插桩测试依赖 AndroidX，在宿主工程中运行时请设置 `android.useAndroidX=true`。

在 JDK 17、Android SDK 35 与 Gradle 8.11.1 环境下运行存储契约测试与 Lint：

```bash
gradle -p platform/android testDebugUnitTest lintDebug assembleDebug
```

存储契约测试使用真实临时文件验证快照替换、跨进程重开、二进制长度与路径拒绝，但不验证 Android URI 授权、系统剪贴板或跨应用交互。

`gradle -p platform/android connectedDebugAndroidTest` 在已连接的 Android 设备上运行解析器与会话生命周期契约测试，仅使用测试应用自有提供方与隔离故障注入，不读写系统剪贴板；跨应用授权与剪贴板发布需另行原生验证。

Wayland 桥接单元测试通过真实的 `App` 剪切/粘贴请求投递协议结果，验证选区守卫、单操作准入、关窗失败与恰好一次回执；WGPU 挂起测试验证排队结果在原生窗口退役后仍存活。这些测试不依赖也不替代真实合成器。

Wayland 会话检查还覆盖宿主驱动队列分发、写入同步与取消、读取中途选区替换、独立 seat 所有权、过期回调以及保连清理。传输共享轮转字节与系统调用预算；协议同步仅确认请求已被处理，不保证后续消费者读取或剪贴板管理器持久化。

`wayland_clipboard_transfer` 使用私有管道验证二进制 EOF、共享快照所有权、有界非阻塞推进、绝对超时与描述符清理，不访问系统剪贴板，也不覆盖合成器、seat 授权或 `Surface` 事件循环。

`wayland_clipboard_source` 通过私有 Unix 套接字运行 Wayland 客户端与服务端绑定，验证 MIME 宣告、描述符传递、源替换与取消、有界并发传输、多格式完整读取与源清理。已接受传输在选区替换后仍保留原快照；读取绑定单个 offer，拒绝失效 offer、非法文本与超时传输且不交付残缺数据。输入订阅将序列号限定在聚焦目标并在能力移除时退役；失焦立即取消挂起读取（即使同一批次重新获焦），而同客户端内切换表面未产生新 offer 时新读取可复用保留选区。销毁订阅不影响宿主表面。该套件使用构造协议事件，不验证合成器授权策略或 `Surface` 事件循环。

`x11_clipboard_source` 与 `x11_clipboard_transfer` 通过内存 X11 协议夹具验证选区所有权、多格式读取、快照替换、分块边界与请求窗口清理（含 `x11rb` 编解码与增量分块传输）。完成、拒绝与超时会退役读窗口而不丢弃活跃复制源，过期窗口事件不会完成另一读取；不连接真实 X 服务器或 `Surface` 输入循环。

可选的原生 X11 契约测试会自行拉起禁用 TCP 的隔离 `Xvfb` 服务并在结束或失败时关闭，不使用桌面 `DISPLAY` 或系统剪贴板。确保 `Xvfb` 在 `PATH` 中后运行：

```bash
cargo test --test x11_clipboard_source --no-default-features --features std native_contracts -- --ignored
```

该测试通过独立连接验证连续增量传输、空载荷与尾零二进制数据、快照替换、所有权变更与读窗口退役；`Xvfb` 不可用或套接字目录异常会显式失败，常规测试默认忽略。不验证 SDL/WGPU 窗口集成或其他应用的格式处理。

生产 X11 工作线程同样提供隔离服务端契约测试，覆盖连接建立、后台传输、`App` 剪切/粘贴回执与关闭清理，确认剪切等待写入回执且源关闭后后续粘贴失败不改写目标。在 macOS 或 Linux 上运行：

```bash
cargo test --lib --no-default-features --features sdl native_worker_preserves_app_receipts_and_releases_server_resources -- --ignored
```

该测试不创建 SDL 窗口，也不访问桌面剪贴板。

`x11_clipboard_stream` 通过私有 Unix 套接字对验证 `x11rb` 握手期取消、回复等待、写背压、绝对 I/O 超时、连接隔离与描述符传递，不连接真实 X 服务器或桌面剪贴板。

X11 工作线程单元测试通过私有 Unix 套接字把生产工作线程连到协议夹具，覆盖 `App` 剪切/粘贴请求与完成通知、二进制载荷所有权、重复复制时间戳、初始化失败、单操作准入与建连期间关闭；不能替代真实 X 服务器或窗口实测。

macOS 格式检查运行在进程主线程并使用隔离的具名粘贴板（named pasteboard），不触碰公共剪贴板，需在桌面会话中显式触发，常规测试自动跳过。

在 macOS 上，`cargo test --test native_clipboard --no-default-features --features wgpu -- --menu-window` 打开临时 WGPU 窗口验证 AppKit 菜单目标查找、事件循环投递与响应链卸载（不读写系统剪贴板）；这是程序化原生窗口检查，而非手工菜单栏交互测试。

同一目标配合 `--features sdl-gpu -- --menu-sdl` 或 `--menu-sdl-gpu` 验证 SDL 软件/GPU 窗口（含活跃原生文本输入与连续窗口生命周期），要求桌面会话允许测试窗口成为焦点窗口。`--menu-sdl-responder` 与 `--menu-sdl-gpu-responder` 则在不抢焦点的前提下验证响应链投递、窗口级事件路由与卸载（不验证系统菜单查找或活跃文本输入路由）。

同一 `native_clipboard` 测试目标也支持 iOS：面向已安装的 iOS Simulator 构建并在模拟器中加 `--ignored` 运行，校验条目分组、原生桥接、UTF-16、全部 `UIImage` 朝向、非法写入保护与隔离具名粘贴板，不访问公共剪贴板，也不覆盖跨应用隐私弹窗、原生菜单或真机环境：

```bash
cargo test --test native_clipboard --features sdl -- --ignored
```

在 Windows 上，上述命令在不打开系统剪贴板的前提下校验 WIC 图像转换与文件 URI 映射。真实系统剪贴板交换测试需额外传入显式标志；以下命令**会直接覆盖当前 Windows 系统剪贴板内容**并留下测试文本（不会自动恢复原有内容），仅应在一次性桌面会话中运行：

```bash
cargo test --test native_clipboard --features wgpu -- --ignored --replace-system-clipboard
```
