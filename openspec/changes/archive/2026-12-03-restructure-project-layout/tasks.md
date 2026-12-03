# Tasks

证据根目录：`E:\cargo-target\gpui-cef-poc\component-validation\restructure\`。每个阶段开始与结束各打一次不可覆盖 ZIP + `sha256-manifest.txt`。

## 1. S0 基线

- [x] 1.1 打包源码 ZIP（排除 `.cef/`、`.deps/`、`.cargo-home/`、`.git/`），生成逐文件 SHA 清单
- [x] 1.2 记录 4 个 `Cargo.lock` 的 SHA-256
- [x] 1.3 运行 `cargo gc check --workspace --all-targets`、`cargo fmt --all -- --check`，记录 warning 数
- [x] 1.4 运行 `cargo gc test -p cef-rs-runtime --lib`、`cargo gc test -p cef-rs-runtime --lib --features test-support`、`cargo gc test -p cef-rs-gpui --lib`，记录通过/skip 数
- [x] 1.5 生成 `cef-rs-runtime`、`cef-rs-gpui` 公开 item 路径集合
- [x] 1.6 实跑 `runtime-probe` 既有最短阶段与 `gpui-cef-component-demo` 启动-关闭，保存日志

## 2. S1 清理

- [x] 2.1 确认 `openspec/openspec/` 只含空 `.gitkeep` 与相同 `config.yaml`，归档后删除
- [x] 2.2 搜索 `openspec/.agents` 引用；把缺失内容复制到根 `.agents/`；无引用证据前保留原目录并在证据中注明
- [x] 2.3 根 `dragstress.log`、`realmove.log`、`st.log` 归档进 ZIP 后移除
- [x] 2.4 `execution/` 与 `validation/gpui-runtime-probe/evidence-*` 逐字节重复的文件只保留 `validation/` 一份，`execution/` 归档后移除
- [x] 2.5 删除 `scripts/__pycache__/`，`.gitignore` 增加 `__pycache__/`
- [x] 2.6 验证：列目录 + SHA 对比，符合 spec “Single OpenSpec root / No stray artifacts”

## 3. S2 `scripts/` 分层

- [x] 3.1 生成脚本调用图（脚本名被哪些文件引用），按 design D2 定出每个文件归属，写入映射表
- [x] 3.2 创建 `stages/`、`drivers/`、`fixtures/`、`selftest/`，按映射表移动（入口脚本不动）
- [x] 3.3 修正被移动脚本的仓库根定位与 `poc_paths` 导入，改为基于自身位置
- [x] 3.4 修正入口脚本、`.github/workflows/*.yml`、`README.md`、`docs/*.md` 中对被移动脚本的引用
- [x] 3.5 对比根与 `adapters/gpui`、`examples/gpui-demo` 的 `cargo-run.ps1` 差异，有意差异合并进根脚本并记录
- [x] 3.6 包级 `cargo-run.ps1`（`crates/*`、`adapters/gpui`、`examples/gpui-demo`、`validation/gpui-runtime-probe`）改为转发薄壳
- [x] 3.7 验证：`scripts/check.ps1` 实跑；`cargo gc test -p cef-rs-core --lib` 在包目录下命中根 runner；从仓库外 cwd 调用一个 `drivers/` 与一个 `stages/` 脚本的最短参数

## 4. S3 runtime 测试支撑隔离

- [x] 4.1 从 `crates/cef-rs-runtime/src/lib.rs` 列出全部 `cfg(feature = "test-support")`（含组合 `cfg(all(...))`）模块，写入映射表
- [x] 4.2 建 `src/testing/{mod.rs,support.rs,fixtures/,probes/,reports/}`，按映射表移动，`cfg` 逐字保留
- [x] 4.3 `lib.rs` 以 `pub use` / `pub(crate) use` 回填原路径
- [x] 4.4 修正被移动文件中的 `include_str!` / `include_bytes!` / `#[path]` 相对路径
- [x] 4.5 验证：两种 feature 组合的 `check --all-targets` 与 `--lib` 单测对齐 S0；探针二进制零改动编译通过；公开 item 集合相等

## 5. S4 超大文件机械拆分

- [x] 5.1 `crates/cef-rs-runtime/src/registry.rs` → `registry/`，每切一个子文件即 `cargo gc check -p cef-rs-runtime`
- [x] 5.2 `crates/cef-rs-runtime/src/client.rs` → `client/`
- [x] 5.3 `crates/cef-rs-runtime/src/runtime.rs` → `runtime/`
- [x] 5.4 确认 `migrate-to-gpui-pre` 不再触及 `adapters/gpui/src/view.rs` 后，拆分 `view.rs` → `view/`
- [x] 5.5 每个文件拆完：行数统计（≤ 800 或附理由）、公开 item 集合相等、`--lib` 单测对齐 S0
- [x] 5.6 实跑冒烟：`runtime-probe` 同一最短阶段 + `gpui-cef-component-demo` 启动-关闭，与 S0 日志同口径对比

## 6. 文档与收口

- [x] 6.1 更新 `docs/project-structure.md` 目录表与 `cef-rs-runtime` 模块列表
- [x] 6.2 更新 `AGENTS.md` 中受影响的脚本路径（若有）
- [x] 6.3 汇总映射表、各阶段 ZIP/SHA、4 个 `Cargo.lock` 前后 SHA、检查与实跑日志，写入证据目录 `README.md`
- [x] 6.4 `openspec validate restructure-project-layout --strict` 通过
