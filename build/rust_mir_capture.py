#!/usr/bin/env python3
"""Cargo rustc wrapper: replay project target invocations for RFC D2 MIR only.

The original invocation builds the binary unchanged. The replay sees the same
externs, cfg, target, generated inputs and environment; only its opt-level and
output options change. No target executable is run.
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import shlex
import sys

RELEASE = "1.100.1"
COMMIT = "20ddd01716a87c0fcf06ae4752d85a4abc15bcdf"


def sha(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def values(args, name):
    result = []
    for i, arg in enumerate(args):
        if arg == name:
            result.append(args[i + 1])
        elif arg.startswith(name + "="):
            result.append(arg[len(name) + 1:])
    return result


def pinned(version):
    lines = version.splitlines()
    return f"release: {RELEASE}" in lines and f"commit-hash: {COMMIT}" in lines


def replay(args, mir, dep):
    result = []
    i = 0
    while i < len(args):
        arg = args[i]
        if arg in ("--emit", "--out-dir"):
            i += 2
            continue
        if arg.startswith(("--emit=", "--out-dir=")):
            i += 1
            continue
        if arg == "-C" and args[i + 1].startswith(("opt-level=", "incremental=")):
            i += 2
            continue
        if arg.startswith(("-Copt-level=", "-Cincremental=")):
            i += 1
            continue
        result.append(arg)
        i += 1
    result.extend(["-C", "opt-level=0"])
    # Cargo omits false checks at optimized levels. Explicitly supply the
    # builder's pinned false defaults, because rustc O0 defaults differ.
    codegen = values(args, "-C") + [a[2:] for a in args if a.startswith("-C") and a != "-C"]
    for flag in ("debug-assertions", "overflow-checks"):
        if not any(c.startswith(flag + "=") for c in codegen):
            result.extend(["-C", flag + "=no"])
    result.append(f"--emit=mir={mir},dep-info={dep}")
    return result



def project_inputs(dep, root):
    """Exact project-owned files listed by rustc, never a directory scan."""
    first = dep.read_text().splitlines()[0]
    _, sep, inputs = first.partition(": ")
    if not sep:
        raise ValueError("unrecognized rustc dep-info")
    result = {}
    for name in shlex.split(inputs):
        path = Path(name).resolve()
        if path.is_relative_to(root) and not path.is_relative_to(root / "vendor"):
            result[str(path.relative_to(root))] = sha(path)
    return result

def capture(compiler, args, env):
    root = Path(env["FB_MIR_ROOT"]).resolve()
    manifest = Path(env.get("CARGO_MANIFEST_DIR", "/")).resolve()
    target = values(args, "--target")
    name = values(args, "--crate-name")
    if not (target == [env["FB_MIR_TARGET"]] and name and manifest.is_relative_to(root)
            and not manifest.is_relative_to(root / "vendor")
            and "proc-macro" not in values(args, "--crate-type")
            and values(args, "--emit")):
        return
    version = subprocess.check_output([compiler, "-Vv"], text=True)
    if not pinned(version):
        raise ValueError("unsupported rustc MIR compiler: " + version)
    inputs = [Path(a).resolve() for a in args if a.endswith(".rs") and Path(a).is_file()]
    if len(inputs) != 1 or not inputs[0].is_relative_to(root):
        raise ValueError("cannot identify project crate root")
    source = inputs[0]
    externs = []
    for item in values(args, "--extern"):
        alias, sep, file = item.partition("=")
        if not sep or not Path(file).is_file():
            raise ValueError("unresolved extern: " + item)
        externs.append({"name": alias, "path": file, "sha256": sha(file)})
    identity = {
        "package": env["CARGO_PKG_NAME"], "package_version": env["CARGO_PKG_VERSION"],
        "manifest": str(manifest.relative_to(root) / "Cargo.toml"),
        "crate": name[0], "crate_types": values(args, "--crate-type"),
        "binary_target": env.get("CARGO_BIN_NAME"),
        "source": str(source.relative_to(root)), "source_sha256": sha(source),
        "target": target[0], "cfg": values(args, "--cfg"), "rustc_args": args,
        "externs": externs, "rustc_version": version,
    }
    key = hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()
    directory = Path(env["FB_MIR_DIR"]) / key
    directory.mkdir()  # duplicate identities are an error, never overwrite
    mir, dep = directory / "body.mir", directory / "inputs.d"
    reference = replay(args, mir, dep)
    subprocess.run([compiler, *reference], check=True, close_fds=False, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    # A second, diagnostic-only replay emits compiler source spans. Never
    # set bootstrap on Cargo or the original production rustc invocation.
    spans = directory / "spans.mir"
    span_dep = directory / "spans.d"
    span_args = replay(args, spans, span_dep) + ["-Zmir-include-spans=yes"]
    subprocess.run([compiler, *span_args], env=dict(env, RUSTC_BOOTSTRAP="1"), check=True,
                   close_fds=False, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    inputs = project_inputs(dep, root)
    if inputs != project_inputs(span_dep, root) or str(source.relative_to(root)) not in inputs:
        raise ValueError("reference replay source inputs differ")
    identity.update(span_args=span_args, span_sha256=sha(spans), span_dep_sha256=sha(span_dep),
                    project_inputs=inputs, reference_args=reference, mir_sha256=sha(mir), dep_info_sha256=sha(dep),
                    cargo_lock_sha256=sha(root / "Cargo.lock"),
                    manifest_sha256=sha(manifest / "Cargo.toml"))
    # Preserve build-script-generated inputs, with their paths and digests.
    generated = []
    if env.get("OUT_DIR"):
        out = Path(env["OUT_DIR"])
        for entry in sorted(out.rglob("*")):
            if entry.is_file():
                rel = entry.relative_to(out)
                data = entry.read_bytes()
                dest = directory / "generated" / rel
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(data)
                generated.append({"path": str(rel), "sha256": hashlib.sha256(data).hexdigest()})
        identity["out_dir"] = str(out)
    identity["generated"] = generated
    (directory / "record.json").write_text(json.dumps(identity, sort_keys=True, indent=2) + "\n")


def main():
    compiler, *args = sys.argv[1:]
    result = subprocess.run([compiler, *args], close_fds=False)
    if result.returncode:
        return result.returncode
    try:
        capture(compiler, args, os.environ)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        print(f"FreshBench MIR capture failed: {exc}", file=sys.stderr)
        if isinstance(exc, subprocess.CalledProcessError) and exc.stderr:
            sys.stderr.buffer.write(exc.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
