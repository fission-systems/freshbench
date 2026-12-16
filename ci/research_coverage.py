"""Count auxiliary research coverage against an independent target population."""
import argparse
import collections
import json
import re

METRICS = ("data_flow", "type_layout", "semantic_equivalence")
LANGUAGES = ("cpp", "go", "rust")
STATUSES = {
    "measured", "equivalent", "different", "unknown", "not_applicable",
    "not_measured", "infrastructure_error",
}
DIGEST = re.compile(r"[0-9a-f]{64}")


REFUSED = {"not_applicable", "infrastructure_error"}
DIE = slice(3, 5)  # die_offset, cu_offset in an identity


def key(row, unnamed_die=False):
    identity = tuple(row.get(k) for k in (
        "language", "binary_sha256", "entry", "die_offset", "cu_offset",
        "source_sha256", "compiler_record_sha256", "function_selector",
    ))
    language, binary, entry, die, cu, source, compiler, function = identity
    if (language not in LANGUAGES
            or any(not isinstance(d, str) or not DIGEST.fullmatch(d)
                   for d in (binary, source, compiler))
            or type(entry) is not int or entry < 0
            or (not (unnamed_die and die is None and cu is None)
                and any(type(n) is not int or n < 0 for n in (die, cu)))
            or (language == "rust" and (not isinstance(function, str) or not function))
            or (function is not None and not isinstance(function, str))):
        raise ValueError("invalid independent target identity")
    return identity


def coverage(population, reports):
    expected = set()
    stable = set()
    for row in population:
        identity = key(row)
        if identity[:5] in stable:
            raise ValueError("duplicate population target")
        stable.add(identity[:5])
        expected.add(identity)
    if not expected:
        raise ValueError("empty population")
    observed = {}
    for report in reports:
        identity = key(report, unnamed_die=True)
        if identity[3] is None:
            # No unique concrete DIE, so the report cannot name one: it takes a
            # still unreported target that matches in every other field.
            identity = next((k for k in sorted(expected - observed.keys(), key=repr)
                             if k[:3] + k[DIE.stop:] == identity[:3] + identity[DIE.stop:]), None)
            refused = True
        else:
            refused = False
        if identity not in expected or identity in observed:
            raise ValueError("foreign or duplicate report")
        if (report.get("schema") != "freshbench-multilang-research-v1"
                or report.get("ranked") is not False
                or report.get("qualification") != "local_unqualified"):
            raise ValueError("not an auxiliary research report")
        statuses = []
        for metric in METRICS:
            status = report.get(metric, {}).get("status")
            # Rust's existing D2 report serializes its enum as PascalCase.
            status = {"NotApplicable": "not_applicable", "Unknown": "unknown",
                      "NotMeasured": "not_measured", "Measured": "measured"}.get(status, status)
            if status not in STATUSES:
                raise ValueError("invalid metric status")
            if metric != "semantic_equivalence" and status in ("equivalent", "different"):
                raise ValueError("wrong metric status")
            if metric == "semantic_equivalence" and status == "measured":
                raise ValueError("semantic proof status required")
            if refused and status not in REFUSED:
                raise ValueError("measurement without a target DIE")
            statuses.append(status)
        observed[identity] = statuses
    result = {}
    for language in LANGUAGES:
        targets = sorted(k for k in expected if k[0] == language)
        if not targets:
            continue
        metrics = {}
        for i, metric in enumerate(METRICS):
            counts = collections.Counter(
                observed[k][i] if k in observed else "missing_report" for k in targets
            )
            metrics[metric] = dict(sorted(counts.items()))
        result[language] = {"targets": len(targets), "statuses": metrics}
    return {"schema": "freshbench-research-coverage-v1", "ranked": False,
            "languages": result}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("population", help="independently selected targets JSONL")
    parser.add_argument("reports", help="one auxiliary report per target JSONL")
    args = parser.parse_args()
    with open(args.population, encoding="utf-8") as population, open(
        args.reports, encoding="utf-8"
    ) as reports:
        print(json.dumps(coverage(map(json.loads, population), map(json.loads, reports)),
                         sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
