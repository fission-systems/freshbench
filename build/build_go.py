#!/usr/bin/env python3
"""Build every `package main` of one Go project at one configuration, inside the image.

usage: build_go <src_dir> <config> <out_dir>
config: Nl       -gcflags=all=-N -l   (optimizations and inlining off; the runtime ignores -N)
        default  gc's defaults

Fixed (docs/rfc-multilang-corpus.md 6.2, D13): CGO_ENABLED=0, GOOS=linux, GOARCH=amd64 (GOAMD64
v1), -trimpath, -buildmode=exe, -mod=vendor, GOTOOLCHAIN=local, GOFLAGS cleared, GOPROXY=off, so a
build can only use the vendored tree (go.sum + vendor/modules.txt) and runs without a network.
No -ldflags: the binary keeps its symbol table and DWARF (the "unstripped" grading input). No
-s -w, no -buildid. `go generate` is not run (the vendored tree is taken as committed).
Nothing built is ever run.
"""
import json, os, shutil, struct, subprocess, sys, time

src, cfg, out = sys.argv[1:4]
GC = {"Nl": ["-gcflags=all=-N -l"], "default": []}[cfg]
work = f"/tmp/fbwork/go-{cfg}"
shutil.rmtree(work, ignore_errors=True)
shutil.copytree(src, work, symlinks=True)
os.makedirs(out, exist_ok=True)
bindir = os.path.join(out, "bin"); os.makedirs(bindir, exist_ok=True)
env = dict(os.environ, CGO_ENABLED="0", GOOS="linux", GOARCH="amd64", GOFLAGS="", GOPROXY="off",
           GOTOOLCHAIN="local", GOWORK="off", GOCACHE="/tmp/fbwork/gocache", LC_ALL="C",
           GOMAXPROCS="4")
steps, ok = [], True


def run(cmd, timeout=1800):
    global ok
    t = time.time()
    try:
        p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, text=True, timeout=timeout)
        rc, o, e = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        rc, o, e = -999, "", "timeout"
    steps.append({"cmd": " ".join(cmd), "rc": rc, "secs": round(time.time() - t, 1),
                  "tail": o[-3000:] + "\n--stderr--\n" + e[-6000:]})
    if rc != 0:
        ok = False
    return rc, o


MOD = "-mod=vendor" if os.path.exists(os.path.join(work, "vendor", "modules.txt")) else "-mod=readonly"
rc, listing = run(["go", "list", MOD, "-f",
                   '{{if eq .Name "main"}}{{.ImportPath}}\t{{.Dir}}{{end}}', "./..."])
mains = [l.split("\t") for l in listing.splitlines() if "\t" in l] if rc == 0 else []
bins = []
for imp, d in mains:
    name = imp.replace("/", "__")
    dest = os.path.join(bindir, name)
    rc, _ = run(["go", "build", MOD, "-trimpath", "-buildmode=exe", *GC, "-o", dest, imp])
    if rc == 0 and os.path.exists(dest):
        bins.append({"rel": os.path.relpath(d, work), "file": name, "import_path": imp,
                     "size": os.path.getsize(dest)})
ver = subprocess.run(["go", "version"], capture_output=True, text=True).stdout.strip()
json.dump({"language": "go", "compiler": "gc", "config": cfg,
           "flags": " ".join(GC) or "(defaults)", "go_version": ver,
           "env": {k: env[k] for k in ("CGO_ENABLED", "GOOS", "GOARCH", "GOFLAGS", "GOPROXY",
                                       "GOTOOLCHAIN")},
           "fixed_args": f"{MOD} -trimpath -buildmode=exe",
           "arch": "x86_64", "success": ok and bool(bins), "main_packages": [m[0] for m in mains],
           "steps": steps, "binaries": bins, "work_dir": work},
          open(os.path.join(out, "build.json"), "w"), indent=1)
print(json.dumps({"config": f"gc-{cfg}", "ok": ok, "bins": len(bins)}))
