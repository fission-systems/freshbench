#!/usr/bin/env python3
"""The evaluate dispatches of one full sweep of one corpus (`--corpus`, default m1).

A sweep runs every registered tool over every target of one frozen corpus in
both tracks; two corpora are never swept together. It is
split the way the manual reruns were: per architecture and track, one
dispatch for the ordinary projects (every build in one job each) and one for
each large project, whose builds get a job each. A tool whose registry entry
says `"decompile": false` prints no evidence a decompile row could be scored
by, so it runs in the boundary track only. One with `"sweep": false` is left
out of sweeps (it cannot run on the standard runners); it stays registered and
can be dispatched by hand.

The evaluate runs of a sweep share one cap on concurrent jobs
(`TOTAL_PARALLEL`, sweep.yml's `total_parallel` input): each run gets its own
`max_parallel`. GitHub has no limit across runs, so a run that ends early
frees its share only for other repositories. With the job times of an earlier
sweep (`ci/sweep_weights.py`), each run's share follows the work it is
expected to have, and its longest projects and tools come first in the
matrix, so long jobs start early instead of ending the sweep on a few slots;
without them every run gets an equal share, the remainder going to the
largest runs. A job with no earlier time (a new tool or project) is assumed
to take as long as the median earlier job of its tool, or of all tools.

A tool whose registry entry has `"shards": {"<arch>": N}` runs on that
architecture as N jobs per (project, build) job, each holding one shard of the
binaries (`freshbench decompile --shard KofN`), in a run of its own. rev.ng
needs more than the job's 290 minutes for one project (on armv7 alone, and on
every arch once a binary that timed out beside others is run again alone), and
a function the job's deadline cuts off is FreshBench's failure, not the
tool's: sharding makes the work fit the job instead of making the job fail.

The population comes from the corpus's pinned manifest (its truth files are
`truth/<build>/<project>/targets.json`), never from a hand-kept list, and the
architectures and the default split from its `corpus.json` (ci/corpora.py).
"""
import argparse
import gzip
import json
from pathlib import Path

try:
    from ci import corpora, language_qualification
except ImportError:  # run as a script: ci/ is the script's directory
    import corpora
    import language_qualification

# every architecture a build name can carry, in M1's order (M1 sweeps all four)
ARCHES = corpora.ARCH_NAMES
TRACKS = ("decompile", "boundaries")
# concurrent evaluate jobs of a whole sweep: the organization runs 60 at once,
# and the rest stay free for other repositories' CI
TOTAL_PARALLEL = 40
# builds whose name has no architecture prefix are x86_64 (gcc-O0, clang-Os)
PREFIXED = tuple(a for a in ARCHES if a != "x86_64")


def arch_of(build):
    for arch in PREFIXED:
        if build.startswith(arch + "-"):
            return arch
    return "x86_64"


def population(manifest):
    """{arch: {project: [builds]}} from the manifest's truth files."""
    out = {}
    with gzip.open(manifest, "rt") as source:
        for line in source:
            if not line.strip():
                continue
            path = json.loads(line)["path"]
            parts = path.split("/")
            if len(parts) != 4 or parts[0] != "truth" or parts[3] != "targets.json":
                continue
            build, project = parts[1], parts[2]
            out.setdefault(arch_of(build), {}).setdefault(project, []).append(build)
    return {a: {p: sorted(b) for p, b in sorted(ps.items())} for a, ps in sorted(out.items())}


def tools_for(registry, track):
    """Registered non-LLM tools, in registry order, that run in `track`."""
    out = []
    for tool, info in registry.items():
        if info.get("llm", False) or info.get("sweep", True) is False:
            continue
        if track == "decompile" and info.get("decompile", True) is False:
            continue
        out.append(tool)
    return out


def shards_of(registry, tool, arch):
    """How many shards `tool` runs in on `arch` (1: not sharded)."""
    n = (registry.get(tool, {}).get("shards") or {}).get(arch, 1)
    if not isinstance(n, int) or n < 1:
        raise ValueError(f"{tool}: shards for {arch} must be a whole number of at least 1, not {n!r}")
    return n


def shard_names(n):
    """The matrix values of n shards: `KofN` (an artifact name cannot hold `/`)."""
    return [f"{k}of{n}" for k in range(n)] if n > 1 else [""]


def jobs_of(s):
    return len(s["tools"]) * len(s["projects"]) * len(s["builds"]) * len(s.get("shards") or [""])


def share(slices, total):
    """Set each slice's `max_parallel` so that they sum to `total`."""
    if total < len(slices):
        raise ValueError(f"total_parallel {total} is below one job for each of {len(slices)} runs")
    each, rest = divmod(total, len(slices))
    jobs = jobs_of
    for s in slices:
        s["max_parallel"] = each
    for s in sorted(slices, key=jobs, reverse=True)[:rest]:
        s["max_parallel"] += 1
    return slices


def median(values):
    v = sorted(values)
    return v[len(v) // 2] if v else 0.0


def estimator(weights):
    """minutes(arch, track, project, tool) from an earlier sweep's job times;
    a job it has no time for gets the median of its tool, else of all."""
    by_tool = {}
    for key, m in weights.items():
        by_tool.setdefault(key.rsplit(" ", 1)[1], []).append(m)
    tool_median = {t: median(v) for t, v in by_tool.items()}
    overall = median(list(weights.values())) or 1.0

    def est(arch, track, project, tool):
        got = weights.get(f"{arch} {track} {project} {tool}")
        if got is not None:
            return max(got, 0.1)
        return max(tool_median.get(tool, overall), 0.1)

    return est


def weighted_share(slices, total, work):
    """Shares that make the expected end of the longest run as early as the
    cap allows: one job each, then each further slot to the run with the
    most expected work per slot, never more slots than a run has jobs."""
    if total < len(slices):
        raise ValueError(f"total_parallel {total} is below one job for each of {len(slices)} runs")
    jobs = [jobs_of(s) for s in slices]
    share_of = [1] * len(slices)
    for _ in range(total - len(slices)):
        open_ = [i for i in range(len(slices)) if share_of[i] < jobs[i]]
        if not open_:
            break
        i = max(open_, key=lambda i: (work[i] / share_of[i], -i))
        share_of[i] += 1
    for s, k in zip(slices, share_of):
        s["max_parallel"] = k
    return slices


def plan(pop, registry, split, total=TOTAL_PARALLEL, weights=None, only_tools=None, arches=ARCHES, tracks=TRACKS):
    """The dispatches: one dict of evaluate inputs each, over the corpus's
    `arches` (each must have targets, and no other may). `only_tools`
    restricts the sweep to those registered tools: an internal run, never a
    publishable sweep (sweep.yml tags it `internal/<id>`)."""
    extra = sorted(set(pop) - set(arches))
    if extra:
        raise ValueError(f"targets for architectures the corpus does not have: {extra}")
    if only_tools is not None:
        unknown_tools = sorted(set(only_tools) - set(registry))
        if unknown_tools or not only_tools:
            raise ValueError(f"tools not in the registry: {unknown_tools or 'none given'}")
        registry = {t: v for t, v in registry.items() if t in only_tools}
    unknown = sorted(set(split) - {p for ps in pop.values() for p in ps})
    if unknown:
        raise ValueError(f"split projects not in the corpus: {unknown}")
    slices = []
    for arch in arches:
        projects = pop.get(arch)
        if not projects:
            raise ValueError(f"no targets for {arch}")
        for track in tracks:
            all_tools = tools_for(registry, track)
            if not all_tools:
                raise ValueError(f"no tools for the {track} track")
            ordinary = [p for p in projects if p not in split]
            # tools that run sharded on this architecture, by shard count: a
            # run of their own each (one tool per run keeps it under 256 jobs)
            sharded = {t: shards_of(registry, t, arch) for t in all_tools}
            unsharded = [t for t in all_tools if sharded[t] == 1]
            groups = ([(unsharded, 1)] if unsharded else []) + [
                ([t], sharded[t]) for t in all_tools if sharded[t] > 1]
            for tools, n in groups:
                if ordinary:
                    slices.append({"arch": arch, "track": track, "tools": tools,
                                   "projects": ordinary, "builds": [""], "shards": shard_names(n)})
                for project in split:
                    if project in projects:
                        slices.append({"arch": arch, "track": track, "tools": tools,
                                       "projects": [project], "builds": projects[project],
                                       "shards": shard_names(n)})
    for s in slices:
        jobs = jobs_of(s)
        # GitHub runs at most 256 jobs from one matrix
        if jobs > 256:
            raise ValueError(f"{s['arch']} {s['track']} {s['projects'][:3]}: {jobs} jobs > 256; split further")
    if not weights:
        return share(slices, total)
    est = estimator(weights)
    work = []
    for s in slices:
        a, t = s["arch"], s["track"]
        cost = lambda p, tool: est(a, t, p, tool)
        # longest first: GitHub starts a matrix in its order (project, then tool)
        s["projects"] = sorted(s["projects"], key=lambda p: (-sum(cost(p, x) for x in s["tools"]), p))
        s["tools"] = sorted(s["tools"], key=lambda x: (-sum(cost(p, x) for p in s["projects"]), x))
        work.append(sum(cost(p, x) for p in s["projects"] for x in s["tools"]))
    return weighted_share(slices, total, work)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--corpus", default=corpora.LEGACY,
                    help="the corpus to sweep (corpus/<id>/): its manifest, arches and split")
    ap.add_argument("--corpora", type=Path, default=corpora.CORPORA, help="the directory holding corpus/<id>/")
    ap.add_argument("--registry", type=Path, default=Path("ci/tools.json"))
    ap.add_argument("--split", default="",
                    help="JSON list of projects that get one job per build (default: the corpus's)")
    ap.add_argument("--total-parallel", type=int, default=TOTAL_PARALLEL,
                    help="concurrent evaluate jobs of the whole sweep")
    ap.add_argument("--tools", default="",
                    help="JSON list of tools: an internal run of those alone (default: every tool)")
    ap.add_argument("--weights", type=Path,
                    help="an earlier sweep's job minutes (ci/sweep_weights.py)")
    args = ap.parse_args()
    corpora.check_distinct(args.corpora)
    corpus = corpora.load(args.corpus, args.corpora)
    manifest = corpora.directory(args.corpus, args.corpora) / "manifest.jsonl.gz"
    registry = json.loads(args.registry.read_text())
    registry = language_qualification.eligible(corpus, registry, args.corpora)
    tracks = TRACKS if corpus["language"] == "c" else ("decompile",)
    split = json.loads(args.split) if args.split else corpus["split"]
    if not isinstance(split, list) or not all(isinstance(p, str) for p in split):
        raise SystemExit("--split must be a JSON list of project names")
    weights = json.loads(args.weights.read_text()) if args.weights else None
    only = json.loads(args.tools) if args.tools else None
    if only is not None and not (isinstance(only, list) and all(isinstance(t, str) for t in only)):
        raise SystemExit("--tools must be a JSON list of tool names")
    print(json.dumps(plan(population(manifest), registry, split, args.total_parallel, weights, only,
                          arches=tuple(corpus["arches"]), tracks=tracks)))


if __name__ == "__main__":
    main()
