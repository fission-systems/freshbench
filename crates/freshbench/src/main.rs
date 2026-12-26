use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use freshbench::{bands, callsites, cfg, csyntax, headroom, manifest, rows, score};

#[cfg(feature = "sentry")]
mod telemetry;

#[derive(Parser)]
#[command(
    name = "freshbench",
    version,
    about = "FreshBench: decompiler benchmark with its own ground truth, metrics and improvement targets"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Unranked D1/D2/D5 comparison for independently selected non-C targets.
    ResearchCompare {
        binary: PathBuf,
        #[arg(long)]
        entry: u64,
        #[arg(long)]
        language: String,
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        compiler_record: PathBuf,
        #[arg(long)]
        function: Option<String>,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        evidence: Option<PathBuf>,
        /// Explicit independent confirmation of normal x86-64 SysV ABI.
        #[arg(long)]
        sysv: bool,
        #[arg(long, default_value = "/usr/bin/gcc")]
        gcc: PathBuf,
    },
    /// Experimental D1: compare two isolated unsigned-int C functions (JSON).
    DataFlow {
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Experimental D5: static comparison under the x86-64 SysV integer ABI.
    SemanticEquivalence {
        binary: PathBuf,
        #[arg(long)]
        function: String,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long, default_value = "/usr/bin/gcc")]
        gcc: PathBuf,
    },
    /// Score one decompiled function against its source function (JSON).
    Score {
        /// Preprocessed translation unit holding the source definition.
        #[arg(long)]
        source: PathBuf,
        /// Decompiler output for the function.
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        function: String,
    },
    /// Experimental D2: compare declared layout of the first pointer argument.
    TypeLayout {
        binary: PathBuf,
        #[arg(long)]
        entry: u64,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        evidence: Option<PathBuf>,
    },
    /// Print the CFG FreshBench builds for a function in a C file (JSON).
    Cfg {
        file: PathBuf,
        #[arg(long)]
        function: String,
    },
    /// Score a tool's decompiled code in a dataset tree with FreshBench's metrics (native rows, JSON lines).
    Rescore {
        root: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        out: PathBuf,
        /// Only the first N source TUs (in path order).
        #[arg(long)]
        limit_tus: Option<usize>,
        #[arg(long, default_value_t = freshbench::ged::DEFAULT_BUDGET)]
        budget: u64,
        /// content-addressed score cache (JSON lines; created if missing, new entries appended)
        #[arg(long)]
        cache: Option<PathBuf>,
        /// only these arch-qualified builds (`gcc-O0`, `aarch64-gcc-O0`; comma list)
        #[arg(long, value_delimiter = ',')]
        builds: Vec<String>,
        /// read the ground truth from this artifact (`truth build`) instead of
        /// rebuilding it; the rows are the same bytes. A target the artifact
        /// lacks, or another scorer's artifact, is an error.
        #[arg(long, requires = "truth_digest")]
        truth: Option<PathBuf>,
        /// the artifact's `digest` as `corpus/m1/README.md` pins it; required
        /// with --truth, because everything inside an artifact can be rewritten
        /// consistently and only a digest from outside proves which one it is
        #[arg(long, requires = "truth", value_parser = parse_sha256)]
        truth_digest: Option<String>,
        /// only the binaries of this shard `K/N` (see `decompile --shard`)
        #[arg(long)]
        shard: Option<freshbench::shard::Shard>,
    },
    /// Eligible functions of one build directory (build.json, tu_log.jsonl, i/, bin/).
    Eligible {
        build_dir: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long, value_delimiter = ',')]
        submodules: Vec<String>,
        /// JSON list of token fingerprints to exclude
        #[arg(long)]
        exclude: Option<PathBuf>,
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Select rows for every build of a project, strip, and write the prepared tree.
    Prepare {
        #[arg(long)]
        project: String,
        /// directory holding <compiler>-<config>/ build outputs
        #[arg(long)]
        builds: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, value_delimiter = ',')]
        submodules: Vec<String>,
        #[arg(long)]
        exclude: Option<PathBuf>,
        #[arg(long, default_value_t = 300)]
        select: usize,
        #[arg(long, default_value = "/opt/llvm/bin/llvm-strip")]
        strip_tool: PathBuf,
        /// comma list of <compiler>-<config> builds
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// count eligible functions only (qualification pre-check), write nothing but the summary
        #[arg(long)]
        count_only: bool,
        /// `selection/<corpus>/rule.json`: the rows are the ones it allows
        /// (its cap per build, by function band when its strata say so) instead
        /// of the first `--select`; also writes `code-bytes.json`
        #[arg(long, conflicts_with_all = ["select", "count_only"])]
        rule: Option<PathBuf>,
        /// JSON list of renamed fingerprints (`fingerprints --renamed`) that are
        /// never rows
        #[arg(long, requires = "rule")]
        exclude_renamed: Option<PathBuf>,
    },
    /// Token fingerprints of every function defined in the C files under a directory
    /// (to exclude another corpus's functions from selection). Sorted JSON list.
    Fingerprints {
        dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// renamed fingerprints instead (`duplicates`' level `renamed`: a
        /// consistently renamed copy has the same one), for `prepare
        /// --exclude-renamed`
        #[arg(long)]
        renamed: bool,
    },
    /// Source-level clone audit of the selected functions (exact copies,
    /// consistently renamed copies, and copies with other literals); JSON.
    Duplicates {
        root: PathBuf,
        /// one architecture only
        #[arg(long)]
        arch: Option<String>,
        /// groups listed per level
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// also count selected functions defined in this corpus's .c/.i files
        #[arg(long)]
        against: Option<PathBuf>,
    },
    /// Run a decompiler on every prepared build under ROOT (stripped binaries,
    /// selected addresses); writes ROOT/results/<tool>/<build>/<project>/records.jsonl.gz.
    Decompile {
        root: PathBuf,
        /// fission, or any name with --adapter
        #[arg(long)]
        tool: String,
        /// fission_cli path (tool fission)
        #[arg(long)]
        fission_cli: Option<PathBuf>,
        #[arg(long)]
        resource_root: Option<PathBuf>,
        /// adapter command following the script contract (other tools)
        #[arg(long, num_args = 1.., allow_hyphen_values = true)]
        adapter: Vec<String>,
        #[arg(long, default_value_t = 1800)]
        binary_timeout_s: u64,
        #[arg(long, default_value_t = 300)]
        function_timeout_s: u64,
        /// only these arch-qualified builds (`gcc-O0`, `aarch64-gcc-O0`; comma list)
        #[arg(long, value_delimiter = ',')]
        builds: Vec<String>,
        /// binaries decompiled at once (each one a separate tool process)
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        /// only the binaries of shard `K/N` (a hash of build, project and
        /// binary decides): the sweep runs N jobs of a slow tool, each inside
        /// the job's deadline. `rescore` takes the same value.
        #[arg(long)]
        shard: Option<freshbench::shard::Shard>,
        /// Unix time (seconds) by which every call must have ended: whatever
        /// is not decompiled by then is recorded as a timeout. For a CI job
        /// with a hard limit, so a slow tool is charged, not left without rows.
        #[arg(long)]
        deadline: Option<u64>,
        /// from `reuse context`: record each binary's reuse key, and take
        /// outputs with an equal key from --reuse-from (never for fission)
        #[arg(long)]
        reuse_context: Option<PathBuf>,
        /// downloaded `eval-*` artifacts of earlier runs
        #[arg(long)]
        reuse_from: Vec<PathBuf>,
    },
    /// Function boundary track: each tool lists the functions it finds in every
    /// stripped binary under ROOT (no addresses given); compared with the
    /// unstripped binary's symbols and DWARF. Writes one JSON line per binary.
    Boundaries {
        root: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        fission_cli: Option<PathBuf>,
        #[arg(long)]
        resource_root: Option<PathBuf>,
        #[arg(long, num_args = 1.., allow_hyphen_values = true)]
        adapter: Vec<String>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 1800)]
        binary_timeout_s: u64,
        #[arg(long, value_delimiter = ',')]
        builds: Vec<String>,
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        /// only the binaries of shard `K/N` (see `decompile --shard`)
        #[arg(long)]
        shard: Option<freshbench::shard::Shard>,
        /// as-built (stripped binary as shipped) or no-unwind (unwind tables removed)
        #[arg(long, default_value = "as-built")]
        variant: String,
        /// Unix time (seconds) by which every call must have ended; a binary
        /// not listed by then is recorded as a timeout.
        #[arg(long)]
        deadline: Option<u64>,
        /// from `reuse context`: record each binary's reuse key, and take
        /// function lists with an equal key from --reuse-from (never for fission)
        #[arg(long, requires = "found_out")]
        reuse_context: Option<PathBuf>,
        /// downloaded `bound-*` artifacts of earlier runs
        #[arg(long)]
        reuse_from: Vec<PathBuf>,
        /// file for each binary's reuse key and function list
        #[arg(long)]
        found_out: Option<PathBuf>,
    },
    /// Rates per tool (overall, distinct binaries, by arch/compiler/level) from
    /// `boundaries` rows (files or directories of *.jsonl); JSON.
    BoundariesSummary { rows: Vec<PathBuf> },
    /// After a job in which the memory cap killed processes while several
    /// binaries ran at once: mark the binaries that ended in a crash or a kill
    /// as not reusable (`reuse::mark_after_kills`).
    ReuseMarkKills {
        /// the job's output directory (`reuse.jsonl` and `found/` under it)
        dir: PathBuf,
        /// binaries that ran at once (`--jobs` of the job)
        #[arg(long)]
        jobs: usize,
        /// the job's count of processes killed at the cap (`oom-kills`)
        #[arg(long)]
        kills: u64,
    },
    /// What identifies a tool and its setup, for reusing its outputs
    /// (`decompile --reuse-context`, `boundaries --reuse-context`).
    ReuseContext {
        #[arg(long)]
        pins: PathBuf,
        #[arg(long)]
        registry: PathBuf,
        #[arg(long)]
        tool: String,
        /// the adapter's directories; their files are part of every key
        #[arg(long, required = true)]
        adapter_dir: Vec<PathBuf>,
        /// what `ci/setup_tool.sh` recorded about the environment
        #[arg(long)]
        env_file: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Record or check where results came from (CI provenance and page metadata).
    Provenance {
        #[command(subcommand)]
        action: ProvCmd,
    },
    /// Upper bound on the eligible functions of one build directory (fast pre-filter).
    Quickcount { build_dir: PathBuf },
    /// Set key=value pairs in a JSON status file.
    Status { file: PathBuf, pairs: Vec<String> },
    /// How fast each tool is: CPU time, wall time and peak memory per binary and
    /// per function, from `timing.jsonl` files (`decompile`) and boundary rows.
    Speed {
        /// files or directories searched for *.jsonl
        paths: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Local instruction provenance and cross-build robustness diagnostics (C).
    QualityDiagnostics {
        /// Directory containing scored rows
        rows: PathBuf,
        /// Complete, unmodified corpus with unstripped binaries
        #[arg(long)]
        corpus: PathBuf,
        /// Pinned corpus manifest
        #[arg(long)]
        manifest: PathBuf,
    },
    /// The Fission quality sweep: decompile a corpus with one fission_cli, score
    /// it, and keep a run directory that can be resumed, reported and compared.
    Sweep {
        #[command(subcommand)]
        action: SweepCmd,
    },
    /// The dynamic track (docs/rfc-dynamic-analysis.md): score the records one
    /// sandboxed run left (`ci/dynamic/run.py`). Executes nothing.
    Dynamic {
        #[command(subcommand)]
        action: DynamicCmd,
    },
    /// Internal comparison of a run that carries other tools' results over
    /// from an earlier sweep (`ci/internal_carry.py`). Prints text for the
    /// maintainers; never a site, never a ranking.
    Internal {
        #[command(subcommand)]
        action: InternalCmd,
    },
    /// The pinned M1 sample set: a small tool-blind subset to check one tool
    /// in minutes. Its ranking is the sample's, never M1's.
    Sample {
        #[command(subcommand)]
        action: SampleCmd,
    },
    /// Version history of the sample ranking: append the `results.json` of a
    /// `sample site` run, draw how the tools rank from one version to the next.
    /// A sample result: never a leaderboard, never published.
    History {
        #[command(subcommand)]
        action: HistoryCmd,
    },
    /// The developer dashboard: from the output directory of a `sample diff`,
    /// write a static site (overview, metrics, functions, the gate page and,
    /// with a history, the rank by version). A sample result: never published.
    Dev {
        #[command(subcommand)]
        action: DevCmd,
    },
    /// Merge a prepared tree (`prepare --out`) into a corpus root with
    /// arch-qualified builds: binaries/ stripped/ truth/ sources/<arch>/ projects/.
    Assemble {
        prepared: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// the project's license files (copied to projects/<project>/)
        #[arg(long)]
        license: Option<PathBuf>,
    },
    /// Static results site (index.html, gaps-<tool>.html, summary.json) from result rows,
    /// in English at --out and in Korean and Chinese under ko/ and zh/ of --site-root.
    Report {
        root: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// the root of the published site, --out or a directory above it
        /// (default: --out). The English pages go to --out; the Korean and
        /// Chinese ones to <site-root>/ko/<path of --out> and .../zh/..., so
        /// `--out site/dedup --site-root site` writes site/ko/dedup/.
        #[arg(long)]
        site_root: Option<PathBuf>,
        /// JSON {title, corpus, pins: {..}, notes: [..]} shown on every page
        #[arg(long)]
        meta: Option<PathBuf>,
        #[arg(long, default_value_t = 2000)]
        resamples: usize,
        #[arg(long, default_value_t = 5)]
        keep: usize,
        /// only functions present in every build (the matched track)
        #[arg(long)]
        matched: bool,
        /// the corpus root (its `truth/`): every selected function is a row,
        /// also one no tool has a result for, so the denominator is the corpus
        /// and not the union of the result files
        #[arg(long)]
        corpus: Option<PathBuf>,
        /// with --corpus: the truth artifact (`truth build`); a function no
        /// tool has a row for then has a source graph, band and text counts
        /// instead of being unmeasured. Refused if it does not cover exactly
        /// the corpus's functions or disagrees with a row.
        #[arg(long, requires_all = ["corpus", "truth_digest"])]
        truth: Option<PathBuf>,
        /// the artifact's pinned `digest` (see `rescore --truth-digest`)
        #[arg(long, requires = "truth", value_parser = parse_sha256)]
        truth_digest: Option<String>,
        /// `freshbench duplicates` reports (all groups: --top 1000000), one per
        /// architecture: keep one function per clone group
        #[arg(long, num_args = 1..)]
        dedup: Vec<PathBuf>,
        #[arg(long, value_enum, default_value = "renamed")]
        dedup_level: freshbench::clones::Level,
        /// function-boundary rows (files or directories), shown with the main metrics
        #[arg(long, num_args = 1..)]
        boundaries: Vec<PathBuf>,
        /// timing (files or directories): what each tool cost
        #[arg(long, num_args = 1..)]
        speed: Vec<PathBuf>,
        /// tool registry (ci/tools.json); with --last-commits and --now, only
        /// maintained, registered, non-LLM tools are published
        #[arg(long)]
        tools: Option<PathBuf>,
        /// JSON {tool: date of the last upstream commit}
        #[arg(long)]
        last_commits: Option<PathBuf>,
        /// publication date (YYYY-MM-DD)
        #[arg(long)]
        now: Option<String>,
        #[arg(long, default_value_t = 365)]
        max_idle_days: i64,
        /// the corpus publishes no recompile column (`"recompile": false` in its
        /// corpus.json, owner decision M2-D20): the page has none, and a
        /// recompile result or side file among the rows is refused
        #[arg(long)]
        no_recompile: bool,
        /// also write the RE tool tracks section (`<out>/tracks/`: the
        /// capability matrix and the R5 robustness and cost table, `r5.rs`)
        /// from --speed, --boundaries and the rows. While an R5 run is an
        /// infrastructure_error the section is not written (a warning says
        /// why); the other pages and the exit status are not affected. Only
        /// for the all-rows view: R5's unit is the binary.
        #[arg(long, requires = "speed", conflicts_with_all = ["dedup", "matched"])]
        tracks: bool,
    },
    /// DWARF type ground truth (return, parameter and local classes) of a function.
    Signature {
        binary: PathBuf,
        #[arg(long, value_parser = parse_u64)]
        address: u64,
    },
    /// Recompile a tool's outputs with each build's compiler and compare with the original code;
    /// writes JSON lines that `report`/`gaps` attach to the rows (name it `<dir>/rows/<tool>.recompile.jsonl`).
    Recompile {
        root: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        out: PathBuf,
        /// "image" = the build image's fbcc wrappers (default); or an LLVM bin directory, for
        /// local checks: it rebuilds x86_64 clang builds only, and every other row's line says
        /// it was not measured. Each line records the toolchain that measured it.
        #[arg(long, default_value = "image")]
        toolchain: String,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Improvement targets of one tool against the others on the same rows.
    Gaps {
        root: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        json: Option<PathBuf>,
        #[arg(long, default_value_t = 5)]
        keep: usize,
    },
    /// Perfect rate and median normalized GED per tool and size band.
    Bands {
        root: PathBuf,
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Same ground truth + same output text with different scores (must be none).
    Determinism {
        root: PathBuf,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// A multi-language pilot corpus (`pilot-cpp/` of the dataset): verify it
    /// against its pinned manifest and prepare it as a corpus.
    Pilot {
        #[command(subcommand)]
        action: PilotCmd,
    },
    /// Qualification of a tool for a language (RFC D8): the share of the
    /// language's corpus the tool returns code with valid line mappings for.
    /// Measures and reports; the owner's threshold is not set, so the tool is
    /// never declared by this command.
    QualifyLanguage {
        /// the corpus the rows are for (its `truth/`): the denominator
        corpus: PathBuf,
        /// the rows (`rescore --out`, files or a run tree)
        #[arg(long)]
        rows: PathBuf,
        #[arg(long)]
        tool: String,
        /// c, cpp, go or rust: must be the corpus's and the rows'
        #[arg(long)]
        language: String,
        /// the minimum share, when the owner has set one
        #[arg(long)]
        min_share: Option<f64>,
    },
    /// Build, verify or summarize a corpus manifest.
    Manifest {
        #[command(subcommand)]
        action: ManifestCmd,
    },
    /// Generate or verify the map from every target's name key to its stable
    /// identity (binary sha256, entry address, DWARF DIE, compilation unit).
    IdentityMap {
        #[command(subcommand)]
        action: IdentityMapCmd,
    },
    /// Build or verify the ground-truth artifact of a corpus: one
    /// content-addressed record per target (source graphs, DWARF signature,
    /// identity, instruction-index digest), read by `rescore --truth` and
    /// `report --truth`.
    Truth {
        #[command(subcommand)]
        action: TruthCmd,
    },
    /// RE-track truth packs (docs/re-truth.md): call graph, jump tables and
    /// cross-references from relocations and DWARF of an --emit-relocs rebuild.
    ReTruth {
        #[command(subcommand)]
        action: freshbench::retruth::Cmd,
    },
    /// Call-site agreement of one function (objdump of the UNSTRIPPED binary).
    Callsites {
        #[arg(long)]
        objdump_text: PathBuf,
        #[arg(long, value_parser = parse_u64)]
        address: u64,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        function: String,
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        delta: i64,
    },
}

#[derive(Subcommand)]
enum DynamicCmd {
    /// The function starts of a program's unstripped twin (virtual addresses,
    /// comma-separated): the stop addresses of a count run (RFC 4.4).
    Starts {
        #[arg(long)]
        twin: PathBuf,
    },
    /// Choose a workload's stops (RFC 4.4) from its count run. Prints JSON.
    Stops {
        /// the count run's record (`run.py --count`)
        #[arg(long)]
        count: PathBuf,
        /// the program's unstripped twin
        #[arg(long)]
        twin: PathBuf,
        /// the stripped binary the workload executes (its sha256 orders the
        /// functions)
        #[arg(long)]
        binary: PathBuf,
        /// how many entered functions to keep (N, pinned per workload)
        #[arg(long)]
        n: usize,
    },
    /// Whether two runs of one workload (on two hosts) have the same
    /// normalised truth: the qualification gate's determinism check. Exits 1
    /// when they differ.
    SameTruth { a: PathBuf, b: PathBuf },
    /// B1, backtrace exactness: a debugger's answers against the truth of the
    /// run it was attached to, audited against the debugger-free reference run.
    /// Prints a JSON report.
    B1 {
        /// the reference run's record (`run.py` without `--tool`)
        #[arg(long)]
        reference: PathBuf,
        /// the debugged run's record
        #[arg(long)]
        run: PathBuf,
        /// the driver's answers in that run (`tool/tool.jsonl`)
        #[arg(long)]
        tool: PathBuf,
        /// the program's unstripped twin: `main` and the DWARF call sites the
        /// truth is audited against
        #[arg(long)]
        twin: PathBuf,
    },
}

#[derive(Subcommand)]
enum InternalCmd {
    /// The re-measured tool against its earlier numbers, beside the carried tools.
    Compare {
        /// an internal run directory (INTERNAL.json, dl/, baseline/)
        run: PathBuf,
    },
}

#[derive(Subcommand)]
// parsed once per process: the size of a variant does not matter
#[allow(clippy::large_enum_variant)]
enum ProvCmd {
    /// Write one job's provenance.json.
    Write {
        #[arg(long)]
        pins: PathBuf,
        /// the tool registry (`ci/tools.json`), which holds each tool's version rule
        #[arg(long)]
        registry: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long, default_value = "")]
        fission_sha: String,
        #[arg(long)]
        freshbench_commit: String,
        #[arg(long)]
        qualify_run: String,
        #[arg(long)]
        evaluate_run: String,
        #[arg(long)]
        arch: String,
        #[arg(long)]
        project: String,
        #[arg(long, default_value = "")]
        build: String,
        #[arg(long, default_value = "decompile")]
        track: String,
        /// the sweep that started this run (empty: started by hand)
        #[arg(long, default_value = "")]
        sweep: String,
        /// the run belongs to an internal comparison, never published
        #[arg(long)]
        internal: bool,
        /// the corpus the job ran on (`corpus/<id>/`); empty: not recorded,
        /// which the publication gate reads as M1
        #[arg(long, default_value = "")]
        corpus_id: String,
        /// sha256 of that corpus's uncompressed manifest (its `corpus.json`'s `manifest_sha256`)
        #[arg(long, default_value = "", requires = "corpus_id")]
        corpus_manifest_sha256: String,
        #[arg(long)]
        out: PathBuf,
        /// the job's output directory: its reuse records go into provenance.json
        #[arg(long)]
        reuse_entries: Option<PathBuf>,
    },
    /// Page metadata from every provenance.json under DIR; fails on mixed versions.
    Meta {
        dir: PathBuf,
        #[arg(long)]
        corpus: String,
        #[arg(long)]
        note: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum SampleCmd {
    /// Write the sample file from a corpus download (truth and the sources of
    /// the chosen binaries) and the checked-in clone audits. The rule follows
    /// the truth's language: `m1-sample-v1` for M1 (C), `m2-cpp-sample-v1`
    /// for `m2-cpp`, `m2-go-sample-v2` for `m2-go`.
    Generate {
        corpus: PathBuf,
        /// `selection/<corpus>/rule.json`, for a `*-v2` sample rule
        #[arg(long)]
        rule: Option<PathBuf>,
        /// the corpus manifest (corpus/m1/manifest.jsonl.gz): the truth files
        /// are checked against it
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        revision: String,
        /// `duplicates-<arch>.json`, one per architecture
        #[arg(long, num_args = 1.., required = true)]
        duplicates: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Draw the rotating sample (L3) of a period: the pinned rule again, with
    /// the period in both hashes, kept apart from the samples named by
    /// --disjoint-from (no binary of theirs, no function of theirs in any
    /// build). Tool-blind; the same period gives the same file. A check for
    /// fitting the pinned sample, never published.
    Rotate {
        corpus: PathBuf,
        /// the corpus manifest (corpus/m1/manifest.jsonl.gz)
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        revision: String,
        /// `duplicates-<arch>.json`, one per architecture
        #[arg(long, num_args = 1.., required = true)]
        duplicates: Vec<PathBuf>,
        /// the period whose draw this is, like 2026-W51
        #[arg(long)]
        period: String,
        /// samples to keep apart from: the pinned sample at least, and the
        /// earlier rotating samples if you want them avoided too
        #[arg(long, num_args = 1.., required = true)]
        disjoint_from: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Draw the holdout (L4): the same draw with a secret salt in place of a
    /// period, so nobody without the salt can say what is in it. Writes the
    /// holdout file (keep it private) and its public commitment: the hash of
    /// the salt and of the file, which say later that the set was fixed
    /// before the check and tell nothing of what it holds. Never tune against
    /// it: `sample run` takes it only with --release-check.
    Holdout {
        corpus: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        revision: String,
        #[arg(long, num_args = 1.., required = true)]
        duplicates: Vec<PathBuf>,
        /// a file holding the salt (at least 32 bytes; `openssl rand -hex 32`)
        #[arg(long)]
        salt_file: PathBuf,
        /// the pinned sample and every rotating sample drawn so far
        #[arg(long, num_args = 1.., required = true)]
        disjoint_from: Vec<PathBuf>,
        /// the holdout file (private)
        #[arg(long)]
        out: PathBuf,
        /// the public commitment (JSON)
        #[arg(long)]
        commitment: PathBuf,
    },
    /// Check a holdout file against its public commitment: that it is the
    /// file committed to and, with --salt-file, that the salt is too.
    HoldoutCheck {
        holdout: PathBuf,
        #[arg(long)]
        commitment: PathBuf,
        #[arg(long)]
        salt_file: Option<PathBuf>,
    },
    /// What two sample files share, by binary and by function. Fails when
    /// they share any: a rotating sample and the pinned one must not.
    Overlap { a: PathBuf, b: PathBuf },
    /// Derive a smaller, tool-blind tier from the pinned sample file (rule
    /// `micro-v1`: 8 builds, ~80 rows) for the inner loop of a developer. The
    /// result is a sample file every `sample` command accepts; its ranking is a
    /// smoke signal and is never published.
    Subset {
        /// the sample set the tier is derived from
        #[arg(long, default_value = "corpus/m1/sample.jsonl")]
        from: PathBuf,
        #[arg(long, default_value = "micro")]
        tier: String,
        /// write the tier here
        #[arg(long)]
        out: Option<PathBuf>,
        /// fail unless this existing tier file is the derivation of --from
        #[arg(long)]
        check: Option<PathBuf>,
    },
    /// Corpus-relative files a sample run needs (one per line). Without
    /// --corpus: truth and binaries; with a corpus that has the truth: also sources.
    Files {
        sample: PathBuf,
        #[arg(long)]
        corpus: Option<PathBuf>,
    },
    /// Build a corpus-shaped root that holds only the sample's targets.
    Prepare {
        corpus: PathBuf,
        #[arg(long, default_value = "corpus/m1/sample.jsonl")]
        sample: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Decompile the sample with one tool, score it with the normal scorer,
    /// and report it next to other tools' outputs taken from earlier runs.
    Run {
        corpus: PathBuf,
        #[arg(long, default_value = "corpus/m1/sample.jsonl")]
        sample: PathBuf,
        /// where the sample root, rows and report go
        #[arg(long, default_value = "sample-run")]
        work: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        fission_cli: Option<PathBuf>,
        #[arg(long)]
        resource_root: Option<PathBuf>,
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        #[arg(long, default_value_t = 1800)]
        binary_timeout_s: u64,
        #[arg(long, default_value_t = 300)]
        function_timeout_s: u64,
        /// run a holdout (L4): a release check by its owner, never part of
        /// development. Without it a holdout file is refused.
        #[arg(long)]
        release_check: bool,
        /// downloaded `eval-*` artifacts of an earlier sweep: other tools'
        /// outputs are rescored from them, not run again
        #[arg(long, num_args = 1..)]
        others: Vec<PathBuf>,
        /// adapter command (other tools), as for `decompile`
        #[arg(long, num_args = 1.., allow_hyphen_values = true)]
        adapter: Vec<String>,
    },
    /// Report the rows under WORK/rows (written by `run`).
    Report {
        work: PathBuf,
        #[arg(long, default_value = "corpus/m1/sample.jsonl")]
        sample: PathBuf,
        /// a note shown on the report (repeatable), e.g. a tool that failed
        /// and so has no rows (ci/sample_docker)
        #[arg(long)]
        note: Vec<String>,
    },
    /// Write the sample section of the site (`index.html`, `results.json`) from
    /// a `run` directory. It is a section of its own: the official report
    /// refuses sample data, and this command writes no leaderboard content.
    Site {
        work: PathBuf,
        #[arg(long, default_value = "corpus/m1/sample.jsonl")]
        sample: PathBuf,
        /// JSON written by the sample workflow: run id and date, freshbench
        /// commit, the tools it ran with their versions, the sweep and the
        /// dates of the evaluate runs the other outputs came from
        #[arg(long)]
        info: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// tool registry (ci/tools.json), with --last-commits and --now: only
        /// the registered, maintained, non-LLM tools the leaderboard publishes
        /// are shown (same policy as `report`)
        #[arg(long)]
        tools: Option<PathBuf>,
        #[arg(long)]
        last_commits: Option<PathBuf>,
        #[arg(long)]
        now: Option<String>,
        #[arg(long, default_value_t = 365)]
        max_idle_days: i64,
    },
    /// Record one tool's sample rows as a baseline for `check`.
    Baseline {
        rows: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Fail when a run has fewer perfect or fewer scored rows than a baseline.
    Check {
        rows: PathBuf,
        #[arg(long)]
        baseline: PathBuf,
    },
    /// Compare two runs of one tool row by row (base, then head): every row
    /// whose GED status or types-perfect flag got worse is a regression, and
    /// the command exits 1 when more rows regressed than --max-regressions,
    /// whatever improved elsewhere. Writes diff.json, diff.md and the sample
    /// marker to --out; never a ranking, never published.
    Diff {
        base: PathBuf,
        head: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 0)]
        max_regressions: usize,
        /// a GED move proven by the bounds (head's lower bound above base's upper
        /// bound, or the reverse) of at most this much is "changed", not a
        /// regression; 0 (default): every proven worsening is one. A perfect score
        /// lost is never tolerated.
        #[arg(long, default_value_t = 0.0)]
        ged_tolerance: f64,
        /// the base side's provenance.json (tool-CI action): with --head-provenance,
        /// judge whether the two sides were different builds. The same binary and
        /// inputs, or a binary not recorded, make the comparison INCONCLUSIVE (exit 3):
        /// a run that cannot differ cannot show a regression
        #[arg(long, requires = "head_provenance")]
        base_provenance: Option<PathBuf>,
        #[arg(long, requires = "base_provenance")]
        head_provenance: Option<PathBuf>,
        /// accept two sides that ran one binary with the same inputs (a test of the
        /// action); the comparison is still marked as not evidence
        #[arg(long)]
        allow_identical: bool,
        /// accept any inconclusive comparison (a warning instead of exit 3)
        #[arg(long)]
        accept_inconclusive: bool,
        /// tool registry (ci/tools.json): a tool it marks LLM-based is refused
        #[arg(long)]
        registry: Option<PathBuf>,
        #[arg(long, default_value = "base")]
        base_label: String,
        #[arg(long, default_value = "head")]
        head_label: String,
        /// rows listed per verdict in diff.md (diff.json has all)
        #[arg(long, default_value_t = 50)]
        keep: usize,
        /// gate metrics of metric-delta.json one by one (comma-separated `name` or
        /// `name=N`: at most N rows may regress on it, none by default), for example
        /// `recovery.calls,types=2`. Each is judged alone, so an improvement elsewhere
        /// does not offset it; exit 1 when one is over its limit. A name that is not a
        /// metric of the comparison is refused, and a metric with no row compared fails
        #[arg(long, value_delimiter = ',')]
        gate_metrics: Vec<String>,
    },
}

#[derive(Subcommand)]
enum DevCmd {
    /// Run the data-flow (D1) and declared-type-layout (D2) pilots on the base
    /// and on the head output of every pair a manifest lists
    /// (`freshbench-diagnostics-pairs/1`), and write diagnostics-delta.json,
    /// diagnostics.html and the sample marker to --out. A diagnostic over the
    /// pairs you list: no score, no ranking, nothing combined with another
    /// metric, and the pilots' own reports are unchanged.
    Diagnostics {
        /// the pairs manifest (JSON); its paths are relative to it
        pairs: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "Data flow and type layout")]
        title: String,
    },
    /// Compare the RE tracks of two runs of one tool: whether it ran, the
    /// function starts it listed and what it cost, binary by binary, from the
    /// work directories of two `sample run`s (bound/, root/results/, rows/).
    /// Writes re-tracks-delta.json, tracks.html and the sample marker to --out.
    /// A run that was not the tool's is no claim; cost is shown and never
    /// judged; the tracks that need a truth pack are named and not compared.
    Tracks {
        /// the base run's work directory
        base: PathBuf,
        /// the head run's work directory
        head: PathBuf,
        /// compare this tool only (default: every tool both runs have)
        #[arg(long)]
        tool: Option<String>,
        /// the tool registry (default: the one this build was made with)
        #[arg(long)]
        tools: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "RE tracks")]
        title: String,
    },
    /// The quality log: one record of a tool's rows per commit.
    Log {
        #[command(subcommand)]
        action: LogCmd,
    },
    /// Write index.html, metrics.html, functions.html and diff.html (and
    /// history.html with --history) and the sample marker to --out.
    Report {
        /// the `--out` directory of a `sample diff` (diff.json, metric-delta.json)
        diff: PathBuf,
        /// a history file (`history add`) to draw as the rank by version
        #[arg(long)]
        history: Option<PathBuf>,
        /// a quality log (`dev log add`) of the same tool to draw as a
        /// Commits page: each metric, commit by commit
        #[arg(long)]
        commits: Option<PathBuf>,
        /// a `diagnostics-delta.json` (`dev diagnostics`) to draw as a
        /// Diagnostics page: the data-flow and type-layout pilots
        #[arg(long)]
        diagnostics: Option<PathBuf>,
        /// a `re-tracks-delta.json` (`dev tracks`) of the same tool to draw as
        /// a Tracks page: run status, function starts and cost
        #[arg(long)]
        tracks: Option<PathBuf>,
        /// functions listed per section before the rest is left to metric-delta.json
        #[arg(long, default_value_t = 100)]
        keep: usize,
        /// the base rows file `sample diff` was given: with --head-rows, every
        /// function that moved (worst first, up to --inspect) gets a page of
        /// its own, base against head
        #[arg(long, requires = "head_rows")]
        base_rows: Option<PathBuf>,
        /// the head rows file `sample diff` was given
        #[arg(long, requires = "base_rows")]
        head_rows: Option<PathBuf>,
        /// function pages to write (with --base-rows and --head-rows)
        #[arg(long, default_value_t = 200)]
        inspect: usize,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum LogCmd {
    /// Append the numbers of a rows file to a quality log (created when
    /// missing): coverage, the rate of rows passing each status, the GED mean
    /// and p95, the recall of each kind of recovered text. Refuses a commit
    /// already in the log, rows of another tool, and rows that are not one
    /// run of one tool and one scorer. FreshBench reads no clock: the order is
    /// the order of `add`.
    Add {
        /// the log file (JSON)
        log: PathBuf,
        /// the rows file of the run at this commit (`sample run` output)
        rows: PathBuf,
        /// the commit, as you name it (a sha or a tag): unique in the log
        #[arg(long)]
        commit: String,
        /// what the page shows for the commit (the first ten characters of it)
        #[arg(long)]
        label: Option<String>,
        /// shown beside the label (written as given)
        #[arg(long)]
        date: Option<String>,
    },
    /// Write commits.html and the sample marker to --out.
    Render {
        log: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "Quality by commit")]
        title: String,
    },
}

#[derive(Subcommand)]
enum HistoryCmd {
    /// Append the snapshot of a sample `results.json` to a history file
    /// (created when missing). Refuses a file that is not a sample result and a
    /// label already used.
    Add {
        /// the history file (JSON)
        history: PathBuf,
        /// `results.json` of a `sample site` run
        results: PathBuf,
        /// the snapshot's name on the x axis (a release, a run): unique
        #[arg(long)]
        label: String,
        /// shown under the label (written as given; FreshBench never reads a clock)
        #[arg(long)]
        date: Option<String>,
    },
    /// Write history.html (rank by version, mean GED by version, tables) and
    /// the sample marker to --out.
    Render {
        history: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "Sample ranking by version")]
        title: String,
    },
}

#[derive(Subcommand)]
enum SweepCmd {
    /// Decompile every selected function under ROOT and score it. Resumes from
    /// the run's per-binary checkpoints.
    Run {
        root: PathBuf,
        /// the fission_cli to measure
        #[arg(long)]
        cli: PathBuf,
        /// the Fission checkout it was built from (commit, `utils/` resources)
        #[arg(long)]
        repo: PathBuf,
        /// the run's name: results go to <runs>/<label>
        #[arg(long)]
        label: String,
        #[arg(long, default_value = "runs")]
        runs: PathBuf,
        #[arg(long)]
        resource_root: Option<PathBuf>,
        /// binaries at once; each fission_cli gets cores/jobs threads. 0 = half
        /// the cores (on 14 cores: 7 at once took 75 s where 4 took 131 s and
        /// 12 took 86 s, same outputs)
        #[arg(long, default_value_t = 0)]
        jobs: usize,
        /// only these arch-qualified builds (comma list)
        #[arg(long, value_delimiter = ',')]
        builds: Vec<String>,
        /// only binaries whose `<build>/<project>/<binary>` contains this
        #[arg(long)]
        only: Option<String>,
        #[arg(long, default_value_t = 1800)]
        binary_timeout_s: u64,
        #[arg(long, default_value_t = 300)]
        function_timeout_s: u64,
        #[arg(long, default_value_t = freshbench::ged::DEFAULT_BUDGET)]
        budget: u64,
        /// decompile again what is already checkpointed
        #[arg(long)]
        force: bool,
    },
    /// Scores, failures and timing of one run (markdown; `--json` for the numbers).
    Report {
        run: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Compare two runs: output hashes first, scores only on rows whose output changed.
    Diff {
        a: PathBuf,
        b: PathBuf,
        #[arg(long)]
        json: bool,
        /// rows listed in each direction
        #[arg(long, default_value_t = 15)]
        keep: usize,
    },
}

#[derive(Subcommand)]
enum PilotCmd {
    /// Prepare a pinned compiler-input-recorded Go diagnostic pilot.
    PrepareGo {
        pilot: PathBuf,
        #[arg(long, value_parser = parse_sha256)]
        pin: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, value_delimiter = ',')]
        builds: Vec<String>,
        #[arg(long, default_value = "zstd")]
        zstd: String,
        /// `selection/<corpus>/rule.json`: its row cap per (project, build),
        /// by function band when its strata say so; without it every
        /// eligible function is a row
        #[arg(long)]
        rule: Option<PathBuf>,
    },
    /// Count the eligible source functions of one raw Go build directory
    /// (`build.json`, `bin/`, as a qualification job snapshots it) with the
    /// selection `prepare-go` runs. Prints JSON; writes nothing.
    CountGo {
        /// the build directory
        build: PathBuf,
        /// the source tree it was built from (with `vendor/`)
        #[arg(long)]
        tree: PathBuf,
    },
    /// Project code bytes of every binary of one raw Go build
    /// (`docs/rfc-stratification.md` 6.1), read to set size-band boundaries.
    /// Prints JSON; writes nothing.
    CodeBytesGo {
        /// the build record (`build.json`)
        record: PathBuf,
        /// the directory holding the build's binaries
        #[arg(long)]
        bin: PathBuf,
        /// the module path, for a record without compiler inputs
        #[arg(long)]
        module: Option<String>,
    },
    /// Project code bytes of every binary below a directory of C or C++ builds
    /// (`docs/rfc-stratification.md` 6.1), read to set size-band boundaries.
    /// Prints JSON; writes nothing.
    CodeBytesTree {
        /// the directory of binaries, searched recursively
        bin: PathBuf,
        /// the directory the sources were built in; what is declared below it
        /// is the project's
        #[arg(long)]
        root: String,
    },
    /// Prepare an unpublished Rust diagnostic corpus from a rebuilt, pinned raw pilot.
    RustPrepare {
        pilot: PathBuf,
        #[arg(long, value_parser = parse_sha256)]
        pin: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "zstd")]
        zstd: String,
    },
    /// Count the eligible source functions of one raw Rust build directory
    /// (`build.json`, `bin/`, `mir/`, as a qualification job snapshots it)
    /// with the selection `rust-prepare` runs. Prints JSON; writes nothing.
    CountRust {
        /// the build directory
        build: PathBuf,
        /// the source tree it was built from (with `vendor/` and `Cargo.lock`)
        #[arg(long)]
        tree: PathBuf,
    },
    /// Verify all prepared Rust files and independently rebuild from the pinned raw pilot.
    RustVerify {
        pilot: PathBuf,
        #[arg(long, value_parser = parse_sha256)]
        pin: String,
        #[arg(long)]
        corpus: PathBuf,
        #[arg(long, default_value = "zstd")]
        zstd: String,
    },
    /// Unpublished Rust diagnostic decompile/rescore/report; never ranked.
    RustEvaluate {
        pilot: PathBuf,
        #[arg(long, value_parser = parse_sha256)]
        pin: String,
        #[arg(long)]
        corpus: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        adapter: PathBuf,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        tool_version: String,
        #[arg(long)]
        executable: PathBuf,
        #[arg(long, default_value = "zstd")]
        zstd: String,
    },
    /// Select the rows of a C++ pilot, read the source truth of each and write
    /// the corpus at `<out>` (which must not hold another corpus). The pilot is
    /// refused unless its manifest has the pinned sha256 and every file
    /// matches it. Nothing is executed. Needs `zstd` and `tar`.
    Prepare {
        /// the pilot's directory (`pilot-cpp/` of the dataset)
        pilot: PathBuf,
        /// sha256 of the uncompressed manifest, as recorded outside the pilot
        #[arg(long, value_parser = parse_sha256)]
        pin: String,
        #[arg(long)]
        out: PathBuf,
        /// only these builds (`gcc-O0`; comma list)
        #[arg(long, value_delimiter = ',')]
        builds: Vec<String>,
        #[arg(long, default_value = "zstd")]
        zstd: String,
        /// write the per-build counts and every refused function here (JSON)
        #[arg(long)]
        summary: Option<PathBuf>,
        /// the corpus's selection rule (`selection/m2-cpp/rule.json`): at most
        /// its `max_rows_per_project_build` rows per (project, build) (CPP-4);
        /// without it every eligible function is a row, as in the C++ pilot
        #[arg(long)]
        rule: Option<PathBuf>,
    },
    /// Count the eligible source functions of one raw C++ build directory
    /// (`build.json`, `bin/`, `tu_log.jsonl`, `i/`, as a qualification job
    /// leaves it) with the selection `prepare` runs. Prints JSON; writes
    /// nothing.
    Count {
        /// the build directory
        build: PathBuf,
    },
}

#[derive(Subcommand)]
enum TruthCmd {
    /// Write the artifact for the corpus at `<root>` to `<out>`, a path that
    /// does not exist (artifacts are immutable; it is staged and renamed).
    Build {
        root: PathBuf,
        out: PathBuf,
        /// check every truth file, translation unit and binary against this
        /// corpus manifest (corpus/m1/manifest.jsonl.gz)
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// only these arch-qualified builds (comma list); the artifact is then
        /// marked partial
        #[arg(long, value_delimiter = ',')]
        builds: Vec<String>,
        /// worker threads (0: all cores); the bytes do not depend on it
        #[arg(long, default_value_t = 0)]
        jobs: usize,
    },
    /// Check an artifact: digests, record ids, counts, no stray files;
    /// with --manifest every input it names against the corpus manifest;
    /// with --corpus a rebuild from the corpus must be identical.
    Verify {
        artifact: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long)]
        corpus: Option<PathBuf>,
        /// the digest the corpus pins for this artifact
        #[arg(long, value_parser = parse_sha256)]
        digest: Option<String>,
    },
    /// The header of an artifact (format, scorer, digest, counts).
    Show { artifact: PathBuf },
}

#[derive(Subcommand)]
enum IdentityMapCmd {
    /// Write `<out>` (JSON lines, gzip when it ends in .gz) from the truth and
    /// the unstripped binaries of the corpus at `<root>`.
    Generate {
        root: PathBuf,
        out: PathBuf,
        /// accept targets whose binary is not under the root or whose DIE is
        /// not unique (the map says so in its header and is not `complete`)
        #[arg(long)]
        allow_partial: bool,
    },
    /// Regenerate the map from the corpus and compare it with `<map>`.
    Verify { root: PathBuf, map: PathBuf },
}

#[derive(Subcommand)]
enum ManifestCmd {
    Build {
        root: PathBuf,
        out: PathBuf,
        /// JSON {"builds": {"project|build": {...}}, "projects": {"project": {...}}}
        #[arg(long)]
        provenance: Option<PathBuf>,
    },
    Verify {
        root: PathBuf,
        manifest: PathBuf,
    },
    Summary {
        manifest: PathBuf,
    },
}

fn parse_sha256(s: &str) -> Result<String, String> {
    if s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(s.to_string())
    } else {
        Err("a sha256 is 64 lowercase hex digits".into())
    }
}

fn parse_u64(s: &str) -> Result<u64, String> {
    match s.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).map_err(|e| e.to_string()),
        None => s
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string()),
    }
}

fn main() -> ExitCode {
    #[cfg(feature = "sentry")]
    let _telemetry = telemetry::init();
    let command = std::env::args().nth(1).unwrap_or_default();
    freshbench::profile::init_from_env(&command);
    // the whole `report` command is the report stage
    let report_phase = (command == "report")
        .then(|| freshbench::profile::phase(freshbench::profile::Stage::Report));
    let result = run();
    drop(report_phase);
    freshbench::profile::finish();
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}

/// The reuse context of a job, if it has one: it must be this tool's, and
/// never fission's (fission is built per ref and always runs).
fn reuse_context_of(
    file: Option<&std::path::Path>,
    tool: &str,
) -> Result<Option<freshbench::reuse::Context>> {
    let Some(file) = file else {
        return Ok(None);
    };
    anyhow::ensure!(tool != "fission", "fission outputs are never reused");
    let ctx: freshbench::reuse::Context = serde_json::from_slice(
        &std::fs::read(file).with_context(|| format!("read {}", file.display()))?,
    )
    .with_context(|| format!("{}: not a reuse context", file.display()))?;
    anyhow::ensure!(
        ctx.tool == tool,
        "{}: the reuse context is for {}, not {tool}",
        file.display(),
        ctx.tool
    );
    Ok(Some(ctx))
}

/// `--adapter` takes every word after it, so an option meant for FreshBench
/// written after it would silently go to the adapter instead.
fn check_adapter_command(adapter: &[String]) -> Result<()> {
    const OWN: [&str; 7] = [
        "--reuse-context",
        "--reuse-from",
        "--found-out",
        "--deadline",
        "--jobs",
        "--builds",
        "--tool",
    ];
    if let Some(a) = adapter.iter().find(|a| {
        OWN.iter()
            .any(|o| *a == o || a.strip_prefix(o).is_some_and(|r| r.starts_with('=')))
    }) {
        anyhow::bail!("{a} is a FreshBench option: write it before --adapter");
    }
    Ok(())
}

/// (file name, text) of each path: what a derived sample names to stay apart from.
fn named_files(paths: &[PathBuf]) -> Result<Vec<(String, String)>> {
    paths
        .iter()
        .map(|p| {
            let name = p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            Ok((name, read(p)?))
        })
        .collect()
}

fn read(p: &PathBuf) -> Result<String> {
    let b = std::fs::read(p).with_context(|| format!("read {}", p.display()))?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn print_json<T: serde::Serialize>(v: &T) -> Result<()> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, v)?;
    writeln!(out)?;
    Ok(())
}

fn run() -> Result<ExitCode> {
    match Cli::parse().cmd {
        Cmd::ResearchCompare {
            binary,
            entry,
            language,
            source,
            compiler_record,
            function,
            output,
            evidence,
            sysv,
            gcc,
        } => {
            let language = freshbench::language::Language::parse(&language)
                .context("unknown research language")?;
            let binary = std::fs::read(binary)?;
            let source = std::fs::read_to_string(source)?;
            let compiler_record = std::fs::read_to_string(compiler_record)?;
            let output = output.map(std::fs::read_to_string).transpose()?;
            let evidence = evidence.map(std::fs::read).transpose()?;
            print_json(&freshbench::multilang_research::compare(
                language,
                &binary,
                entry,
                &source,
                &compiler_record,
                function.as_deref(),
                output.as_deref(),
                evidence.as_deref(),
                sysv,
                &gcc,
            )?)?;
        }
        Cmd::DataFlow { source, output } => {
            let source = std::fs::read_to_string(source)?;
            let output = output.map(std::fs::read_to_string).transpose()?;
            print_json(&freshbench::data_flow::compare(&source, output.as_deref()))?;
        }
        Cmd::SemanticEquivalence {
            binary,
            function,
            output,
            gcc,
        } => {
            let binary = std::fs::read(binary)?;
            let output = output.map(std::fs::read_to_string).transpose()?;
            print_json(&freshbench::semantic_equivalence::verify(
                &binary,
                &function,
                output.as_deref(),
                &gcc,
            )?)?;
        }
        Cmd::Score {
            source,
            output,
            function,
        } => {
            let (s, o) = (read(&source)?, read(&output)?);
            match score::score(&s, &o, &function) {
                Ok(r) => print_json(&r)?,
                Err(u) => {
                    print_json(&serde_json::json!({ "unscored": u }))?;
                    return Ok(ExitCode::from(1));
                }
            }
        }
        Cmd::TypeLayout {
            binary,
            entry,
            output,
            evidence,
        } => {
            let binary = std::fs::read(binary)?;
            let output = output.map(std::fs::read_to_string).transpose()?;
            let evidence = evidence.map(std::fs::read).transpose()?;
            print_json(&freshbench::type_layout::compare(
                &binary,
                entry,
                output.as_deref(),
                evidence.as_deref(),
            )?)?;
        }
        Cmd::Rescore {
            root,
            tool,
            out,
            limit_tus,
            budget,
            cache,
            builds,
            truth,
            truth_digest,
            shard,
        } => {
            freshbench::profile::note("ged_budget", budget);
            let sc = {
                let _p = freshbench::profile::phase(freshbench::profile::Stage::CacheIo);
                match &cache {
                    Some(p) => freshbench::dataset::ScoreCache::load(p)?,
                    None => freshbench::dataset::ScoreCache::default(),
                }
            };
            let t0 = std::time::Instant::now();
            let store = match &truth {
                Some(dir) => Some(freshbench::truth::Store::open_for_targets(
                    dir,
                    &builds,
                    truth_digest.as_deref(),
                    &freshbench::dataset::targets(&root)?,
                )?),
                None => None,
            };
            freshbench::shard::balance(&root, &builds, &tool, shard.as_ref())?;
            let rows = match (&store, shard) {
                (_, Some(shard)) => freshbench::dataset::rescore_shard(
                    &root,
                    &tool,
                    limit_tus,
                    budget,
                    &sc,
                    &builds,
                    store.as_ref(),
                    shard,
                )?,
                (Some(store), None) => freshbench::dataset::rescore_with_truth(
                    &root, &tool, limit_tus, budget, &sc, &builds, store,
                )?,
                (None, None) => {
                    freshbench::dataset::rescore(&root, &tool, limit_tus, budget, &sc, &builds)?
                }
            };
            let (h, m) = (
                sc.hits.load(std::sync::atomic::Ordering::Relaxed),
                sc.misses.load(std::sync::atomic::Ordering::Relaxed),
            );
            eprintln!(
                "score cache: {h} hits, {m} scored; {:.1} s",
                t0.elapsed().as_secs_f64()
            );
            if let Some(p) = &cache {
                let _p = freshbench::profile::phase(freshbench::profile::Stage::CacheIo);
                let n = sc.save(p)?;
                eprintln!("score cache: {n} new entries appended to {}", p.display());
            }
            let _rows_phase = freshbench::profile::phase(freshbench::profile::Stage::RowsWrite);
            // a shard that holds no binary of this job has nothing to write: no
            // rows file, so the publication gate sees no job where there is none
            if let (true, Some(sh)) = (rows.is_empty(), shard) {
                eprintln!(
                    "{tool}: shard {}/{} holds no binary of this job",
                    sh.index, sh.count
                );
                return Ok(ExitCode::SUCCESS);
            }
            if let Some(d) = out.parent() {
                std::fs::create_dir_all(d)?;
            }
            let mut w = std::io::BufWriter::new(std::fs::File::create(&out)?);
            let mut counts: BTreeMap<String, u64> = BTreeMap::new();
            for r in &rows {
                serde_json::to_writer(&mut w, r)?;
                w.write_all(b"\n")?;
                *counts
                    .entry(headroom::outcome_label(r).to_string())
                    .or_default() += 1;
                if r.ged.as_ref().is_some_and(|g| !g.exact) {
                    *counts.entry("ged_upper_bound_only".into()).or_default() += 1;
                }
            }
            eprintln!("{tool}: {} rows {counts:?}", rows.len());
        }
        Cmd::Eligible {
            build_dir,
            project,
            submodules,
            exclude,
            json,
        } => {
            let r = freshbench::prepare::analyse_build_dir(
                &build_dir,
                &project,
                &submodules,
                exclude.as_deref(),
            )?;
            if let Some(p) = json {
                std::fs::write(&p, serde_json::to_vec_pretty(&r)?)?;
            }
            eprintln!("{}", serde_json::to_string(&r.stats)?);
            println!("eligible {}", r.eligible.len());
        }
        Cmd::Prepare {
            project,
            builds,
            out,
            submodules,
            exclude,
            select,
            strip_tool,
            only,
            count_only,
            rule,
            exclude_renamed,
        } => {
            let policy = rule
                .map(|p| {
                    let bytes =
                        std::fs::read(&p).with_context(|| format!("read {}", p.display()))?;
                    let list = exclude_renamed
                        .map(|l| std::fs::read(&l).with_context(|| format!("read {}", l.display())))
                        .transpose()?;
                    freshbench::c_rows::Policy::new(&bytes, list.as_deref())
                        .with_context(|| p.display().to_string())
                })
                .transpose()?;
            std::fs::create_dir_all(&out)?;
            let mut s = freshbench::prepare::prepare(
                &project,
                &builds,
                &out,
                &submodules,
                exclude.as_deref(),
                // a rule chooses among every eligible function
                policy.as_ref().map_or(select, |_| usize::MAX),
                &strip_tool,
                &only,
                count_only,
            )?;
            if let Some(policy) = &policy {
                freshbench::c_rows::apply_to_project(&builds, &out, &mut s, policy)?;
            }
            std::fs::write(
                out.join("prepare_summary.json"),
                serde_json::to_vec_pretty(&s)?,
            )?;
            for (k, v) in &s.builds {
                println!(
                    "{k}: eligible {} selected {}",
                    v["eligible"],
                    v.get("selected").cloned().unwrap_or_default()
                );
            }
            println!(
                "{}",
                if s.qualifies {
                    "QUALIFIES"
                } else {
                    "DOES NOT QUALIFY"
                }
            );
        }
        Cmd::Duplicates {
            root,
            arch,
            top,
            against,
        } => print_json(&freshbench::clones::audit(
            &root,
            arch.as_deref(),
            top,
            against.as_deref(),
        )?)?,
        Cmd::Fingerprints { dir, out, renamed } => {
            use rayon::prelude::*;
            let mut files = Vec::new();
            rows::walk_sorted(&dir, &mut |p| {
                if p.extension().is_some_and(|e| e == "c" || e == "i") {
                    files.push(p.to_path_buf());
                }
            })?;
            let sets: Vec<Vec<String>> = files
                .par_iter()
                .map(|p| {
                    let t = std::fs::read(p)
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .unwrap_or_default();
                    let Ok(tree) = csyntax::parse(&t) else {
                        return vec![];
                    };
                    csyntax::definitions(&tree, &t)
                        .into_values()
                        .flatten()
                        .map(|n| {
                            if renamed {
                                freshbench::clones::fingerprint(
                                    n,
                                    &t,
                                    freshbench::clones::Level::Renamed,
                                )
                            } else {
                                freshbench::prepare::fingerprint(n, &t)
                            }
                        })
                        .collect()
                })
                .collect();
            let all: std::collections::BTreeSet<String> = sets.into_iter().flatten().collect();
            std::fs::write(&out, serde_json::to_vec(&all)?)?;
            eprintln!(
                "{} files, {} distinct function fingerprints",
                files.len(),
                all.len()
            );
        }
        Cmd::Decompile {
            root,
            tool,
            fission_cli,
            resource_root,
            adapter,
            binary_timeout_s,
            function_timeout_s,
            builds,
            jobs,
            shard,
            deadline,
            reuse_context,
            reuse_from,
        } => {
            use freshbench::adapters::{self, Tool};
            use freshbench::reuse;
            use std::time::Duration;
            adapters::refuse_instrumented_run("decompile")?;
            check_adapter_command(&adapter)?;
            let job = adapters::job_deadline(deadline);
            // which binaries this shard holds: balanced by pinned cost
            freshbench::shard::balance(&root, &builds, &tool, shard.as_ref())?;
            let ctx = reuse_context_of(reuse_context.as_deref(), &tool)?;
            let source = match ctx {
                Some(_) => reuse::decompiled(&reuse_from),
                None => Default::default(),
            };
            let t = if tool == "fission" {
                Tool::Fission {
                    cli: fission_cli.context("--fission-cli is required for fission")?,
                    resource_root,
                    function_timeout_ms: function_timeout_s * 1000,
                    rayon_threads: None,
                }
            } else {
                anyhow::ensure!(
                    !adapter.is_empty(),
                    "--adapter <command...> is required for {tool}"
                );
                Tool::Script {
                    name: tool.clone(),
                    command: adapter,
                }
            };
            use rayon::prelude::*;
            let units: Vec<_> = freshbench::corpus::units(&root)?
                .into_iter()
                // --builds takes arch-qualified build names (`gcc-O0`, `aarch64-gcc-O0`)
                .filter(|u| builds.is_empty() || builds.contains(&u.build))
                .map(|mut u| {
                    // a shard keeps its binaries only; a unit left with none is dropped
                    let build = u.build.clone();
                    let project = u.targets.project.clone();
                    u.targets.binaries.retain(|b, _| {
                        freshbench::shard::keeps(shard.as_ref(), &build, &project, b)
                    });
                    u
                })
                .filter(|u| shard.is_none() || !u.targets.binaries.is_empty())
                .collect();
            // one job per binary, largest first so a long one starts early;
            // results are collected in a fixed order, so output does not depend on --jobs
            let work: Vec<(usize, &String)> = units
                .iter()
                .enumerate()
                .flat_map(|(i, u)| u.targets.binaries.keys().map(move |b| (i, b)))
                .collect();
            let size = |&(i, b): &(usize, &String)| {
                std::fs::metadata(root.join(&units[i].stripped).join(b)).map_or(0, |m| m.len())
            };
            let mut order: Vec<usize> = (0..work.len()).collect();
            order.sort_by_key(|&k| std::cmp::Reverse(size(&work[k])));
            // Thumb functions are requested as address | 1 (the ELF for ARM convention)
            let requested = |i: usize, bin: &String| -> BTreeMap<u64, String> {
                units[i].targets.binaries[bin]
                    .functions
                    .iter()
                    .map(|f| (f.address | u64::from(f.thumb), f.name.clone()))
                    .collect()
            };
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(jobs.max(1))
                .build()?;
            // kills at the memory cap while the binaries ran side by side
            let kills_before = adapters::cgroup_oom_kills();
            type Done = (
                Vec<adapters::Record>,
                adapters::CallStats,
                Option<reuse::Entry>,
                Option<freshbench::speed::Timing>,
            );
            let done: Vec<(usize, Result<Done>)> = pool.install(|| {
                order
                    .par_iter()
                    .map(|&k| {
                        let (i, bin) = work[k];
                        let funcs = requested(i, bin);
                        let path = root.join(&units[i].stripped).join(bin);
                        let r = (|| -> Result<Done> {
                            let parts = match &ctx {
                                Some(c) => Some(reuse::decompile_parts(
                                    c,
                                    reuse::Binary {
                                        build: &units[i].build,
                                        project: &units[i].targets.project,
                                        name: bin,
                                        stripped_sha256: &freshbench::manifest::sha256_file(&path)?,
                                    },
                                    &funcs,
                                    binary_timeout_s,
                                    function_timeout_s,
                                    jobs,
                                )),
                                None => None,
                            };
                            if let Some(parts) = &parts {
                                let key = reuse::key(parts);
                                if let Some(hit) = source.get(&key) {
                                    if let (true, Some(timing)) = (hit.answers(&funcs), &hit.timing)
                                    {
                                        eprintln!(
                                            "{} {bin}: reused from run {}",
                                            units[i].build, hit.run
                                        );
                                        let mut timing = timing.clone();
                                        timing.reused_from = Some(hit.run.clone());
                                        let entry = reuse::Entry::reused(
                                            parts.clone(),
                                            key,
                                            hit.run.clone(),
                                        );
                                        return Ok((
                                            hit.records.clone(),
                                            Default::default(),
                                            Some(entry),
                                            Some(timing),
                                        ));
                                    }
                                }
                            }
                            let (records, stats) = adapters::decompile_binary_until(
                                &t,
                                &path,
                                bin,
                                &funcs,
                                Duration::from_secs(binary_timeout_s),
                                Duration::from_secs(function_timeout_s),
                                job,
                            )?;
                            let entry = parts
                                .map(|p| reuse::Entry::fresh(p, reuse::reusable(&records, jobs)));
                            eprintln!("{} {bin}: done", units[i].build);
                            Ok((records, stats, entry, None))
                        })();
                        (k, r)
                    })
                    .collect()
            });
            let mut by_k: Vec<Option<Done>> = vec![None; work.len()];
            for (k, r) in done {
                by_k[k] = Some(r?);
            }
            // A binary that timed out or was killed while others ran beside it
            // is decompiled again alone, one at a time once all others have
            // ended, under the same limits and the job's deadline, before the
            // tool is charged (adapters::solo_rerun). Its result replaces the
            // first, which is never stored for reuse.
            let mut solo: Vec<Option<adapters::SoloRerun>> = vec![None; work.len()];
            let kills = adapters::cgroup_oom_kills().saturating_sub(kills_before);
            for (k, slot) in by_k.iter_mut().enumerate() {
                let Some((records, stats, entry, None)) = slot else {
                    continue;
                };
                if !adapters::needs_solo_rerun(records, stats, jobs, kills) {
                    continue;
                }
                let (i, bin) = work[k];
                eprintln!("{} {bin}: decompiled again alone", units[i].build);
                let (r, s, first) = adapters::solo_rerun(
                    &t,
                    &root.join(&units[i].stripped).join(bin),
                    bin,
                    &requested(i, bin),
                    (
                        Duration::from_secs(binary_timeout_s),
                        Duration::from_secs(function_timeout_s),
                    ),
                    job,
                    (records, stats),
                    (jobs, kills),
                )?;
                // the solo result is the tool's own, as at J=1 (D1)
                *entry = entry
                    .take()
                    .map(|e| reuse::Entry::fresh(e.parts, reuse::reusable(&r, 1)));
                (*records, *stats, solo[k]) = (r, s, Some(first));
            }
            let (mut ok, mut failed) = (0u64, 0u64);
            for (i, u) in units.iter().enumerate() {
                let mut recs = Vec::new();
                let mut timing = String::new();
                let mut reuse_lines = String::new();
                let pb = &u.targets;
                for (k, (wi, bin)) in work.iter().enumerate() {
                    if *wi == i {
                        let (r, stats, entry, reused_timing) = by_k[k].take().unwrap_or_default();
                        if let Some(e) = entry {
                            reuse_lines.push_str(&serde_json::to_string(&e)?);
                            reuse_lines.push('\n');
                        }
                        let solo_rerun = solo[k].take();
                        // a reused binary keeps the cost measured when it ran
                        let line = reused_timing.unwrap_or_else(|| freshbench::speed::Timing {
                            tool: t.name().to_string(),
                            track: "decompile".into(),
                            project: pb.project.clone(),
                            arch: pb.arch.clone(),
                            compiler: pb.compiler.clone(),
                            config: pb.config.clone(),
                            binary: (*bin).clone(),
                            functions: r.len() as u64,
                            calls: stats.calls,
                            failed_calls: stats.failed_calls,
                            // a binary run again alone was measured alone
                            jobs: if solo_rerun.is_some() {
                                1
                            } else {
                                jobs.max(1) as u32
                            },
                            usage: stats.usage,
                            reused_from: None,
                            solo_rerun,
                        });
                        timing.push_str(&serde_json::to_string(&line)?);
                        timing.push('\n');
                        recs.extend(r);
                    }
                }
                ok += recs.iter().filter(|x| x.code.is_some()).count() as u64;
                failed += recs.iter().filter(|x| x.code.is_none()).count() as u64;
                // results are keyed by the arch-qualified build, so rows of a
                // non-x86-64 build never read back as x86-64
                let out = root
                    .join("results")
                    .join(t.name())
                    .join(&u.build)
                    .join(&pb.project)
                    .join("records.jsonl.gz");
                adapters::write_records(&out, &recs)?;
                // what each binary cost: wall, CPU and peak memory of the tool
                std::fs::write(out.with_file_name("timing.jsonl"), timing)?;
                if ctx.is_some() {
                    std::fs::write(out.with_file_name("reuse.jsonl"), reuse_lines)?;
                }
                eprintln!("{}/{}: {} functions", u.build, pb.project, recs.len());
            }
            eprintln!("{}: {ok} decompiled, {failed} without output", t.name());
        }
        Cmd::Boundaries {
            root,
            tool,
            fission_cli,
            resource_root,
            adapter,
            out,
            binary_timeout_s,
            builds,
            jobs,
            shard,
            variant,
            deadline,
            reuse_context,
            reuse_from,
            found_out,
        } => {
            use freshbench::adapters::{self, Tool};
            use freshbench::boundaries;
            adapters::refuse_instrumented_run("boundaries")?;
            check_adapter_command(&adapter)?;
            let job = adapters::job_deadline(deadline);
            // which binaries this shard holds: balanced by pinned cost
            freshbench::shard::balance(&root, &builds, &tool, shard.as_ref())?;
            let ctx = reuse_context_of(reuse_context.as_deref(), &tool)?;
            let source = match ctx {
                Some(_) => freshbench::reuse::listed(&reuse_from),
                None => Default::default(),
            };
            anyhow::ensure!(
                variant == "as-built" || variant == "no-unwind",
                "--variant is as-built or no-unwind"
            );
            let scratch = tempfile::tempdir()?;
            use rayon::prelude::*;
            let t = if tool == "fission" {
                Tool::Fission {
                    cli: fission_cli.context("--fission-cli is required for fission")?,
                    resource_root,
                    function_timeout_ms: 0,
                    rayon_threads: None,
                }
            } else {
                anyhow::ensure!(
                    !adapter.is_empty(),
                    "--adapter <command...> is required for {tool}"
                );
                Tool::Script {
                    name: tool.clone(),
                    command: adapter,
                }
            };
            let units: Vec<_> = freshbench::corpus::units(&root)?
                .into_iter()
                .filter(|u| builds.is_empty() || builds.contains(&u.build))
                .map(|mut u| {
                    // a shard keeps its binaries only; a unit left with none is dropped
                    let build = u.build.clone();
                    let project = u.targets.project.clone();
                    u.targets.binaries.retain(|b, _| {
                        freshbench::shard::keeps(shard.as_ref(), &build, &project, b)
                    });
                    u
                })
                .filter(|u| shard.is_none() || !u.targets.binaries.is_empty())
                .collect();
            let work: Vec<(usize, &String)> = units
                .iter()
                .enumerate()
                .flat_map(|(i, u)| u.targets.binaries.keys().map(move |b| (i, b)))
                .collect();
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(jobs.max(1))
                .build()?;
            type Done = (boundaries::Row, Option<freshbench::reuse::Listed>);
            let rows: Vec<Result<Done>> = pool.install(|| {
                work.par_iter()
                    .map(|&(i, bin)| {
                        let u = &units[i];
                        let pb = &u.targets;
                        let full = std::fs::read(root.join(&u.binaries).join(bin))?;
                        let truth = boundaries::truth(&full)?;
                        let plt = boundaries::plt_ranges(&full)?;
                        let arm = pb.arch == "armv7";
                        let mut input = root.join(&u.stripped).join(bin);
                        if variant == "no-unwind" {
                            let (bytes, _) = boundaries::without_unwind(&std::fs::read(&input)?)?;
                            let p = scratch.path().join(format!("{i}-{bin}"));
                            std::fs::write(&p, bytes)?;
                            input = p;
                        }
                        use freshbench::reuse;
                        let parts = match &ctx {
                            Some(c) => Some(reuse::boundary_parts(
                                c,
                                &variant,
                                reuse::Binary {
                                    build: &u.build,
                                    project: &pb.project,
                                    name: bin,
                                    stripped_sha256: &freshbench::manifest::sha256_file(
                                        &root.join(&u.stripped).join(bin),
                                    )?,
                                },
                                &freshbench::manifest::sha256_file(&input)?,
                                binary_timeout_s,
                                jobs,
                            )),
                            None => None,
                        };
                        // a stored listing is read again by today's reader; one it cannot
                        // read is no hit
                        // a stored listing is read again by today's reader; one it cannot
                        // read is no hit
                        let reused = parts
                            .as_ref()
                            .and_then(|p| reuse::replay(p, source.get(&reuse::key(p))?));
                        let asked = std::time::Duration::from_secs(binary_timeout_s);
                        let listed = match &reused {
                            // an earlier job's failure to list this binary is reused as it was
                            Some(r) => match &r.error {
                                Some(e) => Err(anyhow::anyhow!("{e}")),
                                None => Ok((r.found.clone(), r.usage, r.export.clone(), None)),
                            },
                            None => adapters::list_functions_within_export(&t, &input, asked, job)
                                .map(|l| {
                                    let (export, raw) = reuse::recorded(&variant, &l);
                                    (l.found, Some(l.usage), export, raw)
                                }),
                        };
                        if variant == "no-unwind" {
                            let _ = std::fs::remove_file(&input);
                        }
                        // scored against the truth now, reused list or not
                        let record = reused.or_else(|| {
                            parts.map(|p| {
                                let (found, usage, error, export, listing) = match &listed {
                                    Ok((f, u, x, raw)) => {
                                        (f.clone(), *u, None, x.clone(), raw.clone())
                                    }
                                    Err(e) => (
                                        Vec::new(),
                                        None,
                                        Some(freshbench::r5::clip_error(&format!("{e:#}"), 300)),
                                        None,
                                        None,
                                    ),
                                };
                                reuse::Listed {
                                    entry: reuse::Entry::fresh(
                                        p,
                                        reuse::listing_reusable(error.as_deref(), jobs),
                                    ),
                                    found,
                                    usage,
                                    error,
                                    export,
                                    listing,
                                }
                            })
                        });
                        let (counts, error, usage) = match listed {
                            Ok((found, usage, _, _)) => {
                                (boundaries::score(&truth, &found, arm, &plt), None, usage)
                            }
                            Err(e) => (
                                boundaries::score(&truth, &[], arm, &plt),
                                Some(freshbench::r5::clip_error(&format!("{e:#}"), 300)),
                                None,
                            ),
                        };
                        eprintln!(
                            "{} {bin}: {} of {} starts",
                            u.build, counts.start_match, counts.truth
                        );
                        let row = boundaries::Row {
                            tool: t.name().to_string(),
                            variant: variant.clone(),
                            project: pb.project.clone(),
                            arch: pb.arch.clone(),
                            compiler: pb.compiler.clone(),
                            config: pb.config.clone(),
                            binary: bin.clone(),
                            stripped_sha256: pb.binaries[bin].stripped_sha256.clone(),
                            counts,
                            error,
                            usage,
                            jobs: jobs.max(1) as u32,
                        };
                        Ok((row, record))
                    })
                    .collect()
            });
            // a shard that holds no binary of this job leaves no file: the
            // publication gate counts a job where a result file is
            if rows.is_empty() && shard.is_some() {
                eprintln!("{tool}: this shard holds no binary of this job");
                return Ok(ExitCode::SUCCESS);
            }
            if let Some(d) = out.parent() {
                std::fs::create_dir_all(d)?;
            }
            let mut f = std::io::BufWriter::new(std::fs::File::create(&out)?);
            let mut found = String::new();
            for r in rows {
                let (row, record) = r?;
                serde_json::to_writer(&mut f, &row)?;
                std::io::Write::write_all(&mut f, b"\n")?;
                if let Some(r) = record {
                    found.push_str(&serde_json::to_string(&r)?);
                    found.push('\n');
                }
            }
            if let (Some(path), true) = (found_out, ctx.is_some()) {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(&path, found)?;
            }
        }
        Cmd::BoundariesSummary { rows: paths } => {
            let rows = freshbench::boundaries::load(&paths)?;
            print_json(&freshbench::boundaries::summarize(&rows))?
        }
        Cmd::ReuseMarkKills { dir, jobs, kills } => {
            let n = freshbench::reuse::mark_after_kills(&dir, jobs, kills)?;
            eprintln!("{n} entries marked not reusable ({kills} kills, {jobs} binaries at once)");
        }
        Cmd::ReuseContext {
            pins,
            registry,
            tool,
            adapter_dir,
            env_file,
            out,
        } => {
            use freshbench::{provenance as pv, reuse};
            anyhow::ensure!(tool != "fission", "fission outputs are never reused");
            let registry: std::collections::BTreeMap<String, freshbench::policy::ToolInfo> =
                serde_json::from_str(&read(&registry)?)
                    .with_context(|| format!("{}: not a tool registry", registry.display()))?;
            let env = read(&env_file)?;
            anyhow::ensure!(
                !env.trim().is_empty(),
                "{}: the environment record is empty",
                env_file.display()
            );
            let ctx = reuse::Context {
                tool_version: pv::tool_version(
                    &tool,
                    &registry,
                    &pv::read_pins(&read(&pins)?),
                    "",
                )?,
                adapter_sha256: reuse::files_sha256(&adapter_dir)?,
                env_sha256: freshbench::manifest::sha256_bytes(env.as_bytes()),
                tool,
            };
            std::fs::write(&out, serde_json::to_vec_pretty(&ctx)?)?;
        }
        Cmd::Provenance { action } => match action {
            ProvCmd::Write {
                pins,
                registry,
                tool,
                fission_sha,
                freshbench_commit,
                qualify_run,
                evaluate_run,
                arch,
                project,
                build,
                track,
                sweep,
                internal,
                corpus_id,
                corpus_manifest_sha256,
                out,
                reuse_entries,
            } => {
                anyhow::ensure!(
                    corpus_id.is_empty() == corpus_manifest_sha256.is_empty(),
                    "--corpus-id and --corpus-manifest-sha256 go together"
                );
                use freshbench::provenance as pv;
                let pins = pv::read_pins(&read(&pins)?);
                let registry: std::collections::BTreeMap<String, freshbench::policy::ToolInfo> =
                    serde_json::from_str(&read(&registry)?)
                        .with_context(|| format!("{}: not a tool registry", registry.display()))?;
                let p = pv::Provenance {
                    tool_version: pv::tool_version(&tool, &registry, &pins, &fission_sha)?,
                    tool,
                    freshbench_commit,
                    qualify_run,
                    evaluate_run,
                    arch,
                    project,
                    build: if build.is_empty() {
                        "all".into()
                    } else {
                        build
                    },
                    track,
                    corpus: corpus_id,
                    corpus_manifest_sha256,
                    sweep,
                    internal,
                    reuse: match &reuse_entries {
                        Some(d) if d.is_dir() => freshbench::reuse::entries_under(d)?,
                        _ => Vec::new(),
                    },
                };
                if let Some(d) = out.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(&out, serde_json::to_vec_pretty(&p)?)?;
            }
            ProvCmd::Meta {
                dir,
                corpus,
                note,
                out,
            } => {
                use freshbench::provenance as pv;
                freshbench::internal::refuse_internal_input(&dir)?;
                let m = pv::meta(&pv::load(&dir)?, &corpus, &note)?;
                std::fs::write(&out, serde_json::to_vec_pretty(&m)?)?;
            }
        },
        Cmd::Quickcount { build_dir } => {
            println!("{}", freshbench::prepare::quick_count(&build_dir)?)
        }
        Cmd::Status { file, pairs } => freshbench::provenance::set_status(&file, &pairs)?,
        Cmd::Speed { paths, json } => {
            for p in &paths {
                freshbench::internal::refuse_internal_input(p)?;
            }
            let s = freshbench::speed::summarize(&freshbench::speed::load(&paths)?);
            if json {
                print_json(&s)?
            } else {
                print!("{}", freshbench::speed::render(&s))
            }
        }
        Cmd::QualityDiagnostics {
            rows,
            corpus,
            manifest,
        } => {
            print_json(&freshbench::quality::run(&corpus, &rows, &manifest)?)?;
        }
        Cmd::Sweep { action } => match action {
            SweepCmd::Run {
                root,
                cli,
                repo,
                label,
                runs,
                resource_root,
                jobs,
                builds,
                only,
                binary_timeout_s,
                function_timeout_s,
                budget,
                force,
            } => {
                freshbench::adapters::refuse_instrumented_run("sweep run")?;
                let run = freshbench::sweep::run(&freshbench::sweep::RunArgs {
                    root,
                    cli,
                    repo,
                    label,
                    runs,
                    resource_root,
                    jobs,
                    builds,
                    only,
                    binary_timeout_s,
                    function_timeout_s,
                    budget,
                    force,
                })?;
                print!(
                    "{}",
                    freshbench::sweep::render_report(&freshbench::sweep::report(&run)?)
                );
            }
            SweepCmd::Report { run, json } => {
                let r = freshbench::sweep::report(&run)?;
                if json {
                    print_json(&r)?
                } else {
                    print!("{}", freshbench::sweep::render_report(&r))
                }
            }
            SweepCmd::Diff { a, b, json, keep } => {
                let d = freshbench::sweep::diff(&a, &b, keep)?;
                if json {
                    print_json(&d)?
                } else {
                    print!("{}", freshbench::sweep::render_diff(&d))
                }
            }
        },
        Cmd::Assemble {
            prepared,
            out,
            license,
        } => {
            let n = freshbench::corpus::assemble(&prepared, license.as_deref(), &out)?;
            eprintln!(
                "{}: {n} files written to {}",
                prepared.display(),
                out.display()
            );
        }
        Cmd::Report {
            root,
            out,
            site_root,
            meta,
            resamples,
            keep,
            matched,
            corpus,
            truth,
            truth_digest,
            dedup,
            dedup_level,
            boundaries,
            speed,
            tools,
            last_commits,
            now,
            max_idle_days,
            no_recompile,
            tracks,
        } => {
            if no_recompile {
                let mut side = Vec::new();
                rows::walk_sorted(&root, &mut |p| {
                    if p.to_string_lossy().ends_with(".recompile.jsonl") {
                        side.push(p.to_path_buf())
                    }
                })?;
                anyhow::ensure!(
                    side.is_empty(),
                    "--no-recompile: recompile side files among the rows: {}",
                    side[0].display()
                );
            }
            let mut meta: freshbench::report::Meta = match meta {
                Some(p) => serde_json::from_str(&read(&p)?)?,
                None => Default::default(),
            };
            // the official report never takes sample-set results: they have
            // their own section (`sample site`)
            for d in std::iter::once(&root).chain(&boundaries).chain(&speed) {
                freshbench::sample::refuse_sample_input(d)?;
                // a run that carries one tool's results over from another sweep
                // is an internal comparison, never a leaderboard
                freshbench::internal::refuse_internal_input(d)?;
            }
            // compiler clones are in no metric (owner decision 2026-12-03)
            let (mut table, mut clones) = rows::load_table_and_clones(&root)?;
            meta.language = table
                .values()
                .flat_map(|per| per.values())
                .map(|r| r.language)
                .next()
                .unwrap_or_default();
            if let Some(c) = &corpus {
                let before = table.len();
                let targets = freshbench::dataset::targets(c)?;
                anyhow::ensure!(
                    table.is_empty() || meta.language == targets[0].language,
                    "the result rows are {} but the corpus at {} is {}",
                    meta.language,
                    c.display(),
                    targets[0].language
                );
                meta.language = targets[0].language;
                let known: std::collections::BTreeSet<_> =
                    targets.iter().map(|t| t.key.clone()).collect();
                let stray = table.keys().filter(|k| !known.contains(*k)).count();
                anyhow::ensure!(
                    stray == 0,
                    "{stray} result rows are not functions of the corpus at {}",
                    c.display()
                );
                if let Some(dir) = &truth {
                    let store = freshbench::truth::Store::open(dir, &[], truth_digest.as_deref())?;
                    store.check(&targets)?;
                    clones.extend(store.compiler_clones(&targets).into_keys());
                    anyhow::ensure!(
                        store.len() == targets.len(),
                        "the truth artifact has {} records for the corpus's {} functions",
                        store.len(),
                        targets.len()
                    );
                    // a row must agree with the truth it is reported against
                    let truth_rows = store.corpus_truth();
                    let by_key: std::collections::BTreeMap<_, _> =
                        truth_rows.iter().map(|(k, g, _)| (k, g)).collect();
                    for (k, per) in &table {
                        for (tool, r) in per {
                            if let (Some(g), Some(t)) = (r.source_graph, by_key.get(k)) {
                                anyhow::ensure!(
                                    g == **t,
                                    "{k}: the row of {tool} has source graph {g:?} but the truth artifact has {t:?}"
                                );
                            }
                        }
                    }
                    freshbench::rows::install_corpus_truth(truth_rows);
                }
                freshbench::report::add_corpus_targets(&mut table, &targets, &clones);
                meta.notes.push(format!(
                    "denominator: the corpus's {} selected functions ({} had no result from any tool{})",
                    table.len(),
                    table.len() - before,
                    if truth.is_some() {
                        "; their source graphs are from the truth artifact"
                    } else {
                        ""
                    }
                ));
            }
            if !clones.is_empty() {
                meta.notes.push(format!(
                    "{} functions are compiler clones (`compiler_clone`): the code at their entry is not the source function, so they are in no metric and no denominator, for every tool",
                    clones.len()
                ));
            }
            // R5 reads every binary's final rows, before any view drops one
            let r5_outcomes = tracks.then(|| freshbench::r5::outcomes(&table));
            let all = table.len();
            if !dedup.is_empty() {
                let reps: Vec<freshbench::clones::Report> = dedup
                    .iter()
                    .map(|d| Ok(serde_json::from_str(&read(d)?)?))
                    .collect::<Result<_>>()?;
                table = freshbench::report::dedup(&table, &reps, dedup_level)?;
                meta.notes.push(format!(
                    "one function per {dedup_level:?} clone group: {} of {all} rows",
                    table.len()
                ));
            }
            if matched {
                let before = table.len();
                table = freshbench::report::matched(&table);
                meta.notes.push(format!(
                    "matched track: functions present in every build, {} of {before} rows",
                    table.len()
                ));
            }
            let mut brows = freshbench::boundaries::load(&boundaries)?;
            let mut trows = freshbench::speed::load(&speed)?;
            if let Some(reg) = &tools {
                let registry: std::collections::BTreeMap<String, freshbench::policy::ToolInfo> =
                    serde_json::from_str(&read(reg)?)?;
                let last: std::collections::BTreeMap<String, String> = match &last_commits {
                    Some(p) => serde_json::from_str(&read(p)?)?,
                    None => Default::default(),
                };
                let now = now.context("--now is required with --tools")?;
                let present: std::collections::BTreeSet<String> = table
                    .values()
                    .flat_map(|m| m.keys().cloned())
                    .chain(brows.iter().map(|r| r.tool.clone()))
                    .chain(trows.iter().map(|r| r.tool.clone()))
                    .collect();
                let (mut keep_tools, mut notes) = freshbench::policy::publishable(
                    &present,
                    &registry,
                    &last,
                    &now,
                    max_idle_days,
                )?;
                // a language's table has the tools that declared the language
                // (RFC D8): the others are not applicable there, never 0 %
                if !meta.language.is_c() {
                    let (declared, more) =
                        freshbench::policy::declared_in(&keep_tools, &registry, meta.language);
                    keep_tools = declared;
                    notes.extend(more);
                }
                for m in table.values_mut() {
                    m.retain(|t, _| keep_tools.contains(t));
                }
                table.retain(|_, m| !m.is_empty() || corpus.is_some());
                brows.retain(|r| keep_tools.contains(&r.tool));
                trows.retain(|r| keep_tools.contains(&r.tool));
                meta.notes.extend(notes);
            }
            // Who is in the boundary table does not depend on --tools: the registry
            // is read from there when it is given, else the one this build was made
            // with (`ci/tools.json`). Speed rows (`trows`) are not filtered by it, and
            // R5 (--tracks) reads every boundary row: radare2 core's list-mode runs are
            // its engine's one R5 entry, and r2dec's (the same engine, `engine` in the
            // registry) are not R5's (D12, `r5::entries`).
            let registry: std::collections::BTreeMap<String, freshbench::policy::ToolInfo> =
                match &tools {
                    Some(reg) => serde_json::from_str(&read(reg)?)?,
                    None => freshbench::policy::embedded_registry(),
                };
            let (in_table, boundary_notes) = freshbench::policy::boundary_tools(
                &brows.iter().map(|r| r.tool.clone()).collect(),
                &registry,
            );
            let (speed_summary, speed_notes) =
                freshbench::speed::summarize_for_report(&trows, &brows);
            meta.notes.extend(speed_notes);
            // R5 decides which list-mode runs count, engine by engine (D12)
            let r5_brows = tracks.then(|| brows.clone());
            brows.retain(|r| in_table.contains(&r.tool));
            meta.notes.extend(boundary_notes);
            anyhow::ensure!(
                !no_recompile
                    || table
                        .values()
                        .all(|per| per.values().all(|r| r.recompile.is_none())),
                "--no-recompile: rows carry recompile results"
            );
            let extras = freshbench::report::Extras {
                boundaries: (!brows.is_empty()).then(|| freshbench::boundaries::summarize(&brows)),
                speed: (!speed_summary.overall.is_empty()).then_some(speed_summary),
                no_recompile,
            };
            let site_root = site_root.unwrap_or_else(|| out.clone());
            let dir = out.strip_prefix(&site_root).map_err(|_| {
                anyhow::anyhow!(
                    "--out {} is not inside --site-root {}",
                    out.display(),
                    site_root.display()
                )
            })?;
            let dir: Vec<String> = dir
                .components()
                .map(|c| match c {
                    std::path::Component::Normal(p) => Ok(p.to_string_lossy().into_owned()),
                    _ => Err(anyhow::anyhow!(
                        "--out must be a plain path below --site-root"
                    )),
                })
                .collect::<Result<_>>()?;
            let mut files = freshbench::report::site_localized(
                &table,
                &meta,
                resamples,
                keep,
                &extras,
                &dir.join("/"),
            );
            if let (Some(outcomes), Some(r5_brows)) = (&r5_outcomes, &r5_brows) {
                let shown: std::collections::BTreeSet<String> = table
                    .values()
                    .flat_map(|m| m.keys().cloned())
                    .chain(r5_brows.iter().map(|r| r.tool.clone()))
                    .chain(trows.iter().map(|r| r.tool.clone()))
                    .collect();
                let killed = freshbench::r5::killed_runs(
                    &speed.iter().chain(&boundaries).cloned().collect::<Vec<_>>(),
                )?;
                let (r5, entries) = freshbench::r5::summarize(&freshbench::r5::Inputs {
                    timings: &trows,
                    outcomes,
                    boundaries: r5_brows,
                    killed: &killed,
                    registry: &registry,
                    tools: &shown,
                    language: meta.language,
                });
                // only the tracks pages are refused (owner decision 2026-12-04)
                match freshbench::r5::refusal(&entries) {
                    Some(why) => eprintln!("warning: {why}"),
                    None => files.extend(freshbench::r5::site(&r5, &dir.join("/"))),
                }
            }
            for (name, body) in &files {
                let path = site_root.join(name);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(path, body)?;
            }
            eprintln!(
                "{} files, {} rows, written to {}",
                files.len(),
                table.len(),
                out.display()
            );
        }
        Cmd::Dynamic { action } => match action {
            DynamicCmd::Starts { twin } => {
                let starts = freshbench::dynamic_run::function_starts(
                    &std::fs::read(&twin).with_context(|| format!("reading {}", twin.display()))?,
                )?;
                let list: Vec<String> = starts.iter().map(|a| format!("0x{a:x}")).collect();
                println!("{}", list.join(","));
            }
            DynamicCmd::Stops {
                count,
                twin,
                binary,
                n,
            } => {
                let r = freshbench::dynamic_run::stops_files(&count, &twin, &binary, n)?;
                println!("{}", serde_json::to_string_pretty(&r)?);
            }
            DynamicCmd::SameTruth { a, b } => {
                let read = |p: &PathBuf| -> Result<freshbench::dynamic_run::Record> {
                    freshbench::dynamic_run::parse_record(
                        &std::fs::read_to_string(p)
                            .with_context(|| format!("reading {}", p.display()))?,
                    )
                    .with_context(|| format!("the record {}", p.display()))
                };
                match freshbench::dynamic_run::truth_difference(&read(&a)?, &read(&b)?) {
                    None => println!("same normalised truth"),
                    Some(d) => {
                        println!("different normalised truth: {d}");
                        return Ok(std::process::ExitCode::from(1));
                    }
                }
            }
            DynamicCmd::B1 {
                reference,
                run,
                tool,
                twin,
            } => {
                // a dynamic-track measurement: never with telemetry on
                freshbench::adapters::refuse_instrumented_run("dynamic b1")?;
                let r = freshbench::dynamic_run::b1_files(&reference, &run, &tool, &twin)?;
                println!("{}", serde_json::to_string_pretty(&r)?);
            }
        },
        Cmd::Internal { action } => match action {
            InternalCmd::Compare { run } => print!("{}", freshbench::internal::compare(&run)?),
        },
        Cmd::Sample { action } => return sample_cmd(action),
        Cmd::History { action } => return history_cmd(action),
        Cmd::Dev { action } => return dev_cmd(action),
        Cmd::Signature { binary, address } => {
            let sigs = freshbench::dwarf::signatures(&std::fs::read(&binary)?)?;
            print_json(&sigs.get(&address))?;
        }
        Cmd::Recompile {
            root,
            tool,
            out,
            toolchain,
            limit,
        } => {
            use freshbench::recompile::ToolchainSource;
            let source = match toolchain.as_str() {
                "image" => ToolchainSource::Image,
                dir => ToolchainSource::Llvm(PathBuf::from(dir)),
            };
            let lines = freshbench::dataset::recompile_all(&root, &tool, &source, limit)?;
            if let Some(d) = out.parent() {
                std::fs::create_dir_all(d)?;
            }
            let mut w = std::io::BufWriter::new(std::fs::File::create(&out)?);
            let (mut compiled, mut exact, mut not_measured) = (0, 0, 0);
            for l in &lines {
                match &l.recompile {
                    Some(r) => {
                        compiled += u64::from(r.compiles);
                        exact += u64::from(r.exact);
                    }
                    None => not_measured += 1,
                }
                serde_json::to_writer(&mut w, l)?;
                w.write_all(b"\n")?;
            }
            eprintln!(
                "{tool}: {} functions, {compiled} compile, {exact} exact, \
                 {not_measured} not measured (no toolchain for their build)",
                lines.len()
            );
        }
        Cmd::Cfg { file, function } => {
            let t = read(&file)?;
            let tree = csyntax::parse(&t)?;
            let def = csyntax::output_function(&tree, &t, &function)
                .context("no single definition of the function")?;
            print_json(&cfg::build(def, &t))?;
        }
        Cmd::Gaps {
            root,
            tool,
            json,
            keep,
        } => {
            let table = rows::load_table(&root)?;
            let h = headroom::compute(&table, &tool, None, keep);
            if !h.tools.contains(&tool) {
                eprintln!("tool {tool:?} not in {:?}", h.tools);
                return Ok(ExitCode::from(2));
            }
            if let Some(p) = json {
                std::fs::write(&p, serde_json::to_vec_pretty(&h)?)?;
            }
            println!("{}", render_gaps(&h));
        }
        Cmd::Bands { root, json } => {
            #[derive(Default, serde::Serialize)]
            struct Cell {
                rows: u64,
                perfect: u64,
                #[serde(skip)]
                norm: Vec<f64>,
                median_normalized_ged: Option<f64>,
            }
            let mut per: BTreeMap<String, BTreeMap<&'static str, Cell>> = BTreeMap::new();
            rows::for_each_row(&root, |r| {
                let g = r.ged.as_ref();
                let b = bands::band(g.and_then(|g| g.source_nodes));
                let c = per.entry(r.tool.clone()).or_default().entry(b).or_default();
                c.rows += 1;
                if r.scored_ged() == Some(0.0) {
                    c.perfect += 1;
                }
                if let Some(n) = bands::normalized_ged(
                    r.scored_ged(),
                    g.and_then(|g| g.source_nodes),
                    g.and_then(|g| g.source_edges),
                ) {
                    c.norm.push(n);
                }
            })?;
            println!("| tool | band | rows | perfect | perfect % | median normalized GED |\n|---|---|---:|---:|---:|---:|");
            for (tool, m) in per.iter_mut() {
                for b in bands::labels().chain([bands::UNKNOWN]) {
                    let Some(c) = m.get_mut(b) else { continue };
                    c.norm.sort_by(f64::total_cmp);
                    c.median_normalized_ged =
                        (!c.norm.is_empty()).then(|| c.norm[c.norm.len() / 2]);
                    let pct = 100.0 * c.perfect as f64 / c.rows.max(1) as f64;
                    let med = c
                        .median_normalized_ged
                        .map(|m| format!("{m:.3}"))
                        .unwrap_or_default();
                    println!(
                        "| {tool} | {b} | {} | {} | {pct:.1}% | {med} |",
                        c.rows, c.perfect
                    );
                }
            }
            if let Some(p) = json {
                std::fs::write(&p, serde_json::to_vec_pretty(&per)?)?;
            }
        }
        Cmd::Determinism { root, limit } => {
            let mut seen: BTreeMap<(String, String), Vec<f64>> = BTreeMap::new();
            rows::for_each_row(&root, |r| {
                if let (Some(g), Some(sha)) = (r.scored_ged(), r.code_sha256.clone()) {
                    let v = seen.entry((r.key.to_string(), sha)).or_default();
                    if !v.contains(&g) {
                        v.push(g);
                    }
                }
            })?;
            let bad: Vec<_> = seen.iter().filter(|(_, v)| v.len() > 1).collect();
            for ((rid, sha), v) in bad.iter().take(limit) {
                println!("{rid}@{}\t{v:?}", &sha[..12.min(sha.len())]);
            }
            println!(
                "{} (ground truth, output) pairs with more than one GED",
                bad.len()
            );
            if !bad.is_empty() {
                return Ok(ExitCode::from(1));
            }
        }
        Cmd::Manifest { action } => match action {
            ManifestCmd::Build {
                root,
                out,
                provenance,
            } => {
                let mut prov = manifest::Provenance::default();
                if let Some(p) = provenance {
                    let v: serde_json::Value = serde_json::from_str(&read(&p)?)?;
                    if let Some(b) = v.get("builds").and_then(|b| b.as_object()) {
                        for (k, x) in b {
                            let (proj, build) = k
                                .split_once('|')
                                .context("builds key must be project|build")?;
                            prov.builds.insert(
                                (proj.into(), build.into()),
                                serde_json::from_value(x.clone())?,
                            );
                        }
                    }
                    if let Some(p) = v.get("projects").and_then(|b| b.as_object()) {
                        for (k, x) in p {
                            prov.projects
                                .insert(k.clone(), serde_json::from_value(x.clone())?);
                        }
                    }
                }
                // binaries of an assembled corpus carry their build's exact
                // compiler version line and flags
                if root.join("truth").is_dir() {
                    for u in freshbench::corpus::units(&root)? {
                        let t = &u.targets;
                        let e = prov
                            .builds
                            .entry((t.project.clone(), u.build.clone()))
                            .or_default();
                        e.entry("compiler_version".into())
                            .or_insert_with(|| t.compiler_version.clone().into());
                        e.entry("flags".into())
                            .or_insert_with(|| t.flags.clone().into());
                    }
                }
                let entries = manifest::build(&root, &prov)?;
                manifest::write(&entries, &out)?;
                print_json(&manifest::summarize(&entries))?;
            }
            ManifestCmd::Verify { root, manifest: m } => {
                let problems = manifest::verify(&root, &manifest::read(&m)?)?;
                for p in problems.iter().take(200) {
                    println!("{p}");
                }
                println!("{} problems", problems.len());
                if !problems.is_empty() {
                    return Ok(ExitCode::from(1));
                }
            }
            ManifestCmd::Summary { manifest: m } => {
                print_json(&manifest::summarize(&manifest::read(&m)?))?
            }
        },
        Cmd::Pilot { action } => match action {
            PilotCmd::PrepareGo {
                pilot,
                pin,
                out,
                builds,
                zstd,
                rule,
            } => {
                let cap = rule
                    .map(|p| {
                        freshbench::lang::go_prepare::RowCap::from_rule(
                            &std::fs::read(&p).with_context(|| format!("read {}", p.display()))?,
                        )
                        .with_context(|| p.display().to_string())
                    })
                    .transpose()?;
                let opened = freshbench::pilot::open(&pilot, &pin)?;
                print_json(&freshbench::lang::go_prepare::prepare(
                    &opened, &out, &builds, &zstd, cap,
                )?)?;
            }
            PilotCmd::CountGo { build, tree } => {
                print_json(&freshbench::lang::go_prepare::count(&build, &tree)?)?
            }
            PilotCmd::CodeBytesGo {
                record,
                bin,
                module,
            } => print_json(&freshbench::code_bytes::go_build(
                &record,
                &bin,
                module.as_deref(),
            )?)?,
            PilotCmd::CodeBytesTree { bin, root } => {
                print_json(&freshbench::code_bytes::tree_build(&bin, &root)?)?
            }
            PilotCmd::RustPrepare {
                pilot,
                pin,
                out,
                zstd,
            } => {
                let opened = freshbench::lang::rust_prepare::open(&pilot, &pin)?;
                print_json(&freshbench::lang::rust_prepare::prepare(
                    &opened, &out, &zstd,
                )?)?;
            }
            PilotCmd::CountRust { build, tree } => {
                print_json(&freshbench::lang::rust_prepare::count(&build, &tree)?)?
            }
            PilotCmd::RustVerify {
                pilot,
                pin,
                corpus,
                zstd,
            } => {
                let opened = freshbench::lang::rust_prepare::open(&pilot, &pin)?;
                freshbench::lang::rust_prepare::verify(&opened, &corpus, &zstd)?;
                println!("Rust diagnostic corpus verified");
            }
            PilotCmd::RustEvaluate {
                pilot,
                pin,
                corpus,
                out,
                adapter,
                tool,
                tool_version,
                executable,
                zstd,
            } => {
                let opened = freshbench::lang::rust_prepare::open(&pilot, &pin)?;
                freshbench::lang::rust_prepare::evaluate(
                    &opened,
                    &corpus,
                    &out,
                    &freshbench::lang::rust_prepare::DiagnosticOptions {
                        adapter: &adapter,
                        tool: &tool,
                        version: &tool_version,
                        executable: &executable,
                        zstd: &zstd,
                    },
                )?;
                println!("unpublished Rust diagnostic report: {}", out.display());
            }
            PilotCmd::Prepare {
                pilot,
                pin,
                out,
                builds,
                zstd,
                summary,
                rule,
            } => {
                let row_cap = match &rule {
                    Some(p) => Some(
                        freshbench::pilot::rule_row_cap(
                            &std::fs::read(p).with_context(|| format!("read {}", p.display()))?,
                        )
                        .with_context(|| p.display().to_string())?,
                    ),
                    None => None,
                };
                let opened = freshbench::pilot::open(&pilot, &pin)?;
                eprintln!(
                    "pilot {}: manifest {} verified, {} files",
                    pilot.display(),
                    opened.manifest_sha256,
                    opened.files
                );
                eprintln!(
                    "row cap: {}",
                    row_cap.map_or("none (every eligible function)".into(), |n| format!(
                        "{n} per (project, build)"
                    ))
                );
                let s = freshbench::pilot::prepare(&opened, &out, &builds, &zstd, row_cap)?;
                for u in &s.units {
                    println!(
                        "{}/{}: rows {} of {} source functions ({} refused)",
                        u.build,
                        u.project,
                        u.stats.get("rows").copied().unwrap_or(0),
                        u.stats.get("source_functions").copied().unwrap_or(0),
                        u.refused.len()
                    );
                }
                println!("total {:?}", s.total);
                if let Some(p) = summary {
                    std::fs::write(p, serde_json::to_vec_pretty(&s)?)?;
                }
            }
            PilotCmd::Count { build } => print_json(&freshbench::pilot::count(&build)?)?,
        },
        Cmd::QualifyLanguage {
            corpus,
            rows: rows_dir,
            tool,
            language,
            min_share,
        } => {
            let lang = freshbench::language::Language::parse(&language)
                .with_context(|| format!("{language}: not a language (c, cpp, go, rust)"))?;
            let targets = freshbench::dataset::targets(&corpus)?;
            anyhow::ensure!(
                targets[0].language == lang,
                "the corpus at {} is {} but the qualification is for {lang}",
                corpus.display(),
                targets[0].language
            );
            let keys: std::collections::BTreeSet<_> =
                targets.iter().map(|t| t.key.clone()).collect();
            let table = rows::load_table(&rows_dir)?;
            let q = freshbench::qualify::qualify(&table, &keys, &tool, lang, min_share)?;
            print_json(&q)?;
            if q.verdict == "below_threshold" {
                return Ok(ExitCode::from(1));
            }
        }
        Cmd::Truth { action } => match action {
            TruthCmd::Build {
                root,
                out,
                manifest,
                builds,
                jobs,
            } => {
                let h = freshbench::truth::build(
                    &root,
                    &out,
                    &freshbench::truth::BuildOptions {
                        builds: &builds,
                        manifest: manifest.as_deref(),
                        jobs,
                    },
                )?;
                print_json(&h)?;
            }
            TruthCmd::Verify {
                artifact,
                manifest,
                corpus,
                digest,
            } => {
                let problems = freshbench::truth::verify(
                    &artifact,
                    manifest.as_deref(),
                    corpus.as_deref(),
                    digest.as_deref(),
                )?;
                for p in problems.iter().take(200) {
                    println!("{p}");
                }
                println!("{} problems", problems.len());
                if !problems.is_empty() {
                    return Ok(ExitCode::from(1));
                }
            }
            TruthCmd::Show { artifact } => print_json(&freshbench::truth::read_header(&artifact)?)?,
        },
        Cmd::ReTruth { action } => return freshbench::retruth::run(action),
        Cmd::IdentityMap { action } => match action {
            IdentityMapCmd::Generate {
                root,
                out,
                allow_partial,
            } => {
                let m = freshbench::identity::build_map(&root)?;
                print_json(&m.header)?;
                if !m.header.complete && !allow_partial {
                    anyhow::bail!(
                        "{} of {} targets have no unique DIE (binaries missing or ambiguous); \
                         --allow-partial writes the map anyway",
                        m.header.targets
                            - m.entries
                                .iter()
                                .filter(|e| e.resolved.is_resolved())
                                .count(),
                        m.header.targets
                    );
                }
                let gz = out.extension().is_some_and(|e| e == "gz");
                std::fs::write(&out, m.to_bytes(gz)?)
                    .with_context(|| format!("write {}", out.display()))?;
            }
            IdentityMapCmd::Verify { root, map } => {
                let now = freshbench::identity::build_map(&root)?;
                let had = freshbench::identity::IdentityMap::read(&map)?;
                if now != had {
                    println!(
                        "{}: differs from the map generated from {}",
                        map.display(),
                        root.display()
                    );
                    return Ok(ExitCode::from(1));
                }
                println!(
                    "{}: identical to the map generated from the corpus",
                    map.display()
                );
            }
        },
        Cmd::Callsites {
            objdump_text,
            address,
            output,
            function,
            delta,
        } => {
            let funcs = callsites::parse_objdump(&read(&objdump_text)?);
            let a2n = callsites::symbol_table(&funcs);
            let f = funcs
                .get(&address)
                .context("no function at that address in the objdump")?;
            let code = read(&output)?;
            let tree = csyntax::parse(&code)?;
            let def = csyntax::output_function(&tree, &code, &function)
                .context("no function in the output")?;
            let feats = csyntax::features(def, &code);
            print_json(&callsites::compare(&f.calls, &feats.calls, &a2n, delta))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn render_gaps(h: &headroom::Headroom) -> String {
    let o = &h.overall;
    let others: Vec<_> = h.tools.iter().filter(|t| **t != h.tool).cloned().collect();
    let mut s = format!("# {}: headroom against {}\n\n", h.tool, others.join(", "));
    s += &format!(
        "rows {}; perfect {}; reachable (another tool perfect, {} not) {}; no score where another tool scored {}\n",
        o.rows, o.perfect, h.tool, o.reachable, o.uncovered
    );
    s += &format!(
        "GED on {} rows both scored: {} {:.0}, per-row best of all tools {:.0}; gap to the best other tool {:.0}\n\n",
        h.common_rows, h.tool, h.tool_ged_on_common, h.virtual_best_ged_on_common, o.gap
    );
    s += "| band | rows | perfect | reachable | gap | no score |\n|---|---:|---:|---:|---:|---:|\n";
    for b in bands::labels().chain([bands::UNKNOWN]) {
        if let Some(g) = h.by_band.get(b) {
            s += &format!(
                "| {b} | {} | {} | {} | {:.0} | {} |\n",
                g.rows, g.perfect, g.reachable, g.gap, g.uncovered
            );
        }
    }
    s += "\n| outcome | rows | reachable | gap |\n|---|---:|---:|---:|\n";
    for (k, g) in &h.by_outcome {
        s += &format!("| {k} | {} | {} | {:.0} |\n", g.rows, g.reachable, g.gap);
    }
    if !h.by_tag.is_empty() {
        s += "\nShape tags (a row counts under each of its tags; totals overlap):\n\n| tag | rows | reachable | gap | worst rows |\n|---|---:|---:|---:|---|\n";
        let mut tags: Vec<_> = h.by_tag.iter().collect();
        tags.sort_by(|a, b| b.1.gap.total_cmp(&a.1.gap).then(a.0.cmp(b.0)));
        for (t, g) in tags {
            let ex: Vec<_> = g
                .examples
                .iter()
                .take(3)
                .map(|e| format!("{} ({:.0})", e.row, e.gap))
                .collect();
            s += &format!(
                "| {t} | {} | {} | {:.0} | {} |\n",
                g.rows,
                g.reachable,
                g.gap,
                ex.join(", ")
            );
        }
    }
    s += "\nSimilarity gaps (GED), not correctness defects.";
    s
}

fn read_rows_file(p: &std::path::Path) -> Result<Vec<freshbench::rows::Row>> {
    use std::io::BufRead;
    let mut v = Vec::new();
    for l in freshbench::rows::open_lines(p)?.lines() {
        let l = l?;
        if !l.trim().is_empty() {
            v.push(serde_json::from_str(&l)?);
        }
    }
    Ok(v)
}

/// Cost of the requested sample workload, not of the subset that scored.
/// Never mix imported sweep timings with local sample measurements.
fn sample_report_speed(
    work: &std::path::Path,
    s: &freshbench::sample::Sample,
    table: &rows::Table,
    imported: &BTreeMap<String, freshbench::sample::Imported>,
    notes: &mut Vec<String>,
) -> Result<Option<freshbench::speed::Summary>> {
    use freshbench::{adapters::Usage, speed};
    use std::collections::BTreeSet;
    let root = work.join("root/results");
    if !root.is_dir() {
        return Ok(None);
    }
    let mut expected = BTreeMap::new();
    for row in &s.rows {
        *expected
            .entry((row.build(), row.project.clone(), row.binary.clone()))
            .or_insert(0u64) += 1;
    }
    let valid_usage = |u: &Usage| {
        [u.wall_s, u.cpu_s, u.max_rss_mb]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0)
    };
    let mut by_tool: BTreeMap<String, Vec<speed::Timing>> = BTreeMap::new();
    for t in speed::load(&[root])? {
        if t.track == "decompile" && !imported.contains_key(&t.tool) {
            by_tool.entry(t.tool.clone()).or_default().push(t);
        }
    }
    let mut complete = Vec::new();
    let shown: BTreeSet<_> = table.values().flat_map(|m| m.keys()).collect();
    for tool in shown {
        if imported.contains_key(tool) {
            continue;
        }
        let timings = by_tool.remove(tool).unwrap_or_default();
        let measured: BTreeMap<_, _> = timings
            .iter()
            .map(|t| {
                (
                    (
                        rows::build_name(&t.arch, &t.compiler, &t.config),
                        t.project.clone(),
                        t.binary.clone(),
                    ),
                    t.functions,
                )
            })
            .collect();
        if measured != expected
            || timings.len() != expected.len()
            || timings.iter().any(|t| {
                t.jobs == 0
                    || t.reused_from.is_some()
                    || !valid_usage(&t.usage)
                    || t.solo_rerun
                        .as_ref()
                        .is_some_and(|r| !valid_usage(&r.first_usage))
            })
        {
            notes.push(format!(
                "Cost for {tool} not reported: missing, reused, invalid or mismatched sample timing measurements."
            ));
            continue;
        }
        complete.extend(timings);
    }
    if complete.is_empty() {
        return Ok(None);
    }
    notes.push(
        "Cost covers the full requested sample workload, including failed requests and retries, not only scored rows. Imported sweep results are excluded. Wall time is the sum of per-binary elapsed times, not the run's elapsed time; CPU time is process-tree user + system time, not host CPU utilization."
            .into(),
    );
    Ok(Some(speed::summarize(&complete)))
}

fn sample_report(
    work: &std::path::Path,
    s: &freshbench::sample::Sample,
    tool_note: &str,
    notes: &[String],
) -> Result<()> {
    let (table, left_out, _) = freshbench::sample::load_common(work, s, None)?;
    let mut extra = notes.to_vec();
    if left_out > 0 {
        extra.push(format!(
            "PARTIAL: {left_out} of {} sample rows are left out for every tool because a tool shown has no output for their binary; the {} rows left are the same for all tools.",
            s.rows.len(),
            table.len()
        ));
    }
    // where the other tools' outputs came from (written by `sample run`)
    let others: BTreeMap<String, freshbench::sample::Imported> =
        match std::fs::read(work.join("others.json")) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
    if !others.is_empty() {
        extra.push(format!(
                "Other tools' outputs were taken from earlier sweep artifacts and rescored by this build's scorer: {}.",
                others.iter().map(|(t, i)| i.describe(t)).collect::<Vec<_>>().join("; ")
            ));
        extra.push(
                "Not like for like in one respect: the tool under test was asked only for the sample's addresses (about 20 per binary), while the other tools' outputs come from sweep jobs that asked for every selected function of the binary (up to 300). A tool's output for one function can depend on which others were requested."
                    .to_string(),
            );
    }
    let speed = sample_report_speed(work, s, &table, &others, &mut extra)?;
    let meta = freshbench::sample::meta(s, tool_note, extra)?;
    let extras = freshbench::report::Extras {
        speed,
        ..Default::default()
    };
    let mut files = freshbench::report::site_with(&table, &meta, 2000, 5, &extras);
    // A holdout run stays one whichever sample file the report is made with
    // (`sample report` without `--sample` reads the pinned one): the mark the
    // run was given is kept, and the report of a holdout is aggregate-only.
    let holdout = s.header.derivation.as_ref().is_some_and(|d| d.is_holdout())
        || freshbench::sample_rotation::is_holdout_run(work);
    if holdout {
        files = freshbench::sample_rotation::aggregate_only(files)?;
    }
    let out = work.join("report");
    std::fs::create_dir_all(&out)?;
    for (n, b) in &files {
        std::fs::write(out.join(n), b)?;
    }
    let mut marker = serde_json::json!({"sample": true, "label": s.label()});
    if holdout {
        marker["holdout"] = true.into();
    }
    std::fs::write(
        work.join(freshbench::sample::MARKER),
        serde_json::to_vec_pretty(&marker)?,
    )?;
    let sm = freshbench::report::summarize(&table, 2000);
    println!("{}", meta.title);
    for n in &meta.notes[3..] {
        println!("{n}");
    }
    if left_out > 0 {
        println!(
            "PARTIAL: {} of {} sample rows (outputs missing for the rest)",
            table.len(),
            s.rows.len()
        );
    }
    println!(
        "{:<12} {:>11} {:>8} {:>16} {:>9} {:>9}",
        "tool", "scored/rows", "perfect", "95% interval", "mean GED", "median"
    );
    for t in &sm.tools {
        let (o, d) = (&sm.overall[t], &sm.distance[t]);
        println!(
            "{:<12} {:>5}/{:<5} {:>8} {:>7.1}-{:<7.1}% {:>9.2} {:>9.2}",
            t,
            o.scored,
            o.rows,
            o.perfect,
            100.0 * o.perfect_rate_ci95.0,
            100.0 * o.perfect_rate_ci95.1,
            d.mean,
            d.median
        );
    }
    if let Some(speed) = &extras.speed {
        println!("{}", freshbench::speed::render(speed));
    }
    println!("report: {}", out.join("index.html").display());
    Ok(())
}

fn dev_cmd(action: DevCmd) -> Result<ExitCode> {
    match action {
        DevCmd::Log { action } => return log_cmd(action),
        DevCmd::Diagnostics { pairs, out, title } => {
            let d = freshbench::diagnostics_delta::compute(&pairs)?;
            freshbench::diagnostics_view::write(&d, &title, &out)?;
            for (name, t) in [
                ("data_flow", &d.data_flow),
                ("type_layout", &d.type_layout),
                ("semantic", &d.semantic),
            ] {
                if let Some(t) = t {
                    println!(
                        "{name}: {} judged, {} not applicable, {} moved",
                        t.compared,
                        t.not_applicable,
                        t.pairs.len()
                    );
                }
            }
            if let Some(r) = &d.readability {
                println!(
                    "readability: {} compared, {} left out, {} differ",
                    r.compared,
                    r.incomplete,
                    r.pairs.len()
                );
            }
            println!("{}", out.join("diagnostics.html").display());
        }
        DevCmd::Tracks {
            base,
            head,
            tool,
            tools,
            out,
            title,
        } => {
            let registry: std::collections::BTreeMap<String, freshbench::policy::ToolInfo> =
                match &tools {
                    Some(p) => serde_json::from_slice(
                        &std::fs::read(p).with_context(|| format!("read {}", p.display()))?,
                    )
                    .with_context(|| format!("{}: not a tool registry", p.display()))?,
                    None => freshbench::policy::embedded_registry(),
                };
            let d = freshbench::re_track_delta::compute(&base, &head, &registry, tool.as_deref())?;
            freshbench::re_track_view::write(&d, &title, &out)?;
            for (name, t) in &d.tools {
                for (mode, m) in &t.modes {
                    println!(
                        "{name} · {mode}: {} compared, {} moved{}",
                        m.compared,
                        m.runs.len(),
                        if m.only_base + m.only_head > 0 {
                            format!(", {} on one side only", m.only_base + m.only_head)
                        } else {
                            String::new()
                        }
                    );
                }
            }
            println!("{}", out.join("tracks.html").display());
        }
        DevCmd::Report {
            diff,
            history,
            commits,
            diagnostics,
            tracks,
            keep,
            base_rows,
            head_rows,
            inspect,
            out,
        } => {
            let rows = match (&base_rows, &head_rows) {
                (Some(b), Some(h)) => Some(freshbench::dev_dashboard::InspectRows {
                    base: b,
                    head: h,
                    limit: inspect,
                }),
                _ => None,
            };
            freshbench::dev_dashboard::write(
                &diff,
                freshbench::dev_dashboard::ExtraFiles {
                    history: history.as_deref(),
                    commits: commits.as_deref(),
                    diagnostics: diagnostics.as_deref(),
                    tracks: tracks.as_deref(),
                },
                rows,
                keep,
                &out,
            )?;
            println!("{}", out.join("index.html").display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn log_cmd(action: LogCmd) -> Result<ExitCode> {
    use freshbench::quality_log as ql;
    match action {
        LogCmd::Add {
            log: path,
            rows,
            commit,
            label,
            date,
        } => {
            let rows = freshbench::sample_diff::read_rows(&rows)?;
            let (tool, record) = ql::record_of(&rows, &commit, label.as_deref(), date.as_deref())?;
            let mut l = if path.exists() {
                ql::read(&path)?
            } else {
                ql::QualityLog::new(&tool)
            };
            ql::add(&mut l, &tool, record)?;
            ql::write_log(&l, &path)?;
            println!(
                "{}: {} record(s) of {}, last {commit}",
                path.display(),
                l.records.len(),
                l.tool
            );
        }
        LogCmd::Render { log, out, title } => {
            let l = ql::read(&log)?;
            freshbench::quality_view::write(&l, &title, &out)?;
            println!("{}", out.join("commits.html").display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn history_cmd(action: HistoryCmd) -> Result<ExitCode> {
    use freshbench::history;
    match action {
        HistoryCmd::Add {
            history: path,
            results,
            label,
            date,
        } => {
            let mut h = if path.exists() {
                history::read(&path)?
            } else {
                history::History::default()
            };
            let r: serde_json::Value = serde_json::from_slice(
                &std::fs::read(&results).with_context(|| format!("read {}", results.display()))?,
            )
            .with_context(|| format!("{}: not JSON", results.display()))?;
            history::add(&mut h, history::snapshot_of(&r, &label, date.as_deref())?)?;
            history::write_history(&h, &path)?;
            println!(
                "{}: {} snapshot(s), last {label}",
                path.display(),
                h.snapshots.len()
            );
        }
        HistoryCmd::Render {
            history: path,
            out,
            title,
        } => {
            let h = history::read(&path)?;
            history::write(&h, &title, &out)?;
            println!("{}", out.join("history.html").display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn sample_cmd(action: SampleCmd) -> Result<ExitCode> {
    use freshbench::sample::{self, Sample};
    match action {
        SampleCmd::Generate {
            corpus,
            manifest,
            revision,
            duplicates,
            out,
            rule,
        } => {
            let audits: Vec<freshbench::clones::Report> = duplicates
                .iter()
                .map(|p| Ok(serde_json::from_str(&read(p)?)?))
                .collect::<Result<_>>()?;
            let s = sample::generate(&sample::Inputs {
                root: &corpus,
                manifest: Some(&manifest),
                revision: &revision,
                clone_audits: &audits,
                rule: rule.as_deref(),
            })?;
            std::fs::write(&out, s.render()?)?;
            eprintln!("{} ({} binaries)", s.label(), s.header.binaries);
        }
        SampleCmd::Rotate {
            corpus,
            manifest,
            revision,
            duplicates,
            period,
            disjoint_from,
            out,
        } => {
            let audits: Vec<freshbench::clones::Report> = duplicates
                .iter()
                .map(|p| Ok(serde_json::from_str(&read(p)?)?))
                .collect::<Result<_>>()?;
            let texts = named_files(&disjoint_from)?;
            let others: Vec<(&str, &str)> = texts
                .iter()
                .map(|(n, t)| (n.as_str(), t.as_str()))
                .collect();
            let s = freshbench::sample_rotation::rotate(
                &sample::Inputs {
                    root: &corpus,
                    manifest: Some(&manifest),
                    revision: &revision,
                    clone_audits: &audits,
                    rule: None,
                },
                &period,
                &others,
            )?;
            std::fs::write(&out, s.render()?)?;
            eprintln!("{} ({} binaries)", s.label(), s.header.binaries);
            if let Some(d) = &s.header.derivation {
                if !d.builds_left_out.is_empty() {
                    eprintln!(
                        "left out, every eligible binary being taken: {}",
                        d.builds_left_out.join(", ")
                    );
                }
            }
        }
        SampleCmd::Holdout {
            corpus,
            manifest,
            revision,
            duplicates,
            salt_file,
            disjoint_from,
            out,
            commitment,
        } => {
            let audits: Vec<freshbench::clones::Report> = duplicates
                .iter()
                .map(|p| Ok(serde_json::from_str(&read(p)?)?))
                .collect::<Result<_>>()?;
            let salt = freshbench::sample_rotation::read_salt(&salt_file)?;
            let texts = named_files(&disjoint_from)?;
            let others: Vec<(&str, &str)> = texts
                .iter()
                .map(|(n, t)| (n.as_str(), t.as_str()))
                .collect();
            let s = freshbench::sample_rotation::holdout(
                &sample::Inputs {
                    root: &corpus,
                    manifest: Some(&manifest),
                    revision: &revision,
                    clone_audits: &audits,
                    rule: None,
                },
                &salt,
                &others,
            )?;
            let text = s.render()?;
            let c = freshbench::sample_rotation::commitment_of(&s, &text)?;
            std::fs::write(&out, &text)?;
            std::fs::write(&commitment, serde_json::to_vec_pretty(&c)?)?;
            eprintln!(
                "{} ({} binaries). Keep {} private; {} is the public commitment.",
                s.label(),
                s.header.binaries,
                out.display(),
                commitment.display()
            );
        }
        SampleCmd::HoldoutCheck {
            holdout,
            commitment,
            salt_file,
        } => {
            let salt = salt_file
                .as_deref()
                .map(freshbench::sample_rotation::read_salt)
                .transpose()?;
            freshbench::sample_rotation::verify(
                &read(&holdout)?,
                &read(&commitment)?,
                salt.as_deref(),
            )?;
            eprintln!(
                "{} is the holdout {} commits to{}",
                holdout.display(),
                commitment.display(),
                if salt.is_some() {
                    ", and the salt is its salt"
                } else {
                    ""
                }
            );
        }
        SampleCmd::Overlap { a, b } => {
            let (sa, sb) = (Sample::read(&a)?, Sample::read(&b)?);
            let o = freshbench::sample_rotation::overlap(&sa, &sb);
            println!(
                "{} binaries and {} functions in both",
                o.binaries.len(),
                o.functions.len()
            );
            for (build, project, binary) in o.binaries.iter().take(20) {
                println!("  binary {build} {project}/{binary}");
            }
            for (project, source, name) in o.functions.iter().take(20) {
                println!("  function {project}/{source}:{name}");
            }
            anyhow::ensure!(
                o.is_disjoint(),
                "{} and {} are not disjoint",
                a.display(),
                b.display()
            );
        }
        SampleCmd::Subset {
            from,
            tier,
            out,
            check,
        } => {
            anyhow::ensure!(tier == "micro", "unknown tier {tier} (known: micro)");
            anyhow::ensure!(
                out.is_some() || check.is_some(),
                "give --out to write the tier or --check to verify one"
            );
            let text = read(&from)?;
            let parent = Sample::parse(&text)?;
            let s = freshbench::sample_tier::micro(&parent, &text)?;
            if let Some(p) = check {
                let have = Sample::parse(&read(&p)?)?;
                freshbench::sample_tier::check_against_parent(&have, &text)?;
                anyhow::ensure!(
                    have.render()? == s.render()?,
                    "{} is not the byte-identical derivation of {}",
                    p.display(),
                    from.display()
                );
                eprintln!("{} is the {tier} tier of {}", p.display(), from.display());
            }
            if let Some(p) = out {
                std::fs::write(&p, s.render()?)?;
                eprintln!("{} ({} builds)", s.label(), s.header.builds);
            }
        }
        SampleCmd::Files { sample, corpus } => {
            for f in sample::needed_files(&Sample::read(&sample)?, corpus.as_deref())? {
                println!("{f}");
            }
        }
        SampleCmd::Prepare {
            corpus,
            sample,
            out,
        } => {
            sample::prepare(&corpus, &Sample::read(&sample)?, &out)?;
        }
        SampleCmd::Run {
            corpus,
            sample,
            work,
            tool,
            fission_cli,
            resource_root,
            jobs,
            binary_timeout_s,
            function_timeout_s,
            release_check,
            others,
            adapter,
        } => {
            let s = Sample::read(&sample)?;
            eprintln!("{}", s.label());
            let holdout = s.header.derivation.as_ref().is_some_and(|d| d.is_holdout());
            anyhow::ensure!(
                !holdout || release_check,
                "{} is a holdout: it is never tuned against, and a run of it is a release check by its owner (--release-check). docs/sample-set.md, \"The rotating sample and the holdout\"",
                sample.display()
            );
            if holdout {
                // marked before anything is written, so a half-finished run is marked too
                std::fs::create_dir_all(&work)?;
                std::fs::write(
                    work.join(freshbench::sample::MARKER),
                    serde_json::to_vec_pretty(
                        &serde_json::json!({"sample": true, "holdout": true}),
                    )?,
                )?;
            }
            let root = work.join("root");
            sample::prepare(&corpus, &s, &root)?;
            // the normal decompile command, on the sample root
            let exe = std::env::current_exe()?;
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("decompile")
                .arg(&root)
                .args(["--tool", &tool])
                .args(["--jobs", &jobs.to_string()])
                .args(["--binary-timeout-s", &binary_timeout_s.to_string()])
                .args(["--function-timeout-s", &function_timeout_s.to_string()]);
            if let Some(c) = &fission_cli {
                cmd.arg("--fission-cli").arg(c);
            }
            if let Some(r) = &resource_root {
                cmd.arg("--resource-root").arg(r);
            }
            if !adapter.is_empty() {
                cmd.arg("--adapter").args(&adapter);
            }
            let t0 = std::time::Instant::now();
            let st = cmd.status()?;
            anyhow::ensure!(st.success(), "decompile failed: {st}");
            let decompile_s = t0.elapsed().as_secs_f64();
            let imported = sample::import_outputs(&others, &s, &root, &tool)?;
            let t1 = std::time::Instant::now();
            // every tool under root/results is rescored by the normal scorer;
            // stale rows of an earlier run are replaced
            let _ = std::fs::remove_dir_all(work.join("rows"));
            let tools = sample::rescore_all(&root, &work.join("rows"))?;
            eprintln!(
                "decompile {decompile_s:.1} s, scoring {:.1} s ({} tools: {})",
                t1.elapsed().as_secs_f64(),
                tools.len(),
                tools.join(", ")
            );
            std::fs::write(
                work.join("others.json"),
                serde_json::to_vec_pretty(&imported)?,
            )?;
            let note = format!("Tool under test: {tool} (a run of your build).");
            sample_report(&work, &s, &note, &[])?;
        }
        SampleCmd::Report { work, sample, note } => {
            sample_report(
                &work,
                &Sample::read(&sample)?,
                "Rows rescored from the outputs under the sample root.",
                &note,
            )?;
        }
        SampleCmd::Site {
            work,
            sample,
            info,
            out,
            tools,
            last_commits,
            now,
            max_idle_days,
        } => {
            let s = Sample::read(&sample)?;
            anyhow::ensure!(
                s.header.tier.is_none(),
                "{} is a {} tier, a smoke signal for local runs; the sample section of the site is built from the pinned sample set",
                sample.display(),
                s.header.tier.as_ref().map_or("", |t| t.rule.as_str())
            );
            anyhow::ensure!(
                s.header.derivation.is_none(),
                "{} is a {}: the sample section of the site is built from the pinned sample set",
                sample.display(),
                s.header
                    .derivation
                    .as_ref()
                    .map_or(String::new(), |d| d.what())
            );
            let info: sample::SiteInfo = serde_json::from_str(&read(&info)?)?;
            let others: BTreeMap<String, sample::Imported> =
                match std::fs::read(work.join("others.json")) {
                    Ok(b) => serde_json::from_slice(&b)?,
                    Err(_) => BTreeMap::new(),
                };
            let registry: Option<BTreeMap<String, freshbench::policy::ToolInfo>> = match &tools {
                Some(p) => Some(serde_json::from_str(&read(p)?)?),
                None => None,
            };
            let last: BTreeMap<String, String> = match &last_commits {
                Some(p) => serde_json::from_str(&read(p)?)?,
                None => Default::default(),
            };
            let now = match (&registry, now) {
                (Some(_), Some(n)) => n,
                (Some(_), None) => anyhow::bail!("--now is required with --tools"),
                (None, n) => n.unwrap_or_default(),
            };
            let policy = |present: &std::collections::BTreeSet<String>| match &registry {
                Some(r) => freshbench::policy::publishable(present, r, &last, &now, max_idle_days),
                None => Ok((present.clone(), Vec::new())),
            };
            let effective_registry = registry
                .clone()
                .unwrap_or_else(freshbench::policy::embedded_registry);
            let sample::SiteInputs {
                table,
                left_out,
                notes,
                extras,
            } = sample::site_inputs(&work, &s, Some(&policy), &effective_registry)?;
            let files = sample::site_with_registry(
                &table,
                left_out,
                &notes,
                &s,
                &others,
                &info,
                &extras,
                &effective_registry,
            )?;
            for (n, b) in &files {
                let path = out.join(n);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(path, b)?;
            }
            eprintln!("{} files written to {}", files.len(), out.display());
        }
        SampleCmd::Baseline { rows, out } => {
            freshbench::sample_rotation::refuse_holdout_run(&rows, "a baseline")?;
            let r = read_rows_file(&rows)?;
            let tool = r.first().map(|x| x.tool.clone()).unwrap_or_default();
            std::fs::write(
                &out,
                serde_json::to_vec_pretty(&sample::baseline_of(&r, &tool)?)?,
            )?;
        }
        SampleCmd::Check { rows, baseline } => {
            freshbench::sample_rotation::refuse_holdout_run(&rows, "a check against a baseline")?;
            let r = read_rows_file(&rows)?;
            let tool = r.first().map(|x| x.tool.clone()).unwrap_or_default();
            let base: sample::Baseline = serde_json::from_str(&read(&baseline)?)?;
            match sample::check(&base, &sample::baseline_of(&r, &tool)?) {
                Ok(m) => print!("sample check passed ({tool})\n{m}"),
                Err(m) => {
                    print!("sample check FAILED ({tool})\n{m}");
                    return Ok(ExitCode::from(1));
                }
            }
        }
        SampleCmd::Diff {
            base,
            head,
            out,
            max_regressions,
            ged_tolerance,
            base_provenance,
            head_provenance,
            allow_identical,
            accept_inconclusive,
            registry,
            base_label,
            head_label,
            keep,
            gate_metrics,
        } => {
            use freshbench::sample_diff;
            let gates = sample_diff::parse_gates(&gate_metrics)?;
            let (b, h) = (
                sample_diff::read_rows(&base)?,
                sample_diff::read_rows(&head)?,
            );
            if let (Some(reg), Some(r)) = (&registry, b.first().or(h.first())) {
                sample_diff::refuse_llm(&r.tool, reg)?;
            }
            let mut d = sample_diff::diff_with(
                &b,
                &h,
                (&base_label, &head_label),
                max_regressions,
                ged_tolerance,
            )?;
            if let (Some(bp), Some(hp)) = (&base_provenance, &head_provenance) {
                use freshbench::comparison_evidence as ce;
                let ((bs, bt), (hs, ht)) = (ce::read_side(bp)?, ce::read_side(hp)?);
                anyhow::ensure!(
                    bt == d.tool && ht == d.tool,
                    "the provenance is of {bt} and {ht}, the rows of {}: one tool on both sides",
                    d.tool
                );
                d = d.with_evidence(ce::assess(bs, hs, allow_identical, accept_inconclusive));
            }
            if !gates.is_empty() {
                d = d.with_metric_gates(&gates)?;
            }
            print!("{}", sample_diff::write(&d, keep, &out)?);
            match d.exit_code() {
                0 => {}
                c => return Ok(ExitCode::from(c)),
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_report_uses_complete_local_timings() {
        let mut s = freshbench::sample::Sample::read(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/m1/sample.jsonl"),
        )
        .unwrap();
        s.rows.truncate(1);
        s.header.rows = 1;
        s.header.binaries = 1;
        s.header.builds = 1;
        s.header.projects = 1;
        s.header.distinct_functions = 1;
        let d = tempfile::tempdir().unwrap();
        let r = &s.rows[0];
        let unit = d
            .path()
            .join("root/results/t")
            .join(r.build())
            .join(&r.project);
        std::fs::create_dir_all(&unit).unwrap();
        std::fs::write(unit.join("records.jsonl.gz"), b"").unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        let row = serde_json::json!({
            "project": r.project, "arch": r.arch, "compiler": r.compiler,
            "config": r.config, "binary": r.binary, "function": r.function,
            "tool": "t", "outcome": "scored", "scorer": "s",
            "ged": {"value": 0.0, "exact": true, "source_nodes": 3, "source_edges": 2},
            "source_graph": {"nodes": 3, "edges": 2}
        });
        std::fs::write(rows.join("t.jsonl"), format!("{row}\n")).unwrap();
        let mut timing = serde_json::json!({
            "tool": "t", "track": "decompile", "project": r.project,
            "arch": r.arch, "compiler": r.compiler, "config": r.config,
            "binary": r.binary, "functions": 1, "calls": 1, "failed_calls": 0,
            "jobs": 1, "wall_s": 2.0, "cpu_s": 3.0, "max_rss_mb": 10.0
        });
        let path = unit.join("timing.jsonl");
        let report = || {
            sample_report(d.path(), &s, "local test", &[]).unwrap();
            serde_json::from_slice::<serde_json::Value>(
                &std::fs::read(d.path().join("report/summary.json")).unwrap(),
            )
            .unwrap()
        };
        std::fs::write(&path, format!("{timing}\n")).unwrap();
        let result = report();
        let cost = &result["extras"]["speed"]["overall"]["decompile"]["t"];
        assert_eq!(cost["functions"], 1);
        assert_eq!(cost["cpu_ms_per_function"], 3000.0);
        assert_eq!(cost["wall_s"], 2.0);
        timing["functions"] = 2.into();
        std::fs::write(&path, format!("{timing}\n")).unwrap();
        assert!(report()["extras"]["speed"].is_null());
        timing["functions"] = 1.into();
        timing["reused_from"] = "old-run".into();
        std::fs::write(&path, format!("{timing}\n")).unwrap();
        assert!(report()["extras"]["speed"].is_null());
        timing.as_object_mut().unwrap().remove("reused_from");
        timing["wall_s"] = (-1.0).into();
        std::fs::write(&path, format!("{timing}\n")).unwrap();
        assert!(report()["extras"]["speed"].is_null());
        timing["wall_s"] = 2.0.into();
        timing["binary"] = "unselected-binary".into();
        std::fs::write(&path, format!("{timing}\n")).unwrap();
        assert!(report()["extras"]["speed"].is_null());
        timing["binary"] = r.binary.clone().into();
        timing["failed_calls"] = 1.into();
        std::fs::write(&path, format!("{timing}\n")).unwrap();
        assert_eq!(
            report()["extras"]["speed"]["overall"]["decompile"]["t"]["failed_calls"],
            1
        );
        std::fs::write(
            d.path().join("others.json"),
            serde_json::to_vec(&serde_json::json!({
                "t": {
                    "tool_version": "v1",
                    "evaluate_runs": ["123"],
                    "freshbench_commits": ["abc"],
                    "provenance_date": "2026-12-01",
                    "units": [[r.build(), r.project]]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(report()["extras"]["speed"].is_null());
        std::fs::remove_file(d.path().join("others.json")).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(report()["extras"]["speed"].is_null());
    }

    #[test]
    fn freshbench_options_after_adapter_are_refused() {
        let ok = |w: &[&str]| {
            check_adapter_command(&w.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert!(ok(&["python", "adapters/angr/run"]).is_ok());
        assert!(ok(&["run", "--jobs-per-call", "2"]).is_ok());
        assert!(ok(&["run", "--reuse-from", "d"]).is_err());
        assert!(ok(&["run", "--deadline=5"]).is_err());
    }
}
