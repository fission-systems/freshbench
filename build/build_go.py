#!/usr/bin/env python3
"""Build every `package main` of one Go project at one configuration, inside the image.

usage: build_go <src_dir> <config> <out_dir>
config: Nl       -gcflags=all=-N -l   (optimizations and inlining off; the runtime ignores -N)
        default  gc's defaults
FB_GO_ARCH may select arm64 (GOARM64 v8.0) instead of the default amd64 (GOAMD64 v1); gc
cross-compiles itself, as CGO_ENABLED=0 needs no C toolchain. Without it the build and its record
are exactly the pilot's. FB_GO_WORK_ROOT moves the work tree and the build cache out of
/tmp/fbwork (a test on a host whose /tmp is a link). FB_STEP_TIMEOUT is the seconds after which
one `go` command is cut (rc -999; recorded as step_timeout_s); without it, 1800.

Fixed (docs/rfc-multilang-corpus.md 6.2, D13): CGO_ENABLED=0, GOOS=linux, GOARCH=amd64 (GOAMD64
v1) or arm64 (GOARM64 v8.0), -trimpath, -buildmode=exe, -mod=vendor, GOTOOLCHAIN=local, GOFLAGS
cleared, GOPROXY=off, so a build can only use the vendored tree (go.sum + vendor/modules.txt) and
runs without a network.
No -ldflags: the binary keeps its symbol table and DWARF (the "unstripped" grading input). No
-s -w, no -buildid. `go generate` is not run (the vendored tree is taken as committed).
Nothing built is ever run.
"""
import hashlib, json, os, shutil, subprocess, sys, time, traceback


def crashed(kind, value, trace):
    """A defect of this builder is not the project's failed build: its own exit status says so
    (m2_qualify.BUILDER_CRASH, docs/rfc-m2-corpus.md M2-D31)."""
    traceback.print_exception(kind, value, trace)
    sys.stderr.flush()
    os._exit(70)


sys.excepthook = crashed


src, cfg, out = sys.argv[1:4]
STEP_TIMEOUT = int(os.environ.get("FB_STEP_TIMEOUT", "1800"))
if STEP_TIMEOUT < 1:
    sys.exit("FB_STEP_TIMEOUT must be a positive number of seconds")
GC = {"Nl": ["-gcflags=all=-N -l"], "default": []}[cfg]
work_root = os.environ.get("FB_GO_WORK_ROOT", "/tmp/fbwork")
work = f"{work_root}/go-{cfg}"
shutil.rmtree(work, ignore_errors=True)
shutil.copytree(src, work, symlinks=True)
os.makedirs(out, exist_ok=True)
bindir = os.path.join(out, "bin"); os.makedirs(bindir, exist_ok=True)
GOARCH = os.environ.get("FB_GO_ARCH", "amd64")
ARCH, LEVEL = {"amd64": ("x86_64", ("GOAMD64", "v1")), "arm64": ("aarch64", ("GOARM64", "v8.0"))}[GOARCH]
env = dict(os.environ, CGO_ENABLED="0", GOOS="linux", GOARCH=GOARCH, GOFLAGS="", GOPROXY="off",
           GOTOOLCHAIN="local", GOWORK="off", GOCACHE=f"{work_root}/gocache", LC_ALL="C",
           GOMAXPROCS="4", GOEXPERIMENT="", GOSUMDB="off", GOPRIVATE="", GONOPROXY="none",
           GONOSUMDB="", GOENV="off")
env.pop("GOAMD64", None)
env.pop("GOARM64", None)
env[LEVEL[0]] = LEVEL[1]
steps, ok = [], True


def run(cmd):
    global ok
    t = time.time()
    try:
        p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, encoding="utf-8", errors="replace",
                           timeout=STEP_TIMEOUT)
        rc, o, e = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        rc, o, e = -999, "", "timeout"
    steps.append({"cmd": " ".join(cmd), "rc": rc, "secs": round(time.time() - t, 1),
                  "tail": o[-3000:] + "\n--stderr--\n" + e[-6000:]})
    if rc != 0:
        ok = False
    return rc, o


MOD = "-mod=vendor"
rc, listing = run(["go", "list", MOD, "-f",
                   '{{if eq .Name "main"}}{{.ImportPath}}\t{{.Dir}}{{end}}', "./..."])
mains = [l.split("\t") for l in listing.splitlines() if "\t" in l] if rc == 0 else []
# go list uses the exact build configuration and asks the compiler-facing
# CompiledGoFiles field, not all .go files in a directory. Record this per
# executable (different main packages have different dependency closures).
def inputs(imp):
    rc, listing = run(["go", "list", MOD, "-trimpath", "-buildmode=exe", "-buildvcs=false", "-compiled", "-deps", "-json", *GC, imp])
    if rc != 0:
        return None
    decoder = json.JSONDecoder()
    packages = []
    while listing.strip():
        pkg, end = decoder.raw_decode(listing.lstrip())
        listing = listing.lstrip()[end:]
        module = pkg.get("Module") or {}
        owned = bool(module.get("Main")) and not pkg.get("Standard")
        files = []
        for name in pkg.get("CompiledGoFiles", []):
            path = os.path.realpath(os.path.join(pkg["Dir"], name))
            rel = os.path.relpath(path, work)
            if owned and (rel.startswith("../") or rel == ".."):
                raise ValueError("project compilation input outside source tree")
            with open(path, "rb") as f:
                sha = hashlib.file_digest(f, "sha256").hexdigest()
            files.append({"path": rel if owned else name, "sha256": sha})
        packages.append({"import_path": pkg["ImportPath"], "name": pkg["Name"],
                         "project_owned": owned, "module": module.get("Path"),
                         "version": module.get("Version"),
                         "replacement": {k: module["Replace"].get(k) for k in ("Path", "Version")}
                         if module.get("Replace") else None,
                         "files": sorted(files, key=lambda f: f["path"])})
    return sorted(packages, key=lambda p: p["import_path"])


bins = []
for imp, d in mains:
    name = imp.replace("/", "__")
    dest = os.path.join(bindir, name)
    compilation_inputs = inputs(imp)
    if compilation_inputs is None:
        continue
    rc, _ = run(["go", "build", MOD, "-trimpath", "-buildmode=exe", "-buildvcs=false", *GC, "-o", dest, imp])
    if rc == 0 and os.path.exists(dest):
        bins.append({"rel": os.path.relpath(d, work), "file": name, "import_path": imp,
                     "size": os.path.getsize(dest), "compilation_inputs": compilation_inputs})
ver = subprocess.run(["go", "version"], capture_output=True, text=True).stdout.strip()
json.dump({"language": "go", "compiler": "gc", "config": cfg,
           "flags": " ".join(GC) or "(defaults)", "go_version": ver,
           "env": {k: env[k] for k in ("CGO_ENABLED", "GOOS", "GOARCH", "GOFLAGS", "GOPROXY",
                                       "GOTOOLCHAIN", LEVEL[0], "GOEXPERIMENT", "GOSUMDB", "GOENV", "GOWORK", "GOPRIVATE", "GONOPROXY")},
           "fixed_args": f"{MOD} -trimpath -buildmode=exe -buildvcs=false",
           "build_tags": [], "input_schema": 1,
           "arch": ARCH, "success": ok and bool(bins), "main_packages": [m[0] for m in mains],
           "steps": steps, "binaries": bins, "work_dir": work,
           **({"step_timeout_s": STEP_TIMEOUT} if "FB_STEP_TIMEOUT" in os.environ else {})},
          open(os.path.join(out, "build.json"), "w"), indent=1)
print(json.dumps({"config": f"gc-{cfg}", "ok": ok, "bins": len(bins)}))
