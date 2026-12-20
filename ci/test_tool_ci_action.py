"""The reusable tool-CI action (.github/actions/tool-ci) and its dogfood workflow
(.github/workflows/tool-ci.yml): pinned, injection-free, the same for every tool.

What the action computes is tested in Rust (`sample_diff`, `tests/sample_diff_cli.rs`), and
that the gate refuses its artifact in ci/test_leaderboard_gate.py. This reads the YAML, and
runs the action's own step scripts (taken from action.yml, with their `env:` resolved the
way the runner resolves it) against a stub `freshbench` and a stub `gh`, so the pass/fail
wiring between the steps is tested, not only the diff.
"""

import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent
ACTION = ROOT / ".github" / "actions" / "tool-ci" / "action.yml"
DOGFOOD = ROOT / ".github" / "workflows" / "tool-ci.yml"
PINNED = re.compile(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")


def steps(doc):
    if "runs" in doc:
        return doc["runs"]["steps"]
    return [s for job in doc["jobs"].values() for s in job.get("steps", [])]


class ToolCiActionTest(unittest.TestCase):
    def setUp(self):
        self.action = yaml.safe_load(ACTION.read_text())
        self.dogfood = yaml.safe_load(DOGFOOD.read_text())

    def test_every_third_party_action_is_pinned_by_commit(self):
        for doc in (self.action, self.dogfood):
            for s in steps(doc):
                if "uses" in s and not s["uses"].startswith("./"):
                    self.assertRegex(s["uses"], PINNED)

    def test_no_expression_is_expanded_inside_a_script(self):
        # inputs reach the shell through env only (template injection)
        for doc in (self.action, self.dogfood):
            for s in steps(doc):
                self.assertNotIn("${{", s.get("run", ""), s.get("name", s.get("id")))
        for s in steps(self.action):
            if "run" in s:
                self.assertEqual(s["shell"], "bash")

    def test_the_action_never_branches_on_a_tool_name(self):
        names = json.loads((ROOT / "ci" / "tools.json").read_text())
        scripts = "\n".join(s.get("run", "") for s in steps(self.action))
        for name in names:
            with self.subTest(tool=name):
                # `--fission-cli` is the harness's own flag, not a test of the name
                self.assertIsNone(re.search(rf"(?<![\w-]){re.escape(name)}(?![\w-])", scripts))
        # the one use of the registry: the gate's LLM rule
        self.assertIn("(.[$t].llm // false) != true", scripts)

    def test_the_baseline_is_the_base_side_of_the_same_job(self):
        setup = next(s for s in steps(self.action) if s.get("id") == "setup")["run"]
        for check in ("no base run in this job", "another FreshBench", "other limits"):
            self.assertIn(check, setup)
        diff = next(s for s in steps(self.action) if s.get("id") == "diff")["run"]
        self.assertIn('"$FB_CI/base/rows/$TOOL.jsonl"', diff)
        self.assertIn("--registry", diff)

    def test_regressions_fail_after_the_report_is_out(self):
        names = [s.get("name") or s.get("uses", "") for s in steps(self.action)]
        last = steps(self.action)[-1]
        self.assertEqual(last["name"], "fail on regressions")
        self.assertLess(names.index("comment on the pull request"), names.index("fail on regressions"))
        upload = next(s for s in steps(self.action) if "upload-artifact" in s.get("uses", ""))
        self.assertIn("always()", upload["if"])

    def test_a_fork_gets_no_comment_and_a_summary(self):
        comment = next(s for s in steps(self.action) if s.get("name") == "comment on the pull request")
        self.assertIn('"$head_repo" != "$GITHUB_REPOSITORY"', comment["run"])
        self.assertIn("GITHUB_STEP_SUMMARY", comment["run"])

    def test_the_dogfood_runs_on_pull_requests_of_its_own_paths_only(self):
        on = self.dogfood[True] if True in self.dogfood else self.dogfood["on"]
        self.assertEqual(list(on), ["pull_request"])
        self.assertIn(".github/actions/tool-ci/**", on["pull_request"]["paths"])
        self.assertEqual(self.dogfood["permissions"], {})
        job = self.dogfood["jobs"]["fission"]
        self.assertEqual(job["permissions"], {"contents": "read", "pull-requests": "write"})
        sides = [s["with"]["side"] for s in job["steps"] if s.get("uses") == "./.github/actions/tool-ci"]
        self.assertEqual(sides, ["base", "head"])


STUB_FRESHBENCH = r"""#!/usr/bin/env bash
# stub freshbench: records its arguments and environment, exits as STUB_RC says
set -eu
printf '%s\n' "$@" > "$STUB_LOG/args-$2"
env > "$STUB_LOG/env-$2"
arg() { local want=$1; shift; while [ $# -gt 0 ]; do if [ "$1" = "$want" ]; then echo "$2"; return; fi; shift; done; }
case "$2" in
  run)
    w=$(arg --work "$@"); t=$(arg --tool "$@")
    mkdir -p "$w/rows"
    echo "{\"tool\": \"$t\", \"scorer\": \"stub\"}" > "$w/rows/$t.jsonl"
    echo '{"sample": true}' > "$w/SAMPLE.json";;
  diff)
    rc=${STUB_RC:-0}
    if [ "$rc" = 2 ]; then exit 2; fi
    o=$(arg --out "$@"); mkdir -p "$o"
    bp=$(arg --base-provenance "$@"); hp=$(arg --head-provenance "$@")
    ev=""; banner=""
    # the judgement of comparison_evidence, as far as the action's wiring needs it
    if [ -n "$bp" ]; then
      bs=$(jq -r '.tool_sha256 // ""' "$bp"); hs=$(jq -r '.tool_sha256 // ""' "$hp")
      if [ -z "$bs" ] || [ -z "$hs" ]; then rel=unrecorded
      elif [ "$bs" != "$hs" ]; then rel=distinct
      else rel=identical_source_changed; fi
      cmp=conclusive
      if [ "$rel" != distinct ]; then cmp=inconclusive; fi
      case " $* " in *" --allow-identical "*) if [ "$rel" = identical_source_changed ]; then cmp=accepted; fi;; esac
      case " $* " in *" --accept-inconclusive "*) if [ "$cmp" = inconclusive ]; then cmp=accepted; fi;; esac
      ev=", \"evidence\": {\"relation\": \"$rel\", \"comparison\": \"$cmp\", \"reason\": \"stub reason\"}"
      if [ "$cmp" = inconclusive ]; then banner='> INCONCLUSIVE stub\n\n'; if [ "$rc" = 0 ]; then rc=3; fi; fi
      if [ "$cmp" = accepted ]; then banner='> Accepted stub\n\n'; fi
    fi
    printf '<!-- freshbench-sample-diff:t -->\n%b### stub diff\n' "$banner" > "$o/diff.md"
    if [ "$rc" = 0 ]; then p=true; n=0; else p=false; n=3; fi
    if [ "$rc" = 3 ]; then n=0; fi
    # a gated metric over its limit: no row regressed, the gate did
    g=""
    gm=$(arg --gate-metrics "$@")
    if [ -n "$gm" ] && [ "$rc" = 1 ]; then n=0; g=", \"metric_gates\": [{\"metric\": \"$gm\", \"passed\": false}]"; fi
    echo "{\"passed\": $p, \"regressed\": $n, \"improved\": 0$g$ev}" > "$o/diff.json"
    exit "$rc";;
esac
"""

STUB_GH = r"""#!/usr/bin/env bash
# stub gh: records every call; the listing fails when STUB_GH_LIST_FAIL is set
printf '%s\n' "$*" >> "$STUB_LOG/gh"
case "$*" in *--paginate*) if [ -n "${STUB_GH_LIST_FAIL:-}" ]; then exit 1; fi;; esac
exit 0
"""

EXPR = re.compile(r"\$\{\{\s*([^}]+?)\s*\}\}")


class ActionStepsTest(unittest.TestCase):
    """The action's steps, run in order as the runner would (minus the cache, the build and the
    corpus fetch, which need the network), with stubs for freshbench and gh."""

    def setUp(self):
        self.action = yaml.safe_load(ACTION.read_text())
        self.steps = self.action["runs"]["steps"]
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        self.temp = self.tmp / "runner-temp"
        self.temp.mkdir()
        self.log = self.tmp / "log"
        self.log.mkdir()
        stubs = self.tmp / "stubs"
        stubs.mkdir()
        (stubs / "gh").write_text(STUB_GH)
        (stubs / "gh").chmod(0o755)
        self.path = f"{stubs}:{os.environ['PATH']}"
        self.outputs = {}
        self.summary = self.tmp / "summary.md"
        self.summary.write_text("")
        self.event = self.tmp / "event.json"
        self.pr_from("o/r")
        self.base_env = {"STUB_LOG": str(self.log), "GITHUB_EVENT_NAME": "pull_request"}
        # tool binaries of the two sides
        self.bin_a = self.tmp / "tool-a"
        self.bin_a.write_text("build a")
        self.bin_b = self.tmp / "tool-b"
        self.bin_b.write_text("build b")

    def pr_from(self, repo):
        self.event.write_text(json.dumps({"pull_request": {"number": 7, "head": {"repo": {"full_name": repo}}}}))

    def step(self, key):
        return next(s for s in self.steps if s.get("id") == key or s.get("name") == key)

    def resolve(self, value, inputs):
        def one(m):
            expr = m.group(1)
            if expr.startswith("inputs."):
                name = expr[len("inputs."):]
                if name in inputs:
                    return inputs[name]
                return str(self.action["inputs"][name].get("default", ""))
            if expr == "runner.temp":
                return str(self.temp)
            parts = expr.split(".")
            if parts[0] == "steps" and parts[2] == "outputs":
                return self.outputs.get(parts[1], {}).get(parts[3], "")
            if expr == "github.token":
                return "the-job-token"
            raise AssertionError(f"unresolved expression {expr}")
        return EXPR.sub(one, str(value))

    def run_step(self, key, inputs, extra_env=None):
        s = self.step(key)
        out = self.tmp / "output"
        out.write_text("")
        env = {
            "PATH": self.path, "HOME": str(self.tmp), "RUNNER_TEMP": str(self.temp), "RUNNER_OS": "Linux",
            "GITHUB_ACTION_PATH": str(ACTION.parent), "GITHUB_OUTPUT": str(out),
            "GITHUB_STEP_SUMMARY": str(self.summary), "GITHUB_EVENT_PATH": str(self.event),
            "GITHUB_REPOSITORY": "o/r", "GITHUB_ENV": str(self.tmp / "github-env"),
            "GITHUB_PATH": str(self.tmp / "github-path"), "GITHUB_TOKEN": "the-job-token",
            **self.base_env,
        }
        env.update({k: self.resolve(v, inputs) for k, v in s.get("env", {}).items()})
        env.update(extra_env or {})
        script = self.tmp / "step.sh"
        script.write_text(s["run"])
        r = subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", str(script)],
                           env=env, cwd=self.tmp, capture_output=True, text=True, timeout=300)
        if "id" in s:
            self.outputs[s["id"]] = dict(l.split("=", 1) for l in out.read_text().splitlines() if "=" in l)
        return r

    def ok(self, r):
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def side(self, side, tool_binary, **inputs):
        """setup and run of one side; the build is the stub, as the cache or the build step leaves it"""
        inputs = {"side": side, "tool": "t", "fission-cli": str(tool_binary), "version": side, **inputs}
        self.ok(self.run_step("setup", inputs))
        fb = self.temp / "freshbench-tool-ci" / "bin"
        if not (fb / "freshbench").exists():
            fb.mkdir(parents=True)
            (fb / "freshbench").write_text(STUB_FRESHBENCH)
            (fb / "freshbench").chmod(0o755)
            (fb / "source-key").write_text(self.outputs["setup"]["key"] + "\n")
        self.ok(self.run_step("run", inputs))
        return inputs

    def head(self, rc, head_binary=None, **inputs):
        """both sides, then the head's diff, comment and final steps; their results"""
        self.side("base", self.bin_a, **inputs)
        inputs = self.side("head", head_binary or self.bin_b, **inputs)
        extra = {"STUB_RC": str(rc)}
        diff = self.run_step("diff", inputs, extra)
        if diff.returncode != 0:
            return diff, None, None
        comment = self.run_step("comment on the pull request", inputs, extra)
        final = self.run_step("fail on regressions", inputs, extra)
        return diff, comment, final

    def test_passed_regressed_and_refused_reach_the_job_result(self):
        diff, comment, final = self.head(0)
        self.ok(diff)
        self.assertEqual(self.outputs["diff"]["rc"], "0")
        self.ok(comment)
        self.ok(final)

    def test_regressions_are_reported_then_fail_the_job(self):
        diff, comment, final = self.head(1)
        self.ok(diff)  # the report goes out first
        self.assertEqual((self.outputs["diff"]["rc"], self.outputs["diff"]["passed"]), ("1", "false"))
        self.assertIn("stub diff", self.summary.read_text())
        self.ok(comment)
        self.assertNotEqual(final.returncode, 0)
        self.assertIn("3 sample rows regressed", final.stdout)

    def test_a_refused_comparison_fails_at_once(self):
        diff, comment, _ = self.head(2)
        self.assertNotEqual(diff.returncode, 0)
        self.assertIn("refused", diff.stdout)
        self.assertIsNone(comment)

    def test_the_threshold_reaches_the_diff(self):
        self.head(0, **{"max-regressions": "3"})
        args = (self.log / "args-diff").read_text().split("\n")
        self.assertEqual(args[args.index("--max-regressions") + 1], "3")
        self.assertEqual(args[2:4], [str(self.temp / "freshbench-tool-ci/base/rows/t.jsonl"),
                                     str(self.temp / "freshbench-tool-ci/head/rows/t.jsonl")])

    def test_the_ged_tolerance_defaults_to_zero(self):
        self.head(0)
        args = (self.log / "args-diff").read_text().split("\n")
        self.assertEqual(args[args.index("--ged-tolerance") + 1], "0")

    def test_the_ged_tolerance_reaches_the_diff(self):
        self.head(0, **{"ged-tolerance": "2.5"})
        args = (self.log / "args-diff").read_text().split("\n")
        self.assertEqual(args[args.index("--ged-tolerance") + 1], "2.5")

    def test_no_metric_is_gated_unless_asked_for(self):
        self.head(0)
        args = (self.log / "args-diff").read_text().split("\n")
        self.assertNotIn("--gate-metrics", args)

    def test_the_gated_metrics_reach_the_diff_as_one_argument(self):
        self.head(0, **{"gate-metrics": "recovery.calls,types=2"})
        args = (self.log / "args-diff").read_text().split("\n")
        self.assertEqual(args[args.index("--gate-metrics") + 1], "recovery.calls,types=2")

    def test_a_gated_metric_over_its_limit_fails_the_job_and_says_which(self):
        diff, comment, final = self.head(1, **{"gate-metrics": "recovery.calls"})
        self.ok(diff)
        self.assertEqual(self.outputs["diff"]["gates-failed"], "recovery.calls")
        self.assertEqual(self.outputs["diff"]["regressed"], "0")
        self.ok(comment)
        self.assertNotEqual(final.returncode, 0)
        self.assertIn("metric gates failed: recovery.calls", final.stdout)
        self.assertNotIn("sample rows regressed", final.stdout)

    def test_a_malformed_gate_metrics_is_refused_before_anything_runs(self):
        # shell metacharacters, and values the shape allows but `sample diff` would refuse
        # only after the tool was built and run
        for bad, why in [("recovery.calls; rm -rf /", "gate-metrics"), ("ged=many", "gate-metrics"),
                         ("ged,,types", "gate-metrics"), ("ged,", "gate-metrics"), ("=2", "gate-metrics"),
                         ("types,types=1", "twice"), ("ged=1,ged", "twice")]:
            with self.subTest(bad=bad):
                inputs = {"side": "base", "tool": "t", "fission-cli": str(self.bin_a), "version": "base",
                          "gate-metrics": bad}
                setup = self.run_step("setup", inputs)
                self.assertNotEqual(setup.returncode, 0)
                self.assertIn(why, setup.stdout)

    def test_a_same_repository_pull_request_gets_a_comment(self):
        self.head(1)
        calls = (self.log / "gh").read_text()
        self.assertIn("repos/o/r/issues/7/comments -F body=@", calls)

    def test_a_fork_gets_no_comment_and_the_summary_says_why(self):
        self.pr_from("someone/fork")
        _, comment, final = self.head(1)
        self.ok(comment)
        self.assertFalse((self.log / "gh").exists(), "gh was called for a fork")
        self.assertIn("from a fork (someone/fork)", self.summary.read_text())
        self.assertNotEqual(final.returncode, 0)  # the exit code still carries the result

    def test_a_failed_comment_listing_warns_and_the_result_stands(self):
        self.base_env["STUB_GH_LIST_FAIL"] = "1"
        _, comment, final = self.head(1)
        self.ok(comment)
        self.assertIn("::warning::could not list", comment.stdout)
        self.assertNotEqual(final.returncode, 0)

    def test_triggers_that_give_a_fork_a_write_token_are_refused(self):
        for event in ("pull_request_target", "workflow_run"):
            with self.subTest(event=event):
                self.base_env["GITHUB_EVENT_NAME"] = event
                r = self.run_step("setup", {"side": "base", "tool": "t", "fission-cli": str(self.bin_a)})
                self.assertNotEqual(r.returncode, 0)
                self.assertIn(f"refusing {event}", r.stdout)

    def test_the_tool_gets_no_token_and_no_runner_files(self):
        self.side("base", self.bin_a)
        env = dict(l.split("=", 1) for l in (self.log / "env-run").read_text().splitlines() if "=" in l)
        for name in ("GITHUB_ENV", "GITHUB_PATH", "GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY", "GITHUB_TOKEN", "GH_TOKEN"):
            self.assertNotIn(name, env)
        prov = json.loads((self.temp / "freshbench-tool-ci/base/provenance.json").read_text())
        self.assertEqual(prov["sample"], True)
        self.assertEqual(len(prov["tool_sha256"]), 64)

    def test_one_binary_on_both_sides_is_inconclusive_and_fails_the_job(self):
        diff, comment, final = self.head(0, head_binary=self.bin_a)
        self.ok(diff)  # the report goes out first
        self.assertEqual(self.outputs["diff"]["rc"], "3")
        self.assertEqual((self.outputs["diff"]["identical"], self.outputs["diff"]["inconclusive"]), ("true", "true"))
        self.ok(comment)
        self.assertNotEqual(final.returncode, 0)
        self.assertIn("INCONCLUSIVE", final.stdout)
        self.assertNotIn("sample rows regressed", final.stdout)
        text = (self.temp / "freshbench-tool-ci/diff/comment.md").read_text()
        self.assertTrue(text.startswith("<!-- freshbench-sample-diff:t -->\n> INCONCLUSIVE"), text)
        self.assertIn("INCONCLUSIVE", self.summary.read_text())

    def test_the_diff_is_given_both_provenances(self):
        self.head(0)
        args = (self.log / "args-diff").read_text().split("\n")
        root = str(self.temp / "freshbench-tool-ci")
        self.assertEqual(args[args.index("--base-provenance") + 1], f"{root}/base/provenance.json")
        self.assertEqual(args[args.index("--head-provenance") + 1], f"{root}/head/provenance.json")
        self.assertNotIn("--allow-identical", args)
        self.assertNotIn("--accept-inconclusive", args)

    def test_allow_identical_accepts_it_and_says_so(self):
        diff, _, final = self.head(0, head_binary=self.bin_a, **{"allow-identical": "true"})
        self.ok(diff)
        self.ok(final)
        self.assertIn("::warning::this comparison is not evidence", diff.stdout)
        self.assertIn("--allow-identical", (self.log / "args-diff").read_text())
        self.assertIn("Accepted", (self.temp / "freshbench-tool-ci/diff/comment.md").read_text())

    def test_on_inconclusive_warn_accepts_any_inconclusive_comparison(self):
        diff, _, final = self.head(0, head_binary=self.bin_a, **{"on-inconclusive": "warn"})
        self.ok(diff)
        self.ok(final)
        self.assertIn("--accept-inconclusive", (self.log / "args-diff").read_text())
        self.assertEqual(self.outputs["diff"]["inconclusive"], "false")

    def test_on_inconclusive_must_be_fail_or_warn(self):
        r = self.run_step("setup", {"side": "base", "tool": "t", "fission-cli": str(self.bin_a), "on-inconclusive": "ignore"})
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("on-inconclusive must be fail or warn", r.stdout)

    def test_the_inputs_are_fingerprinted_and_a_change_is_recorded(self):
        res_a, res_b = self.tmp / "res-a", self.tmp / "res-b"
        for d, body in ((res_a, "one"), (res_b, "two")):
            (d / "sub").mkdir(parents=True)
            (d / "sub" / "x.sla").write_text(body)
        self.side("base", self.bin_a, **{"resource-root": str(res_a)})
        base = json.loads((self.temp / "freshbench-tool-ci/base/provenance.json").read_text())
        self.assertEqual(len(base["inputs_sha256"]), 64)
        shutil.rmtree(self.temp / "freshbench-tool-ci/head", ignore_errors=True)
        self.side("head", self.bin_a, **{"resource-root": str(res_b)})
        head = json.loads((self.temp / "freshbench-tool-ci/head/provenance.json").read_text())
        self.assertNotEqual(base["inputs_sha256"], head["inputs_sha256"])

    def test_the_same_content_under_another_path_has_the_same_fingerprint(self):
        res_a, res_b = self.tmp / "res-a", self.tmp / "res-b"
        for d in (res_a, res_b):
            (d / "sub").mkdir(parents=True)
            (d / "sub" / "x.sla").write_text("one")
        self.side("base", self.bin_a, **{"resource-root": str(res_a)})
        self.side("head", self.bin_b, **{"resource-root": str(res_b)})
        shas = [json.loads((self.temp / f"freshbench-tool-ci/{s}/provenance.json").read_text())["inputs_sha256"]
                for s in ("base", "head")]
        self.assertEqual(shas[0], shas[1])
        self.assertEqual(len(shas[0]), 64)

    def test_no_input_named_records_none(self):
        self.side("base", self.bin_a)
        prov = json.loads((self.temp / "freshbench-tool-ci/base/provenance.json").read_text())
        self.assertEqual(prov["inputs_sha256"], "")

    def test_a_fingerprint_path_that_is_missing_fails_the_run(self):
        self.side("base", self.bin_a)
        inputs = {"side": "head", "tool": "t", "fission-cli": str(self.bin_b), "fingerprint": "no/such/dir"}
        self.ok(self.run_step("setup", inputs))
        r = self.run_step("run", inputs)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("fingerprint path not found", r.stdout + r.stderr)

    def test_two_builds_carry_no_note(self):
        self.head(0)
        self.assertEqual(self.outputs["diff"]["identical"], "false")
        comment = (self.temp / "freshbench-tool-ci/diff/comment.md").read_text()
        self.assertEqual(comment, "<!-- freshbench-sample-diff:t -->\n### stub diff\n")

    def test_the_head_refuses_a_freshbench_swapped_after_the_base_ran(self):
        self.side("base", self.bin_a)
        fb = self.temp / "freshbench-tool-ci/bin/freshbench"
        fb.write_text(fb.read_text() + "# swapped\n")
        r = self.run_step("setup", {"side": "head", "tool": "t", "fission-cli": str(self.bin_b)})
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("not the binary the base side ran", r.stdout)

    def test_the_head_refuses_without_a_base_or_with_other_limits(self):
        r = self.run_step("setup", {"side": "head", "tool": "t", "fission-cli": str(self.bin_b)})
        self.assertIn("no base run in this job", r.stdout)
        self.side("base", self.bin_a)
        r = self.run_step("setup", {"side": "head", "tool": "t", "fission-cli": str(self.bin_b), "jobs": "3"})
        self.assertIn("other limits", r.stdout)


if __name__ == "__main__":
    unittest.main()
