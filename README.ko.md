<p align="center">
  <img src="assets/logo.svg" width="112" height="112" alt="FreshBench 로고: 눈금이 이진수처럼 읽히는 자 위에서, 중괄호 사이로 새싹이 자라는 모양">
</p>

<h1 align="center">FreshBench</h1>

<p align="center"><a href="README.md">English</a> | <b>한국어</b> | <a href="README.zh-CN.md">简体中文</a></p>

<p align="center"><b>언어마다 고정된 코퍼스 하나를 두는 정적 다중 언어 디컴파일러 벤치마크(M2).</b><br>
첫 게시 M2 코퍼스: <code>m2-go</code>(대상 14,708개 · Go 프로젝트 30개 · x86-64, AArch64 · gc)</p>

<p align="center">
  <a href="https://github.com/fission-systems/freshbench/actions/workflows/test.yml"><img src="https://github.com/fission-systems/freshbench/actions/workflows/test.yml/badge.svg" alt="test"></a>
  <a href="https://bench.fission-systems.dev"><img src="https://img.shields.io/badge/leaderboard-bench.fission--systems.dev-1f9d55" alt="Leaderboard: bench.fission-systems.dev"></a>
  <a href="https://huggingface.co/datasets/sjkim1127/freshbench-m2-go"><img src="https://img.shields.io/badge/dataset-Hugging_Face-0f766e" alt="Dataset on Hugging Face"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache-2.0"></a>
</p>

<p align="center"><b><a href="https://bench.fission-systems.dev">리더보드</a></b> · <b><a href="#동작-방식">동작 방식</a></b> · <b><a href="corpus/m2-go/README.md">M2 Go 코퍼스</a></b> · <b><a href="https://huggingface.co/datasets/sjkim1127/freshbench-m2-go">데이터셋</a></b> · <b><a href="https://github.com/fission-systems/freshbench/issues">이슈</a></b></p>

FreshBench는 정적 디컴파일러 벤치마크입니다. 디컴파일러의 출력이 원래 함수와
얼마나 가까운지 측정하고, 각 디컴파일러가 어디를 개선할 수 있는지 보여 줍니다.
출력이 올바른지는 측정하지 않습니다.

각 M2 마일스톤은 Go(`m2-go`)부터 시작해 언어마다 고정된 OSI 라이선스 코퍼스를
하나씩 구축합니다([`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md)). 신선도 컷오프는
두지 않으므로 M2 코드가 미공개·비오염이라고 주장하지 않습니다. FreshBench는 정답(ground
truth)과 지표를 자체적으로 갖추고 있으며, Rust로 작성되어
[`crates/freshbench`](crates/freshbench/)에 있습니다.

> **현황 (2026-12-29):** 채점기, CFG 빌더, GED·타입·재컴파일 지표, `gaps`, 매니페스트는
> 구현과 테스트를 마쳤습니다. 현재 활성 라인은 M2입니다. `m2-go`는 게시되었고
> ([`corpus/m2-go`](corpus/m2-go/README.md)), 도구 9개가 자격을 갖췄으며 `evaluate` 실행 24개로
> 리더보드가 운영 중입니다([`ci/leaderboard_runs.json`](ci/leaderboard_runs.json)). `m2-c`
> ([`corpus/m2-c`](corpus/m2-c/README.md))는 게시되었고 아직 리더보드가 없습니다. `m2-cpp`
> ([`corpus/m2-cpp`](corpus/m2-cpp/README.md))는 규칙이 결정되고 빌드 이미지가 고정되었으며
> 아직 자격 검증 전입니다. `m2-rust`([`corpus/m2-rust`](corpus/m2-rust/README.md)),
> `m2-swift`([`corpus/m2-swift`](corpus/m2-swift/README.md)),
> `m2-zig`([`corpus/m2-zig`](corpus/m2-zig/README.md))는 제안 단계입니다. 이전 C 코퍼스
> M1([`corpus/m1`](corpus/m1/README.md))은 2026-12-21에 운영이 종료되었고
> ([`corpus/retired.json`](corpus/retired.json)), 데이터는 출처 확인을 위해 고정된 Hugging Face
> 리비전(`sjkim1127/freshbench-v2`)에 그대로 남습니다.

## 목차

- [동작 방식](#동작-방식)
- [FreshBench와 DecBench](#freshbench와-decbench)
- [빠른 시작](#빠른-시작)
- [측정하는 것과 측정하지 않는 것](#측정하는-것과-측정하지-않는-것)
- [정책](#정책)
- [GED 계산 방식](#ged-계산-방식)
- [코퍼스 (M2 및 운영 종료된 M1)](#코퍼스-m2-및-운영-종료된-m1)
- [공개](#공개)
- [샘플 세트](#샘플-세트)
- [정답 아티팩트](#정답-아티팩트)
- [개선 목표](#개선-목표-freshbench-gaps)
- [스윕과 속도](#스윕과-속도)
- [디렉터리 구성](#디렉터리-구성)
- [선행 연구와 라이선스](#선행-연구와-라이선스)

## 동작 방식

```mermaid
flowchart LR
  corpus["코퍼스<br/>스트립된/스트립되지 않은 바이너리,<br/>소스 · manifest verify"]
  truth["정답<br/>truth build / verify:<br/>소스 그래프, DWARF"]
  decompile["decompile<br/>도구마다 어댑터 하나,<br/>출력은 있는 그대로"]
  score["채점<br/>rescore: GED · Joern GED · 타입<br/>recompile: 바이트 일치"]
  rows["행<br/>함수·도구·빌드마다<br/>하나씩"]
  boundaries["boundaries<br/>별도 트랙: 주소 없이<br/>찾아낸 함수"]
  report["report · gaps · speed"]
  corpus --> truth --> score
  corpus --> decompile --> score --> rows --> report
  corpus --> boundaries --> report
```

* 디컴파일러는 스트립된 바이너리만 봅니다. 어댑터는 도구가 출력한 내용을 그대로,
  도구 자신의 라인 매핑과 함께 돌려줍니다.
* 정답은 소스와 스트립되지 않은 바이너리에서 얻으며 채점에만 씁니다. `truth build`가
  이를 한 번 아티팩트로 기록하면 `rescore --truth`가 그것을 읽고, 아티팩트가 없으면
  `rescore`가 직접 만듭니다. 코퍼스 바이너리는 하나도 실행하지 않습니다.
* `rescore`가 출력을 채점하고, `recompile`이 바이트 일치 지표를 더합니다. 함수 경계는
  별도 트랙입니다. `boundaries`는 도구에 주소를 주지 않으며, 그 결과는 함수별 행과 따로
  보관되다가 보고서에서 나란히 표시됩니다.
* 분모는 코퍼스 매니페스트와 정답이 정합니다. 모든 행은 남습니다. 출력이 없거나,
  크래시했거나, 파싱할 수 없으면 사라지는 대신 perfect가 아닌 행으로 남습니다.
* 공개하려면 등록된 비LLM 도구가 둘 이상 있고, 각 도구가 모든 대상에 대해 행을 갖고
  있어야 합니다([공개](#공개)).

## FreshBench와 DecBench

FreshBench의 지표 계열은 [DecBench](https://github.com/Noelo-Lab/decbench)를 따릅니다.
소스와의 제어 흐름 그래프 편집 거리, DWARF 대비 타입 복원, 재컴파일 바이트 일치,
그리고 perfect 점수들의 Union입니다. 나머지는 FreshBench 고유의 것입니다.

| | FreshBench |
|---|---|
| 코드 | Rust로 독립 구현했으며 DecBench 코드를 쓰지 않습니다. Joern 방식의 CFG는 벤더링한 [rust-joern](https://github.com/Noelo-Lab/rust-joern)에서 가져오지만 FreshBench의 GED로 채점하므로, 그 점수는 DecBench 점수가 아닙니다 |
| 코퍼스 | 신선도 컷오프 없는 언어별 M2 OSI 라이선스 코퍼스, Go부터 시작(`m2-go`: 프로젝트 30개, 대상 14,708개, x86-64·AArch64). 운영 종료된 M1 C 코퍼스는 DecBench 함수 대부분을 토큰 핑거프린트로 제외([M1이 실제로 몇 개의 함수인지](corpus/m1/README.md#how-many-functions-this-really-is))([코퍼스](#코퍼스-m2-및-운영-종료된-m1)) |
| 순위 | GED 거리, 커버리지, 함수 경계로 순위를 매깁니다. perfect 비율과 나머지 지표는 보여 주기만 하고 순위에는 쓰지 않습니다 |
| 근거 | 모든 함수에 도구 자신의 라인 매핑이 있어야 합니다. 타입은 이 근거를 통해서만 맞추며, C 텍스트를 읽어서 맞추지 않습니다 |
| 알려진 결함 | DecBench가 찾아낸 채점 결함을 이 구현에 대해 하나씩 추적하며, 각각의 상태와 회귀 테스트를 [`docs/decbench-compatibility-audit.md`](docs/decbench-compatibility-audit.md)에 기록합니다 |

출처 표기에 관한 자세한 내용은 [선행 연구와 라이선스](#선행-연구와-라이선스)에 있습니다.

## 빠른 시작

```bash
cargo build --release --locked -p freshbench
target/release/freshbench --help

# Check the corpus you downloaded against the pinned manifest
target/release/freshbench manifest verify data/m2-go corpus/m2-go/manifest.jsonl.gz
```

디컴파일러 하나를 몇 분 안에 시험해 보려면 [샘플 세트](#샘플-세트)부터 시작하세요.
내려받은 코퍼스에서 도구 하나를 전부 평가하는 과정은 디컴파일, 채점, 보고서 생성
순서입니다. 어댑터별로 필요한 환경은 [`adapters/README.md`](adapters/README.md)에
설명되어 있습니다.

```bash
target/release/freshbench decompile data/m2-go --tool ghidra --adapter "$PWD/adapters/ghidra/run"
target/release/freshbench rescore data/m2-go --tool ghidra --out rows/ghidra.jsonl
target/release/freshbench report rows --out site --corpus data/m2-go
```

테스트와 린트(저장소 루트에서 실행하며, [`AGENTS.md`](AGENTS.md) 참고):

```bash
cargo fmt -p freshbench --check
cargo clippy --locked -p freshbench --all-targets -- -D warnings
cargo test --locked -p freshbench
```

개발자는 `cargo xtask doctor`, `cargo xtask check`, `cargo xtask test`로 기존 도구를
하나의 CLI에서 실행할 수 있습니다. 로컬 벤치마크, 검증, 기계 판독용 실행 계획은
[개발 작업](docs/xtask.md)을 참고하세요.

지원하는 최소 Rust 버전은 1.90입니다(`Cargo.toml`의 `rust-version`).

**선택 사항: 오류 보고.** `--features sentry`로 빌드하면 패닉을 Sentry로 보고할 수
있으며, 실행 시 `FRESHBENCH_SENTRY=1`과 `SENTRY_DSN`이 모두 설정된 경우에만
보고합니다. 측정은 이 기능을 끈 상태에서 이루어집니다. `FRESHBENCH_SENTRY`,
`FISSION_SENTRY`, `SENTRY_DSN` 중 하나라도 설정되어 있으면 `decompile`, `boundaries`,
`sweep run`은 시작을 거부합니다. 보고서에 담길 수 있는 것과 절대 담기지 않는 것은
[`docs/telemetry.md`](docs/telemetry.md)에 있습니다.

## 측정하는 것과 측정하지 않는 것

**측정하는 것:** 출력이 소스에 얼마나 가까운지, 그리고 바이너리와의 정적 일치 신호.

### 순위 지표와 보조 지표

| | 지표 | 보고하는 값 |
|---|---|---|
| 순위 | 소스와의 GED 거리 | 도구가 채점받은 행에 대한 평균, 중앙값, 0인 행의 수 |
| 순위 | 커버리지 | 도구가 채점받은 행의 비율. 별도로 순위를 매김 |
| 순위 | 함수 경계 | 도구가 스스로 찾은 함수의 시작 F1과 정확한 끝. 언와인드 테이블이 있을 때와 없을 때 |
| 보고 | 속도 | CPU 시간, 벽시계 시간, 최대 메모리. 순위 지표 옆에 표시 |
| 보조 | perfect 비율, Joern GED, 타입, 재컴파일(바이트 일치), 복원(상수, 문자열, 임포트 함수 호출, 멤버 접근) | 표시하지만 순위에는 쓰지 않음 |

점수가 없는 행은 거리에 반영하지 않습니다. 그런 행에 소스 그래프 크기(노드 수와 간선 수의
합, 즉 빈 출력까지의 거리)를 매기면, 소스에서 그보다 먼 어떤 출력보다도 실패하는 쪽이
점수가 좋아집니다. 실제로 스윕 a3615ac00에서 x86_64 프로젝트 5개를 보면 도구마다 채점된
행의 8-15%가 그런 경우였습니다(#78). 그래서 거리는 항상 커버리지와 나란히 표시하고,
모든 도구가 채점받은 행, 즉 모든 도구에 공통인 함수들에 대해서도 따로 보여 줍니다.
쉬운 함수만 출력하는 도구는 거리에서는 순위가 높게 나오지만, 커버리지와 공통 행에서
그 사실이 드러납니다.

### 지표 정의

| 지표 | 비교 대상 | perfect |
|---|---|---|
| GED | 출력의 CFG 대 소스 함수의 CFG. 둘 다 FreshBench의 단일 CFG 빌더(`cfg.rs`)로 만듭니다 | 0 |
| Joern GED | 같은 비교를 Joern의 기본 블록 CFG(벤더링한 rust-joern, `joern.rs`)에서 수행하고, 같은 GED 엔진으로 채점합니다. 출력은 관대하게 파싱하며, rust-joern이 함수 안에서 오류를 보고한 행에는 `joern_parse_recovered`가 붙습니다. 보고서에서 `parse_recovered`처럼 세고, 어떤 상태도 바꾸지 않습니다 | 0 |
| 타입 | ABI 위치별 매개변수 타입 클래스와 스택 슬롯 지역 변수 클래스(`int<N>`, `float<N>`, bool, ptr, array, struct, void)를 DWARF와 비교합니다(`types.rs`, `dwarf.rs`). 레지스터 지역 변수는 맞출 슬롯이 없으므로 커버리지로만 셉니다. DWARF 매개변수의 클래스가 `unknown`이면 절대 맞을 수 없으므로 그 함수는 perfect가 될 수 없고, `unknown` 클래스의 스택 슬롯은 제외합니다. 반환 클래스는 시그니처의 일부일 뿐 perfect 판정에는 들어가지 않습니다. 대부분의 도구가 기계가 읽을 수 있는 반환 타입을 내보내지 않기 때문입니다 | 인자 개수, 모든 매개변수 클래스, 모든 스택 슬롯 지역 변수가 맞음 |
| 재컴파일 | 출력을 출력된 그대로, 바이너리 자신의 컴파일러와 플래그에 고정된 관대한 플래그 묶음 하나(GCC의 `-fpermissive`, Clang에는 그와 같은 `-Wno-error=` 목록)를 더해 빌드합니다. 그 명령어를 원본의 명령어와 비교하며, 모든 상수, 변위, 레지스터를 그대로 비교합니다(`recompile.rs`). 각 결과는 지표 정의의 id와 측정한 툴체인을 기록합니다 | 명령어 단위로 동일 |
| Union | GED, Joern GED, 타입, 재컴파일 중 하나라도 perfect | |
| Intersection, strict | 적용 가능한 모든 지표가 perfect. 두 그래프 계열 모두에서 GED 0. 오류 복구 없이 파싱된 출력에서 GED 0 | |
| 제어 흐름 있음 | 소스에 분기나 루프가 있는 행에 대한 perfect 비율. 제어 흐름이 없는 소스는 제어 흐름이 없는 어떤 출력과도 일치하므로, 그런 perfect는 별도의 `straight-line` 구간으로도 보고합니다. "Union with control flow"는 같은 행들에 대한 Union이며, 대표 Union은 모든 행을 셉니다 | |
| 크기 구간 | 모든 표를 소스 CFG 노드 수로 나눕니다: straight-line(≤2), 3–5, 6–20, 21–50, 51–100, >100 | |
| 정규화 GED | GED / (소스 노드 수 + 간선 수) | 0 |
| 복원 | 소스 함수가 출력하는 것과 출력 결과가 출력하는 것을 같은 파서로 셉니다(`recovery.rs`): -1, 0, 1을 제외한 정수 및 문자 상수, 이스케이프를 해석한 문자열 내용, 바이너리가 임포트하는 함수 호출(피호출자별, 그리고 (피호출자, 인자 개수)별. 어셈블러 이름(`__asm__("__isoc23_sscanf")`)은 TU에서 읽음), 멤버 접근 횟수. 재현율은 소스가 있는 모든 행(점수가 없는 행은 아무것도 복원하지 못한 것으로 봄)에 대해, 정밀도는 채점된 출력에 대해 계산합니다 | 재현율과 정밀도 1 |
| 시그니처 구성 요소 | DWARF 타입이 있는 행 중에서: 매개변수 개수(인자 개수), 모든 매개변수 클래스, DWARF가 제공하는 경우 반환 클래스 | |
| 호출 지점 | 스트립되지 않은 바이너리의 직접 호출 명령어 대 출력된 호출(`freshbench callsites`. 행에 들어가지 않는 CLI 점검) | 누락 없음, 초과 없음 |
| 형태 태그 | 노드 과다/과소, 불필요한 goto/return/삼항 연산자/호출, 사라진 `&&`/`||`, 사라진 switch(`taxonomy.rs`) | |
| 함수 경계 | 도구는 주소를 받지 않고, 스트립된 바이너리에서 찾은 함수를 나열합니다. 시작과 끝을 스트립되지 않은 바이너리의 `STT_FUNC` 심볼 및 DWARF 범위와 비교합니다(`boundaries.rs`). 변형: `as-built`와 `no-unwind`(`.eh_frame`, `.eh_frame_hdr`, `.ARM.exidx`, `.ARM.extab`을 0으로 채움. 이 섹션들이 정확한 함수 범위를 드러내기 때문) | 시작의 정밀도/재현율/F1, 정확한 끝과 패딩 포함 끝 |

### 상태

모든 행은 `ged`, `joern_ged`, `types`, `recompile`, `strict` 각 지표에 대해 무슨 일이
있었는지를 기록합니다(`crates/freshbench/src/rows.rs`의 `MetricStatus`). 집계는 이
상태로만 정의됩니다.

| 상태 | 의미 |
|---|---|
| `pass` | 측정했고 perfect. perfect로 세는 유일한 상태 |
| `fail` | 측정했지만 perfect가 아님. 도구가 채점 가능한 결과를 내지 못한 경우와, 하한이 0보다 크다고 증명된 GED를 포함 |
| `not_applicable` | 정답에 이곳에서 측정할 대상이 없음. 모든 도구에 똑같이 적용 |
| `not_measured` | 정답이나 평가에 값이 없음(정답의 공백, 또는 실행되지 않은 단계). 모든 도구에 똑같이 적용 |
| `unknown` | 정확하지 않고 하한이 0인 GED. perfect인지 아닌지 결정되지 않았으며, perfect로 세지 않음 |
| `infrastructure_error` | 도구가 아니라 FreshBench가 실패함. 공개 게이트가 거부 |

`not_measured`나 `infrastructure_error` 행이 있는 지표는 그 행에서 절대 통과로 세지
않으며, 보고서는 그 지표를 부분 결과로 표시합니다.

### 측정하지 않는 것: 정확성

GED는 그래프의 형태만 봅니다. 잘못된 상수, 잘못된 인자, 지어낸 호출을 출력한 함수도
perfect를 받을 수 있고, 빠진 코드를 되살리면 오히려 점수가 나빠질 수 있습니다. 호출 지점
일치는 각 호출이 한 번씩 출력되었는지만 확인할 뿐, 인자가 맞는지는 확인하지 않습니다.
점수가 좋아졌다고 그 변경이 옳다는 증거가 되지 않고, 나빠졌다고 틀렸다는 증거도 되지
않습니다.

**제안 단계, 미구현:** 리버스 엔지니어의 도구가 디컴파일러 아래 단계에서 복원하는 것(호출
그래프, 점프 테이블, 상호 참조, 견고성)을 컴파일러와 링커 메타데이터를 정답으로 삼아,
합산 점수 없이 측정하는 트랙들이 [`docs/rfc-re-tool-tracks.md`](docs/rfc-re-tool-tracks.md)에
설명되어 있습니다. 그 문서는 현재의 지표를 전혀 바꾸지 않습니다.

## 정책

* **보정 없음.** 모든 지표는 출력을 출력된 그대로 읽습니다. FreshBench는 컴파일하거나
  파싱하기 전에 키워드를 바꾸거나, 의사 타입을 정의하거나, 선언을 끼워 넣거나, 코드를
  고치지 않습니다. 출력하지 않은 선언이 필요한 출력은 컴파일에 실패하며, 그 책임은 그것을
  출력한 디컴파일러에게 돌아갑니다. 모든 도구에 똑같이 주는 입력은 컴파일러 플래그
  (`-w -fpermissive -std=gnu17
  -fno-builtin`에 빌드 자체의 플래그를 더한 것)와 채점할 함수를 고르는 규칙뿐입니다.
  소스와 이름이 같은 함수를 고르고, 없으면 출력에 정의된 유일한 함수를 고릅니다.
* **라인 매핑 필수.** 디컴파일된 모든 함수에는 도구 자신의 라인 매핑(각 출력 줄이 어떤
  명령어에서 나왔는지)이 있어야 하고, 타입을 위해서는 ABI 인자 위치와 스택 슬롯이 붙은
  변수 정보도 있어야 합니다. 주소는 해당 함수의 명령어와 대조해 검사합니다. 유효한 라인
  매핑이 하나도 없는 출력은 채점하지 않습니다. 타입은 오직 이 근거를 통해서만 DWARF와
  맞추며, C 텍스트를 읽어서 맞추지 않습니다. 다만 GED는 구조를 측정하는 지표이므로 출력의
  C 코드를 읽습니다.
* **편애 없음.** 어떤 도구에도 전용 채점, 파싱, 컴파일, 보정 경로를 두지 않습니다.
  FreshBench는 Fission 디컴파일러를 함께 개발하는 fission-systems 조직의 소유이지만,
  그렇다고 Fission이 특별 대우를 받지는 않습니다.
* **정적 분석만.** 벤치마크는 코퍼스 바이너리를 실행하지 않습니다. 유일한 예외는 파일럿 동적 트랙
  (`docs/rfc-dynamic-analysis.md`)입니다. 이 트랙은 `d1` 코퍼스(`"execution": "sandboxed"`)에 고정된
  워크로드만, 샌드박스 안의 고정된 에뮬레이터로 실행하며, 그 결과는 정적 표에 들어가지 않습니다.
* **모든 행이 집계됩니다.** 행은 고정된 매니페스트와 정답이 정합니다. 결과 누락, 크래시,
  타임아웃, 파싱 실패는 각각의 결과로 보이게 남으며 절대 perfect 점수가 되지 않습니다.
  모든 도구는 같은 행에서 비교합니다.
* **표 하나에 채점기 id 하나.** 모든 행에는 그 행을 만든 채점기의 id가 붙습니다. 패키지
  버전, 채점 소스의 해시(C 이외의 언어라면 언어와 그 언어 전용 파일의 해시도), GED 예산으로
  이루어지므로, 점수 계산 방식이 바뀌면 id도 바뀝니다(`score.rs`). id가 섞인 표, 스윕
  비교, 공개는 거부됩니다.
* **정직한 중복 제거.** 프로젝트들은 파일 사이에서 코드를 복사하므로, 행 수는 서로 다른
  함수의 수보다 많아 보입니다. 클론 그룹을 측정하고(`freshbench duplicates`), 중복을
  제거한 뷰(이름만 바뀐 클론 그룹마다 함수 하나)를 전체 행 뷰 옆에 함께 공개합니다.
* **LLM 기반 도구는 순위에 넣지 않으며**, 등록되고 유지 관리되는 도구만 공개합니다.
  [공개](#공개)의 규칙을 참고하세요.

## GED 계산 방식

* **양쪽에 같은 CFG 빌더.** 소스와 출력을 모두 tree-sitter-c로 파싱하고 같은 코드로
  그래프를 만들므로, 제어 흐름이 같은 두 텍스트는 같은 그래프가 됩니다.
  * `&&`, `||`, `?:`는 기계어에서처럼 제어 흐름으로 다룹니다.
  * 리터럴 조건은 접습니다(`while (1)`, `do {} while (0)`).
  * `goto`, `break`, `continue`, `return;`은 블록이 아니라 간선입니다.
  * 반환하지 않는 함수의 호출은 EXIT에서 끝납니다.
  * 빈 블록은 제거하고, 일직선 연결은 합치며, 도달할 수 없는 코드는 버립니다.
* **편집 비용.** 노드나 간선 하나를 넣거나 지우는 비용은 1입니다. 노드 치환 비용은
  레이블(ENTRY, EXIT, block)이 같으면 0, 다르면 1입니다.
* **탐색.** 하한은 크기 차이입니다. 상한은 헝가리안 노드 할당에 결정적 지역 탐색을 더해
  구합니다. 이어서 분기 한정 탐색이 고정된 작업량 안에서 상한을 좁히며, 시간 제한은 쓰지
  않습니다. 행마다 `exact`와 `lower_bound`를 기록합니다. 값이 0이면 항상 정확한 값입니다.
* **결정적.** 입력이 같으면 어느 머신에서든 바이트 단위로 같은 행이 나옵니다.
  `freshbench determinism`은 (함수, 출력 해시) 쌍 하나에 점수가 둘 이상 붙지 않았는지
  확인합니다.
* **점수 캐시.** 점수의 키는 채점기, 지표 리비전, 예산, 함수, 소스 정의 핑거프린트와 DWARF
  시그니처, 출력 해시입니다. 지표 리비전은 CFG 빌더나 벤더링한 rust-joern이 바뀔 때마다
  바뀌므로, 캐시가 예전 정의로 계산한 점수를 돌려주는 일은 없습니다. `rescore --cache FILE`로
  실행 사이에 캐시를 유지할 수 있습니다.

## 코퍼스 (M2 및 운영 종료된 M1)

| 마일스톤 | 언어 | 아키텍처 | 컴파일러 | 최적화 | 상태 |
|---|---|---|---|---|---|
| **M2** | Go, C, C++, Rust, Zig, Swift: 언어마다 코퍼스 하나 | x86-64, AArch64(C는 네 가지 모두) | 언어별 | 언어별 | `m2-go`: 게시됨([`corpus/m2-go`](corpus/m2-go/README.md)), 도구 9개 자격 통과, 리더보드 운영 중([`ci/leaderboard_runs.json`](ci/leaderboard_runs.json)). `m2-c`: 게시됨([`corpus/m2-c`](corpus/m2-c/README.md)), 리더보드는 아직 없음. `m2-cpp`(2026-12-04 결정): 빌드 이미지 고정, 자격 검증 전. `m2-rust`, `m2-swift`, `m2-zig`: 제안 단계, 자격 검증 전([`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md)) |
| M1(운영 종료) | C | x86-64, i686, AArch64, ARMv7 (Thumb-2, hard float) | GCC 16.2.0, Clang 23.1.6 | O0 O1 O2 O3 Os O2-noinline | 공개됨([`corpus/m1`](corpus/m1/README.md)). 2026-12-09 동결(더 이상 스윕하지 않음, 리더보드 없음). 2026-12-21 운영 종료, 샘플 섹션도 없음 |
| 이후 | C, C++ | + PE/PDB | + MSVC, MinGW-w64 | | 언어 코퍼스 다음의 별도 축으로 계획 |

C++, Rust, Go 코퍼스를 추가하는 방법은
[`docs/rfc-multilang-corpus.md`](docs/rfc-multilang-corpus.md)에서 결정되었습니다(2026-12-03 승인, 그 D4 제외).
M2 코퍼스는 [`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md)에서 정의하며 언어마다 동결된 코퍼스 하나씩
둡니다. `m2-go`는 첫 번째로 게시된 M2 코퍼스로, Go 프로젝트 30개, 대상 14,708개(x86-64와 AArch64의
`gc` `Nl`·`default`), 정답 파일 120개, 샘플 세트([`corpus/m2-go/sample.jsonl`](corpus/m2-go/sample.jsonl),
규칙 `m2-go-sample-v2`: 행 208개, 서로 다른 함수 129개, 바이너리 12개)를 포함합니다. `m2-c`는 두 번째
코퍼스로, C 프로젝트 30개, 대상 214,465개(x86-64, i686, AArch64, ARMv7에서 GCC·Clang의 O0, O2, Os),
정답 파일 720개, 샘플 세트([`corpus/m2-c/sample.jsonl`](corpus/m2-c/sample.jsonl), 규칙 `m2-c-sample-v2`:
행 1,448개, 서로 다른 함수 532개, 바이너리 81개)를 포함합니다. M1은 운영이 종료된
상태로 유지됩니다. 데이터는 출처 확인을 위해 고정된 Hugging Face 리비전(`sjkim1127/freshbench-v2`, 프로젝트
20개, 행 285,875개, 서로 다른 소스 함수 7,885개. [M1이 실제로 몇 개의 함수인지](corpus/m1/README.md#how-many-functions-this-really-is)
참고)에 남아 있으며, 리더보드와 샘플 세트는 게시하지 않습니다. 이를 위한 원시 파일럿 빌드
([`corpus/pilot-cpp`](corpus/pilot-cpp/README.md), [`corpus/pilot-rust`](corpus/pilot-rust/README.md),
[`corpus/pilot-go`](corpus/pilot-go/README.md))는 공개되지 않았으며 마일스톤이 아닙니다.

규칙:

* **OSI 라이선스 소스.** OSI 라이선스를 가진 GitHub 프로젝트만 씁니다. 각
  프로젝트의 라이선스 파일, SPDX id, 커밋이 데이터셋과 함께 배포됩니다. GPL 바이너리는
  전처리된 소스와 업스트림 커밋을 함께 배포합니다. 악성 코드는 없습니다. M2는 신선도
  컷오프를 두지 않으며 코드가 미공개·비오염이라고 주장하지 않습니다.
* **바이너리마다 정확히 하나의 툴체인.** 빌드 이미지는 다이제스트로 고정합니다. 매니페스트
  항목마다 컴파일러 버전 줄, 타깃, 플래그를 기록합니다.
* **입력은 스트립된 바이너리뿐.** 디컴파일러는 스트립된 사본만 봅니다. 이름, 주소, 타입은
  스트립되지 않은 원본에서 가져오며 채점에만 씁니다.
* **정적 분석만.** 벤치마크는 코퍼스 바이너리를 실행하지 않습니다. 유일한 예외는 파일럿 동적 트랙
  (`docs/rfc-dynamic-analysis.md`)입니다. 이 트랙은 `d1` 코퍼스(`"execution": "sandboxed"`)에 고정된
  워크로드만, 샌드박스 안의 고정된 에뮬레이터로 실행하며, 그 결과는 정적 표에 들어가지 않습니다.
* **매트릭스 전체에서 같은 함수.** 선택 순서는 sha256(`project/source/name`)이며,
  아키텍처와 컴파일러에 영향을 받지 않습니다.

코퍼스 파일과 결과는 Hugging Face에 고정된 리비전으로 올라가 있습니다(M2 코퍼스마다
데이터셋 하나, 예: `sjkim1127/freshbench-m2-go`. 운영 종료된 M1은 `sjkim1127/freshbench-v2`).
이 저장소에는 매니페스트, 해시, 문서만 있습니다. Git LFS는 쓰지 않습니다.

## 공개

GitHub Pages 워크플로([pages](../../actions/workflows/pages.yml))는 고정된 코퍼스마다 하나씩
공개 리더보드를 만듭니다. 각 리더보드는 [`ci/leaderboard_runs.json`](ci/leaderboard_runs.json)에
그 코퍼스 몫으로 나열된, 완료된 `evaluate` 실행으로 만들어지며, 이 파일은 코퍼스 id마다 목록을
하나씩 가집니다(`{"m1": [], "m2-go": [...]}`). M1(`m1`)은 사이트 루트를 차지하고, 다른
코퍼스는 `/<id>/`에 있으며, 둘 사이를 오가는 전환 링크가 붙습니다.
[`corpus/retired.json`](corpus/retired.json)에 오른 코퍼스는 아무것도 게시하지 않습니다. 그 목록은
비어 있어야 하고, 배포는 그 순위를 내리며, 그 샘플 섹션은 게시되지 않습니다. M1은 2026-12-21부터
운영이 종료되었고, `m2-go`가 `/m2-go/`에 게시되어 있습니다. 코퍼스는 절대 합치지 않습니다.
각 코퍼스는 자기 표, 게이트, 중복 제거 뷰, 행 수를 따로 가집니다. `main`에 이 파일을 바꾸는 푸시가
들어오면 리더보드를 다시 빌드해 배포합니다. 수동 디스패치로 한 코퍼스의 다른 실행 ID를 넘길 수도
있습니다. 워크플로는 코퍼스마다 그 코퍼스의 고정된 대상 매니페스트만 내려받아 SHA-256 다이제스트를
검증하고, 등록된 비LLM 도구가 둘 이상 그 코퍼스의 모든 대상에 대해 행을 갖고 있는지 확인합니다.
명시적인 실패 행이나 미지원 행은 인정되지만, 아예 없는 행은 게이트를 통과하지 못합니다. 게이트를
통과하지 못한 실행 목록은 아무것도 배포하지 않으므로, 현재 공개된 순위들은 그대로 유지됩니다.

코퍼스는 `corpus/<id>/` 디렉터리입니다. 고정된 매니페스트와 `corpus.json`이 들어 있고,
`corpus.json`은 언어, 데이터셋 리비전, qualify-arch 실행, 아키텍처, 컴파일러와 최적화 수준,
모집단 크기, 페이지 경로, 재컴파일 열의 유무를 적습니다([`ci/corpora.py`](ci/corpora.py)).
게이트, 스윕, 페이지는 모든 것을 여기서 읽으므로, 코퍼스는 스크립트를 고치지 않고 이 파일들을
커밋해서 추가합니다. 모든 `evaluate` 작업은 자기가 돌린 코퍼스와 그 코퍼스의 매니페스트
다이제스트를 `provenance.json`에 기록하고, 게이트는 작업들이 두 코퍼스를 가리키거나 실행 목록과
다른 코퍼스를 가리키는 표를 거부합니다. 재컴파일 열이 없는 코퍼스(소유자 결정 M2-D20: 첫 공개
시점의 비C 코퍼스)는 재컴파일 열을 공개하지 않으며, 게이트는 그 코퍼스의 재컴파일 부속 파일을
거부합니다.

공개 규칙:

* [`ci/tools.json`](ci/tools.json)에 있는 도구 중, 페이지를 빌드하는 시점에 업스트림
  저장소에 최근 365일 이내의 커밋이 있는 도구만 공개합니다. 유지 관리되지 않는 도구의 수치는
  원시 결과에는 남지만 공개되지 않습니다.
* LLM 기반 디컴파일러는 순위에 넣지 않습니다. 코퍼스가 공개되어 있어 모델이 이를 보았을 수
  있기 때문입니다.
  이들을 위한 별도의, 순위에 들어가지 않는 트랙도 검토했으나 보류되었습니다(소유자 결정,
  2026-12-03): [`docs/rfc-ai-track.md`](docs/rfc-ai-track.md).
* 코퍼스 전체에 대한 결과는 `report --corpus`를 사용하므로, 분모는 결과 파일들의 합집합이
  아니라 코퍼스입니다.
* 진입점에 함수의 컴파일러 클론(`.constprop`, `.isra`, `.part`: 그 주소의 심볼이 모두
  파생 이름이며, `identity::compiler_clone` 참고)이 있는 대상은 모든 도구에 대해 어떤
  지표에도 들어가지 않습니다(소유자 결정, 2026-12-03). 그 행은 `compiler_clone` 태그로
  기록되고 게이트의 완전성 검사 대상이지만, 모든 분모(거리, 커버리지, perfect, union,
  intersection 비율)에서 빠지고 재컴파일 점수도 받지 않으며, 보고서는 그 수를 주석으로 셉니다.
* 중복을 제거한 뷰(이름만 바뀐 클론 그룹마다 함수 하나)를 전체 행 뷰 옆에 함께 공개합니다.

한 코퍼스 전체를 다시 돌리려면 `main`에서 그 코퍼스를 지정해(`corpus`, 기본값 `m1`)
[sweep](../../actions/workflows/sweep.yml) 워크플로를 한 번 디스패치하면 됩니다. 이 워크플로는
커밋에 태그를 달고 그 태그에서 모든 `evaluate` 실행을 시작하며, 실행이 끝나면
[sweep-collect](../../actions/workflows/sweep-collect.yml)가 같은 게이트로 결과를 확인합니다.
게이트를 통과하면 pages 워크플로로 공개하고 실행 목록을 이슈에 기록합니다. 거부되면 아무것도
공개하지 않고, 이슈에 그 이유를 남깁니다. 스윕은 한 번에 하나만 돕니다. 다른 스윕의 실행이 끝나지
않았으면 새 스윕은 시작하지 않습니다.

입력이 바뀌지 않았다면 고정된 도구를 다시 실행하지 않습니다. 도구, 그 버전과 어댑터, 실행
환경, 하네스, 바이너리, 요청한 함수, 제한값이 모두 같으면 스윕은 이전 실행에서 그 바이너리의
출력을 가져와 다시 채점합니다. 각 작업의 `provenance.json`에는 재사용한 출력마다 어느 실행에서
왔는지가 기록되고, 재사용한 바이너리의 속도 수치는 당시 측정한 값이며, Fission은 항상 새로
실행합니다. 키와 그 검사는 [`reuse.rs`](crates/freshbench/src/reuse.rs)와 공개 게이트에
있습니다.

`deploy`를 false로 두고 수동 디스패치하면 확인용 `leaderboard-preview` 아티팩트만
만들어집니다. 순위를 배포할 때는 게시된 순위마다 랜딩 페이지에 그래프로 그립니다. 랜딩 페이지만
배포하는 것은 아직 게시된 순위가 없고 `main`에서 `site-bootstrap/` 디렉터리가 바뀔 때이며, 그곳에서
배포됩니다. 그때는 코퍼스 통계와 운영이 종료된 코퍼스마다 안내문 하나를 담고 순위는 담지 않습니다.

## 샘플 세트

M1 전체 스윕은 약 20시간이 걸립니다. 샘플 세트는 M1의 작고 고정된 일부로, 도구 하나
(보통 디컴파일러의 로컬 빌드)를 먼저 몇 분 안에 점검하는 용도입니다.
**그 순위는 샘플의 순위이며, M1의 순위가 결코 아닙니다.** 샘플에서 실행한 도구는 리더보드와
같이(각자 채점된 행의 평균 GED로) 순위를 매기고, 페이지에는 "sample set, N rows, M distinct
functions — ranked on the sample, not M1's ranking"이라는 표시가 붙습니다. 스윕 출력을 다시 채점한
도구는 같은 조건이 아니므로 순위 없이 나열하고, 리더보드 공개 게이트는 샘플 결과를 거부하며
(`ci/leaderboard_gate.py`), 샘플에서의 수치는 M1에서의 수치를 거의 말해 주지 않습니다. 실행 비용, 다른 도구의 재채점, 사이트의 샘플
섹션, 선택 사항인 회귀 게이트는 [`docs/sample-set.md`](docs/sample-set.md)에 설명되어 있습니다.
M1은 운영이 종료되었습니다(2026-12-21). 그 샘플 섹션은 더 이상 게시되지 않으며(샘플 공개 게이트가
운영이 종료된 코퍼스의 샘플을 거부합니다), `rotating-sample.yml`은 더 이상 그 순환 샘플을 뽑지
않습니다. 샘플 파일과 아래 명령은 그대로 동작합니다.

* **구성.** [`corpus/m1/sample.jsonl`](corpus/m1/sample.jsonl): 바이너리 48개에 들어 있는
  행 910개(서로 다른 함수 786개, 이름만 바뀐 클론 사본을 빼면 784개). M1의 빌드 48개
  (아키텍처 4 x 컴파일러 2 x 수준 6)마다 바이너리 하나씩이며, 프로젝트 18개에서 나왔습니다.
  규칙 `m1-sample-v1`(전문은 `crates/freshbench/src/sample.rs`):
  1. 선택된 함수가 60개 이상인 바이너리만 대상이 됩니다.
  2. 빌드마다 바이너리 하나를 고릅니다. (빌드, 프로젝트) 쌍을
     sha256(`m1-sample-v1/unit/<build>/<project>`) 순으로 정렬하고, 빌드가 아직 채워지지
     않았고 그 프로젝트가 3번 미만으로 쓰였을 때 가져갑니다. 그 프로젝트에서 선택된 함수가
     가장 많은 바이너리가 뽑힙니다.
  3. 그 바이너리에서 이름만 바뀐 클론 그룹의 사본인 함수는 따로 빼고, 나머지는 소스 CFG
     크기 구간(`bands.rs`)에 나눈 뒤, 각 구간은 정해진 수(straight-line 2, 3-5 4, 6-20 6,
     21-50 4, 51-100 2, >100 2)만큼 sha256(`m1-sample-v1/function/<build>/<project>/<source>/<name>`)
     값이 가장 작은 함수를 남깁니다.

  어떤 도구의 출력이나 점수도 읽지 않으므로, 샘플을 특정 도구에 맞출 수 없습니다.
  크기는 절충의 결과입니다. 도구는 바이너리마다 한 번씩 시작하므로(지난 스윕 평균으로
  Ghidra ~25 s, angr ~35 s, rev.ng ~12 min, Fission ~2.5 s), 바이너리 48개는 빠른 도구에게는
  몇 분, Ghidra나 angr에는 수십 분, rev.ng에는 몇 시간이 걸립니다. 한편 바이너리당 20행은
  모든 크기 구간을 채울 수 있는 최소한의 수입니다. CDP8 프로젝트에는 선택된 함수가 60개인
  바이너리가 없어서 샘플에 들어 있지 않습니다.
* <a id="sample-biases"></a>**수치를 읽기 전에 알아야 할 편향.**
  * *크기 구간.* 고정된 할당량 때문에 M1에 비해 큰 함수의 비중은 높고 straight-line 함수의
    비중은 낮습니다. 소스 CFG 노드 수에 따른 행의 비율을 M1과 샘플로 비교하면 다음과
    같습니다(M1 쪽은 스윕 a3615ac00에서 프로젝트 다섯 개의 x86-64 행 17,990개로 구했으며,
    소스 그래프가 확보된 행은 이것뿐입니다. M1 전체는 측정하지 않았습니다).

    | 구간 | M1 (프로젝트 5개, x86-64) | 샘플 |
    |---|---:|---:|
    | straight-line (<=2) | 43.5% | 10.5% |
    | 3-5 | 19.8% | 21.1% |
    | 6-20 | 29.7% | 31.6% |
    | 21-50 | 5.9% | 21.1% |
    | 51-100 | 0.9% | 9.7% |
    | >100 | 0.2% | 5.9% |

    따라서 샘플의 perfect 비율과 평균 거리는 M1의 값이 아닙니다. 샘플은 더 어려운 함수가
    주를 이룹니다. 샘플에서는 도구끼리, 또는 한 도구를 자신의 기준선과 비교하세요. M1의
    추정치로 읽어서는 안 됩니다.
  * *큰 프로그램.* 빌드마다 선택된 함수가 가장 많은 바이너리를 고르고 최소 60개를 요구하므로,
    모든 빌드에서 작은 도구보다 큰 프로그램(프로젝트의 주 바이너리나 라이브러리)이 유리합니다.
  * *빠진 프로젝트.* CDP8에는 선택된 함수가 60개인 바이너리가 없습니다.
    Matroska-Org__foundation-source는 48개 빌드 모두에서 대상이 되지만, 프로젝트당 상한 3이
    다른 빌드를 채우기 전에 해시 순서가 이 프로젝트에 닿지 않았기 때문에 빠졌을 뿐입니다.
    프로젝트 20개 중 18개가 들어 있으며, 어느 것이 들어갔는지는 판단이 아니라 해시의
    결과입니다.
  * *바이너리당 행이 적음*(최대 20): 바이너리별, 프로젝트별 차이에는 잡음이 많습니다.
* **고정되어 있고 재현 가능.** 파일에는 코퍼스 리비전과 매니페스트 해시가 기록되어 있습니다.
  `freshbench sample generate`는 내려받은 M1에서 이 파일을 다시 만듭니다. 테스트
  `checked_in_sample_regenerates_byte_for_byte`는 `FRESHBENCH_M1_ROOT`가 내려받은 M1을
  가리키면 재생성까지 수행하고(선택된 바이너리의 소스만 있으면 충분), 그렇지 않더라도 항상
  파일을 자신의 헤더 및 매니페스트와 대조합니다.
* **필요한 것만 내려받기**(13 GB 대신 약 100 MB):

  ```bash
  S=corpus/m1/sample.jsonl; REV=15b6f2c52c379cf9361f22edaa75886602e5e1ff
  fetch() { while read -r p; do [ -f "data/m1/$p" ] || curl -fL --create-dirs -o "data/m1/$p" \
      "https://huggingface.co/datasets/sjkim1127/freshbench-v2/resolve/$REV/m1/$p"; done; }
  target/release/freshbench sample files $S | fetch                       # truth, binaries
  target/release/freshbench sample files $S --corpus data/m1 | fetch      # and sources
  ```
* **도구 하나 실행하기.** 이 명령은 샘플 대상만 담은, 코퍼스와 같은 구조의 루트를 만들고,
  그 위에서 일반 `decompile` 명령(같은 어댑터, 새로운 것 없음)을 실행한 뒤 일반 채점기
  (`rescore`)로 채점합니다. 디컴파일 출력이 같다면 행은 전체 실행에서 얻는 행과 같습니다(실제
  행으로 확인함). 다만 출력 자체는 전체 실행과 다를 수 있습니다. 도구에게 선택된 함수 전부
  (최대 300개)가 아니라 샘플의 함수(바이너리당 약 20개)만 요청하기 때문입니다.

  ```bash
  target/release/freshbench sample run data/m1 --tool fission \
      --fission-cli ../Fission/target/quick-release/fission_cli --resource-root ../Fission/utils
  target/release/freshbench sample run data/m1 --tool ghidra --jobs 3 --adapter "$PWD/adapters/ghidra/run"   # the FB_ADAPTER ci/setup_tool.sh gives
  ```

  결과는 `sample-run/`에 저장됩니다: `rows/<tool>.jsonl`과 `report/index.html`
  (`SAMPLE.json`이 이 디렉터리가 샘플임을 표시합니다). 지난 스윕의 `eval-*` 아티팩트를 두고
  `--others sweep/`을 더하면, 같은 채점기로 재채점한 다른 도구의 결과를 옆에 함께 볼 수
  있습니다([자세히](docs/sample-set.md#next-to-other-tools)).

## 정답 아티팩트

`freshbench truth build`는 코퍼스의 정답(소스 그래프, DWARF 시그니처, 식별 정보, 명령어 인덱스
다이제스트)을 한 번만 기록해, 코퍼스 매니페스트로 검증되는 콘텐츠 주소 기반 아티팩트로
만듭니다. `rescore --truth`는 도구마다 정답을 다시 만드는 대신 이 아티팩트를 읽고(행은 바이트
단위로 같음), `report --corpus --truth`는 어떤 도구도 시도하지 않은 함수를 측정되지 않은 채로
두는 대신 그 소스 그래프를 부여합니다. 형식, 규칙, 측정값, 그리고 공개하고 고정하는 방법은
[docs/truth-artifact.md](docs/truth-artifact.md)에 있습니다.

## 개선 목표: `freshbench gaps`

```bash
target/release/freshbench rescore <dataset> --tool <tool> --out rows/<tool>.jsonl
target/release/freshbench gaps <dir-with-rows> --tool <tool> --json gaps.json
```

함수마다 해당 도구를 같은 행의 다른 모든 도구와 비교합니다.

* **reachable(도달 가능):** 다른 디컴파일러는 같은 스트립된 바이너리에서 GED 0을 받았는데 이
  도구는 그러지 못했습니다. 소스의 형태를 복원할 수 있다는 뜻입니다.
* **gap(격차):** 이 도구의 GED에서 다른 도구 중 가장 좋은 GED를 뺀 값입니다.
* **no score(점수 없음):** 다른 도구는 채점받았는데 이 도구에는 채점할 것이 없습니다.

결과는 크기 구간, 결과 유형, 형태 태그별로 묶이며, 가장 나쁜 것부터 예시 행과 함께
보여 줍니다. 이는 유사도의 격차이지 정확성 결함이 아닙니다. 하나를 고치기 전에 반드시 출력을
직접 살펴보세요.

## 스윕과 속도

개발 중인 디컴파일러 하나를 위한 품질 개선 루프입니다.

```bash
target/release/freshbench sweep run data/m1 --cli <decompiler-cli> --repo <repo> --label main
target/release/freshbench sweep report runs/main
target/release/freshbench sweep diff runs/main runs/fix
```

* `run`은 `runs/<label>/`에 `meta.json`(CLI sha256, 커밋, 채점기 id, 함수 집합 id, 소요
  시간), 바이너리마다 체크포인트 하나, `rows.jsonl`을 씁니다. 중단된 실행은 체크포인트에서
  이어서 진행합니다. 다른 CLI나 다른 함수 집합으로 이어 가려 하면 거부합니다.
* 크래시하거나 타임아웃된 호출은 실패하는 함수가 혼자 남을 때까지 이분하여, 그 바이너리의
  나머지 함수는 출력을 유지합니다.
* `diff`는 먼저 출력 해시를 비교합니다. 출력이 같으면 점수를 비교하지 않습니다. 서로 다른
  채점기로 채점한 실행은 비교를 거부합니다.

모든 도구 실행은 Rust에서 시간을 잽니다. 벽시계 시간, 프로세스 트리의 CPU 시간, 최대 상주
메모리입니다. 도구끼리 비교할 때는 CPU 시간을 보세요.

```bash
target/release/freshbench speed results/ boundaries/
```

디컴파일은 채점보다 훨씬 비쌉니다. 점수 캐시가 채워져 있으면 변경 전후 비교에서 출력이 바뀐
행만 다시 채점합니다.

## 디렉터리 구성

| 경로 | 내용 |
|---|---|
| [`crates/freshbench/`](crates/freshbench/) | 채점기와 CLI(Rust) |
| [`crates/rust-joern/`](crates/rust-joern/) | 벤더링한 rust-joern(Apache-2.0). `VENDORED.md` 참고 |
| [`adapters/`](adapters/) | 디컴파일러 어댑터와 그 계약 |
| [`corpus/`](corpus/) | 고정된 코퍼스 매니페스트와 다이제스트 |
| [`selection/`](selection/) | 후보 열거와 프로젝트 목록 |
| [`ci/`](ci/) | 도구 고정 버전, 도구 레지스트리, 자격 검증 및 게이트 스크립트 |
| [`docs/`](docs/) | DecBench 호환성 감사, [제안된 RE 도구 완전성 트랙](docs/rfc-re-tool-tracks.md)(RFC, 미구현), [AI 디컴파일러 트랙](docs/rfc-ai-track.md)(RFC, 보류), [M2 코퍼스](docs/rfc-m2-corpus.md)(`m2-go`·`m2-c` 게시, `m2-cpp` 결정, 나머지 제안), [전역 RE 도구 카탈로그](docs/re-tool-catalog.md)(탐색 목록, 측정 없음) |
| [`.github/workflows/`](.github/workflows/) | 테스트, 자격 검증, 평가, Pages |
| [`assets/`](assets/) | 로고(`logo.svg`) |

이 README는 [영어](README.md)와 [중국어 간체](README.zh-CN.md)로도 제공됩니다. 기준은
영어판입니다. 이 파일을 바꿀 때는 같은 풀 리퀘스트에서 세 파일을 모두 고쳐야 하며,
`ci/test_readme_i18n.py`가 구조, 명령, 링크가 서로 일치하는지 검사합니다.

## 선행 연구와 라이선스

FreshBench의 지표 계열은 [DecBench](https://github.com/Noelo-Lab/decbench)(Noelo-Lab)를
따릅니다. 소스와의 제어 흐름 그래프 편집 거리, DWARF 대비 타입 복원, 재컴파일 바이트 일치,
그리고 perfect 점수들의 Union입니다. 구현은 독립적이며 DecBench 코드를 전혀 쓰지 않습니다.
두 번째 CFG 계열을 위해 [rust-joern](https://github.com/Noelo-Lab/rust-joern)(Apache-2.0)을
벤더링하지만, 그 그래프는 FreshBench의 GED로 채점하므로 그 점수는 DecBench 점수가 아닙니다.
DecBench 메인테이너는 2026-11-25에 지표 설계의 이러한 재사용에 동의하면서 한 가지를
요청했고, 우리는 이를 지킵니다. 중복에 대해 정직할 것. DecBench가 찾아낸 채점 결함은 이
구현에 대해 하나씩 추적하며, 각각의 상태와 회귀 테스트를
[`docs/decbench-compatibility-audit.md`](docs/decbench-compatibility-audit.md)에 기록합니다.

출처 표기는 [`NOTICE`](NOTICE)를 참고하세요.

하네스: Apache-2.0([`LICENSE`](LICENSE)). 코퍼스 파일은 각 프로젝트의 라이선스를 따릅니다.
