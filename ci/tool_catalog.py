"""Validate and render the global RE tool catalog (docs/re-tool-catalog.json).

The catalog is a discovery inventory, not a registry: no entry is a registered tool, has an
adapter, or enters a sweep, a sample run or a leaderboard. This module reads nothing from
`ci/tools.json` and nothing here reaches pages, sweep or leaderboard publication.

    python3 ci/tool_catalog.py render   # rewrite docs/re-tool-catalog.md from the JSON
    python3 ci/tool_catalog.py check    # validate the JSON and require the .md to match it
"""
import collections
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
JSON_PATH = ROOT / "docs" / "re-tool-catalog.json"
MD_PATH = ROOT / "docs" / "re-tool-catalog.md"

SCHEMA = "freshbench-re-tool-catalog-v1"
# Adding a status (measured, failed, unsupported, ...) is a reviewed change that must arrive with
# the measurement provenance it stands for; today every entry is unmeasured.
STATUSES = {"planned_unmeasured"}
EVIDENCE = {"github_metadata", "github_discovery", "official_docs", "candidate_url"}
FLAGS = {"catalog_only", "not_independent", "commercial", "license_review", "legacy",
         "specialist", "owned_hardware_only"}
LICENSE_STATES = {"spdx", "unverified", "noassertion", "unknown"}
ID = re.compile(r"[a-z0-9+][a-z0-9+-]*")
DATE = re.compile(r"\d{4}-\d{2}-\d{2}")
# A catalog row carries no rank, score or registration: unknown keys are refused, so a field that
# would make an entry look measured or registered cannot slip in unreviewed.
ENTRY_KEYS = {"id", "name", "category", "role", "evidence", "flags", "status", "note",
              "repo", "license", "language", "pushed", "archived"}
METADATA_KEYS = {"repo", "license", "language", "pushed", "archived"}

EVIDENCE_COUNT_LABEL = {
    "github_metadata": "GitHub metadata reads",
    "github_discovery": "GitHub discovery results",
    "official_docs": "official documentation checks",
    "candidate_url": "candidate URLs",
}
EVIDENCE_LABEL = {
    "github_metadata": "GitHub metadata read",
    "github_discovery": "GitHub discovery result; metadata pending",
    "official_docs": "Official documentation checked",
    "candidate_url": "Candidate URL; verification pending",
}
FLAG_LABEL = {
    "catalog_only": "catalog only",
    "not_independent": "not independent",
    "commercial": "commercial",
    "license_review": "license review",
    "legacy": "legacy",
    "specialist": "specialist",
    "owned_hardware_only": "owned hardware only",
}
LICENSE_LABEL = {"unverified": "license unverified", "noassertion": "NOASSERTION (not a license)",
                 "unknown": "license unknown"}


def load(path=JSON_PATH):
    return json.loads(pathlib.Path(path).read_text(encoding="utf-8"))


def validate(data):
    """Raise ValueError on the first structural problem; return the evidence distribution."""
    if data.get("schema") != SCHEMA:
        raise ValueError("unknown catalog schema")
    track_ids = {t["id"] for t in data["tracks"]}
    if len(track_ids) != len(data["tracks"]):
        raise ValueError("duplicate track id")
    categories = {}
    for c in data["categories"]:
        if c["id"] in categories:
            raise ValueError(f"duplicate category {c['id']}")
        if not set(c["tracks"]) <= track_ids:
            raise ValueError(f"category {c['id']} names an unknown track")
        categories[c["id"]] = c
    seen = set()
    per_category = collections.Counter()
    evidence = collections.Counter()
    for e in data["entries"]:
        name = e.get("name")
        extra = set(e) - ENTRY_KEYS
        if extra:
            raise ValueError(f"{name}: unknown field(s) {sorted(extra)}")
        missing = {"id", "name", "category", "role", "evidence", "flags", "status"} - set(e)
        if missing:
            raise ValueError(f"{name}: missing field(s) {sorted(missing)}")
        if not ID.fullmatch(e["id"]):
            raise ValueError(f"{name}: invalid id {e['id']!r}")
        if e["id"] in seen:
            raise ValueError(f"duplicate id {e['id']}")
        seen.add(e["id"])
        if e["category"] not in categories:
            raise ValueError(f"{name}: unknown category {e['category']!r}")
        if e["status"] not in STATUSES:
            raise ValueError(f"{name}: status {e['status']!r} is not an allowed status")
        if e["evidence"] not in EVIDENCE:
            raise ValueError(f"{name}: unknown evidence level {e['evidence']!r}")
        if len(e["flags"]) != len(set(e["flags"])) or not set(e["flags"]) <= FLAGS:
            raise ValueError(f"{name}: invalid flags {e['flags']!r}")
        if e["evidence"] == "github_metadata":
            if not {"license", "language", "pushed", "archived"} <= set(e):
                raise ValueError(f"{name}: metadata evidence without license/language/pushed/archived")
            lic = e["license"]
            if lic["state"] not in LICENSE_STATES or (lic["state"] == "spdx") != bool(lic["spdx"]):
                raise ValueError(f"{name}: invalid license record {lic!r}")
            if not DATE.fullmatch(e["pushed"]) or not e["language"]:
                raise ValueError(f"{name}: invalid pushed date or language")
            if e["archived"] is not False:
                raise ValueError(f"{name}: an archived repository needs an explicit decision")
            if e.get("repo") is not None and not re.fullmatch(r"[\w.-]+/[\w.-]+", e["repo"]):
                raise ValueError(f"{name}: invalid repository {e['repo']!r}")
        elif METADATA_KEYS & set(e):
            # Never carry a license, language or date for an entry whose metadata was not read.
            raise ValueError(f"{name}: {sorted(METADATA_KEYS & set(e))} without metadata evidence")
        per_category[e["category"]] += 1
        evidence[e["evidence"]] += 1
    for cid, c in categories.items():
        if per_category[cid] != c["count"]:
            raise ValueError(f"category {cid}: declares {c['count']}, holds {per_category[cid]}")
    return evidence


def _cell(text):
    return str(text).replace("|", "\\|")


def _evidence_cell(e):
    if e["evidence"] != "github_metadata":
        return EVIDENCE_LABEL[e["evidence"]]
    lic = e["license"]
    parts = [lic["spdx"] if lic["state"] == "spdx" else LICENSE_LABEL[lic["state"]],
             e["language"], f"push {e['pushed']}", "not archived"]
    if e.get("repo"):
        parts.insert(0, f"`{e['repo']}`")
    return "metadata: " + "; ".join(parts)


def render(data):
    evidence = validate(data)
    out = []
    w = out.append
    w("<!-- Generated by `python3 ci/tool_catalog.py render` from docs/re-tool-catalog.json. "
      "Edit the JSON, not this file; `ci/test_tool_catalog.py` fails when they differ. -->")
    w("")
    w("# Global RE tool catalog")
    w("")
    w(f"Status: **discovery inventory, nothing measured.** As of {data['as_of']}. {data['source']}")
    w("")
    w(f"{len(data['entries'])} candidate entries in {len(data['categories'])} categories. "
      "Evidence as recorded in the source: "
      + ", ".join(f"{evidence[k]} {EVIDENCE_COUNT_LABEL[k]}" for k in
                  ("github_metadata", "github_discovery", "official_docs", "candidate_url"))
      + ". GitHub language is repository-reported (build glue can dominate), the push date is not the "
        "latest commit or a release, and NOASSERTION is not a license. Runtime compatibility and "
        "headless feasibility are unknown for every entry.")
    w("")
    w("## Policy")
    w("")
    for p in data["policy"]:
        w(f"- {p}")
    w("")
    w("Flags are read from the source's role text; an absent flag means the source did not say. "
      "`not_independent` marks components, wrappers, frontends and shared engines.")
    w("")
    w("## Debugger track")
    w("")
    w("The debugging and record/replay entries are candidates for the evaluation family below. Two "
      f"open RFCs define what a debugger track could measure (state as of {data['related_rfcs_as_of']}):")
    w("")
    for r in data["related_rfcs"]:
        w(f"- [#{r['pr']}]({r['url']}) `{r['path']}`: {r['title']}. {r['summary']}")
    w("")
    w("Until the owner decides them, no debugger, emulator or instrumentation tool is integrated and "
      "no corpus binary is executed. Cataloguing a tool does not make it a candidate for #237's first wave.")
    w("")
    w("## Evaluation families (proposal, not implemented)")
    w("")
    w("| Track | Comparison unit | Proposed measurement scope |")
    w("|---|---|---|")
    for t in data["tracks"]:
        w(f"| {_cell(t['title'])} | {_cell(t['unit'])} | {_cell(t['scope'])} |")
    w("")
    w("No exploit generation, third-party target testing, evasion, live malware execution, offensive "
      "automation or unauthorized process interaction is part of any track. Future dynamic work uses "
      "controlled, benign, owned or explicitly licensed fixtures, with environment and corpus governance "
      "kept apart from tool integration, and explicit unsupported, not applicable, failed and unmeasured "
      "states. Commercial tools need licensing and publication review.")
    w("")
    titles = {t["id"]: t["title"] for t in data["tracks"]}
    for c in data["categories"]:
        w(f"## {c['title']} ({c['count']})")
        w("")
        if c["tracks"]:
            w("Candidate track(s): " + ", ".join(titles[t] for t in c["tracks"]) + ".")
            w("")
        w("| Tool | Role | Evidence | Flags |")
        w("|---|---|---|---|")
        for e in data["entries"]:
            if e["category"] != c["id"]:
                continue
            role = _cell(e["role"]) + (f" _{_cell(e['note'])}_" if e.get("note") else "")
            flags = ", ".join(FLAG_LABEL[f] for f in e["flags"])
            w(f"| {_cell(e['name'])} | {role} | {_cell(_evidence_cell(e))} | {flags} |")
        w("")
    w(f"## Decompiler registry corrections ({data['registry_corrections_as_of']} review)")
    w("")
    w("Carried over from the owner's review of the separate Native Decompiler Master Registry. "
      "Not re-verified here (the repositories named are outside this repository's access); "
      "`ci/tools.json` is unchanged.")
    w("")
    w("| Name | Status | Note |")
    w("|---|---|---|")
    for r in data["registry_corrections"]:
        name = _cell(r["name"]) + (f" (`{r['repo']}`)" if r["repo"] else "")
        w(f"| {name} | {_cell(r['status'])} | {_cell(r['note'])} |")
    w("")
    x = data["registry_cross_references"]
    w(f"{x['note']} Names: " + ", ".join(x["names"]) + ".")
    w("")
    w("## Roadmap")
    w("")
    w("Planning checklist; nothing is done by this document.")
    w("")
    for p in data["roadmap"]:
        w(f"### Phase {p['id']}: {p['title']}")
        w("")
        for item in p["items"]:
            w(f"- [ ] {item}")
        w("")
    w("### Publication gates")
    w("")
    for g in data["publication_gates"]:
        w(f"- {g}")
    w("")
    w("Commercial references: " + " · ".join(f"[{r['name']}]({r['url']})"
                                              for r in data["commercial_references"]) + ".")
    w("")
    w("## Discovery procedure")
    w("")
    for s in data["discovery_procedure"]:
        w(f"- [ ] {s}")
    w("")
    return "\n".join(out)


def main(argv):
    if len(argv) != 2 or argv[1] not in ("render", "check"):
        print(__doc__)
        return 2
    text = render(load())
    if argv[1] == "render":
        MD_PATH.write_text(text, encoding="utf-8")
        return 0
    if MD_PATH.read_text(encoding="utf-8") != text:
        print(f"{MD_PATH.name} is out of date; run: python3 ci/tool_catalog.py render")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
