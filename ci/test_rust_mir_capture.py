"""Offline tests for the pinned compiler MIR capture path."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
WRAPPER = ROOT / "build/rust_mir_capture.py"
spec = importlib.util.spec_from_file_location("capture", WRAPPER)
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)


class MirCaptureTests(unittest.TestCase):
    def test_pin_and_flags(self):
        self.assertTrue(capture.pinned(f"release: {capture.RELEASE}\ncommit-hash: {capture.COMMIT}\n"))
        self.assertFalse(capture.pinned(f"release: {capture.RELEASE}\ncommit-hash: other\n"))
        args = ["--crate-name", "x", "--emit=link", "--target", "x86_64-unknown-linux-gnu",
                "-C", "opt-level=s", "--cfg", 'feature="x"', "-Cpanic=unwind",
                "--extern", "dep=some.rlib", "--out-dir", "out"]
        actual = capture.replay(args, "data.mir", "data.d")
        self.assertEqual(actual, ["--crate-name", "x", "--target", "x86_64-unknown-linux-gnu",
                                 "--cfg", 'feature="x"', "-Cpanic=unwind", "--extern", "dep=some.rlib",
                                 "-C", "opt-level=0", "-C", "debug-assertions=no",
                                 "-C", "overflow-checks=no", "--emit=mir=data.mir,dep-info=data.d"])

    def test_real_compiler_capture(self):
        # The normal scorer toolchain may differ from the corpus toolchain.
        # Explicitly select the latter via PATH to exercise this integration test.
        rustc, cargo = shutil.which("rustc"), shutil.which("cargo")
        if not rustc or not cargo or not capture.pinned(subprocess.check_output([rustc, "-Vv"], text=True)):
            self.skipTest("pinned raw-pilot compiler not on PATH")
        fixture = ROOT / "crates/freshbench/tests/fixtures/rust"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            project = root / "src"
            project.mkdir()
            (project / "src").mkdir()
            (project / "dep/src").mkdir(parents=True)
            (project / "Cargo.toml").write_text(
                '[package]\nname="pilot"\nversion="0.1.0"\nedition="2021"\n'
                '[features]\ndefault=["selected"]\nselected=[]\n'
                '[dependencies]\ndep={path="dep"}\n')
            (project / "dep/Cargo.toml").write_text(
                '[package]\nname="dep"\nversion="0.1.0"\nedition="2021"\n')
            (project / "dep/src/lib.rs").write_text("pub fn value() -> u32 { 7 }")
            (project / "build.rs").write_text(
                'fn main() { std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap())'
                '.join("generated.rs"), "const GENERATOR: u32 = 1;").unwrap(); }')
            (project / "src/main.rs").write_text(
                'include!(concat!(env!("OUT_DIR"), "/generated.rs"));\n'
                '#[cfg(feature="selected")] fn main() { let _ = dep::value() + GENERATOR; }')
            env = dict(os.environ, RUSTC_WRAPPER=str(WRAPPER), FB_MIR_ROOT=str(project),
                       FB_MIR_TARGET="x86_64-unknown-linux-gnu", FB_MIR_DIR=str(root / "mir"),
                       CARGO_TARGET_DIR=str(root / "target"), CARGO_NET_OFFLINE="true",
                       CARGO_PROFILE_RELEASE_OPT_LEVEL="2", CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS="false",
                       CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS="false", CARGO_PROFILE_RELEASE_PANIC="unwind")
            env.pop("RUSTC_WORKSPACE_WRAPPER", None)
            (root / "mir").mkdir()
            subprocess.run([cargo, "generate-lockfile", "--offline"], cwd=project, env=env, check=True)
            cmd = [cargo, "build", "--release", "--bins", "--workspace", "--locked", "--offline",
                   "--target", env["FB_MIR_TARGET"]]
            subprocess.run(cmd, cwd=project, env=env, check=True)
            records = sorted((root / "mir").glob("*/record.json"))
            self.assertEqual(len(records), 2)  # app + project dependency; not build script
            app = next(p for p in records if json.loads(p.read_text())["crate"] == "pilot")
            record = json.loads(app.read_text())
            self.assertIn('feature="selected"', record["cfg"])
            self.assertIn("opt-level=2", record["rustc_args"])
            self.assertIn("opt-level=0", record["reference_args"])
            self.assertEqual(record["externs"][0]["name"], "dep")
            self.assertEqual(record["binary_target"], "pilot")
            self.assertEqual(record["mir_sha256"], capture.sha(app.parent / "body.mir"))
            self.assertEqual(record["dep_info_sha256"], capture.sha(app.parent / "inputs.d"))
            self.assertEqual(record["span_sha256"], capture.sha(app.parent / "spans.mir"))
            self.assertEqual(record["span_dep_sha256"], capture.sha(app.parent / "spans.d"))
            self.assertEqual(record["project_inputs"]["src/main.rs"], capture.sha(project / "src/main.rs"))
            self.assertIn("-Zmir-include-spans=yes", record["span_args"])
            self.assertNotIn("-Zmir-include-spans=yes", record["rustc_args"])
            self.assertEqual(record["cargo_lock_sha256"], capture.sha(project / "Cargo.lock"))
            generated = app.parent / "generated/generated.rs"
            self.assertEqual(record["generated"][0]["sha256"], capture.sha(generated))
            binary = root / "target/x86_64-unknown-linux-gnu/release/pilot"
            self.assertTrue(binary.is_file())
            expected_binary = capture.sha(binary)
            expected_records = {str(p.relative_to(root / "mir")): capture.sha(p)
                                for p in (root / "mir").rglob("*") if p.is_file()}
            shutil.rmtree(root / "target")
            shutil.rmtree(root / "mir")
            (root / "mir").mkdir()
            subprocess.run(cmd, cwd=project, env=env, check=True)
            self.assertEqual(expected_records, {str(p.relative_to(root / "mir")): capture.sha(p)
                             for p in (root / "mir").rglob("*") if p.is_file()})
            shutil.rmtree(root / "target")
            no_wrapper = dict(env)
            no_wrapper.pop("RUSTC_WRAPPER")
            subprocess.run(cmd, cwd=project, env=no_wrapper, check=True)
            self.assertEqual(expected_binary, capture.sha(binary))
            # Reproduce the checked-in compiler fixture byte for byte.
            out = root / "fixture.mir"
            subprocess.run([rustc, "--crate-name", "mir_inputs", "--crate-type", "lib", "--edition", "2021",
                            "-C", "opt-level=0", "-C", "panic=unwind", "-C", "overflow-checks=no",
                            "-C", "debug-assertions=no", f"--emit=mir={out}", "mir_inputs.rs"],
                           cwd=fixture, check=True)
            self.assertEqual(out.read_bytes(), (fixture / "mir_inputs.mir").read_bytes())
            for checks in ("no", "yes"):
                subprocess.run([rustc, "--crate-name", "cfg_inputs", "--crate-type", "lib", "--edition", "2021",
                                "-C", "opt-level=0", "-C", "panic=unwind", "-C", f"overflow-checks={checks}",
                                "-C", f"debug-assertions={checks}", f"--emit=mir={out}", "cfg_inputs.rs"],
                               cwd=fixture, check=True)
                self.assertEqual(out.read_bytes(), (fixture / f"cfg_{checks}.mir").read_bytes())
            subprocess.run([rustc, "--crate-name", "forms_inputs", "--crate-type", "lib", "--edition", "2021",
                            "-C", "opt-level=0", "-C", "panic=unwind", "-C", "overflow-checks=no",
                            "-C", "debug-assertions=no", f"--emit=mir={out}", "forms_inputs.rs"],
                           cwd=fixture, check=True)
            self.assertEqual(out.read_bytes(), (fixture / "forms_inputs.mir").read_bytes())


if __name__ == "__main__":
    unittest.main()
