#!/usr/bin/env python3
"""The publication gate for the sample section (`sample-site`).

    sample_publish.py check RESULTS.json --registry ci/tools.json

A published sample must be a complete run of the default decompilation tool
set. The record lives in `results.json` under `tool_set`:

    {"complete": true|false,
     "required": [...],       # tools in the default sample evaluation
     "evaluated": [...],      # tools that actually produced sample rows
     "missing": [...],        # required tools not evaluated
     "excluded": {tool: why}} # registered tools not in the default evaluation

`required` and `excluded` are derived from the tool registry: a tool is in the
default evaluation when it is not LLM-based, decompiles, and does not say
`"sample": false`. A subset named in sample.yml's `tools` input may be run as a
preview, but it is never the public section. Partial results (missing or extra
tools, or missing rows for some sample binaries) are allowed only in the
`sample-preview` artifact.

The exit status is 0 only for a publishable section; 1 lists every reason it is
preview-only; 2 is a usage error.
"""
import argparse
import json
import sys
from pathlib import Path


def tool_policy(registry):
    """(required tools, {excluded tool: reason}) of a registry (ci/tools.json)."""
    required, excluded = [], {}
    for tool, info in sorted(registry.items()):
        why = []
        if info.get("llm"):
            why.append("LLM-based, not in the sample")
        if info.get("decompile", True) is False:
            why.append("has no decompilation rows (decompile: false)")
        if info.get("sample", True) is False:
            why.append("excluded from the sample (sample: false)")
        if why:
            excluded[tool] = "; ".join(why)
        else:
            required.append(tool)
    return required, excluded


def _tool_names(results):
    tools = results.get("tools")
    if not isinstance(tools, list):
        return None
    names = []
    for t in tools:
        if not isinstance(t, dict) or not isinstance(t.get("tool"), str):
            return None
        names.append(t["tool"])
    return sorted(names)


def problems(results, registry):
    """Every reason `results` cannot be published; empty means publishable."""
    if not isinstance(results, dict):
        return ["results.json is not a JSON object"]
    if results.get("sample") is not True:
        return ["results.json is not a sample section"]
    out = []
    required, excluded = tool_policy(registry)
    ts = results.get("tool_set")
    if not isinstance(ts, dict):
        return ["no tool_set record: required, evaluated and exclusion reasons are missing"]

    if ts.get("required") != required:
        out.append(f"required tool set does not match the registry (expected {required}, got {ts.get('required')})")
    if ts.get("excluded") != excluded:
        out.append(f"exclusion reasons do not match the registry (expected {excluded}, got {ts.get('excluded')})")

    evaluated = ts.get("evaluated")
    if not isinstance(evaluated, list) or not all(isinstance(t, str) for t in evaluated):
        out.append("tool_set.evaluated is not a list of tool names")
        evaluated = []
    elif evaluated != sorted(set(evaluated)):
        out.append("tool_set.evaluated is not sorted and unique")

    missing = sorted(set(required) - set(evaluated))
    extra = sorted(set(evaluated) - set(required))
    if extra:
        out.append(f"evaluated tool set has tools outside the default evaluation: {extra}")
    if ts.get("missing") != missing:
        out.append(f"missing tool set does not match the required set (expected {missing}, got {ts.get('missing')})")
    if evaluated != required:
        out.append(f"required tools were not evaluated: {missing}")
    if ts.get("complete") is not (not missing and not extra):
        out.append("tool_set.complete does not match the required and evaluated sets")

    names = _tool_names(results)
    if names is None:
        out.append("results.json has no valid tools list")
    elif names != evaluated:
        out.append(f"tools listed in results.json ({names}) differ from the evaluated tool set ({evaluated})")

    if results.get("left_out_rows") != 0:
        out.append(
            "the sample is partial: rows were left out because a tool lacks outputs for some sample binaries "
            f"(left_out_rows={results.get('left_out_rows')!r}); preview only"
        )
    return out


def validate(results, registry):
    """Raise ValueError with every reason unless `results` is publishable."""
    why = problems(results, registry)
    if why:
        raise ValueError("; ".join(why))


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("action", choices=["check"])
    ap.add_argument("results")
    ap.add_argument("--registry", required=True)
    a = ap.parse_args(argv[1:])
    try:
        results = json.loads(Path(a.results).read_text())
        registry = json.loads(Path(a.registry).read_text())
    except (OSError, ValueError) as e:
        print(f"sample publication gate: cannot read input: {e}", file=sys.stderr)
        return 1
    why = problems(results, registry)
    if why:
        print("sample publication refused (preview only):")
        for w in why:
            print(f"- {w}")
        return 1
    ts = results["tool_set"]
    print(f"sample publication allowed: {len(ts['evaluated'])}/{len(ts['required'])} required tools evaluated")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
