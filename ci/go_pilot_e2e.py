"""Run the pinned Go pilot through prepare, truth, decompile and rescore.

Diagnostic only: no change to the corpus, registry, leaderboard inputs or site.
The caller installs the registered tool at its pinned version and supplies its
adapter command, or for Fission, whose path is built into `freshbench decompile`
as in evaluate.yml, its `fission_cli` and resource root (ci/pilot_tool.py). All
corpus binaries are data inputs, never executed here.
"""
import argparse
import json
from pathlib import Path
import subprocess

try:
    from ci.pilot_tool import add_arguments, check, tool_args
except ImportError:  # run as a script: ci/ is the script's directory
    from pilot_tool import add_arguments, check, tool_args

ROOT = Path(__file__).resolve().parent.parent


def run_pipeline(args, run=subprocess.run):
    registry = json.loads((ROOT / "ci/tools.json").read_text())
    if args.tool not in registry or registry[args.tool].get("decompile") is False:
        raise ValueError("tool must be a registered decompiler")
    decompile_with = tool_args(args)
    # No overwriting or accidentally reusing results from a previous attempt.
    args.out.mkdir(parents=True, exist_ok=False)
    pin = args.pin
    prepared = args.out / "prepared"
    corpus, truth = prepared / "corpus", args.out / "truth"
    manifest = prepared / "manifest.jsonl.gz"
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

    prep = fb("pilot", "prepare-go", args.pilot, "--pin", pin, "--out", prepared,
       "--builds", args.build, capture=args.out / "prepare.json")
    fb("manifest", "verify", corpus, manifest)
    header = fb("truth", "build", corpus, truth, "--manifest", manifest, capture=args.out / "truth-header.json")
    if header.get("language") != "go" or header.get("complete") is not True or not header.get("targets") or header["targets"] != prep["stats"]["rows"]:
        raise ValueError("expected complete nonempty Go pilot truth")
    digest = header["digest"]
    fb("truth", "verify", truth, "--corpus", corpus, "--manifest", manifest, "--digest", digest)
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
                  "--language", "go", capture=args.out / "qualification.json")
    if measured["rows"] != header["targets"] or measured["scored"] == 0:
        raise ValueError("pilot did not score any rows or denominator changed")
    meta = args.out / "report-meta.json"
    meta.write_text(json.dumps({"title": "Go pilot (diagnostic, not a ranking)",
        "corpus": "pilot-go", "notes": ["Raw pinned pilot, selected build only; not a milestone."]}))
    fb("report", rows, "--out", args.out / "diagnostic-report", "--corpus", corpus,
       "--truth", truth, "--truth-digest", digest, "--meta", meta, "--no-recompile")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--freshbench", type=Path, required=True)
    p.add_argument("--pilot", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--tool", required=True)
    p.add_argument("--build", default="gc-Nl")
    p.add_argument("--pin", required=True, help="externally pinned uncompressed raw manifest sha256")
    p.add_argument("--jobs", type=int, default=1)
    p.add_argument("--binary-timeout", type=int, default=1800)
    p.add_argument("--function-timeout", type=int, default=300)
    add_arguments(p)
    args = p.parse_args()
    check(p, args)
    run_pipeline(args)


if __name__ == "__main__":
    main()
