//! Developer-only orchestration. The scorer and CI scripts own all evaluation policy.
use clap::{Parser, Subcommand};
use serde_json::json;
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

#[derive(Parser)]
#[command(about = "FreshBench developer tasks (internal-only remote execution; no publication)")]
struct Cli {
    /// Maximum local Cargo/test/Truth Pack workers (1–4).
    #[arg(long, global = true, default_value_t = 4, value_parser = clap::value_parser!(u8).range(1..=4))]
    jobs: u8,
    /// Print the argv plan without executing any planned step.
    #[arg(long, global = true)]
    dry_run: bool,
    /// Emit a machine-readable plan; requires --dry-run.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Check local prerequisites; optional tools are reported separately.
    Doctor,
    /// Check Rust formatting and clippy (default and Sentry).
    Check,
    /// Run FreshBench and xtask Rust tests and Python CI tests.
    Test,
    /// Run a broader local CI check, including adapter/Joern tests.
    Ci,
    /// Verify a downloaded corpus against its manifest.
    Corpus {
        #[command(subcommand)]
        action: Corpus,
    },
    /// Build or verify a Ground Truth Pack using the scorer.
    Truth {
        #[command(subcommand)]
        action: Truth,
    },
    /// Local sample evaluation or a read-only sweep matrix plan.
    Bench {
        #[command(subcommand)]
        action: Bench,
    },
    /// Measure local scorer A/B, compare archived sweeps or summarize profile logs.
    Perf {
        #[command(subcommand)]
        action: Perf,
    },
    /// Report registered corpus/language readiness, not a qualification claim.
    Qualify {
        #[arg(long)]
        out: String,
    },
    /// GitHub internal runs, monitoring, collection and offline runner estimates.
    Remote {
        /// Remote subcommand and options, after --.
        #[arg(last = true, required = true)]
        args: Vec<String>,
    },
    /// Run the existing read-only publication gate, without publishing.
    Leaderboard {
        #[command(subcommand)]
        action: Leaderboard,
    },
}

#[derive(Subcommand)]
enum Corpus {
    Verify { root: String, manifest: String },
}

#[derive(Subcommand)]
enum Truth {
    Build {
        root: String,
        out: String,
        #[arg(long)]
        manifest: String,
        #[arg(long)]
        builds: Option<String>,
    },
    Verify {
        artifact: String,
        #[arg(long)]
        manifest: Option<String>,
        #[arg(long)]
        corpus: Option<String>,
        #[arg(long)]
        digest: Option<String>,
    },
}

#[derive(Subcommand)]
enum Bench {
    /// Run the pinned static sample locally; requires prepared corpus and tool.
    Smoke {
        corpus: String,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        work: String,
        #[arg(long)]
        fission_cli: Option<String>,
        #[arg(long)]
        resource_root: Option<String>,
        /// Optional adapter argv, after -- (one argv element per token).
        #[arg(last = true)]
        adapter: Vec<String>,
    },
    /// Generate the canonical sweep matrix; never dispatch a workflow.
    Sweep {
        #[arg(long, default_value = "m1")]
        corpus: String,
        #[arg(long, default_value_t = 40, value_parser = clap::value_parser!(u8).range(1..=40))]
        total_parallel: u8,
        #[arg(long, value_delimiter = ',')]
        tools: Vec<String>,
    },
}

#[derive(Subcommand)]
enum Perf {
    /// Measure a local scorer pair against pinned inputs (does not run a decompiler).
    Measure {
        #[arg(long)]
        root: String,
        #[arg(long)]
        baseline: String,
        #[arg(long)]
        candidate: String,
        #[arg(long)]
        base_commit: String,
        #[arg(long)]
        head_commit: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        language: String,
        #[arg(long)]
        out: String,
        #[arg(
            long,
            requires = "manifest_digest",
            conflicts_with = "diagnostic",
            required_unless_present = "diagnostic"
        )]
        manifest: Option<String>,
        #[arg(long, requires = "manifest")]
        manifest_digest: Option<String>,
        #[arg(long)]
        diagnostic: bool,
        #[arg(long, requires = "truth_digest")]
        truth: Option<String>,
        #[arg(long, requires = "truth")]
        truth_digest: Option<String>,
        #[arg(long, requires = "truth")]
        truth_cache: bool,
        #[arg(long, default_value_t = 3)]
        repeats: u32,
        #[arg(long, default_value_t = 200_000)]
        budget: u64,
        #[arg(long, default_value_t = 3600)]
        timeout_seconds: u64,
    },
    /// Compare previously archived internal off/auto sweeps (no rerun).
    Ab {
        #[arg(long)]
        corpus: String,
        #[arg(long)]
        baseline: String,
        #[arg(long)]
        candidate: String,
        #[arg(long)]
        baseline_environment: String,
        #[arg(long)]
        candidate_environment: String,
        #[arg(long)]
        out: String,
    },
    /// Summarize existing profiling logs.
    Profile {
        #[arg(required = true)]
        logs: Vec<String>,
        #[arg(long, num_args = 1..)]
        timing: Vec<String>,
        #[arg(long)]
        median: bool,
    },
}
#[derive(Subcommand)]
enum Leaderboard {
    Verify {
        /// Existing leaderboard_gate.py options, after --.
        #[arg(last = true, required = true)]
        args: Vec<String>,
    },
}

#[derive(Debug)]
struct Step {
    program: String,
    args: Vec<String>,
    optional: bool,
    required_output: Option<&'static str>,
    new_output: Option<String>,
}
impl Step {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|s| (*s).into()).collect(),
            optional: false,
            required_output: None,
            new_output: None,
        }
    }
    fn extend(mut self, args: impl IntoIterator<Item = String>) -> Self {
        self.args.extend(args);
        self
    }
    fn option(mut self, flag: &str, value: Option<String>) -> Self {
        if let Some(value) = value {
            self.args.extend([flag.into(), value]);
        }
        self
    }
    fn new_output(mut self, path: String) -> Self {
        self.new_output = Some(path);
        self
    }
    fn expect_output(mut self, marker: &'static str) -> Self {
        self.required_output = Some(marker);
        self
    }
    fn optional(mut self) -> Self {
        self.optional = true;
        self
    }
}
fn cargo(args: &[&str], jobs: u8) -> Step {
    let split = args
        .iter()
        .position(|arg| *arg == "--")
        .unwrap_or(args.len());
    Step::new("cargo", &args[..split])
        .extend(["--jobs".into(), jobs.to_string()])
        .extend(args[split..].iter().map(|arg| (*arg).into()))
}
fn scorer(args: &[&str], jobs: u8) -> Step {
    cargo(&["run", "--release", "--locked", "-p", "freshbench"], jobs)
        .extend(std::iter::once("--".into()).chain(args.iter().map(|s| (*s).into())))
}
fn python(module: &str, args: &[&str]) -> Step {
    Step::new("python3", &["-m", module]).extend(args.iter().map(|s| (*s).into()))
}
fn checks(jobs: u8) -> Vec<Step> {
    vec![
        Step::new(
            "cargo",
            &["fmt", "-p", "freshbench", "-p", "xtask", "--check"],
        ),
        cargo(
            &[
                "clippy",
                "--locked",
                "-p",
                "freshbench",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
            jobs,
        ),
        cargo(
            &[
                "clippy",
                "--locked",
                "-p",
                "freshbench",
                "--features",
                "sentry",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
            jobs,
        ),
        cargo(
            &[
                "clippy",
                "--locked",
                "-p",
                "xtask",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
            jobs,
        ),
    ]
}
fn tests(jobs: u8) -> Vec<Step> {
    vec![
        Step::new(
            "python3",
            &["-m", "unittest", "discover", "-s", "ci", "-p", "test_*.py"],
        ),
        cargo(
            &["test", "--locked", "-p", "freshbench", "-p", "xtask"],
            jobs,
        ),
    ]
}
fn plan(cli: Cli) -> Vec<Step> {
    let jobs = cli.jobs;
    match cli.task {
        Task::Doctor => vec![
            Step::new("git", &["--version"]),
            Step::new("cargo", &["--version"]),
            Step::new("rustc", &["--version"]),
            Step::new("python3", &["--version"]),
            Step::new(
                "python3",
                &["-c", "import yaml; print('PyYAML', yaml.__version__)"],
            ),
            Step::new("gh", &["--version"]).optional(),
            Step::new("clang", &["--version"]).optional(),
            Step::new("ld.lld", &["--version"]).optional(),
            Step::new("llvm-strip", &["--version"]).optional(),
            Step::new("r2", &["-v"]).optional(),
            Step::new("actionlint", &["--version"]).optional(),
        ],
        Task::Check => checks(jobs),
        Task::Test => tests(jobs),
        Task::Ci => {
            let mut steps = checks(jobs);
            steps.extend(tests(jobs));
            steps.extend([
                cargo(
                    &[
                        "test",
                        "--locked",
                        "-p",
                        "freshbench",
                        "--features",
                        "sentry",
                    ],
                    jobs,
                ),
                cargo(&["test", "--locked", "--release", "-p", "rust-joern"], jobs),
                cargo(
                    &[
                        "test",
                        "--locked",
                        "--manifest-path",
                        "adapters/ghidra-rs/Cargo.toml",
                    ],
                    jobs,
                ),
            ]);
            if cfg!(target_os = "linux") {
                steps.push(
                    cargo(
                        &[
                            "test",
                            "--locked",
                            "-p",
                            "freshbench",
                            "elf_end_to_end",
                            "--",
                            "--nocapture",
                        ],
                        jobs,
                    )
                    .expect_output("cc is gcc = true"),
                );
            }
            steps
        }
        Task::Corpus {
            action: Corpus::Verify { root, manifest },
        } => vec![scorer(&["manifest", "verify", &root, &manifest], jobs)],
        Task::Truth {
            action:
                Truth::Build {
                    root,
                    out,
                    manifest,
                    builds,
                },
        } => vec![scorer(
            &[
                "truth",
                "build",
                &root,
                &out,
                "--manifest",
                &manifest,
                "--jobs",
                &jobs.to_string(),
            ],
            jobs,
        )
        .option("--builds", builds)],
        Task::Truth {
            action:
                Truth::Verify {
                    artifact,
                    manifest,
                    corpus,
                    digest,
                },
        } => vec![scorer(&["truth", "verify", &artifact], jobs)
            .option("--manifest", manifest)
            .option("--corpus", corpus)
            .option("--digest", digest)],
        Task::Bench {
            action:
                Bench::Smoke {
                    corpus,
                    tool,
                    work,
                    fission_cli,
                    resource_root,
                    adapter,
                },
        } => {
            let mut step = scorer(
                &[
                    "sample",
                    "run",
                    &corpus,
                    "--work",
                    &work,
                    "--tool",
                    &tool,
                    "--jobs",
                    &jobs.to_string(),
                ],
                jobs,
            )
            .option("--fission-cli", fission_cli)
            .option("--resource-root", resource_root)
            .new_output(work);
            if !adapter.is_empty() {
                step = step.extend(std::iter::once("--adapter".into()).chain(adapter));
            }
            vec![step]
        }
        Task::Bench {
            action:
                Bench::Sweep {
                    corpus,
                    total_parallel,
                    tools,
                },
        } => {
            vec![python(
                "ci.sweep_plan",
                &[
                    "--corpus",
                    &corpus,
                    "--total-parallel",
                    &total_parallel.to_string(),
                ],
            )
            .option(
                "--tools",
                (!tools.is_empty()).then(|| json!(tools).to_string()),
            )]
        }
        Task::Perf {
            action:
                Perf::Measure {
                    root,
                    baseline,
                    candidate,
                    base_commit,
                    head_commit,
                    revision,
                    tool,
                    language,
                    out,
                    manifest,
                    manifest_digest,
                    diagnostic,
                    truth,
                    truth_digest,
                    truth_cache,
                    repeats,
                    budget,
                    timeout_seconds,
                },
        } => {
            let mut step = python(
                "ci.performance_qualify",
                &[
                    "--root",
                    &root,
                    "--baseline",
                    &baseline,
                    "--candidate",
                    &candidate,
                    "--base-commit",
                    &base_commit,
                    "--head-commit",
                    &head_commit,
                    "--revision",
                    &revision,
                    "--tool",
                    &tool,
                    "--language",
                    &language,
                    "--out",
                    &out,
                    "--repeats",
                    &repeats.to_string(),
                    "--budget",
                    &budget.to_string(),
                    "--timeout-seconds",
                    &timeout_seconds.to_string(),
                ],
            )
            .option("--manifest", manifest)
            .option("--manifest-digest", manifest_digest)
            .option("--truth", truth)
            .option("--truth-digest", truth_digest);
            step = step.extend(["--jobs".into(), "1".into()]);
            if jobs > 1 {
                step = step.extend([jobs.to_string()]);
            }
            if diagnostic {
                step = step.extend(["--diagnostic".into()]);
            }
            if truth_cache {
                step = step.extend(["--truth-cache".into()]);
            }
            vec![step]
        }
        Task::Perf {
            action:
                Perf::Ab {
                    corpus,
                    baseline,
                    candidate,
                    baseline_environment,
                    candidate_environment,
                    out,
                },
        } => vec![python(
            "ci.production_sweep",
            &[
                "compare",
                "--mode-comparison",
                "--corpus",
                &corpus,
                "--baseline",
                &baseline,
                "--candidate",
                &candidate,
                "--baseline-environment",
                &baseline_environment,
                "--candidate-environment",
                &candidate_environment,
                "--out",
                &out,
            ],
        )],
        Task::Perf {
            action:
                Perf::Profile {
                    logs,
                    timing,
                    median,
                },
        } => {
            let mut step = python("ci.profile_summary", &[]).extend(logs);
            if !timing.is_empty() {
                step = step.extend(std::iter::once("--timing".into()).chain(timing));
            }
            if median {
                step = step.extend(["--median".into()]);
            }
            vec![step]
        }
        Task::Qualify { out } => vec![python("ci.production_languages", &["--out", &out])],
        Task::Remote { args } => vec![python("ci.xtask_remote", &[]).extend(args)],
        Task::Leaderboard {
            action: Leaderboard::Verify { args },
        } => vec![python("ci.leaderboard_gate", &[]).extend(args)],
    }
}

fn root() -> Result<PathBuf, String> {
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    cwd.ancestors()
        .find(|dir| {
            dir.join("xtask/Cargo.toml").is_file()
                && dir.join("ci/tools.json").is_file()
                && dir.join("crates/freshbench/Cargo.toml").is_file()
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| "run xtask inside a FreshBench checkout".into())
}
fn execute(root: &Path, steps: &[Step], jobs: u8) -> Result<(), String> {
    for step in steps {
        eprintln!("xtask: {} {:?}", step.program, step.args);
        if let Some(path) = &step.new_output {
            match std::fs::symlink_metadata(root.join(path)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Ok(_) => return Err(format!("output already exists; choose a new path: {path}")),
                Err(e) => return Err(format!("cannot check output {path}: {e}")),
            }
        }
        let mut command = Command::new(&step.program);
        command
            .args(&step.args)
            .current_dir(root)
            .env("RUST_TEST_THREADS", jobs.to_string())
            .env("RAYON_NUM_THREADS", jobs.to_string())
            .stdin(Stdio::null());
        let status = if let Some(marker) = step.required_output {
            let output = command
                .output()
                .map_err(|e| format!("{}: {e}", step.program))?;
            use std::io::Write;
            std::io::stdout()
                .write_all(&output.stdout)
                .map_err(|e| e.to_string())?;
            std::io::stderr()
                .write_all(&output.stderr)
                .map_err(|e| e.to_string())?;
            if output.status.success()
                && !String::from_utf8_lossy(&output.stdout).contains(marker)
                && !String::from_utf8_lossy(&output.stderr).contains(marker)
            {
                return Err(format!(
                    "{}: required output missing: {marker}",
                    step.program
                ));
            }
            Ok(output.status)
        } else {
            command.status()
        };
        match status {
            Ok(s) if s.success() => (),
            failure if step.optional => eprintln!(
                "xtask: optional tool unavailable: {} ({failure:?})",
                step.program
            ),
            failure => return Err(format!("{} failed: {failure:?}", step.program)),
        }
    }
    Ok(())
}
fn run() -> Result<(), String> {
    let cli = Cli::parse();
    if cli.json && !cli.dry_run {
        return Err("--json requires --dry-run; executed commands keep their native output".into());
    }
    let cwd = root()?;
    let (dry, json, jobs) = (cli.dry_run, cli.json, cli.jobs);
    let steps = plan(cli);
    if dry {
        if json {
            println!(
                "{}",
                json!({"schema_version": 1, "cwd": cwd, "jobs": jobs, "steps": steps.iter().map(|s| json!({"program": s.program, "args": s.args, "optional": s.optional, "required_output": s.required_output, "new_output": s.new_output})).collect::<Vec<_>>()})
            );
        } else {
            println!("cwd: {}", cwd.display());
            for step in steps {
                println!(
                    "{} {:?}{}",
                    step.program,
                    step.args,
                    if step.optional { " (optional)" } else { "" }
                );
                if let Some(marker) = step.required_output {
                    println!("  requires output: {marker}");
                }
                if let Some(path) = &step.new_output {
                    println!("  requires new output: {path}");
                }
            }
        }
        return Ok(());
    }
    execute(&cwd, &steps, jobs)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}
