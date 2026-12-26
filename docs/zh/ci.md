# CI 检查与门禁 {#ci-checks}

`cargo xtask ci` 统一驱动全仓库的质量门禁流水线——涵盖代码格式校验、`cha` 架构静态分析、双配置运行时测试（`std` + `linux-fb`）、`trybuild` 编译期诊断契约以及裸机/WebAssembly 交叉目标检查。

<ArchFlow kind="ci-matrix" />

## 在本地运行 CI 检查 {#running-ci-checks-locally}

使用 `cargo xtask ci --list` 列出所有已注册的检查项，或传入指定名称仅运行对应的门禁子集：

```sh
cargo xtask ci format
cargo xtask ci test-layout
cargo xtask ci cha-policy cha-analysis
cargo xtask ci tests-std
cargo xtask ci contracts-std
cargo xtask ci host-clippy examples
cargo xtask ci wasm-check riscv-check linux-fb-check tui-check
```

检查项名称在执行前会先行校验：未知或重复的名称会直接报错终止，绝不会静默回退到其他检查项。每项检查都会输出墙钟耗时（包含子进程执行与系统调度耗时）。

在本地开发环境中，若缺少交叉编译目标或非 Linux 宿主环境，相关检查可自动跳过；而在 GitHub Actions 中，任何缺失目标工具链或被跳过的检查都会直接判负。

在 Apple Silicon macOS + Homebrew 环境下，`.cargo/config.toml` 已为原生构建与文档测试（doctest）预置了 `/opt/homebrew/lib` 库搜索路径；若 SDL2 安装在自定义前缀下，运行 `cargo xtask ci tests-std` 时再额外传入 `RUSTDOCFLAGS="-L native=/path/to/lib"` 即可。

---

## 检查分组与运行器矩阵 {#check-groups-and-runner-matrix}

GitHub Actions 从 `.github/ci-matrix.json` 读取检查分组，并在独立运行器（runner）上并发执行 **10** 个分组。每个分组使用独立的 Rust 缓存键，并按需安装专属工具链组件（`rustfmt`、`clippy`、`xrune-fmt`、`cha` 以及 `wasm32` / `riscv32imc` 目标标准库）。

| 矩阵分组 | `cargo xtask ci` 检查项 | 核心职责与前置条件 |
| --- | --- | --- |
| **`format`** | `schema-check`, `test-layout`, `format` | 校验 `mirui-schema` 元数据同步、[自动化测试架构与规范](./test-architecture.md)的 7 条目录/布局静态门禁、全仓 `cargo fmt --check` 与含 `ui!` 块的 `xrune-fmt --check` |
| **`cha-policy`** | `cha-policy` | 校验 `cha` 健康度夹具（必须触发预期诊断错误）与仓库 API 边界策略 |
| **`cha-analysis`** | `cha-analysis` | 对工作区各 crate 执行静态架构规则检查（本地可用 `cargo xtask cha` 一并运行 `cha-policy` 与 `cha-analysis`） |
| **`release`** | `build`, `size` | Release 优化库构建与产物体积检查 |
| **`host`** | `host-clippy`, `examples` | 宿主零警告 Clippy 检查以及 Gallery 与示例编译 |
| **`runtime-std`** | `tests-std` | 在 `std` 配置下运行库/二进制单元测试、自动发现的运行时集成测试与文档测试 |
| **`contracts-std`** | `contracts-std` | 在锁定 `rustc` 工具链与 `std` 配置下运行 `[package.metadata.ci].contract-tests` 声明的 `trybuild` 编译失败 `.stderr` 快照与外部可见性契约 |
| **`runtime-linux-fb`** | `tests-linux-fb` | 在 Linux 帧缓冲（`linux-fb`）配置下运行工作区运行时测试与文档测试 |
| **`contracts-linux-fb`** | `contracts-linux-fb` | 在锁定 `rustc` 工具链与 `linux-fb` 配置下运行 `trybuild` 编译失败与可见性契约 |
| **`targets`** | `wasm-check`, `riscv-check`, `linux-fb-check`, `tui-check` | 校验 `wasm32-unknown-unknown`、裸机 `riscv32imc-unknown-none-elf`（`no_std + alloc`）、Linux `fbdev`/`evdev` 与 `tui`/`crossterm` 终端目标 |

### 集成测试自动发现与渲染器单测 {#test-discovery-and-renderer-unit-suites}

集成测试目标通过 Cargo 元数据自动归类（完整分层、目录放置与共享夹具规范参见[自动化测试架构与编写规范](./test-architecture.md)）：
- 各软件包在 `[package.metadata.ci].contract-tests` 中显式列出编译期契约测试目标；
- 其余所有集成测试目标自动进入运行时测试组——新增普通集成测试**无需修改任何 CI 列表配置**；
- 渲染器内部单元测试位于 `tests/unit/render/` 下，通过模块挂载保留对私有渲染类型的访问权限。可单独运行：

```sh
cargo test --lib --features sdl-gpu,wgpu render::
```

最终的 `ci` 汇总门禁要求矩阵准备阶段与所有检查分组全部成功完结；任何缺失、跳过、取消或失败的分项都会阻断合入。

---

## 形式化验证与性能基准 {#formal-verification-and-benchmarks}

除 `cargo xtask ci` 外，`xtask` 还内置形式化验证（工具链版本锁定于 `.github/verify-versions.env`）与跨平台 `mirui-bench` 基准命令（详见[性能调优](./tuning/index.md#benchmark-overview)）：

```sh
cargo xtask verify [all|verus|miri|kani]
cargo xtask bench <gen-assets|export-assets|import|patch-footprint|verify|quality-ab>
```

- **`verus`**：针对 `mirx` 与 `mirui` 纯数学内核的无界 SMT 证明（`mirx/proofs/verus/lib.rs`、`proofs/verus/lib.rs`）。
- **`miri`**：针对 `mirx` 与 `mirui` 的 ECS、布局、渲染与核心模块的动态未定义行为（UB）检测。
- **`kani`**：针对 `mirx` 与 `mirui` 关键状态机与算子的有界模型检测（含 `PixelTransport` / `TransportRing` 状态迁移与 `RGB565` 混合误差边界）。
- **`bench`**：生成基准资产、导出参考 PNG 与代码片段、导入真机 JSON 跑分、回填内存足迹、核验 FNV-64 逐比特帧缓冲哈希，以及执行标准画质与精锐实战 A/B 对照。

---

## 文档站点检查 {#documentation-checks}

在 `docs/` 目录下使用 `bun install --frozen-lockfile` 安装锁定依赖，构建编译级 Wasm 演练场，并执行静态站点构建、全站双语指南 1:1 锚点对齐测试与 Live-Link 协议单测（`docs/.vitepress/theme/live/*.test.mjs`）：

```sh
bun install --frozen-lockfile
bun run playground
bun run build
bun run test
cargo test -p mirui-first-app
```

GitHub Pages 工作流在独立运行器上分别构建 Gallery 展厅与双语文档手册。当 `mirui-first-app` 针对已发布的 crate 完成构建且 Pages 校验归档哈希与 Wasm 产物通过后，对应的版本快照即会出现在顶栏版本切换器中。
