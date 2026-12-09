# qubit-config 覆盖率策略

[English](coverage_policy.md) | 简体中文

本文说明 `qubit-config` 的 package 级逐文件覆盖率门槛。项目使用共享覆盖率生成器完成
插桩和报告生成，再依据本项目策略检查 `src/` 下的文件。

## 强制规则

生成的 `.infra/bootstrap.sh`、`.infra/bin/prepare-local-path-dependencies.sh`、`update-infra.sh` 和
`.infra/bootstrap-source.json` 来自 `rs-infra-tools` 的 `assets/project-bootstrap`
软件包。快照记录已安装提交、软件包和共享配置摘要、受管文件摘要及执行位。
Cargo metadata 在 `[workspace.metadata.rs-infra.path-dependencies."../rs-value"]` 中声明
`../rs-value` 的仓库和 `dev-starfish` 分支。生成的
`.infra/bin/prepare-local-path-dependencies.sh` 包装器经由 `.infra/bootstrap.sh`，调用所选
`rs-infra-tools` 源码中的共享 helper `.infra/lib/prepare-local-path-dependencies.sh`。Helper
扫描 Cargo 清单，并依据 workspace metadata 准备或校验 sibling checkout。普通基础设施命令解析当前
上游 `main` 提交并使用缓存 manager。Manager 还会解析各基础设施工具仓库当前的 `main`；
完整固定验收须登记并固定实际使用的工具与 helper 源码提交。固定验收应成对注入来源根目录
和对应可执行文件：

```text
RS_INFRA_SHARED_ROOT=/path/to/rs-infra-tools
RS_INFRA_TOOLS_BIN=/path/to/rs-infra-tools/target/release/rs-infra-tools
```

将这两个变量传给 `./.infra/bin/prepare-local-path-dependencies.sh`、
`./.infra/bin/ci-check.sh` 或 `./scripts/check-project-coverage.sh`。直接运行 T2
覆盖率流水线测试时，通过以下变量选择 helper 来源：

```text
RS_INFRA_SHARED_ROOT=/path/to/rs-infra-tools python3 -B scripts/coverage_pipeline_tests.py
```

历史 T1 验收记录使用了由 `rs-infra-tools` revision
`d0eb06071356d921e7ceca1148779ab25467221e` 构建的 manager，以及同一 checkout 中的共享
helper。该记录只描述此前运行，不能证明当前候选的结果。复验时应从登记工作副本构建并核验对应 manager；来源不明、过期或曾受替身编译器/包装器
影响的可执行文件不能作为验收依据。

使用本地覆盖率基础设施前，请先在仓库根目录执行
[`./.infra/bin/prepare-local-path-dependencies.sh`](../README.zh_CN.md#测试)，按 manifest 配置准备路径依赖。
候选 `Cargo.toml` 定义 `../rs-value` 的预期仓库和 `dev-starfish` 分支。Sibling 缺失时 helper 会克隆该分支；已有 checkout 须符合配置的 origin 和远端分支。请记录实际使用的提交；分支配置不固定 SHA。基础设施工具由 bootstrap 解析：普通命令使用上游 `main`，固定运行使用上文记录的来源根目录和二进制变量。如果本地已有 Cargo 依赖 checkout 不符合要求，
请按[本地依赖 checkout 不匹配时的恢复方法](../README.zh_CN.md#local-path-checkout-recovery)准备隔离布局；
该步骤也说明相对目录布局及如何保留原开发副本。

使用以下命令运行完整的本地覆盖率流程：

```text
./scripts/check-project-coverage.sh
```

脚本先运行 `.infra/bin/coverage.sh`，与 CI 一样启用增量编译，在仓库根目录生成
报告 `coverage.json`，再调用：

```text
python3 -B scripts/check-coverage-files.py coverage.json --config .infra/coverage/coverage.json
```

检查器还会默认读取 `scripts/coverage-metric-overrides.json`。可用
`--metric-overrides PATH` 指定其他项目 sidecar。单元测试和 pipeline fixture
通过检查器默认路径提供各自隔离的 sidecar。

同一项目根目录的覆盖率运行共用父锁 `target/infra/coverage-run.lock`。同一 CI 运行中的嵌套收集使用父锁下 `transaction.*` 目录中的子槽；已有子运行时，兄弟运行会被拒绝，待活动子运行结束后可重试。收集前，父、子逻辑仅会将根目录已有的普通文件或符号链接 `coverage.json` 移入同一文件系统上的备份；普通目录不会备份。`backup-path` 标记表示预定的备份位置，不证明移动已完成：脚本先写标记，再移动报告目录项；若两步之间中断，标记可能存在而备份目录项尚不存在。父锁用 `coverage-run.lock/pid` 记录所有者，用 `transaction.*/parent-pid` 标记当前事务，并在 `coverage-run.lock/backup-path` 记录预定备份位置。嵌套收集有独立的 `transaction.*/child-run.lock/pid`；存在普通文件或符号链接时，其预定位置记录在 `transaction.*/child-run.lock/backup-path`。诊断会指出适用的父锁或子锁、事务/子槽和备份路径；子进程中断诊断还会指出自身备份以及父锁中的 `backup-path` 标记。

普通自动收尾根据根目录 `coverage.json` 目录项决定备份处理：根目录项不存在时恢复备份；任何根目录项存在时丢弃备份。因此，普通失败收集即使在根目录留下未通过覆盖率门禁的诊断输出，也会保留该输出并删除备份。若运行被中断，应保留带标记的父子锁，并在恢复前停止父进程及所有可能写报告的子进程。先保存诊断输出、适用的每个 `backup-path` 标记内容，以及可能需要移走的根目录项，再改变任何目录项。父标记指向父运行开始前的报告；子标记指向嵌套收集前的输入，应按回滚范围选择对应标记，并检查真实备份目录项（包括普通文件或符号链接）。引导脚本仅备份根报告路径上的普通文件或符号链接；若原根路径是普通目录，则不会创建备份，也不应期待对应标记或备份。相对或悬空符号链接移入备份目录后可能无法解析；恢复时应移动链接目录项本身并保留原链接文字。

若中断后根目录已有新报告，先检查其语法和结构是否有效，再恢复任何备份。有效且可解析的报告应保留，即使其覆盖率低于门槛。若报告被截断或无效，先将诊断输出另存，再将根目录 `coverage.json` 的目录项本身移到当前未使用的保留位置。保留位置必须独立于根报告路径及所有拟清理的锁、事务、子槽和备份树。核对实际父目录路径；若父目录经符号链接落入任何清理范围，应拒绝该位置。移动前确认新路径同时不存在（`! -e DESTINATION` 且 `! -L DESTINATION`，包括悬空符号链接），不要覆盖目标，也不要将目录项移入已有目录。保留目录项本身：普通文件或目录应重命名，符号链接应移动链接本身而不是其目标，并保留链接文字。若没有安全落点，应停止操作并保留锁、标记、根目录项和其他证据，不要恢复备份。移动后，确认根目录报告路径已不存在（`! -e coverage.json` 且 `! -L coverage.json`），再恢复所选标记备份，以免与无效目录项冲突。将标记视为预定位置，同时检查该备份目录项、根报告目录项及保存的运行前状态。若备份不存在，但根目录仍是运行前保存的原文件或链接，则移动尚未发生，应保留该报告。若原根目录项是普通目录，则本来就不会有备份或标记。若备份和原报告目录项都不存在，或根目录项与保存的原状态不符，应保留报告、标记、锁和其他证据；不要猜测或改用其他备份。将需保留证据移出清理范围并确认所有报告写入者已停止后，仅移除对应的陈旧锁，再重新运行收集以生成新报告。报告可解析且结构有效，与是否达到项目覆盖率门槛是两项独立判断。

CI 的 `coverage-files` job 会下载 `rust-ci` job 生成的 `coverage-reports` artifact，并使用相同的
`.infra/coverage/coverage.json` 策略检查 `artifacts/coverage/coverage.json`。共享覆盖率汇总和 badge
仍可用于查看整体情况，但不能替代逐文件门槛。

策略作用域为 package `qubit-config`，源码目录为 `src/`。每个未豁免源码文件都必须满足：

- functions 不低于 95%；
- lines 高于 90%；
- regions 高于 85%。

每个被选中的生产文件都必须出现在报告中，且 functions、lines、regions 三项计数均有效，
包括配置了指标下限的文件。同一文件不能同时列入 `threshold_exempt_files` 和
`non-executable-files.json`；这种冲突策略会在检查报告 summary 前被拒绝。百分比必须与
`covered / count * 100` 相差不超过 `1e-10` 个百分点；分母为零时，covered 和 percent 都必须为零。
通过一致性检查后，所有阈值判定、override 下限、统计和诊断统一使用 `covered / count * 100`
（分母为零时精确使用零）。报告百分比只用于验证输入，不参与覆盖率判定。历史 sidecar 证据也执行
相同的一致性检查，其百分比同样只用于验证输入，不参与覆盖率判定。
没有 override 时，functions 至少为 95%，lines 必须高于 90%，
regions 必须高于 85%。sidecar 下限只应用于明确列出的指标，并使用包含边界的 `>=`；
其他指标继续使用正常门槛。只有指标低于正常门槛时才使用 override，因此已满足正常规则的
指标不计为例外。sidecar、版本、必需文件条目、理由、证据或有效 summary 缺失时检查器失败，
不会回退为整文件豁免。`checked_files` 包含所有可执行生产文件；`exempt_files` 表示至少有
一个指标正在使用较低下限的文件数。
在普通阈值的精确等号处，lines 和 regions 仍须使用 override，因为其普通规则是严格大于（`>`）；
functions 正好为 95% 时已满足普通规则（`>=`），不计为活跃例外。

两份文件均于 `2026-11-12T06:42:57Z` 使用 `cargo-llvm-cov 0.9.1`、Rust
1.94.0 和 LLVM 21.1.8，通过 `./scripts/check-project-coverage.sh` 测量。证据基线为
`task/rs-config-rsc-20261112 based on 1f46f99 with RSC-20261112-01 and authorized repository alignment; measured after the implementation changes.`。TOML 源码 SHA-256 为
`908e2cd28849e9630bd26239bf8ceaabe3b17e66cf43008fbc75baa0944cbf25`；YAML 源码 SHA-256 为
`2b1345c77ee67a37660b0876eef10fb3c1628385c34a1654dab77a9453e4aacd`。
TOML 回归测试针对 final property 验证标量、日期时间、空数组、同类型数组和字符串/日期时间数组写入，
断言错误保留属性 key 且原值不变。TOML 与 YAML 均仅保留 functions 下限；两者的 lines 和 regions
达到普通门槛。

| 文件 | Functions | Lines | Regions | 生效下限 |
| --- | ---: | ---: | ---: | --- |
| `src/source/toml_config_source.rs` | 93.33% (42/45) | 96.65% (317/328) | 94.44% (611/647) | functions >= 93.33333333333333 |
| `src/source/yaml_config_source.rs` | 82.35% (42/51) | 94.28% (313/332) | 90.77% (600/661) | functions >= 82.35294117647058 |

sidecar 为每个有 override 的文件记录三项指标的完整精度百分比及 covered/count。仅展示百分比保留两位小数，
生效下限按 JSON 数值及 `>=` 判断；达到正常门槛的指标不设置 override。此前移除的六个旧例外继续保持移除：
`src/config/access.rs`、`src/key/config_key.rs`、`src/key/config_path.rs`、
`src/property/property.rs`、`src/property/property_mut.rs` 和 `src/reader/config_section.rs`。
共享 `.infra/coverage/coverage.json` 遵循 `.infra/bin/coverage.sh` 使用的严格 schema。项目 checker
在 `.infra/coverage/non-executable-files.json` 中显式记录仅含声明的文件和仅供测试使用的模块，
不会仅因报告缺少某个文件就静默忽略它。

## 维护策略

不得将业务分支加入例外。新增下限需要最新覆盖率报告、精确的计数归属缺口或不可达防御分支，
以及覆盖对应可观察行为的 focused test。`minimums` 只列出仍低于正常门槛的指标，不得使用整文件
放行。修改机器可读 sidecar 时，须同步更新中英文文档。Rust/LLVM 或 `cargo-llvm-cov` 修复计数
归属问题后，应移除对应下限。

已有报告可单独执行检查：

```text
python3 -B scripts/check-coverage-files.py coverage.json --config .infra/coverage/coverage.json
```

指定其他证据文件时，增加 `--metric-overrides PATH`。
