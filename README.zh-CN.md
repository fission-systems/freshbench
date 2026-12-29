<p align="center">
  <img src="assets/logo.svg" width="112" height="112" alt="FreshBench 标志：一株嫩芽在花括号之间，从一把刻度可读作二进制位的尺子上长出">
</p>

<h1 align="center">FreshBench</h1>

<p align="center"><a href="README.md">English</a> | <a href="README.ko.md">한국어</a> | <b>简体中文</b></p>

<p align="center"><b>每种语言一个固定语料库的静态多语言反编译器基准（M2）。</b><br>
首个发布的 M2 语料库：<code>m2-go</code>（14,708 个目标 · 30 个 Go 项目 · x86-64、AArch64 · gc）</p>

<p align="center">
  <a href="https://github.com/fission-systems/freshbench/actions/workflows/test.yml"><img src="https://github.com/fission-systems/freshbench/actions/workflows/test.yml/badge.svg" alt="test"></a>
  <a href="https://bench.fission-systems.dev"><img src="https://img.shields.io/badge/leaderboard-bench.fission--systems.dev-1f9d55" alt="Leaderboard: bench.fission-systems.dev"></a>
  <a href="https://huggingface.co/datasets/sjkim1127/freshbench-m2-go"><img src="https://img.shields.io/badge/dataset-Hugging_Face-0f766e" alt="Dataset on Hugging Face"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache-2.0"></a>
</p>

<p align="center"><b><a href="https://bench.fission-systems.dev">排行榜</a></b> · <b><a href="#工作原理">工作原理</a></b> · <b><a href="corpus/m2-go/README.md">M2 Go 语料库</a></b> · <b><a href="https://huggingface.co/datasets/sjkim1127/freshbench-m2-go">数据集</a></b> · <b><a href="https://github.com/fission-systems/freshbench/issues">问题反馈</a></b></p>

FreshBench 是一个静态反编译器基准。它衡量反编译器的输出与原始函数有多接近，并指出每个
反编译器可以在哪里改进。它不衡量输出是否正确。

每个 M2 里程碑从 Go（`m2-go`）开始，为每种语言构建一个固定的 OSI 许可证语料库
（[`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md)），不设新鲜度截止日期（因此 M2 不声称其
代码未被见过或未被污染）。FreshBench 有自己的真值（ground truth）和指标，用 Rust 编写，位于
[`crates/freshbench`](crates/freshbench/)。

> **状态（2026-12-29）**： 评分器、CFG 构建器、GED、类型和重编译指标、`gaps` 以及清单都已实现并
> 经过测试。M2 是当前活跃版本：`m2-go` 已发布（[`corpus/m2-go`](corpus/m2-go/README.md)），
> 9 个工具已通过资格验证，其排行榜基于 24 次 `evaluate` 运行上线
> （[`ci/leaderboard_runs.json`](ci/leaderboard_runs.json)）。`m2-c`
> （[`corpus/m2-c`](corpus/m2-c/README.md)）已发布，尚无排行榜。`m2-cpp`
> （[`corpus/m2-cpp`](corpus/m2-cpp/README.md)）已确定规则并固定构建镜像（尚未资格验证）；
> `m2-rust`（[`corpus/m2-rust`](corpus/m2-rust/README.md)）、`m2-swift`
> （[`corpus/m2-swift`](corpus/m2-swift/README.md)）和 `m2-zig`
> （[`corpus/m2-zig`](corpus/m2-zig/README.md)）处于提议阶段。早期的 C 语料库 M1
> （[`corpus/m1`](corpus/m1/README.md)）已于 2026-12-21 退役
> （[`corpus/retired.json`](corpus/retired.json)）；其数据保留在固定的 Hugging Face 修订版本
> （`sjkim1127/freshbench-v2`），用于溯源。

## 目录

- [工作原理](#工作原理)
- [FreshBench 与 DecBench](#freshbench-与-decbench)
- [快速开始](#快速开始)
- [测量什么，不测量什么](#测量什么不测量什么)
- [评测原则](#评测原则)
- [GED 的计算方式](#ged-的计算方式)
- [语料库（M2 与已退役的 M1）](#语料库m2-与已退役的-m1)
- [发布](#发布)
- [样本集](#样本集)
- [真值工件](#真值工件)
- [改进目标](#改进目标freshbench-gaps)
- [全量评测与速度](#全量评测与速度)
- [目录结构](#目录结构)
- [前人工作与许可证](#前人工作与许可证)

## 工作原理

```mermaid
flowchart LR
  corpus["语料库<br/>去符号与未去符号的二进制文件、<br/>源码 · manifest verify"]
  truth["真值<br/>truth build / verify：<br/>源码图、DWARF"]
  decompile["decompile<br/>每个工具一个适配器，<br/>输出保持原样"]
  score["评分<br/>rescore：GED · Joern GED · 类型<br/>recompile：字节匹配"]
  rows["记录<br/>每个函数、工具、<br/>构建各一条"]
  boundaries["boundaries<br/>独立赛道：不给地址，<br/>由工具自行找出函数"]
  report["report · gaps · speed"]
  corpus --> truth --> score
  corpus --> decompile --> score --> rows --> report
  corpus --> boundaries --> report
```

* 反编译器只能看到去符号的二进制文件。适配器原样返回工具打印的输出，并附上工具自己的行映射。
* 真值取自源码和未去符号的二进制文件，仅用于评分。`truth build` 将其一次性写成工件，供
  `rescore --truth` 读取；没有工件时，`rescore` 会自行构建。语料库中的二进制文件一律不执行。
* `rescore` 对输出评分，`recompile` 补充字节匹配指标。函数边界是独立的赛道：`boundaries`
  不向工具提供任何地址，其结果与逐函数记录分开保存，并在报告中并列展示。
* 分母由语料库清单和真值决定。每条记录都会保留：缺失、崩溃或无法解析的输出是一条不完美的记录，
  而不是一条消失的记录。
* 发布要求至少有两个已登记的非 LLM 工具，且每个工具对每个目标都有记录（见[发布](#发布)）。

## FreshBench 与 DecBench

FreshBench 的指标家族沿用 [DecBench](https://github.com/Noelo-Lab/decbench)：与源码之间的
控制流图编辑距离、对照 DWARF 的类型恢复、重编译字节匹配，以及各项完美得分的 Union。其余部分都是
FreshBench 自己的：

| | FreshBench |
|---|---|
| 代码 | 用 Rust 独立实现，不含任何 DecBench 代码。Joern 风格的 CFG 来自内置（vendored）的 [rust-joern](https://github.com/Noelo-Lab/rust-joern)，但用 FreshBench 的 GED 评分，因此其得分不是 DecBench 得分 |
| 语料库 | 不设新鲜度截止日期的按语言 M2 OSI 许可证语料库，从 Go 开始（`m2-go`：30 个项目、14,708 个目标、x86-64 与 AArch64）；已退役的 M1 C 语料库按 token 指纹排除了大部分 DecBench 函数（见 [M1 实际上有多少个函数](corpus/m1/README.md#how-many-functions-this-really-is)）（[语料库](#语料库m2-与已退役的-m1)） |
| 排名 | 按 GED 距离、覆盖率和函数边界排名；完美率和其他指标只展示，不参与排名 |
| 证据 | 每个函数都必须附带工具自己的行映射；类型只通过这些证据匹配，从不靠阅读 C 文本 |
| 已知缺陷 | DecBench 发现的评分缺陷逐一对照本实现进行跟踪，每项的状态和回归测试记录在 [`docs/decbench-compatibility-audit.md`](docs/decbench-compatibility-audit.md) 中 |

署名的细节见[前人工作与许可证](#前人工作与许可证)。

## 快速开始

```bash
cargo build --release --locked -p freshbench
target/release/freshbench --help

# Check the corpus you downloaded against the pinned manifest
target/release/freshbench manifest verify data/m2-go corpus/m2-go/manifest.jsonl.gz
```

想在几分钟内试用一个反编译器，请从[样本集](#样本集)开始。在下载好的语料库上完整评测一个工具，
依次是反编译、评分和生成报告；各适配器所需的环境见 [`adapters/README.md`](adapters/README.md)：

```bash
target/release/freshbench decompile data/m2-go --tool ghidra --adapter "$PWD/adapters/ghidra/run"
target/release/freshbench rescore data/m2-go --tool ghidra --out rows/ghidra.jsonl
target/release/freshbench report rows --out site --corpus data/m2-go
```

测试与 lint（在仓库根目录运行；见 [`AGENTS.md`](AGENTS.md)）：

```bash
cargo fmt -p freshbench --check
cargo clippy --locked -p freshbench --all-targets -- -D warnings
cargo test --locked -p freshbench
```

开发者可以通过 `cargo xtask doctor`、`cargo xtask check` 和 `cargo xtask test`
在统一 CLI 中运行现有工具。本地评测、资格验证和机器可读的预执行计划见
[开发任务](docs/xtask.md)。

最低支持的 Rust 版本是 1.90（`Cargo.toml` 中的 `rust-version`）。

**可选的错误上报**。 使用 `--features sentry` 构建后，可以把 panic 上报到 Sentry，并且只有在运行时
同时设置了 `FRESHBENCH_SENTRY=1` 和 `SENTRY_DSN` 才会上报。测量时该功能保持关闭：只要设置了
`FRESHBENCH_SENTRY`、`FISSION_SENTRY` 或 `SENTRY_DSN` 中的任何一个，`decompile`、`boundaries`
和 `sweep run` 都会拒绝启动。上报内容可能包含什么、绝不包含什么，见
[`docs/telemetry.md`](docs/telemetry.md)。

## 测量什么，不测量什么

**测量的内容**：输出与源码有多接近，以及与二进制文件之间的静态一致性信号。

### 排名指标与辅助指标

| | 指标 | 报告的内容 |
|---|---|---|
| 排名 | 与源码的 GED 距离 | 在该工具已评分的记录上的均值、中位数以及距离为 0 的记录数 |
| 排名 | 覆盖率 | 该工具已评分记录所占的比例，单独排名 |
| 排名 | 函数边界 | 工具自行找到的函数的起始 F1 和精确结束位置，分为有展开表和无展开表两种情况 |
| 报告 | 速度 | CPU 时间、墙钟时间和峰值内存，与排名指标并列展示 |
| 辅助 | 完美率、Joern GED、类型、重编译（字节匹配）、恢复（常量、字符串、导入函数调用、成员访问） | 展示，但不参与排名 |

没有得分的记录不计入距离。如果给这样的记录记上源码图的大小（节点数加边数，即它到空输出的距离），
失败反而会比任何离源码更远的输出得分更好：在全量评测 a3615ac00 中，5 个 x86_64 项目里，每个工具
已评分记录的 8-15% 属于这种情况（#78）。因此距离总是与覆盖率并列展示，同时也在所有工具都已评分的
记录上展示，也就是对每个工具都相同的那批函数：只输出简单函数的工具在距离上排名靠前，但这会在
覆盖率和公共记录上暴露出来。

### 指标定义

| 指标 | 比较的内容 | 完美 |
|---|---|---|
| GED | 输出的 CFG 与源函数的 CFG，两者都由 FreshBench 唯一的 CFG 构建器（`cfg.rs`）构建 | 0 |
| Joern GED | 在 Joern 的基本块 CFG（内置的 rust-joern，`joern.rs`）上做同样的比较，并用同一个 GED 引擎评分。输出按宽松方式解析；rust-joern 在函数内报告了错误的记录带有 `joern_parse_recovered`，报告中像 `parse_recovered` 一样计数，不改变任何状态 | 0 |
| 类型 | 按 ABI 位置的参数类型类别和栈槽局部变量类别（`int<N>`、`float<N>`、bool、ptr、array、struct、void）对照 DWARF（`types.rs`、`dwarf.rs`）；寄存器局部变量没有可匹配的槽位，只计入覆盖率。类别为 `unknown` 的 DWARF 参数永远不可能答对，所以该函数永远不会完美；类别为 `unknown` 的栈槽不计入。返回类别是签名的一部分，但不计入完美判定：大多数工具不导出机器可读的返回类型 | 参数个数、每个参数类别和每个栈槽局部变量都正确 |
| 重编译 | 把输出按打印的原样，用该二进制自己的编译器和编译选项再加上一组固定的宽松选项（GCC 的 `-fpermissive`，以及 Clang 上与之等价的 `-Wno-error=` 列表）进行构建；将其指令与原始指令比较，每个常量、偏移和寄存器都保留比较（`recompile.rs`）。每个结果都记录该指标定义的 id 和进行测量的工具链 | 指令完全相同 |
| Union | GED、Joern GED、类型或重编译中任意一项完美 | |
| Intersection, strict | 所有适用指标都完美；两种图家族上 GED 都为 0；在无需错误恢复即可解析的输出上 GED 为 0 | |
| 含控制流 | 源码含有分支或循环的记录上的完美率。没有控制流的源码与任何没有控制流的输出都匹配，因此这类完美也单独作为 `straight-line` 区间报告。“Union with control flow”是同一批记录上的 Union；主 Union 统计所有记录 | |
| 规模区间 | 每张表都按源码 CFG 节点数划分：straight-line（≤2）、3–5、6–20、21–50、51–100、>100 | |
| 归一化 GED | GED / (源码节点数 + 边数) | 0 |
| 恢复 | 源函数打印的内容与输出打印的内容，用同一个解析器计数（`recovery.rs`）：除 -1、0、1 以外的整数和字符常量；解码转义后的字符串内容；对二进制导入函数的调用，按被调用者以及按（被调用者，参数个数）统计，汇编名（`__asm__("__isoc23_sscanf")`）从翻译单元中读取；成员访问次数。召回率在所有存在源码的记录上计算（没有得分的记录视为什么都没恢复），精确率在已评分的输出上计算 | 召回率和精确率均为 1 |
| 签名组成 | 在有 DWARF 类型的记录中：参数个数、每个参数类别，以及 DWARF 给出时的返回类别 | |
| 调用点 | 未去符号二进制中的直接调用指令与输出中打印的调用（`freshbench callsites`；命令行检查，不写入记录） | 无遗漏、无多余 |
| 形态标签 | 节点过多/过少，多余的 goto/return/三元运算/调用，丢失的 `&&`/`||`，丢失的 switch（`taxonomy.rs`） | |
| 函数边界 | 工具拿不到任何地址，需列出它在去符号二进制中找到的函数；起止位置与未去符号二进制的 `STT_FUNC` 符号和 DWARF 范围比较（`boundaries.rs`）。变体：`as-built` 和 `no-unwind`（`.eh_frame`、`.eh_frame_hdr`、`.ARM.exidx`、`.ARM.extab` 清零，因为它们会暴露精确的函数范围） | 起始位置的精确率/召回率/F1；精确结束和含填充的结束 |

### 状态

每条记录都为 `ged`、`joern_ged`、`types`、`recompile` 和 `strict` 这几个指标分别记录发生了什么
（`crates/freshbench/src/rows.rs` 中的 `MetricStatus`）。所有汇总都只基于这些状态定义：

| 状态 | 含义 |
|---|---|
| `pass` | 已测量且完美。唯一计为完美的状态 |
| `fail` | 已测量但不完美。包括工具自身未能产出可评分结果的情况，以及下界已证明大于 0 的 GED |
| `not_applicable` | 真值在这里没有可测量的内容，对所有工具一视同仁 |
| `not_measured` | 真值或评测在这里没有值（真值缺口，或某个步骤未运行），对所有工具一视同仁 |
| `unknown` | 不精确且下界为 0 的 GED：是否完美尚未确定，从不计为完美 |
| `infrastructure_error` | 失败的是 FreshBench，而不是工具。发布检查会拒绝 |

某个指标若有 `not_measured` 或 `infrastructure_error` 的记录，这些记录绝不计为通过，报告也会把该
指标标记为部分结果。

### 不测量的内容：正确性

GED 只看图的形状。一个打印了错误常量、错误参数或凭空捏造调用的函数也可能得到完美分，而恢复出
缺失的代码反而可能让分数变差。调用点一致性只检查每个调用是否恰好打印一次，不检查参数是否正确。
分数变好不能证明修改是正确的，分数变差也不能证明修改是错误的。

**已提议，尚未实现**：一组衡量逆向工程工具在反编译器之下恢复了什么（调用图、跳转表、交叉引用、
健壮性）的评测赛道，以编译器和链接器元数据为真值，不设综合分，详见
[`docs/rfc-re-tool-tracks.md`](docs/rfc-re-tool-tracks.md)。其中任何内容都不改变现有指标。

## 评测原则

* **不做修补**。每个指标都按打印的原样读取输出。FreshBench 在编译或解析之前，不改写关键字、
  不定义伪类型、不注入声明，也不修复代码。输出若需要一个它自己没有打印的声明，就会编译失败，
  这一点算在打印它的反编译器头上。对所有工具统一提供的只有编译选项（`-w -fpermissive -std=gnu17
  -fno-builtin` 加上该构建自己的选项）和选择被评分函数的规则：取与源码同名的函数，否则取输出中
  唯一定义的函数。
* **必须提供行映射**。每个反编译出的函数都必须附带工具自己的行映射（每一行输出来自哪些指令），
  为了评估类型，还要附带带有 ABI 参数位置和栈槽的变量信息。地址会与该函数的指令核对。没有任何
  有效行映射的输出不予评分。类型只通过这些证据与 DWARF 匹配，从不靠阅读 C 文本。GED 仍然读取
  输出的 C 代码，因为它衡量的正是结构。
* **不偏袒任何工具**。任何工具都没有专属的评分、解析、编译或修复路径。FreshBench 属于
  fission-systems 组织，该组织也在开发 Fission 反编译器，但这并不让 Fission 得到任何特殊待遇。
* **只做静态分析**。基准测试不执行语料库中的二进制文件。唯一的例外是试点动态赛道
  （`docs/rfc-dynamic-analysis.md`）：它只在沙箱中、用固定版本的模拟器运行 `d1` 语料库
  （`"execution": "sandboxed"`）中固定的工作负载，其结果不会进入任何静态表。
* **每条记录都计数**。记录由固定的清单和真值决定。结果缺失、崩溃、超时或解析失败都会作为各自的
  结果保留可见，绝不会算作完美分；所有工具都在同一批记录上比较。
* **一张表只有一个评分器 id**。每条记录都带有产生它的评分器 id：由包版本、评分源码的哈希
  （C 以外的语言还包括语言名及该语言专属文件的哈希）和 GED 预算组成，因此只要得分的计算方式
  有任何变化，id 就会改变（`score.rs`）。混有不同 id 的表、全量评测对比或发布都会被拒绝。
* **诚实去重**。各项目会在文件之间复制代码，所以记录数会夸大不同函数的数量。克隆组会被测量
  （`freshbench duplicates`），去重视图（每个重命名克隆组保留一个函数）与全部记录视图一起发布。
* **基于 LLM 的工具不参与排名**，并且只发布已登记且仍在维护的工具：见[发布](#发布)中的规则。

## GED 的计算方式

* **两边使用同一个 CFG 构建器**。源码和输出都用 tree-sitter-c 解析，并由同一份代码构建，因此
  控制流相同的两段文本会得到相同的图。
  * `&&`、`||` 和 `?:` 被视为控制流，与机器码中一致。
  * 字面量条件会被折叠（`while (1)`、`do {} while (0)`）。
  * `goto`、`break`、`continue` 和 `return;` 是边，而不是块。
  * 对不返回函数的调用终止于 EXIT。
  * 删除空块，合并直线链，丢弃不可达代码。
* **编辑代价**。插入或删除一个节点或一条边的代价为 1。替换节点时，标签（ENTRY、EXIT、block）
  相同代价为 0，否则为 1。
* **搜索**。下界是规模之差。上界来自匈牙利算法的节点分配加确定性的局部搜索。随后分支定界搜索在
  固定的工作量内收紧上界，从不使用时间限制。每条记录都记录 `exact` 和 `lower_bound`。值为 0
  时总是精确的。
* **确定性**。相同的输入在任何机器上都得到逐字节相同的记录。`freshbench determinism` 检查没有
  任何（函数，输出哈希）对出现两个得分。
* **得分缓存**。得分的键由评分器、指标修订版、预算、函数、源码定义指纹和 DWARF 签名以及输出
  哈希组成。只要 CFG 构建器或内置的 rust-joern 发生变化，指标修订版就会改变，因此缓存不会返回
  按旧定义计算的得分。`rescore --cache FILE` 可以在多次运行之间保留缓存。

## 语料库（M2 与已退役的 M1）

| 里程碑 | 语言 | 架构 | 编译器 | 优化级别 | 状态 |
|---|---|---|---|---|---|
| **M2** | Go、C、C++、Rust、Zig、Swift：每种语言一个语料库 | x86-64、AArch64（C：全部四种） | 按语言 | 按语言 | `m2-go`：已发布（[`corpus/m2-go`](corpus/m2-go/README.md)），9 个工具通过资格认定，排行榜已上线（[`ci/leaderboard_runs.json`](ci/leaderboard_runs.json)）。`m2-c`：已发布（[`corpus/m2-c`](corpus/m2-c/README.md)），尚无排行榜。`m2-cpp`（2026-12-04 决定）：构建镜像已固定，尚未资格验证。`m2-rust`、`m2-swift`、`m2-zig`：提议阶段，尚未资格验证（[`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md)） |
| M1（已退役） | C | x86-64, i686, AArch64, ARMv7 (Thumb-2, hard float) | GCC 16.2.0, Clang 23.1.6 | O0 O1 O2 O3 Os O2-noinline | 已发布（[`corpus/m1`](corpus/m1/README.md)）；2026-12-09 冻结（不再 sweep，无排行榜）；2026-12-21 退役，也无样本版块 |
| 之后 | C、C++ | + PE/PDB | + MSVC, MinGW-w64 | | 计划作为语言语料库之后的独立维度 |

如何加入 C++、Rust 和 Go 语料库已在
[`docs/rfc-multilang-corpus.md`](docs/rfc-multilang-corpus.md) 中决定（2026-12-03 通过，其 D4 除外）。
M2 语料库在 [`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md) 中定义：每种语言一个冻结的语料库。
`m2-go` 是首个发布的 M2 语料库：包含 30 个 Go 项目、14,708 个目标（x86-64 与 AArch64 上的 `gc`
`Nl` 和 `default`）、120 个真值文件以及一个样本集（[`corpus/m2-go/sample.jsonl`](corpus/m2-go/sample.jsonl)，
规则 `m2-go-sample-v2`：208 条记录、129 个不同函数、12 个二进制文件）。`m2-c` 是第二个语料库：
30 个 C 项目、214,465 个目标（x86-64、i686、AArch64 与 ARMv7 上 GCC 和 Clang 的 O0、O2、Os）、720 个
真值文件以及一个样本集（[`corpus/m2-c/sample.jsonl`](corpus/m2-c/sample.jsonl)，规则 `m2-c-sample-v2`：
1,448 条记录、532 个不同函数、81 个二进制文件）。M1 保持退役：其数据保留在
固定的 Hugging Face 修订版本（`sjkim1127/freshbench-v2`，20 个项目、285,875 条记录、7,885 个不同
源函数；见 [M1 实际上有多少个函数](corpus/m1/README.md#how-many-functions-this-really-is)）用于溯源，
不再发布排行榜或样本集。为此进行的原始试点构建（[`corpus/pilot-cpp`](corpus/pilot-cpp/README.md)、
[`corpus/pilot-rust`](corpus/pilot-rust/README.md)、[`corpus/pilot-go`](corpus/pilot-go/README.md)）
尚未发布，也不是里程碑。

规则：

* **OSI 许可证源码**。只用带 OSI 许可证的 GitHub 项目。每个项目的许可证文件、SPDX id 和
  提交都随数据集一起发布。GPL 二进制文件与其预处理后的源码和上游提交一起发布。不含恶意软件。
  M2 不设新鲜度截止日期，也不声称其代码未被见过或未被污染。
* **每个二进制文件对应一个确切的工具链**。构建镜像按摘要固定。每条清单条目都记录编译器版本行、
  目标和编译选项。
* **只提供去符号的输入**。反编译器只能看到去符号的副本。名称、地址和类型来自未去符号的原件，
  仅用于评分。
* **只做静态分析**。基准测试不执行语料库中的二进制文件。唯一的例外是试点动态赛道
  （`docs/rfc-dynamic-analysis.md`）：它只在沙箱中、用固定版本的模拟器运行 `d1` 语料库
  （`"execution": "sandboxed"`）中固定的工作负载，其结果不会进入任何静态表。
* **整个矩阵上使用相同的函数**。选择顺序为 sha256(`project/source/name`)，与架构和编译器无关。

语料库文件和结果以固定的修订版存放在 Hugging Face 上（每个 M2 语料库一个数据集，例如
`sjkim1127/freshbench-m2-go`；已退役的 M1 保留在 `sjkim1127/freshbench-v2`）。本仓库只保存
清单、哈希和文档。不使用 Git LFS。

## 发布

GitHub Pages 工作流（[pages](../../actions/workflows/pages.yml)）为每个冻结的语料库各构建一个公开
排行榜，依据是 [`ci/leaderboard_runs.json`](ci/leaderboard_runs.json) 中为该语料库列出的已完成
`evaluate` 运行；该文件按语料库 id 各存一个列表（`{"m1": [], "m2-go": [...]}`）。M1（`m1`）
占用站点根目录，其他语料库位于 `/<id>/`，页面之间有语料库切换链接。列在
[`corpus/retired.json`](corpus/retired.json) 中的语料库什么都不发布：它的列表必须为空，部署会撤下它的
排名，它的样本版块也不发布。M1 自 2026-12-21 起已退役；`m2-go` 已发布在 `/m2-go/`。语料库从不合并：每个语料库都有
自己的表、发布检查、去重视图和记录数。向 `main` 推送且修改了该文件时，会重新构建并部署排行榜。
手动触发时可以为一个语料库提供其他运行 ID。对每个语料库，工作流只下载它固定的目标清单，校验其
SHA-256 摘要，并检查至少有两个已登记的非 LLM 工具对该语料库的每个目标都有记录。显式的失败记录或
不支持记录都算数；缺失的记录无法通过检查。未通过检查的运行列表不会部署任何内容，因此当前已发布的
排名保持不变。

语料库就是目录 `corpus/<id>/`：其中有固定的清单和 `corpus.json`，后者写明语言、数据集修订版本、
qualify-arch 运行、架构、编译器与优化级别、总体规模、页面路径，以及是否有重编译列
（[`ci/corpora.py`](ci/corpora.py)）。发布检查、全量评测和页面都从这里读取一切，因此添加语料库只需
提交这些文件，而不必修改任何脚本。每个 `evaluate` 作业都会在 `provenance.json` 中记录它所运行的
语料库及该语料库清单的摘要；若一张表的作业指向两个语料库，或指向与运行列表不同的语料库，发布检查
会拒绝它。没有重编译列的语料库（所有者决定 M2-D20：首次发布时的非 C 语料库）不发布重编译列，发布
检查也会拒绝它的重编译附属文件。

发布规则：

* 只发布 [`ci/tools.json`](ci/tools.json) 中、在构建页面时其上游仓库在最近 365 天内有过提交的
  工具。不再维护的工具的数据保留在原始结果中，但不发布。
* 基于 LLM 的反编译器不参与排名。语料库是公开的，模型可能已经见过它。
  曾考虑为它们单独设立一个不参与排名的赛道，但已暂缓（所有者决定，2026-12-03）：[`docs/rfc-ai-track.md`](docs/rfc-ai-track.md)。
* 针对整个语料库的结果使用 `report --corpus`，因此分母是语料库，而不是各结果文件的并集。
* 入口处是该函数的编译器克隆（`.constprop`、`.isra`、`.part`：该地址上的符号全是派生名，
  见 `identity::compiler_clone`）的目标，对所有工具都不计入任何指标（所有者决定，
  2026-12-03）。它的记录带 `compiler_clone` 标签写出，并作为发布门禁完整性检查的对象，
  但不进入任何分母（距离、覆盖率、perfect、union 与 intersection 比率），也不获得重编译分数；
  报告在注释中给出它们的数量。
* 去重视图（每个重命名克隆组保留一个函数）与全部记录视图一起发布。

完整重跑一个语料库只需在 `main` 上为该语料库（`corpus`，默认 `m1`）触发一次
[sweep](../../actions/workflows/sweep.yml) 工作流。它会给该提交打标签，从该标签启动所有 `evaluate`
运行；运行结束后，[sweep-collect](../../actions/workflows/sweep-collect.yml) 用同一个检查验证这些
运行。通过检查时，它通过 pages 工作流发布结果，并在一个 issue 中记录运行列表；被拒绝时不发布任何
内容，issue 中会说明原因。同一时间只运行一次全量评测：另一次全量评测的运行尚未结束时，新的不会启动。

输入未变时，固定版本的工具不会重新运行：当工具、其版本和适配器、运行环境、测试框架、二进制文件、
请求的函数和各项限制全部相同时，全量评测会从之前的运行中取出该二进制文件的输出并重新评分。每个
作业的 `provenance.json` 都会注明每份复用输出来自哪次运行，复用的二进制文件的速度数据是当时测得的，
而 Fission 总是重新运行。复用键及其检查位于 [`reuse.rs`](crates/freshbench/src/reuse.rs) 和发布
检查中。

把 `deploy` 设为 false 手动触发时，只会生成供检查的 `leaderboard-preview` 工件。部署排名时，落地页
会把每个已发布的排名绘制成图表。仅当尚未发布任何排名、且 `main` 上的 `site-bootstrap/` 目录发生变化
时，才单独从该目录部署落地页；此时它包含语料库统计和每个已退役语料库的一条说明，不含排名。

## 样本集

M1 的一次全量评测大约需要 20 小时。样本集是 M1 中一个固定的小子集，用于先在几分钟内检查一个工具
（通常是某个反编译器的本地构建）。**它的排名是样本上的排名，绝不是 M1 的排名**：在样本上运行的工具与排行榜一样（按各自已评分行上的平均 GED）
排名，页面标注为“sample set, N rows, M distinct functions — ranked on the sample, not M1's
ranking”；基于全量运行输出重新评分的工具条件不同，不参与排名，仅列出；排行榜的发布检查会拒绝样本结果
（`ci/leaderboard_gate.py`），而且一个工具在样本上的数字很难说明它在 M1 上的数字。它的运行开销、其他工具的重新评分、它在网站上的版块，
以及可选的回归检查，见 [`docs/sample-set.md`](docs/sample-set.md)。
M1 已退役（2026-12-21）：其样本版块不再发布（样本发布检查会拒绝已退役语料库的样本），
`rotating-sample.yml` 也不再抽取它的轮换样本。样本文件和下面的命令仍然可用。

* **构成**。[`corpus/m1/sample.jsonl`](corpus/m1/sample.jsonl)：48 个二进制文件中的 910 条记录
  （786 个不同函数，去掉重命名克隆副本后为 784 个），M1 的 48 个构建（4 种架构 x 2 种编译器 x
  6 个级别）各取一个二进制文件，来自 18 个项目。规则 `m1-sample-v1`（全文见
  `crates/freshbench/src/sample.rs`）：
  1. 至少有 60 个被选函数的二进制文件才有资格入选；
  2. 每个构建取一个二进制文件：（构建，项目）对按 sha256(`m1-sample-v1/unit/<build>/<project>`)
     排序，在该构建尚未填满且该项目被使用不足 3 次时选取；选中的是该项目中被选函数最多的二进制文件；
  3. 在其中，属于某个重命名克隆组的副本函数被搁置，其余函数按源码 CFG 规模区间（`bands.rs`）
     分组，每个区间按配额（straight-line 2、3-5 4、6-20 6、21-50 4、51-100 2、>100 2）保留
     sha256(`m1-sample-v1/function/<build>/<project>/<source>/<name>`) 最小的函数。

  不读取任何工具的输出或得分，因此样本无法针对某个工具调优。规模是一种折中：工具对每个二进制文件
  启动一次（上次全量评测的平均值：Ghidra ~25 s、angr ~35 s、rev.ng ~12 min；Fission ~2.5 s），
  因此 48 个二进制文件对快速的工具只需几分钟，对 Ghidra 或 angr 需要几十分钟，对 rev.ng 则需要
  数小时；而每个二进制文件 20 条记录，是仍能填满每个规模区间的最少数量。项目 CDP8 没有包含 60 个
  被选函数的二进制文件，因此不在样本中。
* <a id="sample-biases"></a>**解读数字之前需要了解的偏差**。
  * *规模区间*。固定配额使大型函数的权重高于 M1，而直线型函数的权重低于 M1。按源码 CFG 节点数
    划分的记录占比，M1 与样本对比如下（M1 的数据来自全量评测 a3615ac00 中五个项目的 17,990 条
    x86-64 记录，这是手头唯一有源码图的记录；整个 M1 尚未测量）：

    | 区间 | M1（5 个项目，x86-64） | 样本 |
    |---|---:|---:|
    | straight-line (<=2) | 43.5% | 10.5% |
    | 3-5 | 19.8% | 21.1% |
    | 6-20 | 29.7% | 31.6% |
    | 21-50 | 5.9% | 21.1% |
    | 51-100 | 0.9% | 9.7% |
    | >100 | 0.2% | 5.9% |

    因此样本的完美率和平均距离不是 M1 的数值：样本以较难的函数为主。可以在样本上比较不同工具，
    或者比较一个工具与它自己的基线；切勿把它当作对 M1 的估计。
  * *大型程序*。每个构建取被选函数最多的二进制文件，并要求至少 60 个，这使得在每个构建中大型程序
    （项目的主程序或库）都比小工具更占优势。
  * *缺席的项目*。CDP8 没有包含 60 个被选函数的二进制文件。Matroska-Org__foundation-source 在全部
    48 个构建中都有资格，它缺席只是因为在每个项目 3 次的上限填满其他构建之前，哈希顺序一直没有轮到
    它；20 个项目中有 18 个入选，具体是哪些由哈希决定，而不是人为判断。
  * *每个二进制文件的记录很少*（最多 20 条）：按二进制文件和按项目的差异噪声很大。
* **固定且可复现**。该文件记录了语料库修订版和清单哈希。`freshbench sample generate` 可以从下载的
  M1 重新生成它；当 `FRESHBENCH_M1_ROOT` 指向一份下载时，测试
  `checked_in_sample_regenerates_byte_for_byte` 会执行重新生成（只需所选二进制文件的源码），并且
  无论如何都会将该文件与其自身的文件头和清单进行核对。
* **只下载需要的部分**（约 100 MB，而不是 13 GB）：

  ```bash
  S=corpus/m1/sample.jsonl; REV=15b6f2c52c379cf9361f22edaa75886602e5e1ff
  fetch() { while read -r p; do [ -f "data/m1/$p" ] || curl -fL --create-dirs -o "data/m1/$p" \
      "https://huggingface.co/datasets/sjkim1127/freshbench-v2/resolve/$REV/m1/$p"; done; }
  target/release/freshbench sample files $S | fetch                       # truth, binaries
  target/release/freshbench sample files $S --corpus data/m1 | fetch      # and sources
  ```
* **运行一个工具**。该命令构建一个只包含样本目标、结构与语料库相同的根目录，在其上运行常规的
  `decompile` 命令（同样的适配器，没有任何新东西），再用常规评分器（`rescore`）评分。对于相同的
  反编译输出，得到的记录与完整运行的记录相同（已在真实记录上核对）。但输出本身可能与完整运行不同，
  因为只向工具请求样本中的函数（每个二进制文件约 20 个），而不是全部被选函数（最多 300 个）：

  ```bash
  target/release/freshbench sample run data/m1 --tool fission \
      --fission-cli ../Fission/target/quick-release/fission_cli --resource-root ../Fission/utils
  target/release/freshbench sample run data/m1 --tool ghidra --jobs 3 --adapter "$PWD/adapters/ghidra/run"   # the FB_ADAPTER ci/setup_tool.sh gives
  ```

  结果写入 `sample-run/`：`rows/<tool>.jsonl` 和 `report/index.html`（由 `SAMPLE.json` 标记该目录
  为样本）。准备好上次全量评测的 `eval-*` 工件并加上 `--others sweep/`，即可在旁边看到由同一个
  评分器重新评分的其他工具结果（[详情](docs/sample-set.md#next-to-other-tools)）。

## 真值工件

`freshbench truth build` 一次性写出语料库的真值（源码图、DWARF 签名、标识、指令索引摘要），形成
一个按内容寻址、并对照语料库清单验证的工件。`rescore --truth` 读取它，而不是为每个工具重新构建
真值（记录逐字节相同）；`report --corpus --truth` 会为没有任何工具尝试过的函数提供源码图，而不是
让它保持未测量。格式、规则、测量结果以及如何发布和固定它，见
[docs/truth-artifact.md](docs/truth-artifact.md)。

## 改进目标：`freshbench gaps`

```bash
target/release/freshbench rescore <dataset> --tool <tool> --out rows/<tool>.jsonl
target/release/freshbench gaps <dir-with-rows> --tool <tool> --json gaps.json
```

对每个函数，把该工具与同一条记录上的所有其他工具进行比较：

* **reachable（可达）**：另一个反编译器在同一个去符号二进制文件上得到了 GED 0，而这个工具没有。
  这说明源码的形状是可以恢复的。
* **gap（差距）**：该工具的 GED 减去其他工具中最好的 GED。
* **no score（无得分）**：其他工具有得分，而该工具没有可评分的输出。

结果按规模区间、结果类型和形态标签分组，并附带示例记录，最差的排在前面。这些是相似度上的差距，
不是正确性缺陷。在据此动手之前，请先检查输出。

## 全量评测与速度

针对一个开发中的反编译器的质量迭代流程：

```bash
target/release/freshbench sweep run data/m1 --cli <decompiler-cli> --repo <repo> --label main
target/release/freshbench sweep report runs/main
target/release/freshbench sweep diff runs/main runs/fix
```

* `run` 写出 `runs/<label>/`，其中包含 `meta.json`（CLI sha256、提交、评分器 id、函数集 id、
  耗时）、每个二进制文件一个检查点，以及 `rows.jsonl`。中断的运行会从检查点恢复；用不同的 CLI 或
  函数集恢复会被拒绝。
* 崩溃或超时的调用会被二分，直到失败的函数被单独隔离出来；该二进制文件的其他函数保留各自的输出。
* `diff` 先比较输出哈希。输出相同时不比较得分。由不同评分器评分的运行会被拒绝比较。

每次工具运行都在 Rust 中计时：墙钟时间、进程树的 CPU 时间和峰值常驻内存。在工具之间比较时，
应当看 CPU 时间。

```bash
target/release/freshbench speed results/ boundaries/
```

反编译的开销远大于评分。得分缓存预热后，前后对比只需重新评分输出发生变化的记录。

## 目录结构

| 路径 | 内容 |
|---|---|
| [`crates/freshbench/`](crates/freshbench/) | 评分器和命令行工具（Rust） |
| [`crates/rust-joern/`](crates/rust-joern/) | 内置的 rust-joern（Apache-2.0）；见其 `VENDORED.md` |
| [`adapters/`](adapters/) | 反编译器适配器及其约定 |
| [`corpus/`](corpus/) | 固定的语料库清单和摘要 |
| [`selection/`](selection/) | 候选项目枚举和项目列表 |
| [`ci/`](ci/) | 工具版本固定、工具登记表、资格验证和检查脚本 |
| [`docs/`](docs/) | DecBench 兼容性审计；[提议中的逆向工具完整性赛道](docs/rfc-re-tool-tracks.md)（RFC，尚未实现）；[AI 反编译器赛道](docs/rfc-ai-track.md)（RFC，已暂缓）；[M2 语料库](docs/rfc-m2-corpus.md)（`m2-go` 与 `m2-c` 已发布，`m2-cpp` 已决定，其余提议中）；[全球逆向工具目录](docs/re-tool-catalog.md)（发现清单，尚未测量） |
| [`.github/workflows/`](.github/workflows/) | 测试、资格验证、评测、Pages |
| [`assets/`](assets/) | 标志（`logo.svg`） |

本 README 另有[英文版](README.md)和[韩文版](README.ko.md)。以英文版为准：修改本文件时，须在同一个
拉取请求中同步修改全部三个文件，`ci/test_readme_i18n.py` 会检查三者的结构、命令和链接是否一致。

## 前人工作与许可证

FreshBench 的指标家族沿用 [DecBench](https://github.com/Noelo-Lab/decbench)（Noelo-Lab）：与源码
之间的控制流图编辑距离、对照 DWARF 的类型恢复、重编译字节匹配，以及各项完美得分的 Union。实现是
独立的，没有使用任何 DecBench 代码。对于第二种 CFG 家族，它内置了
[rust-joern](https://github.com/Noelo-Lab/rust-joern)（Apache-2.0），但用 FreshBench 的 GED 对其
图进行评分，因此其得分不是 DecBench 得分。DecBench 的维护者于 2026-11-25 同意了对其指标设计的
这种复用，并提出了一个我们始终遵守的要求：如实对待重复问题。DecBench 发现的评分缺陷逐一对照本
实现进行跟踪，每项的状态和回归测试记录在
[`docs/decbench-compatibility-audit.md`](docs/decbench-compatibility-audit.md) 中。

署名信息见 [`NOTICE`](NOTICE)。

测试框架：Apache-2.0（[`LICENSE`](LICENSE)）。语料库文件沿用各项目自身的许可证。
