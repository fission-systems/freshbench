#!/usr/bin/env python3
"""Download a run's artifacts without the members a reader does not need.

    ci/fetch_artifacts.py --repo OWNER/REPO --run ID --out DIR \\
        --pattern 'eval-*' --pattern 'bound-*' --skip '*records.jsonl.gz'

Replaces `gh run download ID -p 'eval-*' -p 'bound-*' -D DIR`, with the same
layout (DIR/<artifact name>/<member>), for the publication gate. The gate and
the pages build read rows, provenance, timing and boundary files; the decompiled
text (`results/**/records.jsonl.gz`) is 83% of the bytes of an evaluate
artifact (measured on 180 artifacts of sweep 6c8f06a2f) and nothing there reads
it. Skipping it keeps a sweep's collection at about a sixth of its volume, and
the volume is what runs into "HTTP 503 Egress is over the account limit".

An artifact is a zip file: the files are listed in its central directory at the
end, and the storage behind the download URL answers range requests, so only
the central directory and the wanted members are fetched. Nothing is skipped
silently: the summary says how many bytes were fetched of how many. Adjacent
wanted members share bounded range requests and the tail is reused rather
than fetched again. Skipped members break a batch.

A sweep's manifest artifact (`sweep-<id>`) is accepted only from a run of
.github/workflows/sweep.yml, by workflow_dispatch, on main of this repository itself
(not a fork), as the artifact and the run both say, and at a commit that is on
the real main branch (a tag named `main` is not main); anything else, or metadata
that cannot be read, is refused (the gate trusts the manifest's list of runs).

Needs GH_TOKEN (or GITHUB_TOKEN). Exit status: 0 when every matching artifact
was fetched; 3 when the run has COMPLETED as failure, cancelled, timed_out or
skipped and has no matching artifact (a definitive answer: it uploaded nothing and
never will, so a caller that gates on the run refuses instead of retrying); 1
otherwise, including when none matches in a run that is not over or that
succeeded, and when the run's state could not be read (a fetch error: try again).
"""
import argparse
import fnmatch
import json
import os
import struct
import sys
import time
import urllib.error
import urllib.request
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import PurePosixPath

API = "https://api.github.com"
TRIES = 5
BACKOFF = (3, 10, 30, 60)
# A sweep can have more artifacts than the API allows downloads in an hour (M2 C: 5,000+), so an
# exhausted limit is waited out, apart from the TRIES: each wait is at most one window long.
RATE_WAITS = 4
RATE_WAIT_MAX = 3700
TAIL = 256 * 1024  # the central directory is read from the last 256 KiB at once
BATCH_BYTES = 4 * 1024 * 1024  # extra range buffer per artifact worker


class FetchError(RuntimeError):
    pass


# a run that ended in one of these uploaded what it was going to upload
DEAD_CONCLUSIONS = ("failure", "cancelled", "timed_out", "skipped")
EXIT_NO_ARTIFACTS = 3


class RunWithoutArtifacts(FetchError):
    """The run is over, did not succeed, and has none of the wanted artifacts."""

    def __init__(self, run, conclusion, patterns):
        super().__init__(f"run {run}: completed ({conclusion}) and has no artifact matching {patterns}")
        self.run, self.conclusion = run, conclusion


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


_opener = urllib.request.build_opener(_NoRedirect)


def _api_message(e):
    """The `message` of an API error's body, or "" when there is none to read."""
    try:
        return str(json.loads(e.read())["message"])
    except (AttributeError, KeyError, TypeError, ValueError, OSError):
        return ""


def rate_limit_wait(e, message, now):
    """Seconds GitHub asks us to wait before retrying after error `e`, or None when `e` is
    not a rate limit (docs: "Rate limits for the REST API")."""
    if getattr(e, "code", None) not in (403, 429):
        return None
    headers = e.headers
    after = headers.get("retry-after", "")
    if after.isdigit():
        return int(after)
    reset = headers.get("x-ratelimit-reset", "")
    if headers.get("x-ratelimit-remaining") == "0" and reset.isdigit():
        return max(1, int(reset) - int(now) + 5)
    if e.code == 429 or "rate limit" in message.lower():  # a secondary limit
        return 60
    return None


def _retry(what, call, sleep=time.sleep):
    err, n, waits = None, 0, 0
    while n < TRIES:
        try:
            return call()
        except (urllib.error.URLError, OSError, FetchError) as e:
            err = e
            code = getattr(e, "code", None)
            if code in (401, 404, 410):  # no retry will help
                break
            if code in (403, 429):
                message = _api_message(e)
                err = f"{e} ({message})" if message else e
                wait = rate_limit_wait(e, message, time.time())
                if wait is not None:
                    if waits >= RATE_WAITS or wait > RATE_WAIT_MAX:
                        break
                    waits += 1
                    print(f"fetch_artifacts: {what}: {err}; waiting {wait} s", file=sys.stderr, flush=True)
                    sleep(wait)
                    continue
        n += 1
        if n < TRIES:
            sleep(BACKOFF[min(n - 1, len(BACKOFF) - 1)])
    raise FetchError(f"{what}: {err}")


def api_json(url, token, sleep=time.sleep):
    def call():
        req = urllib.request.Request(url, headers={
            "Authorization": f"Bearer {token}", "Accept": "application/vnd.github+json"})
        with urllib.request.urlopen(req, timeout=60) as f:
            return json.loads(f.read())

    return _retry(url, call, sleep)


def list_artifacts(api, repo, run, token, sleep=time.sleep):
    """Every artifact of the run: [{id, name, size_in_bytes, expired}]."""
    out, page = [], 1
    while True:
        doc = api_json(f"{api}/repos/{repo}/actions/runs/{run}/artifacts?per_page=100&page={page}",
                       token, sleep)
        got = doc.get("artifacts", [])
        out += got
        if len(got) < 100 or len(out) >= doc.get("total_count", len(out)):
            return out
        page += 1


def signed_url(api, repo, artifact_id, token, sleep=time.sleep):
    """The storage URL the API redirects an artifact's zip to."""
    def call():
        req = urllib.request.Request(f"{api}/repos/{repo}/actions/artifacts/{artifact_id}/zip",
                                     headers={"Authorization": f"Bearer {token}"})
        try:
            _opener.open(req, timeout=60)
        except urllib.error.HTTPError as e:
            if e.code in (301, 302, 303, 307, 308) and e.headers.get("Location"):
                return e.headers["Location"]
            raise
        raise FetchError("the zip URL did not redirect to storage")

    return _retry(f"artifact {artifact_id}", call, sleep)


class Remote:
    """Byte ranges of one URL; counts what it fetched."""

    def __init__(self, url, sleep=time.sleep):
        self.url, self.sleep, self.fetched = url, sleep, 0
        self.size = self._size()
        self.tail_at, self.tail = self.size, b""

    def _size(self):
        def call():
            req = urllib.request.Request(self.url, headers={"Range": "bytes=0-0"})
            with urllib.request.urlopen(req, timeout=60) as f:
                rng = f.headers.get("Content-Range", "")
                if "/" not in rng:
                    raise FetchError("the storage does not answer range requests")
                return int(rng.rsplit("/", 1)[1])

        return _retry(self.url.split("?")[0], call, self.sleep)

    def read_tail(self):
        """Keep the already downloaded tail for later member reads."""
        self.tail_at = max(0, self.size - TAIL)
        self.tail = self._read(self.tail_at, self.size)
        return self.tail_at, self.tail

    def read(self, start, length):
        end = min(start + length, self.size)
        if end <= start:
            return b""
        if self.tail and end > self.tail_at and end - start <= BATCH_BYTES:
            # Read only the prefix that was not part of the tail request.
            # Avoid copying a large individual member into a second buffer.
            prefix = self._read(start, self.tail_at) if start < self.tail_at else b""
            return prefix + self.tail[max(0, start - self.tail_at):end - self.tail_at]
        return self._read(start, end)

    def _read(self, start, end):
        if end <= start:
            return b""

        def call():
            req = urllib.request.Request(self.url, headers={"Range": f"bytes={start}-{end - 1}"})
            with urllib.request.urlopen(req, timeout=120) as f:
                data = f.read()
            if len(data) != end - start:
                raise FetchError(f"short read {len(data)} of {end - start} at {start}")
            return data

        data = _retry(self.url.split("?")[0], call, self.sleep)
        self.fetched += len(data)
        return data


def central_directory(remote):
    """ZIP entries and the central directory's starting offset."""
    tail_at, tail = remote.read_tail()
    eocd = tail.rfind(b"PK\x05\x06")
    if eocd < 0:
        raise FetchError("not a zip file: no end-of-central-directory record")
    _, _, _, _, entries, cd_size, cd_off, _ = struct.unpack("<IHHHHIIH", tail[eocd:eocd + 22])
    if entries == 0xFFFF or cd_off == 0xFFFFFFFF or cd_size == 0xFFFFFFFF:
        raise FetchError("zip64 artifacts are not supported")
    if cd_off >= tail_at:
        cd = tail[cd_off - tail_at: cd_off - tail_at + cd_size]
    else:
        cd = remote.read(cd_off, cd_size)
    out, p = [], 0
    for _ in range(entries):
        if cd[p:p + 4] != b"PK\x01\x02":
            raise FetchError("damaged central directory")
        (_, _, _, flags, method, _, _, crc, csize, size, n, m, k, _, _, _, off) = struct.unpack(
            "<IHHHHHHIIIHHHHHII", cd[p:p + 46])
        name = cd[p + 46:p + 46 + n].decode("utf-8" if flags & 0x800 else "cp437")
        if 0xFFFFFFFF in (csize, size, off):
            raise FetchError("zip64 artifacts are not supported")
        out.append((name, off, csize, size, method, crc))
        p += 46 + n + m + k
    return out, cd_off


def read_member(remote, entry):
    """The bytes of one member, checked against its recorded size and CRC."""
    name, off, csize, size, method, crc = entry
    # the local header repeats the name and may carry its own extra field
    chunk = remote.read(off, 30 + len(name.encode()) + 512 + csize)
    if len(chunk) < 30 or chunk[:4] != b"PK\x03\x04":
        raise FetchError(f"{name}: no local header at {off}")
    n, m = struct.unpack("<HH", chunk[26:30])
    start = 30 + n + m
    if start + csize > len(chunk):
        chunk += remote.read(off + len(chunk), start + csize - len(chunk))
    return decode_member(entry, chunk)


def decode_member(entry, chunk):
    """Same size/CRC verification for individual and coalesced reads."""
    name, off, csize, size, method, crc = entry
    if len(chunk) < 30 or chunk[:4] != b"PK\x03\x04":
        raise FetchError(f"{name}: no local header at {off}")
    n, m = struct.unpack("<HH", chunk[26:30])
    start = 30 + n + m
    if start + csize > len(chunk):
        raise FetchError(f"{name}: damaged (member extends beyond its range)")
    data = chunk[start:start + csize]
    if method == 8:
        try:
            data = zlib.decompress(data, -15)
        except zlib.error as e:
            raise FetchError(f"{name}: damaged ({e})") from e
    elif method != 0:
        raise FetchError(f"{name}: compression method {method} is not supported")
    if len(data) != size or zlib.crc32(data) & 0xFFFFFFFF != crc:
        raise FetchError(f"{name}: damaged (size or CRC differs from the central directory)")
    return data


def safe_member(name):
    p = PurePosixPath(name)
    if p.is_absolute() or ".." in p.parts or "\\" in name:
        raise FetchError(f"unsafe path in an artifact: {name!r}")
    return p


def member_ranges(entries, cd_off, skip):
    """Plan bounded contiguous runs of wanted local records in directory order.

    A skipped member or directory ends a batch, even if it is tiny.
    Large records and unusual directory orders use the existing individual
    reader. Offsets are never reordered (duplicate-name extraction semantics).
    """
    offsets = [entry[1] for entry in entries] + [cd_off]
    ordered = all(a < b for a, b in zip(offsets, offsets[1:]))
    pending = []
    for i, entry in enumerate(entries):
        name = entry[0]
        wanted = not name.endswith("/") and not any(
            fnmatch.fnmatchcase(name, pat) for pat in skip)
        if not wanted:
            if pending:
                yield pending
                pending = []
            if name.endswith("/"):
                yield [(entry, None)]
            continue
        # Local records include the header, payload and optional descriptor.
        # The next local header (or central directory) bounds each record.
        end = offsets[i + 1]
        # Do not fetch a padded gap just because the next offset is nearby.
        # Normal local headers/descriptors fit the original reader's allowance.
        record_size = end - entry[1]
        allowance = 30 + len(name.encode()) + 512 + entry[2]
        if not ordered or record_size > min(BATCH_BYTES, allowance):
            if pending:
                yield pending
                pending = []
            yield [(entry, None)]
            continue
        if pending and end - pending[0][0][1] > BATCH_BYTES:
            yield pending
            pending = []
        pending.append((entry, end))
    if pending:
        yield pending


def read_members(remote, entries, cd_off, skip):
    """Yield wanted members in the same order; never buffer a whole artifact."""
    for batch in member_ranges(entries, cd_off, skip):
        if batch[0][1] is None:
            entry = batch[0][0]
            yield entry[0], None if entry[0].endswith("/") else read_member(remote, entry)
            continue
        start = batch[0][0][1]
        chunk = remote.read(start, batch[-1][1] - start)
        for entry, end in batch:
            yield entry[0], decode_member(entry, chunk[entry[1] - start:end - start])


def fetch_one(api, repo, art, out, skip, token, sleep=time.sleep):
    """Extract one artifact under out/<name>; returns (members, bytes fetched, zip size)."""
    root = os.path.join(out, art["name"])
    remote = Remote(signed_url(api, repo, art["id"], token, sleep), sleep)
    members = 0
    entries, cd_off = central_directory(remote)
    # Check every path, including skipped members, before fetching payloads.
    for entry in entries:
        safe_member(entry[0])
    for name, data in read_members(remote, entries, cd_off, skip):
        dest = os.path.join(root, *safe_member(name).parts)
        if data is None:
            os.makedirs(dest, exist_ok=True)
            continue
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        with open(dest, "wb") as f:
            f.write(data)
        members += 1
    os.makedirs(root, exist_ok=True)
    return members, remote.fetched, remote.size


# A sweep's manifest (`sweep-<id>`) says which runs belong to the sweep, and the
# publication gate trusts it (ci/leaderboard_gate.py `verify_sweep_runs`). Anyone
# who can push a branch can run a workflow that uploads an artifact of that name,
# so it is accepted only from the run of sweep.yml on main of this repository.
MANIFEST_PREFIX = "sweep-"
MANIFEST_WORKFLOW = ".github/workflows/sweep.yml"
MANIFEST_BRANCH = "main"
MANIFEST_EVENT = "workflow_dispatch"


def verify_manifest_run(api, repo, run, arts, token, sleep=time.sleep):
    """Fail closed unless `run` is a workflow_dispatch of sweep.yml, on main of
    `repo` itself (not a fork), and every manifest artifact says it came from that
    run. A branch NAME is not a ref: a pushed tag named `main` carrying a modified
    sweep.yml would pass a name check, so the run's commit must also be reachable
    from the real main branch (`branches/main`, then compare). Unreadable
    metadata, an API error, or a field that is missing, is a refusal."""
    doc = api_json(f"{api}/repos/{repo}/actions/runs/{run}", token, sleep)
    repo_of = lambda key: (doc.get(key) or {}).get("full_name")
    want = {
        "path": (doc.get("path"), MANIFEST_WORKFLOW),
        "head branch": (doc.get("head_branch"), MANIFEST_BRANCH),
        "event": (doc.get("event"), MANIFEST_EVENT),
        "repository": (repo_of("repository"), repo),
        "head repository": (repo_of("head_repository"), repo),
    }
    bad = [f"{k} is {got!r}, not {need!r}" for k, (got, need) in want.items() if got != need]
    sha = doc.get("head_sha")
    for a in arts:
        wr = a.get("workflow_run") or {}
        if str(wr.get("id")) != str(run) or wr.get("head_branch") != MANIFEST_BRANCH:
            bad.append(f"artifact {a['name']} does not say it came from run {run} on {MANIFEST_BRANCH}")
        if wr.get("repository_id") is None or wr.get("repository_id") != wr.get("head_repository_id"):
            bad.append(f"artifact {a['name']} came from another repository than the one it ran in")
        if sha is None or wr.get("head_sha") != sha:
            bad.append(f"artifact {a['name']} names another commit than the run")
    if not isinstance(sha, str) or not sha:
        bad.append("the run names no commit")
    if bad:
        raise FetchError(f"run {run} is not a sweep of {repo} (its manifest is refused): " + "; ".join(bad))
    main_sha = ((api_json(f"{api}/repos/{repo}/branches/{MANIFEST_BRANCH}", token, sleep) or {}).get("commit") or {}).get("sha")
    if not main_sha:
        raise FetchError(f"run {run}: the {MANIFEST_BRANCH} branch has no readable commit")
    # compare(base=main, head=sha): `behind` or `identical` is "sha is an ancestor of main"
    status = (api_json(f"{api}/repos/{repo}/compare/{main_sha}...{sha}", token, sleep) or {}).get("status")
    if status not in ("behind", "identical"):
        raise FetchError(f"run {run} is not a sweep of {repo}: its commit {sha[:12]} is not on {MANIFEST_BRANCH} "
                         f"(compare says {status!r}); a tag or branch named {MANIFEST_BRANCH} does not make it so")


def fetch_run(repo, run, out, patterns, skip, token, api=API, workers=8, sleep=time.sleep):
    arts = [a for a in list_artifacts(api, repo, run, token, sleep)
            if any(fnmatch.fnmatchcase(a["name"], pat) for pat in patterns)]
    if not arts:
        # the run's state decides between "never will" and "try again": an API error
        # reading it raises FetchError (retry), a run still going is not an answer
        doc = api_json(f"{api}/repos/{repo}/actions/runs/{run}", token, sleep)
        if doc.get("status") == "completed" and doc.get("conclusion") in DEAD_CONCLUSIONS:
            raise RunWithoutArtifacts(run, doc["conclusion"], patterns)
        raise FetchError(f"run {run}: no artifact matches {patterns} "
                         f"(status {doc.get('status')}, conclusion {doc.get('conclusion')})")
    manifests = [a for a in arts if a["name"].startswith(MANIFEST_PREFIX)]
    if manifests:
        verify_manifest_run(api, repo, run, manifests, token, sleep)
    expired = [a["name"] for a in arts if a.get("expired")]
    if expired:
        raise FetchError(f"run {run}: {len(expired)} artifact(s) expired, e.g. {expired[0]}")
    with ThreadPoolExecutor(workers) as ex:
        results = list(ex.map(lambda a: fetch_one(api, repo, a, out, skip, token, sleep), arts))
    return len(arts), sum(r[0] for r in results), sum(r[1] for r in results), sum(r[2] for r in results)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--repo", required=True)
    ap.add_argument("--run", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--pattern", action="append", required=True, help="artifact name glob (repeatable)")
    ap.add_argument("--skip", action="append", default=[], help="member path glob to leave out (repeatable)")
    args = ap.parse_args()
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    if not token:
        sys.exit("fetch_artifacts: set GH_TOKEN")
    try:
        n, members, got, total = fetch_run(args.repo, args.run, args.out, args.pattern, args.skip, token)
    except RunWithoutArtifacts as e:
        print(f"fetch_artifacts: {e}", file=sys.stderr)
        sys.exit(EXIT_NO_ARTIFACTS)
    except FetchError as e:
        sys.exit(f"fetch_artifacts: {e}")
    print(f"run {args.run}: {n} artifacts, {members} files, {got / 1e6:.1f} MB fetched of {total / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
