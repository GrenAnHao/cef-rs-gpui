# repository-layout Specification

## Purpose

TBD - Update Purpose for repository-layout after archive.

## Requirements

### Requirement: Single OpenSpec root
仓库 SHALL 只有一个 OpenSpec 根 `openspec/`，其下不得存在嵌套的 `openspec/openspec/` 或第二份 `config.yaml`。Agent skills/workflows SHALL 只放在根 `.agents/` 一处。

#### Scenario: No nested scaffold
- **WHEN** 列出 `openspec/` 目录
- **THEN** 不存在 `openspec/openspec/`，且仅有一个 `config.yaml`

### Requirement: No stray artifacts in source tree
仓库根与 `scripts/` SHALL 不包含运行日志、Python 字节码缓存或与其他位置逐字节重复的证据文件。运行日志与证据 SHALL 写入 `E:\cargo-target\gpui-cef-poc\` 下的约定目录，或以带 SHA 清单的 ZIP 归档。

#### Scenario: Clean root
- **WHEN** 在仓库根列出 `*.log` 与 `scripts/__pycache__`
- **THEN** 两者均不存在，且 `.gitignore` 覆盖 `__pycache__/`

#### Scenario: Duplicate evidence removed
- **WHEN** 对 `execution/` 与 `validation/*/evidence-*` 计算 SHA-256
- **THEN** 不存在两份内容相同的文件，被移除的那份可在 S1 归档 ZIP 中按清单找回

### Requirement: Layered scripts with stable entry points
`scripts/` SHALL 保持既有入口脚本路径不变，其余脚本 SHALL 按调用职责分入 `stages/`、`drivers/`、`fixtures/`、`selftest/`。子目录脚本 SHALL 通过自身位置定位仓库根与共享模块，不依赖调用者 cwd。

#### Scenario: Entry point compatibility
- **WHEN** 以搬迁前的命令调用 `scripts/check.ps1`、`scripts/build.ps1`、`scripts/run-example.ps1`、`scripts/package-component.ps1`
- **THEN** 命令路径无需修改，并产生与基线同口径的结果

#### Scenario: Script called from another cwd
- **WHEN** 从仓库外目录调用任一已迁入子目录的脚本
- **THEN** 它能正确找到 `common.ps1` / `poc_paths.py` 与仓库根

### Requirement: Single source cargo runner
`cargo-run.ps1` 的实现 SHALL 只存在于 `scripts/cargo-run.ps1`。包级副本若因 Cargo 以包目录为 cwd 而必须存在，SHALL 仅为转发到根脚本并透传退出码的薄壳。

#### Scenario: Package test uses root runner
- **WHEN** 在包目录下执行 `cargo gc test -p cef-rs-core --lib`
- **THEN** 实际执行逻辑来自 `scripts/cargo-run.ps1`，退出码与直接调用一致

### Requirement: Isolated runtime test support
`cef-rs-runtime` 中仅在 `feature = "test-support"` 下编译的模块 SHALL 位于 `src/testing/` 之下。原有公开模块路径 SHALL 通过重导出保持可用，原 `cfg` 条件 SHALL 逐字保留。

#### Scenario: Probe binaries compile unchanged
- **WHEN** 以 `--features test-support` 编译 `crates/cef-rs-runtime/src/bin/*` 探针
- **THEN** 无需修改探针源码中的 `use` 路径即可通过编译

#### Scenario: Production build excludes testing
- **WHEN** 不启用 `test-support` 编译 `cef-rs-runtime`
- **THEN** `src/testing/` 下任何模块均不参与编译

### Requirement: Bounded source file size
本 change 范围内的 `registry.rs`、`client.rs`、`runtime.rs`（`cef-rs-runtime`）与 `view.rs`（`cef-rs-gpui`）拆分后，每个文件 SHALL 不超过 800 行，确有不可拆分的单一 `impl` 时 SHALL 在映射表中说明原因。

#### Scenario: Split result
- **WHEN** 统计拆分后目录模块中各文件行数
- **THEN** 每个文件 ≤ 800 行或附有书面理由

### Requirement: Zero behavior change for layout moves
结构调整 SHALL 不改变公开 API、依赖、feature、二进制名或任何 `Cargo.lock`。每个阶段 SHALL 留存搬迁前后 ZIP、逐文件 SHA 清单与旧→新路径映射表。

#### Scenario: Public surface unchanged
- **WHEN** 对受影响 crate 比较拆分前后的公开 item 路径集合
- **THEN** 两个集合相等

#### Scenario: Lockfiles unchanged
- **WHEN** 比较 `Cargo.lock`、`validation/api-check/Cargo.lock`、`validation/component-host/Cargo.lock`、`validation/gpui-runtime-probe/Cargo.lock` 的 SHA-256
- **THEN** 与 S0 基线完全一致

#### Scenario: Tests unchanged
- **WHEN** 对受影响 crate 运行 `--lib` 单测（含与不含 `test-support`）
- **THEN** 通过数与 skip 数与 S0 基线一致，失败时保留首次失败日志
