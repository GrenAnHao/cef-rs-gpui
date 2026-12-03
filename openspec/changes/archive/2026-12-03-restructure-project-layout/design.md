# Design

## Context

当前 workspace：5 个 `crates/cef-rs-*`、`adapters/gpui`（`cef-rs-gpui`）、`examples/gpui-demo`，`validation/*` 被 `exclude`。结构问题见 proposal。本设计只做“搬家”，判断标准是：搬迁前后编译单元的行为与公开符号集合一致。

## Goals / Non-Goals

**Goals**：目录职责清晰；同一脚本只有一个真身；测试支撑与生产代码分层；单文件回到 800 行量级；每阶段可独立回退。

**Non-Goals**：见 proposal。

## Decisions

### D1 分阶段，每阶段一个 ZIP 快照

工作区不使用 Git，回退依赖 `E:\cargo-target\gpui-cef-poc\component-validation\restructure\<stage>\` 下的源码 ZIP 与 `sha256-manifest.txt`。每阶段开始前打快照，结束后再打一次并生成“移动映射表”（旧路径 → 新路径 → SHA，纯搬迁文件 SHA 应相同）。

- 备选：一次性大搬迁。拒绝：出错时无法定位是哪类移动造成的。

### D2 `scripts/` 保留入口，内部分层

```
scripts/
  build.ps1 check.ps1 run.ps1 run-bing.ps1 run-example.ps1
  package-component.ps1 cargo-run.ps1 common.ps1 poc_paths.py
  windows-toolchain.cmake
  stages/    # test-component*.ps1、component-*-restart.ps1 等 PowerShell 阶段编排
  drivers/   # *-test.py、capture-*.py、compare-*.py、component-*-observe.py 桌面驱动
  fixtures/  # component-policy-server.py、component-profile-server.py、*-fixture.ps1、*-source.ps1
  selftest/  # test-cargo-run*.{ps1,py,rs}、test-cargo-runner.rs、verify-component-workspace.py、test-component-*-server.py 等脚本自测
```

- 入口保持原路径：`.cargo/config.toml` runner、CI、README、`AGENTS.md`、用户习惯命令均不受影响。
- 迁入子目录的脚本统一用 `$PSScriptRoot\..\common.ps1` / `Path(__file__).resolve().parent.parent` 定位仓库与 `poc_paths.py`，禁止依赖调用者 cwd。
- 分类以“被谁调用”为准，S2 第一步先生成调用图（`Select-String` 扫描脚本名引用），图中被多处引用的脚本归到被调用方一侧，不按文件名前缀猜测。
- 备选：全部按功能（input/menu/profile…）分目录。拒绝：同一功能同时有 ps1 编排、py 驱动、服务夹具，按功能分会让依赖方向更乱。
- `test-component-host.ps1`（148 KB）/`test-component.ps1`（75 KB）本次只搬不拆，拆分另开 change。

### D3 `cargo-run.ps1` 单一真身

先证明各包副本为何存在：Cargo 对 `target.<triple>.runner` 的程序参数不做路径改写，`cargo test` 以包目录为 cwd 运行测试二进制，所以 `-File scripts/cargo-run.ps1` 在包目录下解析。S2 中：

1. 实跑 `cargo gc test -p cef-rs-core --lib`，记录当前命中的是哪份副本；
2. 将副本改为一行转发：`& "$PSScriptRoot\..\..\..\scripts\cargo-run.ps1" @args; exit $LASTEXITCODE`（层级按包位置计算）；
3. 对比 `adapters/gpui`、`examples/gpui-demo` 现有差异版本与根版本的 diff，差异若是有意行为，先合并进根脚本再改壳，并在证据中写明。

- 备选：在 `.cargo/config.toml` 用绝对路径。拒绝：绑死本机路径，CI 失效。

### D4 runtime `testing/` 模块 + 兼容重导出

```
crates/cef-rs-runtime/src/testing/
  mod.rs                 # #![cfg(feature = "test-support")] 汇总
  support.rs             # 原 test_support.rs
  fixtures/{input,navigation,profile,menu_bridge}.rs
  probes/{dialog,menu,renderer,spelling}.rs
  reports/{find,source}.rs
```

`lib.rs` 中原 `pub mod input_fixture;` 等改为 `pub use testing::fixtures::input as input_fixture;`，原 `cfg` 条件（含 `spelling_probe` / `menu_bridge_fixture` 的组合 `cfg(all(...))`）逐字保留到新位置。私有模块（`mod dialog_probe;`）在 `testing` 内保持 `pub(crate)`。

- 判断“是否测试专用”的依据只能是 `lib.rs` 中的 `#[cfg(feature = "test-support")]`，不靠文件名。
- 备选：拆出独立 `cef-rs-runtime-testing` crate。拒绝：会改 workspace 成员和 `Cargo.lock`，且大量 `pub(crate)` 需升级可见性。

### D5 超大文件机械拆分

规则：

- `foo.rs` → `foo/mod.rs` + 若干子文件；子模块以 `mod x;` + `pub(crate) use`/`pub use` 回填原路径，外部 `use crate::registry::Y` 不变。
- 只按已存在的 `impl` 块、类型簇或已有 `// ----` 分节切分；一次只切一个文件，切完即编译。
- 不改函数体、签名、可见性、`cfg`、`#[allow]`、doc 注释；不顺手重命名或“优化”。
- 顺序：`registry.rs` → `client.rs` → `runtime.rs` → `adapters/gpui/src/view.rs`。`runtime-probe.rs`、`cef_example/mod.rs`、`bing_cn.rs` 列为后续候选，不在本 change。

### D6 零行为变更的验收方式

每个 S3/S4 文件完成后只跑直接受影响的最快检查：

| 检查 | 命令 | 判据 |
| --- | --- | --- |
| 编译 | `cargo gc check -p <crate> --all-targets` 与 `--features test-support` | 0 error，warning 数不增加 |
| 单测 | `cargo gc test -p <crate> --lib`（含 `test-support` 组合） | 通过数与 S0 相同，skip 数相同 |
| 公开符号 | `cargo +nightly rustdoc -p <crate> -- -Z unstable-options --output-format json`，对比 item 路径集合 | 集合相等（工具链缺失则改为 `cargo doc` 生成的 `all.html` 条目对比，并记录差异原因） |
| 锁文件 | 4 个 `Cargo.lock` SHA | 与 S0 相同 |
| 实跑冒烟 | S4 结束一次 `runtime-probe` 既有最短阶段 + `component-demo` 启动关闭 | 与 S0 同口径输出一致 |

不跑全量矩阵充数；首次失败保留原日志，不重置计数。

## Risks / Trade-offs

- **脚本相对路径断裂** → S2 前调用图 + 搬迁后对每个入口执行 `-WhatIf`/`--help` 或最短参数实跑。
- **`include_str!`/`include_bytes!` 相对路径**（如 `assets/`、`test_resources/`）在 S4 拆分后失效 → 拆分前 `Select-String 'include_(str|bytes)!'` 列出受影响文件，移动时按新深度修正并列入映射表。
- **与 `migrate-to-gpui-pre` 并行冲突** → 本 change 不碰 `patches/` 与 `examples/`；若其剩余任务需要改 `view.rs`，S4 中 `view.rs` 后置到它完成之后。
- **历史证据引用旧路径** → 不改历史证据文本，以 S0 ZIP 与映射表解释。

## Migration Plan

S0 → S1 → S2 → S3 → S4 → 文档同步；任一阶段失败，用该阶段开始前的 ZIP 恢复对应目录后重做，不跨阶段回退。

## Open Questions

- `openspec/.agents/` 是否被某个外部工具按该路径读取？S1 先搜索引用；查不到证据前只复制到根 `.agents/`，暂不删除原目录。
- 根 `.git/` 已存在但 `AGENTS.md` 规定不使用 Git：本 change 不读写它，只在证据中记录其存在。
