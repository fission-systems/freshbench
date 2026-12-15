"""Run the pinned C++ pilot through prepare, truth, decompile and rescore.

Diagnostic only: no change to the corpus, registry, leaderboard inputs or site.
The caller installs the registered tool at its pinned version and supplies its
adapter command, or for Fission, whose path is built into `freshbench decompile`
as in evaluate.yml, its `fission_cli` and resource root. All corpus binaries are
data inputs, never executed here.
"""
import argparse
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parent.parent


def tool_args(args):
    """How `freshbench decompile` runs the tool: Fission's built-in path, every other
    tool through its adapter. Exactly one of the two is given, and it must fit the tool."""
    fission = (getattr(args, "fission_cli", None), getattr(args, "resource_root", None))
    adapter = getattr(args, "adapter", None)
    if args.tool == "fission":
        if adapter or not all(fission):
            raise ValueError("fission runs through --fission-cli and --resource-root, not an adapter")
        return ["--fission-cli", fission[0], "--resource-root", fission[1]]
    if any(fission) or not adapter:
        raise ValueError(f"{args.tool} runs through its --adapter command")
    return ["--adapter", *adapter]


def run_pipeline(args, run=subprocess.run):
    registry = json.loads((ROOT / "ci/tools.json").read_text())
    if args.tool not in registry or registry[args.tool].get("decompile") is False:
        raise ValueError("tool must be a registered decompiler")
    decompile_with = tool_args(args)
    # No overwriting or accidentally reusing results from a previous attempt.
    args.out.mkdir(parents=True, exist_ok=False)
    pin = (ROOT / "corpus/pilot-cpp/digest.txt").read_text().strip()
    corpus, truth = args.out / "corpus", args.out / "truth"
    rows = args.out / "rows"
    rows.mkdir()

    def fb(*parts, capture=None):
        cmd = [str(args.freshbench), *map(str, parts)]
        if capture is None:
            run(cmd, check=True)
        else:
            with capture.open("w") as output:
                run(cmd, check=True, stdout=output)
            return json.loads(capture.read_text())

    fb("pilot", "prepare", args.pilot, "--pin", pin, "--out", corpus,
       "--builds", args.build, "--summary", args.out / "prepare.json")
    header = fb("truth", "build", corpus, truth, capture=args.out / "truth-header.json")
    if header.get("language") != "cpp" or header.get("complete") is not True or not header.get("targets"):
        raise ValueError("expected complete nonempty C++ pilot truth")
    digest = header["digest"]
    fb("truth", "verify", truth, "--corpus", corpus, "--digest", digest)
    fb("decompile", corpus, "--tool", args.tool, "--jobs", args.jobs,
       "--binary-timeout-s", args.binary_timeout, "--function-timeout-s",
       args.function_timeout, *decompile_with)
    result = rows / f"{args.tool}.jsonl"
    fb("rescore", corpus, "--tool", args.tool, "--out", result,
       "--truth", truth, "--truth-digest", digest)
    live = args.out / "live.jsonl"
    fb("rescore", corpus, "--tool", args.tool, "--out", live)
    if live.read_bytes() != result.read_bytes():
        raise ValueError("pinned and live truth produce different rows")
    if len(result.read_text().splitlines()) != header["targets"]:
        raise ValueError("rescore did not preserve the complete pilot denominator")
    measured = fb("qualify-language", corpus, "--rows", rows, "--tool", args.tool,
                  "--language", "cpp", capture=args.out / "qualification.json")
    if measured["rows"] != header["targets"] or measured["scored"] == 0:
        raise ValueError("pilot did not score any rows or denominator changed")
    meta = args.out / "report-meta.json"
    meta.write_text(json.dumps({"title": "C++ pilot (diagnostic, not a ranking)",
        "corpus": "pilot-cpp", "notes": ["Raw pinned pilot, selected build only; not a milestone."]}))
    fb("report", rows, "--out", args.out / "diagnostic-report", "--corpus", corpus,
       "--truth", truth, "--truth-digest", digest, "--meta", meta, "--no-recompile")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--freshbench", type=Path, required=True)
    p.add_argument("--pilot", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--tool", required=True)
    p.add_argument("--build", default="gcc-O0")
    p.add_argument("--jobs", type=int, default=1)
    p.add_argument("--binary-timeout", type=int, default=1800)
    p.add_argument("--function-timeout", type=int, default=300)
    p.add_argument("--fission-cli", type=Path, help="fission_cli (tool fission only)")
    p.add_argument("--resource-root", type=Path, help="Fission's utils directory (tool fission only)")
    p.add_argument("--adapter", nargs=argparse.REMAINDER, help="adapter command (every other tool); last")
    args = p.parse_args()
    if min(args.jobs,args.binary_timeout,args.function_timeout) < 1:
        p.error("positive limits required")
    try:
        tool_args(args)
    except ValueError as e:
        p.error(str(e))
    run_pipeline(args)


if __name__ == "__main__":
    main()
