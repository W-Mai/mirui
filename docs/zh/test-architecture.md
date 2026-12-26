# 自动化测试架构与编写规范 {#test-architecture}

本指南面向 Mirui 仓库贡献者与自动化代理，完整说明整个工作区（workspace）自动化测试的分层结构、目录放置规则、共享支撑层、并发隔离约束以及 `cargo xtask` 静态门禁。

如果你正在为自己的**应用项目**编写无头 UI 回归与仿真测试，请先阅读[无头测试与输入仿真](./testing.md)；关于 GitHub Actions 运行器矩阵，请参见[CI 检查与门禁](./ci.md)。

## 四层测试金字塔 {#test-pyramid}

Mirui 将全工作区的自动化测试严格划分为四层，每层拥有唯一确定的目录位置、编译产物与可见性边界：

| 层级 | 目录位置 | 编译与挂载方式 | 可见性 | 适用场景 |
| --- | --- | --- | --- | --- |
| **L1 白盒单元测试** | `<crate>/tests/unit/<镜像模块路径>.rs` | `src/` 对应模块末尾仅留 2 行 `#[cfg(test)] #[path = "..."] mod tests;` | 可访问模块私有项，编入 `--lib` / `--bin` 单一二进制 | 内部不变量、私有算法、布局/光栅/调度/字节码内部行为 |
| **L2 黑盒集成测试** | `<crate>/tests/<crate>_<group>/main.rs` + 子模块 | Cargo 自动发现目录入口（同域子模块共享一个测试二进制） | 仅公开 API（严禁 `#[path]` 或 `include!` 穿透 `src/`） | 跨模块端到端行为、公开 API 契约、渲染与零分配回归 |
| **L3 编译期契约测试** | `<crate>/tests/<crate>_contracts/main.rs` | 单 crate 仅 1 个 `trybuild::TestCases::new()`，登记在 `[package.metadata.ci].contract-tests` | 公开 API + 宏诊断 `.stderr` 快照 | `compile_fail` / `pass` 类型约束、可见性边界与宏报错快照 |
| **L4 隔离与矩阵测试** | 显式声明的独立二进制 | `Cargo.toml` 中通过 `[[test]]` 与 `required-features`（必要时 `harness = false`）声明 | 独立操作系统进程 | 改写进程环境变量、OS 主线程、一次性全局 logger 或主题/视口全矩阵 |

**放置决策顺序**：
1. 只需公开 API 即可验证 → 放进对应域的 **L2** 子模块（`<crate>/tests/<crate>_<group>/<topic>.rs`）；
2. 必须访问私有类型/函数/内部状态 → 放进 **L1**（`<crate>/tests/unit/<镜像路径>.rs`）；
3. 验证编译失败报错或外部可见性 → 放进 **L3**（`<crate>_contracts`）；
4. 必须独占进程级不可逆状态（如环境变量、主线程、全局 logger）→ 放进 **L4** 白名单独立二进制。

---

## 源码洁净与单元测试外置 {#unit-tests}

为了保持生产源码短小易读、避免测试代码淹没实现细节，Mirui 对全工作区 `src/` 目录执行**零测试代码铁律**：

1. **`src/` 零纯测试文件**：禁止在任何 crate 的 `src/` 目录下存放 `tests.rs`、`*_tests.rs`、`*_test.rs`、`**/tests/**/*.rs` 或 `test_support.rs`。
2. **`src/` 零内联 `#[cfg(test)] mod ... { ... }` 代码块**：禁止在源码文件末尾直接写内联测试模块或独立 `#[test]` 函数。
3. **两行镜像挂载**：所有白盒单元测试统一外置到 `<crate>/tests/unit/`，源码文件末尾仅保留指向镜像文件的 `#[path]` 声明：

```rust,ignore
// src/ui/dirty.rs 末尾
#[cfg(test)]
#[path = "../../tests/unit/ui/dirty.rs"]
mod tests;
```

这种写法兼顾了两种优势：
- **零额外链接成本**：所有外置白盒测试依然编入 `--lib` 单一测试二进制，不产生新的集成测试可执行文件；
- **完整白盒访问权**：`tests/unit/ui/dirty.rs` 中的 `use super::*;` 与内联写法完全等价，可直接测试私有函数、内部字段与 `pub(crate)` 不变量，同时把源码目录保持 100% 纯净。

### 镜像路径约定 {#mirror-path-convention}

- 普通模块 `src/a/b.rs` → 对应 `tests/unit/a/b.rs`（相对路径按目录层级回退 `../`）；
- 目录模块 `src/a/b/mod.rs` → 对应 `tests/unit/a/b/mod.rs` 或拆分为 `tests/unit/a/b/<topic>.rs`；
- 单个白盒测试文件若演进超过 ~1,500 行，应按职责拆成子目录模块（例如 `tests/unit/ui/view/mod.rs` + 若干主题子文件），避免单文件膨胀；
- 白盒测试共享夹具统一放在 `<crate>/tests/unit/support.rs`（仅在 `#[cfg(test)]` 下挂载于 `lib.rs`）。

---

## 集成测试按域聚合 {#integration-groups}

Cargo 会把 `tests/` 根目录下的每一个 `.rs` 文件编译链接为一个独立的集成测试可执行文件。当单个 crate 散落上百个 `.rs` 文件时，每次构建都会重复链接上百份体积数十 MiB 的二进制，拖慢本地增量测试并迅速占满磁盘。

Mirui 采用 Cargo 原生支持的目录入口分组模式（`tests/<crate>_<group>/main.rs`）：
- Cargo 只把 `tests/<dir>/main.rs` 识别为集成测试二进制入口；
- 目录内其余 `.rs` 文件全部作为普通模块由 `main.rs` 通过 `mod ...;` 组织，共享同一份链接产物与全局分配器；
- 因为 `cargo xtask ci` 要求全工作区集成测试二进制名全局唯一，所有分组目录统一采用 `<crate>_<group>` 前缀命名。

### 如何新增一条集成测试 {#adding-an-integration-test}

**不要**在 `tests/` 根目录直接新建散装 `.rs` 文件。请按以下两步操作：

1. 在所属 crate 对应业务域的分组目录（例如 `tests/mirui_events_widgets/`）下创建或编辑主题子模块 `my_feature.rs`；
2. 在该分组的 `main.rs` 中注册 `mod my_feature;`。

```rust,ignore
// tests/mirui_events_widgets/main.rs
mirui_test_support::install_tracking_allocator!();

mod focus;
mod gestures;
mod my_feature;
```

- 集成测试严格遵守黑盒边界：禁止在 `tests/`（非 `tests/unit/`）中使用 `#[path = "../src/..."]` 或 `include!("../src/...")` 穿透 crate 私有源码。需要访问私有实现的测试一律归入 L1 `tests/unit/`。

### 工作区集成测试分组总览 {#workspace-groups}

| Crate | 分组二进制（`tests/<name>/main.rs`） | 隔离单例 / 契约二进制 |
| --- | --- | --- |
| `mirui` | `mirui_app_ecs`、`mirui_observability`、`mirui_compose_ui`、`mirui_events_widgets`、`mirui_model_persist`、`mirui_render_text`、`mirui_resources_gallery` | `mirui_contracts`（trybuild）、`sdl_poll_event`（SDL 环境变量）、`native_clipboard`（`harness = false`）、`log_bridge`（一次性全局 logger） |
| `mircc` | `mircc_typed`、`mircc_e2e`、`mircc_conformance`、`mircc_cli`、`mircc_logging` | — |
| `mirvm` | `mirvm_runtime`、`mirvm_models` | — |
| `mirx` | `mirx_integration` | `mirx_contracts`（trybuild） |
| `mirui-macros` | — | `mirui_macros_contracts`（trybuild）、`model_cross_crate` |
| `mirui-sprite-stack` | `sprite_stack_core`、`sprite_stack_widget` | — |
| `mirui-live` | `live_device`、`live_host` | — |
| `mirui-bench` | `mirui_bench_suite` | — |
| `gallery` / 其他小 crate | `mirui_continuum`、`mirui_schema`、`miril` 等单入口 | `gallery_theme_viewport_matrix`（`snapshot` / `web-canvas` 矩阵） |

---

## 编译期契约测试与特性门控 {#contracts-and-features}

### 单 crate 单 `trybuild` 入口 {#single-trybuild-per-crate}

每次调用 `trybuild::TestCases::new()` 都会在内部拉起一次嵌套 `cargo` 编译。若同一 crate 拆出多个契约二进制或多次构造 `TestCases`，CI 编译耗时会成倍放大。因此：

1. 每个需要编译期契约校验的 crate 最多只允许 **1 个** `<crate>_contracts` 二进制与 **1 次** `trybuild::TestCases::new()` 调用；
2. 必须在对应 `Cargo.toml` 的 `[package.metadata.ci].contract-tests` 中显式登记该二进制，使其自动进入锁定工具链的 `contracts-*` 分组，不混入普通运行时测试；
3. 禁止重叠 glob 匹配同一批 fixture，也禁止跨 crate 重复校验同一条宏诊断。

```toml
# Cargo.toml
[package.metadata.ci]
contract-tests = ["mirui_contracts"]
```

### 使用 `required-features` 替代裸 `#![cfg(feature = ...)]` {#required-features}

不要在集成测试文件顶部写裸 `#![cfg(feature = "...")]` 来规避编译错误——那样会导致 Cargo 仍将文件编译成一个返回 `0 passed` 的空壳二进制，掩盖 CI 漏测。

当集成测试依赖特定 Cargo feature 时，一律在 `Cargo.toml` 中通过 `[[test]]` 显式声明 `required-features`：

```toml
[[test]]
name = "log_bridge"
path = "tests/log_bridge.rs"
required-features = ["log-bridge"]
```

仅纯平台条件（如 `target_os = "linux"` / `unix` / `windows`）允许使用文件级 `#![cfg(...)]`。

---

## 共享测试支撑与并发隔离 {#shared-support-and-isolation}

### 分层支撑层（无循环依赖 DAG） {#test-support-layers}

为了消除全仓跨 crate 与 crate 内的样板复制，测试支撑严格按依赖层级拆分，保持无环 DAG 且零发布污染（`publish = false`、仅通过无 `version` 的 path dev-dependency 引入）：

- **工作区公共底座 `mirui-test-support`（`test-support/`）**：
  - `alloc_track`：全仓唯一的线程局部（TLS）`TrackingAllocator` 与 `install_tracking_allocator!()` 宏，支持分配次数、申请/释放字节统计、OOM 故障注入、`Drop` panic 恢复守卫与 teardown 安全读取（`try_with`）。**禁止在任何测试中手抄 `unsafe impl GlobalAlloc`**。
  - `temp`：RAII `TempDir`（基于进程 ID + 原子序号生成唯一目录，并在 `Drop` 时自动清理，禁止向 `/tmp` 写固定文件名或在仓库内残留临时目录）。
  - `png`：`assert_valid_png` 与最小 PNG 构造工具。
  - `sync_cells`：兼容 `sync` feature 的 `Rc`/`Cell`/`RefCell` 抽象垫片。
  - 可选 feature `mirx-fixtures`：提供统一的 MIRX 容器/图像/矢量/字体/动图测试夹具（仅由 `mirx` 上层 crate 按需启用，`mirx` 自身不启用，严格无依赖环）。
- **各 crate 专属 `support/`**：
  - `mirui`：`tests/unit/support.rs`（`RecordingRenderer`、`StubRenderer`、`QueuedSurface`、`SwCanvasFixture`、`WgpuTestContext`）与 `tests/support/`（`SharedStore` 等黑盒夹具）；时间推进优先使用 `App::advance_ms` / `MonoClock::manual`，不再手搓零散 `AtomicU64` 时钟。
  - `mircc`：`mircc/tests/support/`（`Dual`、`dual_module!`、`typed_module!`、`pack_mirx`、`load_mrvm_mod`、`MirccCli`）。
  - `mirvm`：`mirvm/tests/support/`（`VmHarness`、`mirui_spawn_fn`、模型方法 thunk 构造器）。
  - `extensions/live` 与 `extensions/sprite-stack`：各自的 `tests/support/` 复用 `MockLiveLink` 与 `SpriteStackFixture`。

### 并发与进程级全局状态隔离 {#concurrency-and-global-state}

当多个测试模块聚合到同一个二进制内并发执行时，必须遵守以下状态隔离规则：

1. **全局分配追踪器**：同一集成二进制仅在 `main.rs` 顶部安装一次 `mirui_test_support::install_tracking_allocator!()`；由于计数完全基于 `thread_local!`，并发线程互不干扰。
2. **`perf::Capture` 单例**：涉及全局追踪采集的测试（如 `frame_trace`、`perf_report_builder`）共享分组 `main.rs` 导出的唯一 `CAPTURE_LOCK: Mutex<()>`。
3. **全局日志注册表**：仅断言日志输出的测试应使用作用域订阅 `subscribe()`；凡调用 `clear_sinks()` 或 `set_max_level()` 修改全局状态的测试，必须获取对应分组的 `LOG_LOCK`。
4. **不可逆进程级状态**：修改进程环境变量（`SDL_VIDEODRIVER`）、要求 OS 主线程（`native_clipboard`）或注册一次性 `log::set_logger`（`log_bridge`）的测试，必须留在 L4 白名单独立二进制中。
5. **`no_std` 单元测试**：关闭 `std` 时响应式运行时退化为进程全局临界区状态，执行 `--no-default-features` 单元测试时应显式附加 `-- --test-threads=1`。

---

## 常用运行命令与发布前门禁 {#commands-and-gate}

日常开发请优先运行与当前改动相关的定向命令，避免频繁触发全工作区编译：

```sh
# 1. 运行测试布局静态门禁（<100ms，零编译开销）
cargo xtask ci test-layout

# 2. 运行单个模块的白盒单元测试（L1）
cargo test --lib --features std ui::dirty::

# 3. 运行单个集成测试分组或其中某个子模块（L2）
cargo test --features std --test mirui_events_widgets
cargo test --features std --test mirui_events_widgets gestures::

# 4. 运行单个 crate 的编译期契约测试（L3）
cargo test --features std --test mirui_contracts
cargo test -p mirui-macros --test mirui_macros_contracts

# 5. 运行 GPU 后端白盒测试与 Gallery 主题/视口矩阵（L1 / L4）
cargo test --lib --features sdl-gpu,wgpu render::
cargo test -p gallery --no-default-features --features snapshot --test gallery_theme_viewport_matrix

# 6. 验证 no_std 单测与裸机交叉编译
cargo test --lib --no-default-features -- --test-threads=1
cargo build --lib --no-default-features --features quad-aa --target riscv32imc-unknown-none-elf
```

### `xtask test-layout` 自动拦截规则 {#enforced-rules}

`cargo xtask ci test-layout` 同时接入 **GitHub Actions CI**（`format` 分组）与 **`cargo xtask release` 发布前本地拦截**（在推送与发版前强制校验）。任何违反以下 7 条规则的改动都会直接阻断合入与发版：

| 规则 | 自动拦截内容 | 允许范围 |
| --- | --- | --- |
| **`src/` 零测试文件** | 任意 crate 的 `src/` 下出现 `tests.rs`、`*_tests.rs`、`*_test.rs`、`**/tests/**/*.rs` 或 `test_support.rs` | 无例外 |
| **`src/` 零内联测试块** | `src/**/*.rs` 出现 `#[cfg(test)]` 修饰的内联 `mod ... { ... }` 或独立 `#[test]` 函数 | 仅允许 `#[path = ".../tests/unit/..."] mod ...;` 外置挂载 |
| **禁止散装集成二进制** | `tests/` 下出现未登记白名单且不遵循 `tests/<group>/main.rs` 结构的独立集成测试目标 | 仅限显式登记的 L3 契约与 L4 隔离单例/单入口小 crate |
| **单 crate 单 `trybuild`** | 同一 crate 内 `trybuild::TestCases::new()` 调用超过 1 次，或未登记进 `[package.metadata.ci].contract-tests` | 无例外 |
| **禁止穿透 `src/` 私有代码** | `tests/`（非 `tests/unit/`）中出现 `#[path = "...src/..."]` 或 `include!("...src/...")` | 无例外 |
| **唯一 `GlobalAlloc`** | 工作区除 `test-support/src/alloc_track.rs` 外出现 `impl GlobalAlloc` | 无例外 |
| **禁止裸特性门控** | 集成测试入口顶层出现 `#![cfg(...feature...)]` 却未在 `Cargo.toml` 对应 `[[test]]` 声明 `required-features` | 仅限纯平台 `target_os` / `unix` / `windows` 条件 |
