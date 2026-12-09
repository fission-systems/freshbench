#!/usr/bin/env python3
"""Deterministic, offline milestone decision from already pinned candidates and
independent preparation/qualification verdicts. This does not run builds, edit
inputs, or publish anything. A pending candidate is never skipped."""
import argparse
import hashlib
import json
import re
from pathlib import Path


def digest(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def decide(rule, candidates, verdicts):
    image = rule.get("build_image_digest")
    if not isinstance(image, str) or not re.fullmatch(r"sha256:[0-9a-f]{64}", image):
        raise ValueError("qualification requires a pinned Rust build image")
    repos = candidates["repos"]
    prev = None
    seen = set()
    for i, row in enumerate(repos):
        name = row["full_name"]
        h = hashlib.sha256(("freshbench-v1/" + name.lower()).encode()).hexdigest()
        if row["index"] != i or row["hash"] != h or (prev is not None and h <= prev) or name.lower() in seen:
            raise ValueError("candidate snapshot is not unique in pinned hash order")
        if row.get("commit") is not None and (not isinstance(row["commit"], str) or not re.fullmatch(r"[0-9a-f]{40}", row["commit"])):
            raise ValueError("candidate has no pinned commit")
        seen.add(name.lower())
        prev = h
    window = repos[:rule["max_candidates"]]
    by_index = {}
    for verdict in verdicts:
        i = verdict["index"]
        if type(i) is not int or i < 0 or i >= len(window) or i in by_index:
            raise ValueError("duplicate or out-of-window verdict")
        row = window[i]
        if verdict["repo"] != row["full_name"] or verdict["commit"] != row["commit"]:
            raise ValueError("verdict identity does not match candidate")
        if verdict["result"] not in ("qualifies", "rejected", "infrastructure_error"):
            raise ValueError("unknown verdict")
        if row["commit"] is None and not (verdict["result"] == "rejected" and verdict.get("reason") == "no_head"):
            raise ValueError("missing head requires an explicit no_head rejection")
        if verdict["result"] == "qualifies":
            expected = {f"{arch}/rustc-{cfg}" for arch in rule["arches"] for cfg in rule["configs"]}
            counts = verdict["builds"]
            if set(counts) != expected:
                raise ValueError("missing or extra architecture/configuration")
            for key, entry in counts.items():
                n, rows = entry["eligible_source_functions"], entry["rows"]
                if type(n) is not int or type(rows) is not int or rows != min(n, rule["max_rows_per_project_build"]):
                    raise ValueError("invalid row count")
                if key.endswith("-O0"):
                    if not rule["o0_min_eligible_functions"] <= n <= rule["o0_max_eligible_functions"]:
                        raise ValueError("O0 qualification population outside rule")
                elif n < rule["optimized_min_eligible_functions"]:
                    raise ValueError("optimized build has no qualified functions")
                if not digest(entry["raw_manifest_sha256"]) or not digest(entry["prepared_manifest_sha256"]) or not digest(entry["truth_digest"]):
                    raise ValueError("build lacks pinned truth identity")
                if entry.get("diagnostic_linker") is not False:
                    raise ValueError("diagnostic build is not a qualification")
            if not (verdict.get("offline") is True and verdict.get("reproducible") is True
                    and verdict.get("dependency_licenses_ok") is True
                    and verdict.get("build_image_digest") == image):
                raise ValueError("qualifier lacks pinned build/license evidence")
        if verdict["result"] == "rejected" and not verdict.get("reason"):
            raise ValueError("rejection needs reason")
        by_index[i] = verdict
    got = []
    for i, row in enumerate(window):
        v = by_index.get(i)
        if v is None or v["result"] == "infrastructure_error":
            return {"state": "needs_more", "next_start": i, "qualifiers": got}
        if v["result"] == "qualifies":
            got.append(v)
        if len(got) == rule["projects"]:
            return {"state": "complete", "last_index": i, "qualifiers": got}
    return {"state": "exhausted", "shortfall": rule["projects"] - len(got), "qualifiers": got}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("rule", type=Path)
    p.add_argument("candidates", type=Path)
    p.add_argument("verdicts", type=Path)
    a = p.parse_args()
    rules = json.loads(a.rule.read_text())
    candidates = json.loads(a.candidates.read_text())
    verdicts = [json.loads(line) for line in a.verdicts.read_text().splitlines() if line.strip()]
    pins = {"rule_sha256": hashlib.sha256(a.rule.read_bytes()).hexdigest(),
            "candidates_sha256": hashlib.sha256(a.candidates.read_bytes()).hexdigest()}
    if any(any(v.get(k) != value for k, value in pins.items()) for v in verdicts):
        raise ValueError("verdict belongs to a different rule or candidate snapshot")
    result = {**decide(rules, candidates, verdicts), **pins}
    print(json.dumps(result, sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
