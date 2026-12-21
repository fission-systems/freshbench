#!/usr/bin/env python3
"""Write the licence data of the M2 OSI gate (`osi-v1`, build/m2_license_osi.py) from the pinned
SPDX License List.

  python3 build/m2_spdx_import.py <license-list-data archive (.tar.gz)> [<out.json>]

The archive is `SPDX_LICENSE_LIST_URL` of ci/pins.env; it is refused unless its sha256 is
`SPDX_LICENSE_LIST_SHA256`. The output (default build/m2_licenses/spdx-osi-v1.json) holds, from the
archive alone and nothing else:

* every licence of `json/licenses.json` with `isOsiApproved: true` (deprecated ids included, so an
  `SPDX-License-Identifier: GPL-2.0+` line can be read), with its name, its matching template
  (`standardLicenseTemplate`) and its standard header template, if any;
* every licence exception of `json/exceptions.json`, with its name and template;
* the SPDX matching guidelines' equivalent words (`website/equivalentwords.txt`);
* the archive's tag, commit and sha256.

The file is generated: never edit it by hand. Its attribution (the SPDX License List is CC-BY-3.0)
is `build/m2_licenses/SPDX-ATTRIBUTION.md`, which must name the pinned tag. A new SPDX tag is a new pin and a new gate version,
since verdicts made under one list are final under it.
"""
import hashlib
import io
import json
import os
import re
import sys
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
OUT = os.path.join(HERE, "m2_licenses", "spdx-osi-v1.json")


def pins(path=os.path.join(ROOT, "ci", "pins.env")):
    with open(path) as fh:
        return dict(re.findall(r"^([A-Z0-9_]+)=(.*)$", fh.read(), re.M))


def build(archive_bytes, pin):
    """The output object from the archive's bytes, which must have the pinned sha256."""
    got = hashlib.sha256(archive_bytes).hexdigest()
    if got != pin["SPDX_LICENSE_LIST_SHA256"]:
        raise SystemExit(f"archive sha256 {got} is not SPDX_LICENSE_LIST_SHA256 "
                         f"{pin['SPDX_LICENSE_LIST_SHA256']}")
    files = {}
    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as t:
        for m in t.getmembers():
            if not m.isfile():
                continue
            parts = m.name.split("/", 1)
            if len(parts) == 2 and (parts[1].startswith("json/") or parts[1] == "website/equivalentwords.txt"):
                files[parts[1]] = t.extractfile(m).read().decode("utf-8")
    index = json.loads(files["json/licenses.json"])
    version = index["licenseListVersion"]
    if f"v{version}" != pin["SPDX_LICENSE_LIST_TAG"] and not pin["SPDX_LICENSE_LIST_TAG"].startswith(f"v{version}"):
        raise SystemExit(f"archive holds list {version}, pin says {pin['SPDX_LICENSE_LIST_TAG']}")
    licenses = {}
    for lic in index["licenses"]:
        if not lic.get("isOsiApproved"):
            continue
        d = json.loads(files[f"json/details/{lic['licenseId']}.json"])
        licenses[lic["licenseId"]] = {
            "name": d["name"],
            "deprecated": bool(d.get("isDeprecatedLicenseId")),
            "template": d["standardLicenseTemplate"],
            "header": d.get("standardLicenseHeaderTemplate") or None,
        }
    exceptions = {}
    for exc in json.loads(files["json/exceptions.json"])["exceptions"]:
        d = json.loads(files[f"json/exceptions/{exc['licenseExceptionId']}.json"])
        exceptions[exc["licenseExceptionId"]] = {
            "name": d["name"],
            "deprecated": bool(d.get("isDeprecatedLicenseId")),
            "template": d["licenseExceptionTemplate"],
        }
    equivalent = [[w.strip() for w in line.split(",")] for line in
                  files["website/equivalentwords.txt"].splitlines() if line.strip()]
    return {
        "source": {
            "repository": pin["SPDX_LICENSE_LIST_REPO"],
            "tag": pin["SPDX_LICENSE_LIST_TAG"],
            "commit": pin["SPDX_LICENSE_LIST_COMMIT"],
            "archive_sha256": got,
            "license_list_version": version,
            "generator": "build/m2_spdx_import.py",
        },
        "licenses": licenses,
        "exceptions": exceptions,
        "equivalent_words": equivalent,
    }


def dump(obj):
    return json.dumps(obj, indent=1, sort_keys=True, ensure_ascii=False) + "\n"


def main(argv):
    if len(argv) not in (2, 3):
        raise SystemExit(__doc__)
    with open(argv[1], "rb") as fh:
        obj = build(fh.read(), pins())
    out = argv[2] if len(argv) > 2 else OUT
    with open(out, "w", encoding="utf-8") as fh:
        fh.write(dump(obj))
    print(f"{out}: {len(obj['licenses'])} OSI licences, {len(obj['exceptions'])} exceptions, "
          f"SPDX {obj['source']['license_list_version']}")


if __name__ == "__main__":
    main(sys.argv)
