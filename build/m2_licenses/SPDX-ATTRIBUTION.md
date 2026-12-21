# Attribution: SPDX License List data

`spdx-osi-v1.json` in this directory is derived from the
[SPDX License List](https://spdx.org/licenses/), data release
[v3.29.0](https://github.com/spdx/license-list-data/tree/v3.29.0)
(commit `31ba1a50e5397e00a304dbadc76531740e89ee48`, archive sha256 in `ci/pins.env`), by the
SPDX Legal Team and contributors.

The SPDX License List is licensed under the
[Creative Commons Attribution 3.0 licence (CC-BY-3.0)](https://creativecommons.org/licenses/by/3.0/)
(see `accessingLicenses.md` in the SPDX repository).

**Changes made:** `build/m2_spdx_import.py` keeps only the following, and drops every other field
and every other licence:

* the OSI-approved licences (`isOsiApproved: true`), with each licence's name, its matching
  template and its standard-header template;
* the licence exceptions, with each exception's name and template;
* the equivalent-words list of the SPDX matching guidelines;
* the release's tag, commit and sha256.

The texts and templates of the individual licences remain under their own terms. This attribution
does not imply that the SPDX project endorses FreshBench.
