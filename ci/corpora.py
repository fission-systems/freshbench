#!/usr/bin/env python3
"""The corpus dimension: which frozen corpora exist, what each one pins, and
which evaluate runs publish a ranking of each.

A corpus is a directory `corpus/<id>/` holding its pinned manifest
(`manifest.jsonl.gz`) and its metadata (`corpus.json`). Nothing in CI names a
corpus in code: the gate, the sweep plan and the pages build read everything
from these two files, so a new corpus is added by committing them (and its
README), never by editing a script. M1 is the corpus `m1`.

`corpus.json`:
- `id`: the directory's name, never a top-level name of the site (`reserved_ids`);
  `label`: what pages and issues call it;
- `language`: the language of every row (`c`, `cpp`, `go`, `rust`);
- `dataset`, `subtree`, `revision`: where its files are on Hugging Face;
- `qualify_run`: the run that qualified the corpus, recorded in every provenance;
  for a C corpus without `inputs`, the qualify-arch run whose
  `qual-<project>-<arch>` artifacts evaluate jobs decompile;
- `inputs`: `"dataset"` when evaluate jobs take their inputs from the pinned
  dataset, checked against the manifest (ci/language_inputs.py), and not from the
  qualify run's artifacts. A corpus of another language than C always does;
- `manifest_sha256`: sha256 of the uncompressed manifest, as its README pins
  it; the committed manifest must have it;
- `arches`, `compilers`, `configs`: the builds (every truth file is one of
  them, and each of them has truth files); `projects`, `truth_files`,
  `targets`: the population's size, checked against the truth;
- `recompile`: whether the corpus publishes a recompile column (owner decision
  M2-D20: a non-C corpus publishes none at first);
- `site_path`: where its ranking is on the site: "" (the root) or `<id>/`;
- `sample_section`: the site's sample section (sample.yml) is of this corpus;
- `split`: the projects a sweep gives one job per build;
- `dedup`: its `duplicates-<arch>.json` files, one per arch;
- `execution`: `"sandboxed"` only for the dynamic corpus `d1` (`docs/rfc-dynamic-analysis.md`),
  which alone may run programs, and only inside the dynamic sandbox. Absent in every
  static corpus, which executes no corpus binary. `available()` lists static corpora
  only, so no static gate, sweep or page ever picks `d1` up; `sandboxed()` lists it.

`corpus/retired.json` lists the retired corpora, `{"<id>": {"since": "YYYY-MM-DD",
"decision": "..."}}`. A corpus's `corpus.json` is never edited after it is written, so its
retirement is recorded beside it, not in it. A retired corpus stays a corpus: its files,
manifest and truth stay pinned for provenance, `load` and `available` still see it and the
gate still checks old records against it. It publishes nothing: the run list may hold no
run of it (`load_run_list`), pages.yml neither builds nor carries its ranking
(`ci/corpus_pages.py`), sweep-collect.yml never dispatches pages.yml for it, no sample section of it is published (`ci/sample_publish.py`), and
the scheduled draw of its rotating sample stops (`.github/workflows/rotating-sample.yml`).
M1 is retired since 2026-12-21 (owner decision).

`ci/leaderboard_runs.json` holds one list of evaluate run IDs per corpus,
`{"<id>": [run, ...]}`: each list is one table, so a table can never mix
corpora. A bare list is the format before corpora and means `{"m1": list}`.

    corpora.py field ID KEY       print one metadata field (JSON for a list)
    corpora.py runs FILE          print the run list as {"<id>": [runs]}, checked
    corpora.py check-run ID RUN   refuse a qualify-arch run that is not the corpus's
    corpora.py inputs ID          print where its jobs' inputs are: `qualify_run` or `dataset`
    corpora.py list               print the ids of every corpus
    corpora.py retired ID         print `true` if the corpus is retired, else `false`
    corpora.py reserved           print the ids no corpus may have, and why
"""
import gzip
import hashlib
import json
import re
import sys
from pathlib import Path

try:
    from ci import site_i18n
except ImportError:  # run as a script: ci/ is the script's directory
    import site_i18n

ROOT = Path(__file__).resolve().parent.parent
CORPORA = ROOT / "corpus"
ID = re.compile(r"^[a-z0-9][a-z0-9-]*$")
LANGUAGES = ("c", "cpp", "go", "rust")
ARCH_NAMES = ("x86_64", "i686", "aarch64", "armv7")
# What legacy records (written before the corpus dimension: run lists,
# provenance, sweep manifests) were about: the only corpus there was.
LEGACY = "m1"

FIELDS = {
    "id": str, "label": str, "language": str, "dataset": str, "subtree": str,
    "revision": str, "qualify_run": str, "manifest_sha256": str,
    "arches": list, "compilers": list, "configs": list,
    "projects": int, "truth_files": int, "targets": int,
    "recompile": bool, "site_path": str, "split": list, "dedup": list,
}
OPTIONAL = {"sample_section": bool, "execution": str, "inputs": str}
# the one corpus allowed to declare it, and the one value it may have
DYNAMIC_ID = "d1"
SANDBOXED = "sandboxed"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def manifest_sha256(path):
    """sha256 of the uncompressed manifest (what a corpus README pins)."""
    h = hashlib.sha256()
    with gzip.open(path, "rb") as source:
        for chunk in iter(lambda: source.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def reserved_ids():
    """{name: why} of the ids no corpus may have: every top-level entry the site
    has of its own (ci/site_i18n.py `site_root_names`: the language mirrors, the
    dedup view, the sample section, the landing and speed files). A corpus other
    than M1 publishes at `/<id>/`, so one with such an id would write into it."""
    return site_i18n.site_root_names()


def directory(corpus_id, corpora=CORPORA):
    require(isinstance(corpus_id, str), f"not a corpus id: {corpus_id!r}")
    reserved = reserved_ids()
    require(corpus_id not in reserved,
            f"corpus id {corpus_id!r} is refused: /{corpus_id} is the site's {reserved.get(corpus_id)}, "
            "and a corpus publishes at /<id>/")
    require(ID.match(corpus_id) is not None, f"not a corpus id: {corpus_id!r}")
    return Path(corpora) / corpus_id


def load(corpus_id, corpora=CORPORA, check_manifest=True):
    """The metadata of one corpus, checked: every field present and typed, the
    id its directory's name, the site path its own, and (`check_manifest`) the
    committed manifest the one the metadata pins."""
    d = directory(corpus_id, corpora)
    path = d / "corpus.json"
    require(path.is_file(), f"no corpus {corpus_id}: {path} does not exist")
    meta = json.loads(path.read_text())
    require(isinstance(meta, dict), f"{path}: not an object")
    for field, kind in FIELDS.items():
        require(field in meta, f"{path}: no {field}")
        # a bool is an int in Python: counts must not be booleans
        require(isinstance(meta[field], kind) and not (kind is int and isinstance(meta[field], bool)),
                f"{path}: {field} is not a {kind.__name__}")
    for field, kind in OPTIONAL.items():
        require(field not in meta or isinstance(meta[field], kind), f"{path}: {field} is not a {kind.__name__}")
    unknown = sorted(set(meta) - set(FIELDS) - set(OPTIONAL))
    require(not unknown, f"{path}: unknown fields {unknown}")
    require(meta["id"] == corpus_id, f"{path}: id {meta['id']!r} is not its directory's name")
    if "execution" in meta:
        require(meta["execution"] == SANDBOXED,
                f"{path}: execution is {meta['execution']!r}; the only value is {SANDBOXED!r}")
        require(corpus_id == DYNAMIC_ID,
                f"{path}: only the dynamic corpus {DYNAMIC_ID!r} may declare execution {SANDBOXED!r}; "
                "every other corpus executes no binary")
    else:
        require(corpus_id != DYNAMIC_ID,
                f"{path}: the dynamic corpus {DYNAMIC_ID!r} must declare execution {SANDBOXED!r}")
    require(meta["language"] in LANGUAGES, f"{path}: unknown language {meta['language']!r}")
    require(meta.get("inputs", "dataset") == "dataset",
            f"{path}: inputs is {meta.get('inputs')!r}; the only value is 'dataset'")
    require(meta["site_path"] in ("", f"{corpus_id}/"),
            f"{path}: site_path is the site's root or {corpus_id}/, not {meta['site_path']!r}")
    require(re.fullmatch(r"[0-9a-f]{64}", meta["manifest_sha256"]) is not None,
            f"{path}: manifest_sha256 is not a sha256")
    require(meta["qualify_run"].isdigit(), f"{path}: qualify_run is not a run id")
    for field in ("arches", "compilers", "configs", "split", "dedup"):
        require(all(isinstance(v, str) and v for v in meta[field]), f"{path}: {field} holds a non-string")
        require(len(set(meta[field])) == len(meta[field]), f"{path}: {field} names one value twice")
    require(meta["arches"] and meta["compilers"] and meta["configs"], f"{path}: no builds")
    require(set(meta["arches"]) <= set(ARCH_NAMES), f"{path}: unknown arch in {meta['arches']}")
    require(min(meta["projects"], meta["truth_files"], meta["targets"]) > 0, f"{path}: an empty population")
    for name in meta["dedup"]:
        require((d / name).is_file() and "/" not in name, f"{path}: dedup file {name} is not in {d}")
    if check_manifest:
        manifest = d / "manifest.jsonl.gz"
        require(manifest.is_file(), f"no manifest for corpus {corpus_id}: {manifest}")
        require(manifest_sha256(manifest) == meta["manifest_sha256"],
                f"{manifest} is not the manifest {path} pins")
    return meta


def inputs(meta):
    """Where the inputs of a corpus's evaluate jobs are: the pinned `dataset`, or
    the artifacts of its `qualify_run`."""
    return "dataset" if meta["language"] != "c" or meta.get("inputs") == "dataset" else "qualify_run"


def _declares_sandboxed(path):
    try:
        meta = json.loads(path.read_text())
    except (OSError, ValueError):
        return False  # a broken file is loaded, and refused, by `load`
    return isinstance(meta, dict) and meta.get("execution") == SANDBOXED


def available(corpora=CORPORA):
    """Ids of every static corpus: a directory with a `corpus.json` (the pilots have
    none) that does not declare `"execution": "sandboxed"`. A dynamic corpus is never
    in this list, so the static gate, sweep plan, pages and run lists cannot pick it up."""
    return sorted(p.parent.name for p in Path(corpora).glob("*/corpus.json") if not _declares_sandboxed(p))


def sandboxed(corpora=CORPORA):
    """Ids of the corpora that declare `"execution": "sandboxed"`."""
    return sorted(p.parent.name for p in Path(corpora).glob("*/corpus.json") if _declares_sandboxed(p))


RETIRED = "retired.json"
DATE = re.compile(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$")


def retired(corpora=CORPORA):
    """{id: {"since", "decision"}} of the retired corpora (`<corpora>/retired.json`,
    absent: none), checked: each a static corpus here, with the date and the decision
    that retired it. A retired corpus publishes nothing (see the module doc)."""
    path = Path(corpora) / RETIRED
    if not path.exists():
        return {}
    doc = json.loads(path.read_text(), object_pairs_hook=_no_duplicate_ids(path))
    require(isinstance(doc, dict), f"{path}: not an object of corpus ids")
    known = set(available(corpora))
    for corpus_id, record in doc.items():
        require(corpus_id in known, f"{path}: {corpus_id!r} is not a static corpus here (known: {sorted(known)})")
        require(isinstance(record, dict) and set(record) == {"since", "decision"},
                f"{path}: {corpus_id} needs exactly `since` and `decision`")
        require(isinstance(record["since"], str) and DATE.match(record["since"]) is not None,
                f"{path}: {corpus_id}'s since is not a YYYY-MM-DD date")
        require(isinstance(record["decision"], str) and record["decision"].strip(),
                f"{path}: {corpus_id} names no decision")
    return doc


def _no_duplicate_ids(path):
    def hook(pairs):
        keys = [k for k, _ in pairs]
        dup = sorted({k for k in keys if keys.count(k) > 1})
        require(not dup, f"{path} names {dup} twice")
        return dict(pairs)
    return hook


# what two corpora never share: one build is one corpus, one manifest is one
# corpus, one page is one corpus, one dataset subtree is one corpus
DISTINCT = ("qualify_run", "manifest_sha256", "site_path", "subtree")


def check_distinct(corpora=CORPORA):
    """Every committed corpus loads, and no two share a qualify-arch run, a
    manifest, a page or a dataset subtree: a job's provenance names its corpus
    by those, so two corpora sharing one could not be told apart."""
    seen = {}
    for corpus_id in available(corpora):
        meta = load(corpus_id, corpora, check_manifest=False)
        for field in DISTINCT:
            other = seen.setdefault((field, meta[field]), corpus_id)
            require(other == corpus_id, f"corpora {other} and {corpus_id} share the {field} {meta[field]!r}")


def parse_ids(ids, where, corpora=CORPORA):
    """A JSON list (text or list) of known corpus ids."""
    if isinstance(ids, str):
        ids = json.loads(ids)
    require(isinstance(ids, list) and all(isinstance(i, str) for i in ids), f"{where}: not a list of corpus ids")
    known = set(available(corpora))
    unknown = sorted(set(ids) - known)
    require(not unknown, f"{where}: unknown corpora {unknown}")
    return ids


def _no_duplicate_keys(pairs):
    keys = [k for k, _ in pairs]
    dup = sorted({k for k in keys if keys.count(k) > 1})
    require(not dup, f"the run list names {dup} twice")
    return dict(pairs)


def parse_runs(runs, where):
    require(isinstance(runs, list), f"{where}: not a list of run IDs")
    out = []
    for r in runs:
        require(not isinstance(r, bool) and isinstance(r, (int, str)) and str(r).isdigit(),
                f"{where}: not a run ID: {r!r}")
        out.append(str(r))
    require(len(set(out)) == len(out), f"{where}: a run is listed twice")
    return out


def load_run_list(text, corpora=CORPORA):
    """`{corpus id: [run IDs as strings]}` from the run list's text: one list
    per corpus, each a known corpus, no run in two lists, and no run of a retired
    corpus (`retired`): it publishes no ranking. A bare list (the format before
    corpora) is M1's."""
    check_distinct(corpora)
    doc = json.loads(text, object_pairs_hook=_no_duplicate_keys)
    if isinstance(doc, list):
        doc = {LEGACY: doc}
    require(isinstance(doc, dict), "the run list is neither {corpus: [runs]} nor a list")
    known = set(available(corpora))
    out, owner = {}, {}
    for corpus_id, runs in sorted(doc.items()):
        require(corpus_id in known, f"the run list names an unknown corpus {corpus_id!r} (known: {sorted(known)})")
        out[corpus_id] = parse_runs(runs, f"run list of {corpus_id}")
        for r in out[corpus_id]:
            require(owner.setdefault(r, corpus_id) == corpus_id,
                    f"run {r} is listed for {owner[r]} and {corpus_id}: a run is of one corpus")
    gone = retired(corpora)
    for corpus_id, runs in out.items():
        require(not (runs and corpus_id in gone),
                f"the run list names runs of {corpus_id}, retired since {gone.get(corpus_id, {}).get('since')} "
                f"(corpus/{RETIRED}): a retired corpus publishes no ranking")
    return out


def site_paths(ids, corpora=CORPORA):
    """{site path: id} of the given corpora; two corpora never share a page."""
    out = {}
    for corpus_id in ids:
        path = load(corpus_id, corpora, check_manifest=False)["site_path"]
        require(out.setdefault(path, corpus_id) == corpus_id,
                f"corpora {out[path]} and {corpus_id} both publish at /{path}")
    return out


def main(argv):
    check_distinct()
    if len(argv) == 3 and argv[0] == "field":
        require(argv[2] in FIELDS or argv[2] in OPTIONAL, f"no field {argv[2]}")
        value = load(argv[1]).get(argv[2], False)
        print(value if isinstance(value, str) else json.dumps(value))
    elif len(argv) == 2 and argv[0] == "runs":
        runs = load_run_list(Path(argv[1]).read_text())
        site_paths(runs)
        print(json.dumps(runs, separators=(",", ":")))
    elif len(argv) == 3 and argv[0] == "check-run":
        corpus = load(argv[1])
        require(argv[2] == corpus["qualify_run"],
                f"qualify-arch run {argv[2]!r} is not corpus {argv[1]}'s {corpus['qualify_run']}")
        print(f"corpus {argv[1]}, qualify-arch run {argv[2]}")
    elif len(argv) == 2 and argv[0] == "retired":
        load(argv[1], check_manifest=False)
        print(json.dumps(argv[1] in retired()))
    elif len(argv) == 2 and argv[0] == "inputs":
        print(inputs(load(argv[1])))
    elif argv == ["list"]:
        print("\n".join(available()))
    elif argv == ["reserved"]:
        print("\n".join(f"{name}\t{why}" for name, why in sorted(reserved_ids().items())))
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except ValueError as e:
        print(f"error: {e}", file=sys.stderr)
        sys.exit(1)
