#!/usr/bin/env python3
"""Independent qualification of registered tools on a frozen language corpus.

The sample is chosen before looking at any results. The existing evaluate
workflow supplies checked line mappings and failure rows; its qualification
runs are internal and can never enter a ranking. The reviewed declaration
pins the resulting certificate bytes in tools.json, per corpus (not just
language). No certificate or threshold approval means no new-language rank.
"""
import argparse
from collections import Counter, defaultdict
from datetime import date
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess

try:
    from ci import corpora, language_inputs
except ImportError:
    import corpora
    import language_inputs

ROOT = Path(__file__).resolve().parent.parent
RULE = ROOT / "ci/language_qualification.json"
FORMAT = "freshbench-language-qualification/1"
FIELDS = ("project", "arch", "compiler", "config", "binary", "function")
SHA = re.compile(r"[0-9a-f]{64}")
SCORER = re.compile(r"\S+\.(cpp|go|rust)\+[0-9a-f]+ ged-budget=[0-9]+")
STATUSES = {"pass", "fail", "not_applicable", "not_measured", "unknown", "infrastructure_error"}
METRICS = {"ged", "joern_ged", "types", "recompile", "strict"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def canonical(value):
    return (json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":")) + "\n").encode()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read_rule(path=RULE):
    doc = json.loads(Path(path).read_text())
    require(doc["format"] == FORMAT and doc["sample_per_build"] == 100,
            "unknown qualification rule")
    require(type(doc["minimum_percent"]) is int and 0 < doc["minimum_percent"] <= 100,
            "invalid minimum percent")
    require(type(doc["owner_approved"]) is bool, "invalid threshold approval")
    require(not doc["owner_approved"] or bool(doc.get("decision")), "missing owner decision")
    return doc


def sample(corpus, keys, rule):
    """Up to 100 fixed targets per architecture/compiler/config stratum.
    Hash rank uses only the frozen manifest and target name key. All tools
    measure the exact same list; a smaller stratum contributes every target.
    """
    groups = defaultdict(list)
    for key in keys:
        groups[key[1:4]].append(key)
    require(bool(groups), "empty qualification population")
    out = []
    for _, group in sorted(groups.items()):
        ordered = sorted(group, key=lambda k: (digest(canonical([FORMAT, corpus["manifest_sha256"], k])), k))
        out.extend(ordered[:rule["sample_per_build"]])
    return sorted(out)


def sample_plan(corpus, keys, rule):
    chosen = sample(corpus, keys, rule)
    groups = defaultdict(set)
    for project, arch, compiler, config, *_ in chosen:
        groups[(arch, compiler, config)].add(project)
    return {"corpus": corpus["id"], "language": corpus["language"],
            "manifest_sha256": corpus["manifest_sha256"], "qualify_run": corpus["qualify_run"], "rule": rule,
            "sample": chosen, "sample_sha256": digest(canonical(chosen)),
            "evaluate_internal": [
                {"arch": arch, "projects": sorted(projects),
                 "builds": [("-".join((compiler, config)) if arch == "x86_64"
                             else "-".join((arch, compiler, config)))],
                 "track": "decompile", "internal": "true", "reuse_runs": []}
                for (arch, compiler, config), projects in sorted(groups.items())]}


def candidate(info):
    return not info.get("llm", False) and info.get("decompile", True) is not False


def pinned_version(tool, registry, pins):
    values = dict(line.split("=", 1) for line in Path(pins).read_text().splitlines()
                  if re.match(r"^[A-Z0-9_]+=", line))
    if tool == "fission":
        return "fission " + values["FISSION_SHA"]
    return re.sub(r"\{([A-Z0-9_]+)\}", lambda m: values[m[1]], registry[tool]["version"])


def valid_mapping(row):
    e = row.get("evidence") or {}
    n, lines, addresses = (e.get(k, 0) for k in ("mapped_lines", "code_lines", "valid_addresses"))
    require(all(type(v) is int and v >= 0 for v in (n, lines, addresses)),
            "invalid checked mapping counts")
    require(n <= lines and n <= addresses, "impossible checked mapping counts")
    return bool(SHA.fullmatch(str(row.get("code_sha256", ""))) and n > 0)


def classify(row):
    if row is None:
        return "not_run"
    tags = set(row.get("tags", []))
    status = row.get("status") or {}
    if tags & {"job_deadline", "no_instruction_index", "scorer_panic"} or "infrastructure_error" in status.values():
        return "infrastructure_error"
    outcome = row["outcome"]
    require(outcome in {"scored", "unscored", "no_output", "abstain"}, "unknown outcome")
    if outcome == "abstain":
        return "unsupported"
    if outcome == "no_output":
        return "not_run" if row.get("failure") == "no_record" else "failed"
    if valid_mapping(row):
        return "mapped"
    return "no_valid_mapping"


def summarize(chosen, rows, rule):
    counts = Counter(classify(rows.get(k)) for k in chosen)
    mapped = counts["mapped"]
    # Missing and CI infrastructure rows cannot qualify even if the nominal
    # share crossed the threshold. They are not failures of a decompiler.
    if counts["not_run"] == len(chosen):
        verdict = "not_run"
    elif counts["not_run"] or counts["infrastructure_error"]:
        verdict = "incomplete"
    elif not rule["owner_approved"]:
        verdict = "threshold_unset"
    elif mapped * 100 >= rule["minimum_percent"] * len(chosen):
        verdict = "meets_threshold"
    else:
        verdict = "below_threshold"
    return {"rows": len(chosen), "counts": dict(sorted(counts.items())),
            "with_valid_line_mappings": mapped, "verdict": verdict}


def check_scorer(scorer, language):
    if language == "c":
        require(isinstance(scorer, str) and re.fullmatch(r"\S+ ged-budget=[0-9]+", scorer)
                and not SCORER.fullmatch(scorer), "invalid C scorer/budget")
    else:
        m = SCORER.fullmatch(scorer)
        require(m and m[1] == language, "scorer/budget does not match language")


def context_sha(tool):
    # Tracked files only: build outputs and caches do not affect the digest.
    paths = subprocess.check_output(["git", "ls-files", "-z", "--",
        "adapters/common", f"adapters/{tool}", "ci/setup_tool.sh", "ci/capped.sh",
        "ci/setup_systemd_user.sh", "crates/freshbench/src/adapters.rs",
        "crates/freshbench/src/main.rs", "crates/freshbench/src/reuse.rs",
        ".github/workflows/evaluate.yml"], cwd=ROOT).decode().split("\0")
    return digest(canonical({p: digest((ROOT / p).read_bytes()) for p in paths if p}))


def check_input_proof(job, corpus, corpora_dir):
    if corpus["language"] == "c":
        return
    proof = job.get("language_qualification") or {}
    require(proof.get("language") == corpus["language"]
            and isinstance(proof.get("context_sha256"), str)
            and SHA.fullmatch(proof["context_sha256"]), "missing language evaluation context")
    build = job["build"] if job["build"] != "all" else ""
    entries = language_inputs.entries_for(corpus, Path(corpora_dir) / corpus["id"] / "manifest.jsonl.gz",
                                          job["project"], job["arch"], build)
    require(proof.get("inputs_sha256") == language_inputs.entries_digest(entries),
            "job inputs do not match the pinned manifest subset")


def check_job(job, corpus, tool, version):
    require(job.get("tool") == tool and job.get("tool_version") == version,
            "wrong tool/version in qualification provenance")
    require(job.get("corpus") == corpus["id"] and job.get("corpus_manifest_sha256") == corpus["manifest_sha256"]
            and str(job.get("qualify_run")) == corpus["qualify_run"], "wrong corpus in qualification provenance")
    require(job.get("track") == "decompile" and job.get("internal") is True,
            "qualification requires internal decompile runs")
    require(str(job.get("evaluate_run", "")).isdigit()
            and re.fullmatch(r"[0-9a-f]{40}", job.get("freshbench_commit", "")),
            "missing run or commit provenance")
    require(not any(e.get("reused_from") is not None for e in job.get("reuse", [])),
            "qualification must use fresh outputs")


def maintained(evidence, repo):
    if not isinstance(evidence, dict) or evidence.get("repo") != repo:
        return False
    try:
        return bool(re.fullmatch(r"[0-9a-f]{40}", evidence["commit"]) and
                    0 <= (date.fromisoformat(evidence["checked_on"]) -
                          date.fromisoformat(evidence["committed_at"][:10])).days <= 365)
    except (KeyError, TypeError, ValueError):
        return False


def certificate(corpus, keys, identities, registry, pins, rule, tool, dirs, qualification_run,
                corpora_dir=corpora.CORPORA, run_metadata=None, maintenance=None):
    """Replay internal evaluate artifacts into a deterministic certificate.
    The caller fetches those artifacts from GitHub run IDs. Every retained
    row carries its original checked evidence, status and artifact digest.
    """
    require(tool in registry and candidate(registry[tool]), "not a registered decompiler")
    require(str(qualification_run).isdigit(), "qualification workflow run ID required")
    chosen = sample(corpus, keys, rule)
    wanted = set(chosen)
    version = pinned_version(tool, registry, pins)
    selected, jobs, scorers, commits = {}, {}, set(), set()
    for directory in dirs:
        for prov in sorted(Path(directory).rglob("provenance.json")):
            job = json.loads(prov.read_text())
            if job.get("tool") != tool:
                continue
            check_job(job, corpus, tool, version)
            if (prov.parent / "rows").is_dir():
                check_input_proof(job, corpus, corpora_dir)
            if run_metadata is not None:
                run = str(job["evaluate_run"])
                require(run in run_metadata and directory / run in prov.parents
                        and run_metadata[run]["head_sha"] == job["freshbench_commit"],
                        "job provenance does not match downloaded evaluate run")
            commits.add(job["freshbench_commit"])
            ident = digest(prov.read_bytes())
            files = {}
            for file in sorted((prov.parent / "rows").glob("*.jsonl")):
                require(not file.name.endswith(".recompile.jsonl"), "recompile data in qualification")
                data = file.read_bytes()
                files[file.name] = digest(data)
                for line in data.splitlines():
                    if not line.strip():
                        continue
                    row = json.loads(line)
                    require(row["tool"] == tool and row.get("language", "c") == corpus["language"],
                            "mixed tool/language in qualification rows")
                    key, _ = identities.resolve(row)
                    require(key in keys and key[0] == job["project"] and key[1] == job["arch"],
                            "row outside job population")
                    require(job["build"] in ("all", "", build_name(key)), "row outside job build")
                    if corpus["language"] != "c":
                        require(row.get("function_id") is not None, "qualification row lacks identity")
                    check_scorer(row["scorer"], corpus["language"])
                    scorers.add(row["scorer"])
                    if key in wanted:
                        require(key not in selected, "duplicate qualification row")
                        if corpus["language"] != "c":
                            validate_metric_row(row, corpus["language"])
                        # A certificate holds evidence metadata, not output text
                        # or a sample ranking. Pin the complete source row and
                        # keep only fields needed to replay qualification.
                        evidence_row = {k: row[k] for k in (*FIELDS, "function_id", "tool", "language",
                            "scorer", "outcome", "code_sha256", "evidence", "tags", "status", "failure")
                            if k in row}
                        selected[key] = {"row": evidence_row, "row_sha256": digest(line),
                                         "job": ident, "file": file.name}
            jobs[ident] = {"provenance": job, "rows_sha256": files}
    require(len(scorers) <= 1 and len(commits) <= 1, "mixed qualification scorer/budget or commit")
    # Retain full rows only for the fixed sample. Job digests also pin inputs
    # containing unsampled rows; replay checks the exact original artifact.
    rows = {k: entry["row"] for k, entry in selected.items()}
    return {"format": FORMAT, "corpus": corpus["id"], "language": corpus["language"],
            "manifest_sha256": corpus["manifest_sha256"], "qualification_run": str(qualification_run),
            "rule": rule, "tool": tool, "tool_version": version, "scorer": next(iter(scorers), None),
            "maintenance": maintenance,
            "source_runs": {r: {"head_sha": m["head_sha"], "conclusion": m.get("conclusion")}
                            for r, m in sorted((run_metadata or {}).items())},
            "sample_sha256": digest(canonical(chosen)), "jobs": jobs,
            "rows": [{"key": list(k), **selected[k]} for k in sorted(selected)],
            "summary": summarize(chosen, rows, rule)}


def build_name(key):
    _, arch, compiler, config, *_ = key
    return "-".join((compiler, config)) if arch == "x86_64" else "-".join((arch, compiler, config))


def read_certificate(corpus, tool, info, corpora_dir, rule):
    pin = (info.get("qualification") or {}).get(corpus["id"])
    require(isinstance(pin, str) and SHA.fullmatch(pin), f"{tool}: no pinned qualification for {corpus['id']}")
    path = Path(corpora_dir) / corpus["id"] / "qualification" / f"{tool}.json"
    data = path.read_bytes()
    require(digest(data) == pin, f"{tool}: qualification artifact digest mismatch")
    doc = json.loads(data)
    require(doc.get("format") == FORMAT and doc.get("corpus") == corpus["id"]
            and doc.get("language") == corpus["language"]
            and doc.get("manifest_sha256") == corpus["manifest_sha256"]
            and doc.get("tool") == tool and doc.get("rule") == rule,
            f"{tool}: stale or wrong qualification")
    require(str(doc.get("qualification_run", "")).isdigit(), f"{tool}: missing qualification run")
    return doc


def eligible(corpus, registry, corpora_dir=corpora.CORPORA, rule=None, pins=ROOT / "ci/pins.env"):
    """Only explicitly declared, evidence-pinned decompilers can enter the
    non-C sweep. Analysis-only tools need a separate track qualification.
    C keeps its existing registry/sweep behavior, including M1.
    """
    if corpus["language"] == "c":
        return registry
    rule = rule or read_rule()
    require(rule["owner_approved"], "language qualification threshold awaits owner approval")
    out = {}
    for tool, info in registry.items():
        if corpus["language"] not in info.get("languages", ["c"]):
            continue
        require(candidate(info), f"{tool}: only decompile-qualified tools are supported")
        # A prior declaration on another immutable revision is not a
        # declaration on this corpus.
        if info.get("qualification") and corpus["id"] not in info["qualification"]:
            continue
        doc = read_certificate(corpus, tool, info, corpora_dir, rule)
        require(doc["tool_version"] == pinned_version(tool, registry, pins),
                f"{tool}: qualification version is stale")
        require(doc["summary"]["verdict"] == "meets_threshold", f"{tool}: qualification did not pass")
        require(maintained(doc.get("maintenance"), info.get("repo")),
                f"{tool}: missing maintained upstream evidence")
        if info.get("sweep", True) is not False:
            out[tool] = info
    require(len(out) >= 2, f"{corpus['id']}: fewer than two qualified sweep tools")
    return out


def replay_certificate(doc, corpus, chosen, identities, rule, version, corpora_dir=corpora.CORPORA,
                       require_pass=True):
    require(doc["tool_version"] == version, "qualification is for another tool version")
    commits = set()
    contexts = set()
    require(doc["sample_sha256"] == digest(canonical(chosen)), "qualification sample differs")
    if doc["scorer"] is not None:
        check_scorer(doc["scorer"], corpus["language"])
    wanted = set(chosen)
    rows = {}
    checked_jobs = set()
    for e in doc["rows"]:
        key = tuple(e["key"])
        row = e["row"]
        require(key in wanted and key not in rows and identities.resolve(row)[0] == key,
                "invalid or duplicate certificate target")
        require(row.get("tool") == doc["tool"] and row.get("language", "c") == corpus["language"]
                and row["scorer"] == doc["scorer"], "mixed certificate rows")
        job = doc["jobs"][e["job"]]
        require(row.get("function_id") is not None or corpus["language"] == "c", "certificate row lacks identity")
        commits.add(job["provenance"]["freshbench_commit"])
        if e["job"] not in checked_jobs:
            check_job(job["provenance"], corpus, doc["tool"], version)
            check_input_proof(job["provenance"], corpus, corpora_dir)
            if doc.get("source_runs"):
                run = str(job["provenance"]["evaluate_run"])
                require(run in doc["source_runs"] and doc["source_runs"][run]["head_sha"]
                        == job["provenance"]["freshbench_commit"], "certificate source run mismatch")
            if corpus["language"] != "c":
                require(digest(canonical(job["provenance"])) == e["job"], "provenance digest mismatch")
            contexts.add((job["provenance"].get("language_qualification") or {}).get("context_sha256"))
            checked_jobs.add(e["job"])
        require(SHA.fullmatch(e["job"]) and SHA.fullmatch(e["row_sha256"]),
                "missing row/provenance digest")
        require(job["provenance"]["project"] == key[0] and job["provenance"]["arch"] == key[1]
                and job["provenance"]["build"] in ("", "all", build_name(key)), "wrong certificate job")
        require(SHA.fullmatch(job["rows_sha256"][e["file"]]), "missing artifact digest")
        rows[key] = row
    require(len(commits) <= 1 and len(contexts) <= 1, "mixed qualification commit or context")
    summary = summarize(chosen, rows, rule)
    require(summary == doc["summary"], "qualification summary does not replay")
    if require_pass:
        require(summary["verdict"] == "meets_threshold" and len(contexts) == 1 and doc["scorer"],
                "qualification did not pass")
    return doc["scorer"], next(iter(contexts), None)


def validate_metric_row(row, language):
    """New language rows must carry explicit status with evidence for a pass.
    Applicability is the scorer's independent language truth, not tool claims.
    """
    status = row.get("status") or {}
    require(row.get("row_schema") == 2 and set(status) == METRICS
            and set(status.values()) <= STATUSES, "missing or invalid metric statuses")
    require(row.get("function_id") is not None, "new-language row lacks identity")
    require(row.get("text") is None and row.get("recompile") is None
            and status["recompile"] != "pass", "C-only metric in new-language rows")
    scored = row["outcome"] == "scored"
    require(row["outcome"] in {"scored", "no_output", "unscored", "abstain"}, "invalid outcome")
    if scored:
        require(valid_mapping(row) and row.get("source_graph") is not None,
                "scored row lacks validated evidence or source graph")
        require(row.get("ged") is not None, "scored row lacks GED")
    else:
        require("pass" not in status.values(), "perfect metric on unscored row")
    for metric in ("ged", "joern_ged"):
        g = row.get(metric)
        if g is not None:
            value, lower = g["value"], g["lower_bound"]
            require(scored and all(type(v) in (int, float) and math.isfinite(v) and v >= 0
                                   for v in (value, lower))
                    and lower <= value and type(g["exact"]) is bool
                    and g["exact"] == (lower == value), "invalid GED bounds")
            expected = "pass" if value == 0 else "fail" if g["exact"] or lower > 0 else "unknown"
            require(status[metric] == expected, "GED status disagrees with evidence")
        else:
            require(status[metric] != "pass", "perfect GED without evidence")
    if scored:
        require(status["strict"] == ("fail" if "parse_recovered" in row.get("tags", [])
                                     else status["ged"]), "strict status disagrees with evidence")
        types = row.get("types")
        require(status["types"] == ("not_applicable" if types is None else
                                    "pass" if types.get("perfect") is True else "fail"),
                "types status disagrees with evidence")
        if language in ("go", "rust"):
            require(row.get("joern_ged") is None and status["joern_ged"] == "not_measured",
                    "Joern truth is unavailable for this language")


def validate_publication(corpus, registry, corpora_dir, pins, rule, keys, identities, rows_dir, provenance_dirs,
                         binaries):
    """Called in addition to the existing full-population, sweep and reuse
    checks. Never use qualification rows as full-run rows.
    """
    if corpus["language"] == "c":
        return
    require(not corpus["recompile"], "non-C corpus cannot publish C recompilation")
    allowed = eligible(corpus, registry, corpora_dir, rule, pins)
    chosen = sample(corpus, keys, rule)
    versions, scorers, contexts, audit = {}, {}, {}, {}
    for tool, info in sorted(registry.items()):
        if not candidate(info):
            audit[tool] = {"verdict": "not_applicable"}
        elif corpus["id"] not in (info.get("qualification") or {}):
            audit[tool] = {"verdict": "not_run"}
        else:
            doc = read_certificate(corpus, tool, info, corpora_dir, rule)
            current = pinned_version(tool, registry, pins)
            if doc["tool_version"] != current:
                audit[tool] = {"verdict": "stale_version", "qualification_run": doc["qualification_run"]}
                continue
            replay_certificate(doc, corpus, chosen, identities, rule,
                               current, corpora_dir, require_pass=False)
            audit[tool] = {**doc["summary"], "qualification_run": doc["qualification_run"],
                           "tool_version": doc["tool_version"]}
            if audit[tool]["verdict"] == "meets_threshold" and not maintained(doc.get("maintenance"), info.get("repo")):
                audit[tool]["verdict"] = "maintenance_unverified"
    for tool, info in allowed.items():
        version = pinned_version(tool, registry, pins)
        doc = read_certificate(corpus, tool, info, corpora_dir, rule)
        versions[tool] = version
        scorers[tool], contexts[tool] = replay_certificate(doc, corpus, chosen, identities, rule, version, corpora_dir)
    require(len(set(scorers.values())) == 1, "qualified tools have different scorers or budgets")
    environments = defaultdict(set)
    for directory in provenance_dirs:
        for p in Path(directory).rglob("provenance.json"):
            job = json.loads(p.read_text())
            tool = job["tool"]
            require(tool in allowed and job["tool_version"] == versions[tool],
                    "unqualified tool or version in publication provenance")
            require(job["track"] == "decompile", "non-C analysis track needs independent qualification")
            check_input_proof(job, corpus, corpora_dir)
            require(job["language_qualification"]["context_sha256"] == contexts[tool],
                    "publication adapter/harness context differs from qualification")
            for e in job.get("reuse", []):
                env = e["parts"].get("env_sha256")
                require(isinstance(env, str) and SHA.fullmatch(env), "missing measured environment hash")
                environments[tool].add(env)
                require(len(environments[tool]) == 1, "mixed tool runtime environments")
    found = set()
    validate_timing(provenance_dirs, allowed, binaries)
    source, applicability, row_seen = {}, {}, set()
    for file in sorted(Path(rows_dir).glob("*.jsonl")):
        for line in file.read_text().splitlines():
            if not line.strip():
                continue
            row = json.loads(line)
            tool = row["tool"]
            require(tool in allowed, "unqualified tool in publication rows")
            require(row["scorer"] == scorers[tool], "publication scorer/budget differs from qualification")
            key, _ = identities.resolve(row)
            validate_metric_row(row, corpus["language"])
            require((tool, key) not in row_seen, "duplicate full-run target")
            row_seen.add((tool, key))
            require(source.setdefault(key, row.get("source_graph")) == row.get("source_graph"),
                    "tools disagree on source graph applicability")
            if row["outcome"] == "scored":
                app = row["status"]["types"] == "not_applicable"
                require(applicability.setdefault(key, app) == app, "tools disagree on types applicability")
            found.add(tool)
    require(found == set(allowed), f"missing qualified tools: {sorted(set(allowed) - found)}")
    # The collector copies files. Make sure the table being gated consists
    # exactly of those job artifacts, not an unrelated file with valid keys.
    submitted = Counter(digest(f.read_bytes()) for f in Path(rows_dir).glob("*.jsonl"))
    original = Counter(digest(f.read_bytes()) for directory in provenance_dirs
                       for prov in Path(directory).rglob("provenance.json")
                       for f in (prov.parent / "rows").glob("*.jsonl"))
    require(submitted == original, "collected rows differ from original job artifacts")
    return {"corpus": corpus["id"], "language": corpus["language"],
            "manifest_sha256": corpus["manifest_sha256"], "sample_rows": len(chosen),
            "sample_sha256": digest(canonical(chosen)), "minimum_percent": rule["minimum_percent"],
            "tools": audit}


def validate_timing(dirs, tools, binaries):
    """Non-C performance is only comparable with complete per-binary timing.
    Keep the independent #144 improvements to the C gate separate.
    """
    seen = {}
    for directory in dirs:
        for prov in Path(directory).rglob("provenance.json"):
            job = json.loads(prov.read_text())
            for f in prov.parent.rglob("timing.jsonl"):
                with f.open() as source:
                    for line in source:
                        if not line.strip():
                            continue
                        row = json.loads(line)
                        tool = row["tool"]
                        key = tuple(row[k] for k in FIELDS[:5])
                        require(tool in tools and tool == job["tool"] and row["track"] == "decompile"
                                and key in binaries and key[0] == job["project"] and key[1] == job["arch"]
                                and job["build"] in ("all", "", build_name((*key, ""))),
                                "timing outside job population")
                        require(all(type(row[k]) in (int, float) and math.isfinite(row[k]) and row[k] >= 0
                                    for k in ("wall_s", "cpu_s", "max_rss_mb")), "invalid timing resource")
                        require(all(type(row[k]) is int and row[k] >= 0
                                    for k in ("calls", "failed_calls", "functions", "jobs"))
                                and row["jobs"] > 0 and row["failed_calls"] <= row["calls"], "invalid timing counters")
                        require((tool, key) not in seen or seen[(tool, key)] == row, "conflicting timing")
                        seen[(tool, key)] = row
    for tool in tools:
        require({k for t, k in seen if t == tool} == binaries,
                f"{tool}: incomplete timing coverage")



def main():
    # Lazy import avoids the gate importing itself when run as a script.
    try:
        from ci import leaderboard_gate as gate
    except ImportError:
        import leaderboard_gate as gate
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("command", choices=("plan", "measure", "stamp"))
    p.add_argument("--corpus-id", required=True)
    p.add_argument("--truth", type=Path)
    p.add_argument("--registry", type=Path, default=ROOT / "ci/tools.json")
    p.add_argument("--pins", type=Path, default=ROOT / "ci/pins.env")
    p.add_argument("--artifacts", type=Path, nargs="*", default=[])
    p.add_argument("--qualification-run")
    p.add_argument("--input-digest", type=Path)
    p.add_argument("--maintenance", type=Path)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    corpus = corpora.load(args.corpus_id)
    if args.command == "stamp":
        job = json.loads(args.out.read_text())
        job["language_qualification"] = {
            "language": corpus["language"], "context_sha256": context_sha(job["tool"]),
            "inputs_sha256": args.input_digest.read_text().strip()}
        check_input_proof(job, corpus, corpora.CORPORA)
        args.out.write_bytes(canonical(job))
        return
    require(args.truth is not None, "--truth is required")
    keys, _, facts, bases, _ = gate.load_population(
        args.truth, corpora.directory(args.corpus_id) / "manifest.jsonl.gz", corpus)
    rule = read_rule()
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "sample.json").write_bytes(canonical(sample_plan(corpus, keys, rule)))
    if args.command == "measure":
        registry = json.loads(args.registry.read_text())
        metadata = {p.stem: json.loads(p.read_text()) for d in args.artifacts for p in d.glob("*.json")
                    if p.stem.isdigit()}
        gate.validate_reuse(args.artifacts, facts, registry)
        maintenance = json.loads(args.maintenance.read_text()) if args.maintenance else {}
        for tool, info in sorted(registry.items()):
            if candidate(info):
                doc = certificate(corpus, keys, gate.Identities(bases), registry, args.pins,
                                  rule, tool, args.artifacts, args.qualification_run, run_metadata=metadata,
                                  maintenance=maintenance.get(tool))
                (args.out / f"{tool}.json").write_bytes(canonical(doc))
                print(tool, doc["summary"])


if __name__ == "__main__":
    main()
