# 帧耗时剖析与追踪 {#timing-diagnostics}

安装时钟插件与内置的帧率汇总报告插件即可开启帧耗时统计：

```rust
use mirui::app::plugins::{FpsSummaryPlugin, StdInstantClockPlugin};

app.add_plugin(StdInstantClockPlugin::default());
app.add_plugin(FpsSummaryPlugin::new(120).with_sink(|report| {
    for operation in report.operations.iter().filter(|op| op.count != 0) {
        println!("{:?}: wall {:?} ns, rate {:?}/s", operation.operation,
            operation.wall_nanos(), report.operation_rate_hz(operation.operation));
    }
}));
```

<div class="arch-diagram" role="img" aria-label="从 App 操作入口经由 FrameTimings 六阶段测量到 256 样本环形窗口与有界 Capture 追踪流的诊断流水线">
  <svg viewBox="0 0 940 184" xmlns="http://www.w3.org/2000/svg">
    <defs>
      <marker id="td-arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
        <path d="M0 0L8 4L0 8Z" fill="var(--site-blue-ink)" />
      </marker>
    </defs>
    <rect x="16" y="20" width="208" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="30" y="46" fill="var(--site-blue-ink)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">01 · OPERATION TICK</text>
    <text x="30" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">按需开启采样</text>
    <text x="30" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">Tick · Update · Draw</text>
    <text x="30" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">request_timings(true)</text>
    <text x="30" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">无订阅时完全跳过时钟读取</text>
    <path d="M224 92H244" stroke="var(--site-blue-ink)" stroke-width="1.5" marker-end="url(#td-arrow)" />
    <rect x="250" y="20" width="208" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="264" y="46" fill="var(--site-blue-ink)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">02 · FRAMETIMINGS (6 PHASES)</text>
    <text x="264" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">六阶段墙钟耗时测量</text>
    <text x="264" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">input · systems · layout</text>
    <text x="264" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">render · flush · seed</text>
    <text x="264" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">phase_wall_nanos() -> u64</text>
    <path d="M458 92H478" stroke="var(--site-blue-ink)" stroke-width="1.5" marker-end="url(#td-arrow)" />
    <rect x="484" y="20" width="208" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="498" y="46" fill="var(--site-blue-ink)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">03 · FRAMESTATS RING</text>
    <text x="498" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">256 样本环形统计</text>
    <text x="498" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">avg · min · max · P99</text>
    <text x="498" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">FpsSummaryPlugin</text>
    <text x="498" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">回调频率与接受提交率</text>
    <path d="M692 92H712" stroke="var(--site-blue-ink)" stroke-width="1.5" marker-end="url(#td-arrow)" />
    <rect x="718" y="20" width="206" height="144" rx="12" fill="var(--site-panel)" stroke="var(--site-rule-strong)" />
    <text x="732" y="46" fill="var(--logo-see)" font-family="var(--font-mono)" font-size="10.5" font-weight="600">04 · CAPTURE</text>
    <text x="732" y="70" fill="var(--site-ink)" font-family="var(--font-ui)" font-size="13.2" font-weight="620">有界追踪事件流</text>
    <text x="732" y="94" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">128 KiB / 8 KiB</text>
    <text x="732" y="114" fill="var(--site-muted)" font-family="var(--font-mono)" font-size="10.5">Chrome JSON</text>
    <text x="732" y="138" fill="var(--site-faint)" font-family="var(--font-ui)" font-size="10.5">满载时丢弃并记数，绝不扩容</text>
  </svg>
</div>

`FpsSummaryPlugin::new(120)` 每完结 120 次 `App` 操作输出一份汇总报告。`Tick` 涵盖输入、系统、绘制与平台维护；将更新与重绘分开投递的宿主会分别产出 `Update` 与 `Draw` 样本；直接调用 `render`、`render_dirty` 或 `snapshot` 则产出 `Draw` 样本（`Tick` 内部嵌套的绘制归入该次 `Tick`，不会重复生成样本）。

耗时采集遵循**按需启动（on-demand）**原则：安装报告插件或启动活动的 `Capture` 会自动开启采集；若未安装两者，需要读取 `FrameTimings` / `FrameStats` 资源的业务代码也可以手动开关：

```rust
app.request_timings(true);
// 通过资源 API 读取 FrameTimings / FrameStats。
app.request_timings(false);
```

当没有任何消费方请求耗时采集时，`App` 完全跳过时钟读取、记录与发布，零额外开销。

### 阶段耗时与 256 样本环形统计 {#phase-timings-and-ring-summaries}

| 阶段 / 统计项 | `FrameTimings` / `FrameStats` 访问器 | 测量范围说明 |
| --- | --- | --- |
| **`input`** | `timings.input()` | 排空 `Surface::poll_event()`、手势识别以及输入/业务通知回调执行 |
| **`systems`** | `timings.systems()` | 已注册的 `#[system]` 与 `#[timer]` 调度执行及延迟命令提交 |
| **`layout`** | `timings.layout()` | 响应式信号刷出、Flexbox/文本测量以及脏矩形收集（`dirty.layout`） |
| **`render`** | `timings.render()` | 场景遍历、离屏渲染目标生成与 `Renderer::submit` 绘制提交 |
| **`flush`** | `timings.flush()` | `Surface::begin_flush()`、`flush(PhysicalRect)`、`end_flush()` 与双缓冲镜像同步 |
| **`seed`** | `timings.seed()` | 播种上一帧视觉覆盖范围，供下一帧局部脏区差分使用 |
| **256 样本环形窗口** | `stats.summary(op, phases)` | 最近 256 次有效完结操作的均值（`avg`）、极值（`min/max`）、最近秩 `P99` 与抖动（`jitter`） |

每次操作的墙钟耗时（wall time）包含业务 `post_render` 钩子与平台维护，但不含后续的报告回调与宿主帧率等待。请注意：**墙钟耗时包含驱动阻塞与线程未被操作系统调度的时间，不能直接等同于 CPU 耗时**。

`FrameTimings` 分别记录六个核心阶段：`input`（输入处理）、`systems`（系统执行）、`layout`（布局与脏区收集）、`render`（渲染器绘制）、`flush`（表面刷新）与 `previous-coverage seeding`（上一帧覆盖范围播种）。各访问器返回 `Option<u64>`（`None` 表示该阶段未运行或无效，`Some(0)` 表示实测为 0 纳秒）。`phase_wall_nanos()` 对已测量的阶段求和。

`FrameStats::summary(operation, phases)` 从容量为 256 的环形窗口中筛选指定操作类型与阶段组合，返回样本数、均值、最小值、最大值、最近秩 P99 与抖动（jitter）。`operation_rate_hz` 统计半开时间区间内的操作回调频率，而 `accepted_submission_rate_hz()` 则统计实际产生并被 `App` 接受的绘制提交频率。

## 有界追踪流 (`PerfReportPlugin` 与 `Capture`) {#bounded-traces}

`PerfReportPlugin` 持有追踪事件流并在每次操作完结后排空已注册的生产者。`with_trace_budget(bytes)` 在安装前设定每个生产者的诊断内存预算（`std` 默认 `128 KiB`，`no_std` 默认 `8 KiB`）。当缓冲区写满时，记录器会直接丢弃新记录并递增丢包计数器，**绝不会在运行时动态扩容缓冲区**。

也可以直接使用 `Capture` 手动捕获并消费追踪流：

```rust
use mirui::core::perf::{self, Capture, DEFAULT_TRACE_BUDGET};

let mut capture = Capture::new(DEFAULT_TRACE_BUDGET)?;
{
    let _span = perf::enter("assets.decode");
    decode_assets();
}
capture.drain_events(|batch, events| {
    // 在回调返回前借用事件批次；空批次同样携带轨道状态。
    consume(batch, events);
});
capture.stop();
capture.drain_events(|batch, events| consume(batch, events));
```

同一时刻全进程只能有一个活动的 `Capture`（重复创建返回 `CaptureError::InUse`）。主捕获线程在构造时自动注册；其他工作线程在打点前需调用一次 `perf::register_thread()`。`Capture::drain` 会聚合包含性墙钟总计（inclusive wall totals）并可输出按行分隔的 Chrome Trace JSON 记录；`Capture::drain_events` 则直接借用原始事件切片而不执行 JSON 编码。

启用 `perf` 特性后，`lifecycle.prepare` 会进一步细分为 `reactive.flush`（内含回收、回调批处理与脏标记）、挂载维护与视图协调，帮助区分轮询边界处的耗时究竟来自业务回调还是输入法/后端同步。

## 操作、提交与显示反馈关联 {#operations-submissions-and-feedback}

同一个有界事件流中除了普通耗时区间（span）外，还包含操作上下文、提交尝试（`perf::submission`）、等待关联（`perf::wait`）、`app.accepted` 确认以及原生硬件反馈（`perf::feedback` / `perf::display_presented`）：

```rust
let attempt = perf::submission("driver.submit");
let token = attempt.id();
match driver.submit() {
    Ok(request) => {
        pending.attach_trace(request, token);
        attempt.finish(perf::SubmissionOutcome::Issued);
    }
    Err(error) => {
        attempt.finish(perf::SubmissionOutcome::Failed);
        return Err(error);
    }
}

// 在后续帧操作中，将等待耗时关联回上面那次具体的提交 token：
let _wait = perf::wait("driver.wait_previous", pending.trace_id());
driver.wait_previous()?;
```

通过 `waits_on` 令牌关联，诊断工具可以明确分辨出当前帧里的长耗时等待究竟是在等哪一帧的 GPU 提交或翻页事件。

## 渲染后端证据探针 (`Backend evidence`) {#backend-evidence}

启用 `perf` 特性后，渲染后端会向有界追踪流写入精细的决策、传输与呈现证据：

- **`output.target`**：记录每次离屏输出决策（`Unchanged` 复用已完成像素、`Reused` 复用可写存储、`Allocated` 新建存储、`NotOffered` 表示渲染器未给出原生方案、`CpuConsumerPreferred` 因存在待读的 CPU 消费者而主动选择 CPU 生产，或 `Budget` / `ArithmeticOverflow` / `WorkspaceUnavailable` / `WorkspaceAllocation` / `AllocationFailed` / `Busy` / `HistoryFrozen` / `WorkingSetProtected` / `BackendError` 等拒绝与失败原因）。记录同时附带物理尺寸、有效缩放、历史策略、`available_bytes` 剩余准入预算以及将 64 位 `(entity_id, generation)` 无损打包为十进制字符串的 `resource` 字段（未知值与算术溢出导出为 `null`；原生拒绝后可能紧接着一次成功的 CPU 分配，统计时需将最终选中路径与拒绝尝试区分开）。
- **`sdl.target.workspace`**：独立于输出池汇报 SDL 目标回退工作区拒绝原因（缺失工作区或所需/可用字节数），可按 operation 与物理尺寸辅助解释 `output.target` 的 `NotOffered` 结果。
- **离屏与传输区间及字节记录**：`draw.offscreen.software` 与 `draw.offscreen.native` 按选中的渲染器拆分生产 span；`sdl.texture.create` 与 `sdl.texture.upload` 测量图像上传存储创建与共享上传调用；`sdl.target.readback` 测量原生回读；目标编辑拆分为 `sdl.target.edit`、`sdl.target.edit.body` 回调与 `sdl.target.writeback` 回写。配套的 `sdl.texture.upload.bytes`、`sdl.target.readback.bytes` 与 `sdl.target.writeback.bytes` 记录单次同步原生调用尝试传输的逻辑像素载荷字节数（`Issued` / `Failed` 仅代表同步调用返回状态，不代表 GPU 执行或屏幕显示完成；字形图集与渐变纹理不计入这些字节总数）。所有区间均为调用线程的包含式墙钟时间，重叠 span 不可直接相加。
- **呈现提交与硬件反馈**：SDL 软件/GPU 在原生 `present` 处记录提交尝试（SDL GPU 额外单独记录显式 queue flush）；WGPU 记录队列提交、呈现调用、surface 获取与同步回读设备轮询（均不引入额外等待或回调）。Linux DRM 将追踪令牌挂载在待决的 page flip 上，待收到内核 CRTC 翻页完成事件时记录硬件时钟域（`drm.monotonic` 或 `drm.realtime`）、32 位原生刷新序号以及单独采样的回调时刻。Web Canvas 确认与嵌入式帧缓冲刷屏只保留既有 App 接收与墙钟 span，不提供硬件 scanout 时序反馈；第三方后端保持现有 `Surface` 契约，可按需复用上述 recorder 接口。

所有内置决策探针在未启用 `perf` 时都会在编译期完全移除。

## 线程 CPU 耗时采样 {#thread-cpu-time}

调用 `FpsSummaryPlugin::with_thread_cpu_time(true)` 可在操作边界采集线程 CPU 时间（无需开启详细追踪）；`PerfReportPlugin::with_thread_cpu_time(true)` 还会同时为追踪到的提交与等待作用域采样；直接捕获模式则使用 `capture.set_thread_cpu_time(true)`。普通绘制 span 不读取线程 CPU 时钟，CPU 采样默认关闭。

Linux、Android、macOS 与 iOS 使用 `CLOCK_THREAD_CPUTIME_ID`，Windows 汇总 `GetThreadTimes` 返回的当前线程内核态与用户态时间；读取失败、时钟回拨或不支持的平台（如 Web 与裸机目标）不返回样本，不会用墙钟时间或周期计数替代。原生线程 ID 会独立于逻辑 track ID 导出，仅在当前进程与捕获生命周期内有效。

`TimingSample::instrumented` 与汇总里的 `instrumented_operations` 标识启用了详细追踪的操作。汇总上的 `thread_cpu_nanos()` 要求该组操作具备完整 CPU 样本覆盖；存在部分缺失时，可通过 `partial_thread_cpu_nanos()` 与 `cpu_samples()` 显式读取。墙钟时间减去线程 CPU 时间只是两项测量值之差，本身不能直接等同于 GPU 执行或某一特定等待原因。

## 诊断观察者自身开销 (`Observer cost`) {#observer-cost}

为了防止性能分析工具自身的开销掩盖真实问题，追踪流会通过 `probe.aggregate`、`probe.encode` 与 `probe.sink` 记录单次排空中互不重叠测量区间的累计墙钟时间（带 `intervals: disjoint-total` 标记，并非连续执行切片或 CPU 采样；`probe.encode` 不含 sink 调用，其余排空墙钟时间计入 `probe.drain`），并由 `probe.report` 单独测量汇总回调耗时。

观察者记录由后续排空交付；仅导出观察者记录本身不会再次触发新一轮观察者报告。停止并最终排空会导出已知尾部，但最后一次 sink 调用本身无法被后续观察覆盖（元数据会显式标注该未覆盖尾部）。业务操作内部的记录追加、时钟读取与探针分支仍包含在插桩测量结果中，需要通过开关对照运行来量化。
