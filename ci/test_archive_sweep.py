import json
from pathlib import Path
import tempfile
import unittest

from ci import archive_sweep as a


class ArchiveSweep(unittest.TestCase):
    def test_paginated_job_count(self):
        pages = [{"total_count": 2, "jobs": [{"id": 1}]},
                 {"total_count": 2, "jobs": [{"id": 2}]}]
        self.assertEqual(a.job_pages("".join(json.dumps(p) for p in pages))["total_count"], 2)
        with self.assertRaisesRegex(ValueError, "incomplete"):
            a.job_pages(json.dumps(pages[0]))
        pages[1]["jobs"][0]["id"] = 1
        with self.assertRaisesRegex(ValueError, "duplicate"):
            a.job_pages("".join(json.dumps(p) for p in pages))

    def test_archive_pins_registry_and_attempt(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = root / "sweep.json"
            sha = "a"*40
            manifest.write_text(json.dumps(dict(sha=sha, id="aaaaaaaaa-9", runs=[10, 11])))
            seen = []

            def fetch(url, *args):
                seen.append((url, args))
                if "contents/" in url:
                    self.assertTrue(url.endswith(sha))
                    return '{"kuna":{}}'
                if "/jobs?" in url:
                    self.assertIn("/attempts/1/", url)
                    self.assertEqual(args, ("--paginate",))
                    return '{"total_count":1,"jobs":[{"id":1}]}'
                return json.dumps(dict(id=int(url.rsplit("/", 1)[1]), head_sha=sha, run_attempt=1))

            out = root / "archive"
            self.assertEqual(a.archive("owner/repo", manifest, out, fetch), 2)
            self.assertTrue((out / "dispatch-jobs.json").exists())
            self.assertTrue((out / "jobs/11.json").exists())
            self.assertEqual(len(seen), 7)
