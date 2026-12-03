"""Text and helpers shared by lang_assemble.py and the pilot README addenda (no side effects)."""
import json

GATES = {
    "cpp": {"need": 50, "cap": None, "stopped": "index 13", "by_rule": "after the second qualified project "
            "(318 distinct project-owned functions at gcc-O0 against a target of about 170 per build)"},
    "go": {"need": 40, "cap": 600, "stopped": "index 23", "by_rule": "once the qualified projects summed to at least 500 "
           "distinct functions at gc-Nl (they reached 769)"},
    "rust": {"need": 30, "cap": 400, "stopped": "index 87", "by_rule": "after the second qualified project "
             "(407 distinct functions at rustc-O0 against a target of about 330)"},
}
IN_FLIGHT = {"cpp": "index 14 (`qicosmos/iguana`)", "go": "index 24 (`google/googet`)", "rust": "index 88 (`Cadiac/sanuli`)"}


def licenses_from_qualification(path):
    """repo -> SPDX id, from the verdict lines of a pilot's qualification.jsonl (no side file)."""
    out = {}
    for line in open(path):
        d = json.loads(line)
        if d.get("license"):
            out[d["repo"]] = d["license"]
    return out


def addendum(lang):
    g = GATES[lang]
    cap = f"at most {g['cap']}" if g["cap"] else "no maximum"
    capwhy = {
        "cpp": "The C++ run was made before any maximum existed.",
        "go": "The maximum was added during this run: the third candidate (`mitaku/andon`) had 1,963 functions, "
              "twice the pilot, so a cap was introduced and the run restarted from candidate 0. No earlier verdict was kept.",
        "rust": "The maximum was in place from the first candidate.",
    }[lang]
    L = ["## Selection, and what it is not", "",
         f"These pilots were **stopped by hand** and are **not a milestone rule**. A milestone needs a rule fixed in "
         f"advance (stop condition, minimum and maximum, candidate window); none of these was.", "",
         f"* Candidates are taken strictly in the hash order of `selection/candidates.json.gz`.",
         f"* Gates: a clone; a source file defining `main`; no copyleft or non-permissive dependency licence; an offline O0 "
         f"build; at least {g['need']} distinct project-owned source functions at O0 (in every O0 build); {cap}; a 50 MB repository size cap.",
         f"* {capwhy}",
         f"* Stop: the loop was killed by hand at {g['stopped']}, {g['by_rule']}. The loop's own `want` count was not the stop.",
         f"* Verdicts: every verdict that was produced is in `selection/qualification.jsonl`, including candidates "
         f"tried after the stop point (they are not in the corpus). The candidate in flight when the loop was killed, "
         f"{IN_FLIGHT[lang]}, has **no recorded verdict**. Candidates beyond it were never tried."]
    if lang == "cpp":
        L.append("* Qualification counts for C++ were taken with an earlier analyzer that counted lambdas; the table above uses the final one.")
        L.append("* The licence scan of C++ trees accepted unclassifiable licence texts when this corpus was qualified; the pinned "
                 "projects pass the stricter, fail-closed scan added afterwards.")
    if lang == "rust":
        L.append("* 35 candidates are `fails_fetch`; the verdict kept only the exit status. 31 of them have no committed `Cargo.lock` "
                 "(checked later on GitHub), which is a project problem (D13). The other 4 (`neiii/bridle`, `GrayJack/janetrs`, "
                 "`krtab/agnos`, `codersauce/red`) do have one and the cause was **not recorded**: they may be tooling failures. "
                 "Later runs keep a stderr tail in the verdict.")
    L += ["", "## Scope of the build image", "",
          "M1 is protected by its pinned image digest. `build/Dockerfile.lang` overwrites `/usr/local/bin/fbcc`, and `fbcxx-*` are "
          "links to it; if the M1 image were ever rebuilt from this repository's `build/fbcc.py`, an M1 project built with "
          "`CXX=fbcxx-*` would pick up the C++ flags added for these pilots (`-std=gnu++17`, `-ffunction-sections`, "
          "`-Wl,--emit-relocs`). The C path is unchanged. The sha256 of the scripts baked into the image are in `build/image-scripts.sha256`.", ""]
    return L
