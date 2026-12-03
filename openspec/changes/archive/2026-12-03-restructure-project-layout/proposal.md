# Proposal

## Why

仓库功能已基本收口（`complete-example-desktop-ux`、`prepare-public-sdk-and-release` 任务全部勾选），但目录与文件组织落后于代码规模，增加维护与审计成本。以下问题均为 2026-12-03 对当前字节实测所得：

- **OpenSpec 自身重复初始化**：`openspec/openspec/{config.yaml,specs/.gitkeep,changes/archive/.gitkeep}` 是一套空的二次脚手架，`config.yaml` 与 `openspec/config.yaml` 内容完全相同；`openspec/.agents/` 又放了一套 OpenSpec skills/workflows（`.openspec-target = agents`），与根 `.agents/` 职责重叠。
- **根目录与证据散落**：根下残留 `dragstress.log`、`realmove.log`、`st.log`；`execution/task-5.4-*.log` 与 `validation/gpui-runtime-probe/evidence-*.txt` 逐字节相同（SHA-256 已核对，例如 `9a757a39…` / `f9829262…`）；`scripts/__pycache__/` 下的 `.pyc` 未被 `.gitignore` 覆盖。
- **`scripts/` 平铺约 80 个文件**：构建、运行、打包、PowerShell 阶段编排、Python 桌面驱动、夹具服务、cargo runner 自测混在一层；`test-component-host.ps1` 单文件 148 KB，`test-component.ps1` 75 KB。
- **`cargo-run.ps1` 多份拷贝**：`crates/*/scripts/`（5 份）、`adapters/gpui/scripts/`、`examples/gpui-demo/scripts/`、`validation/gpui-runtime-probe/scripts/` 各有一份，其中至少 `adapters/gpui` 与 `examples/gpui-demo` 两份与根 `scripts/cargo-run.ps1` 哈希不同（`5b7cf8e3…` vs `fce0217c…`），存在漂移。
- **`cef-rs-runtime` 生产与测试代码混层**：`src/` 根下与业务模块并列的 `test_support.rs`（2720 行）、`*_fixture.rs`、`*_probe.rs`、`*_probe_report.rs` 共 10+ 个 `#[cfg(feature = "test-support")]` 模块。
- **超大源文件**：`crates/cef-rs-runtime/src/registry.rs` 12138 行、`adapters/gpui/src/view.rs` 7165 行、`crates/cef-rs-runtime/src/client.rs` 4338 行、`runtime.rs` 3337 行，远超项目 800 行上限约定。

## What Changes

按“先零风险、后机械搬迁、每阶段独立可验可回退”分五阶段推进，**不改变任何行为、公开 API、依赖或 Cargo.lock**：

1. **S0 基线**：源码 + 证据不可覆盖 ZIP、逐文件 SHA 清单、4 个 `Cargo.lock` 哈希、最快相关检查结果。
2. **S1 清理**：删除空的 `openspec/openspec/`；合并 `openspec/.agents/` 到根 `.agents/`（确认无引用后）；根 `*.log` 与重复 evidence 归档进 ZIP 后移除重复份；`.gitignore` 增加 `__pycache__/`。
3. **S2 `scripts/` 分层**：保留对外入口路径不变（`build.ps1`、`check.ps1`、`run*.ps1`、`package-component.ps1`、`cargo-run.ps1`、`common.ps1`、`windows-toolchain.cmake`、`poc_paths.py`），其余迁入 `scripts/{stages,drivers,fixtures,selftest}/`；各包 `scripts/cargo-run.ps1` 改为转发到根脚本的薄壳（或证明 Cargo 不需要后删除）。
4. **S3 runtime 测试支撑隔离**：所有 `test-support` 专用模块收拢到 `crates/cef-rs-runtime/src/testing/`，原 `cef_rs_runtime::{input_fixture,navigation_fixture,…}` 公开路径以 `pub use` 保持兼容，探针二进制无需改 import。
5. **S4 超大文件机械拆分**：`registry.rs`、`view.rs`、`client.rs`、`runtime.rs` 拆为同名目录模块，仅移动代码，不改签名、可见性、`cfg` 与调用顺序。

最后同步 `docs/project-structure.md` 与 `AGENTS.md` 中涉及的路径。

## Non-goals

- 不改包名、crate 边界、`default-members`、feature 名、二进制名。
- 不改 `patches/`（`migrate-to-gpui-pre` 仍有 6 项未完成）、`validation/*` 工程位置、`legacy-demo` 去留、`examples/gpui-demo` 内部结构。
- 不拆分 `docs/` 大文档，不改 CI 语义，不新增依赖或工具链。
- 不初始化 Git、不造提交或 worktree（遵循 `AGENTS.md`）。

## Capabilities

### New Capabilities
- `repository-layout`：约束仓库目录职责、单一来源脚本、测试支撑隔离、源文件规模与结构调整的零行为变更验收。

### Modified Capabilities
- None。

## Impact

- 影响路径：`openspec/`、`scripts/`、各包 `scripts/cargo-run.ps1`、`crates/cef-rs-runtime/src/`、`adapters/gpui/src/view.rs`、`.gitignore`、`docs/project-structure.md`、`AGENTS.md`、引用 `scripts/` 路径的 14 个文件（含 `.github/workflows/*.yml`）。
- 不影响：4 个 `Cargo.lock`、公开 API、产物名、`E:\cargo-target\gpui-cef-poc\` 输出约定。
- 风险：脚本内相对路径与 Python `import poc_paths` 断裂；历史证据中记录的旧脚本路径失效（以 S0 ZIP 留存解决）。
