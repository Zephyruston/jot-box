from __future__ import annotations

import contextlib
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import open_source_audit as audit  # noqa: E402


class ScanTextTests(unittest.TestCase):
    def test_detects_and_masks_personal_and_credential_findings(self) -> None:
        token = "AKIA" + "1234567890ABCDEF"
        placeholder_token = "AKIA" + "IOSFODNN7EXAMPLE"
        text = "\n".join(
            [
                "cache at " + "/home/" + "alice/work",
                "mail " + "alice" + "@company.com",
                "skip " + "alice" + "@example.org",
                "host 10." + "20.30.40",
                "token " + token,
                "placeholder " + placeholder_token,
                "url https://" + "user:pass" + "@example.com/x",
                "placeholder path " + "/home/" + "tester/work",
            ]
        )

        findings = audit.scan_text(text, "docs/note.md")
        by_rule = {finding.rule: finding for finding in findings}

        self.assertEqual(by_rule["home-path"].severity, "low")
        self.assertEqual(by_rule["home-path"].evidence, "/home/*")
        self.assertEqual(by_rule["personal-email"].severity, "low")
        self.assertNotIn("company.com", by_rule["personal-email"].evidence)
        self.assertEqual(by_rule["internal-ip"].severity, "low")
        self.assertEqual(by_rule["aws-access-key"].severity, "high")
        self.assertNotIn(token, by_rule["aws-access-key"].evidence)
        self.assertEqual(by_rule["url-basic-auth"].severity, "high")
        self.assertNotIn("user:pass", by_rule["url-basic-auth"].evidence)

        rendered = " ".join(finding.evidence for finding in findings)
        self.assertNotIn(placeholder_token, rendered)
        self.assertNotIn("alice", rendered)
        self.assertNotIn("/home/tester", rendered)

    def test_placeholder_emails_are_ignored(self) -> None:
        text = "\n".join(
            [
                "hello@example.com",
                "tester@example.test",
                "git" + "@github.com",
                "users.noreply.github.com",
                "noreply@example.org",
            ]
        )
        findings = audit.scan_text(text, "README.md")
        self.assertFalse(any(finding.rule == "personal-email" for finding in findings))


class RepositoryAuditTests(unittest.TestCase):
    def test_clean_directory_with_license(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "LICENSE").write_text("MIT License\n", encoding="utf-8")
            (root / "README.md").write_text("# Demo\n\nNo personal data here.\n", encoding="utf-8")
            report = audit.audit_repository(root, scan_history=False)
            self.assertEqual(report["counts"], {"info": 0, "low": 0, "medium": 0, "high": 0})
            self.assertEqual(report["findings"], [])
            self.assertEqual(report["files_scanned"], 2)

    def test_missing_license_and_outside_symlink(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "README.md").write_text("# Demo\n", encoding="utf-8")
            local_dir = root / ".claude"
            local_dir.mkdir()
            target = "/home/" + "alice/settings.json"
            os.symlink(target, local_dir / "settings.json")
            report = audit.audit_repository(root, scan_history=False)
            rules = {item["rule"] for item in report["findings"]}
            self.assertIn("missing-license", rules)
            self.assertIn("symlink-outside-repo", rules)
            symlink = next(item for item in report["findings"] if item["rule"] == "symlink-outside-repo")
            self.assertEqual(symlink["severity"], "medium")
            self.assertEqual(symlink["evidence"], "/home/*/settings.json")
            self.assertNotIn("alice", json.dumps(report))

    @unittest.skipUnless(shutil.which("git"), "git is required")
    def test_git_history_and_ignored_file(self) -> None:
        token = "AKIA" + "1234567890ABCDEF"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            git = ["git", "-C", str(root)]
            subprocess.run([*git, "init", "-q"], check=True)
            subprocess.run([*git, "config", "user.name", "Test User"], check=True)
            subprocess.run([*git, "config", "user.email", "dev@example.com"], check=True)
            (root / ".gitignore").write_text(".env\n", encoding="utf-8")
            (root / "LICENSE").write_text("MIT License\n", encoding="utf-8")
            (root / "notes.md").write_text("# Demo\nSEED=" + token + "\n", encoding="utf-8")
            subprocess.run([*git, "add", "."], check=True)
            subprocess.run([*git, "commit", "-q", "-m", "init"], check=True)
            (root / "notes.md").write_text("# Demo\nclean now\n", encoding="utf-8")
            subprocess.run([*git, "commit", "-q", "-am", "remove secret"], check=True)
            (root / ".env").write_text("LOCAL_SETTING=1\n", encoding="utf-8")

            report = audit.audit_repository(root)
            findings = report["findings"]
            self.assertTrue(
                any(
                    item["rule"] == "aws-access-key" and item["source"] == "history"
                    for item in findings
                )
            )
            self.assertTrue(any(item["rule"] == "ignored-sensitive-file" for item in findings))
            self.assertFalse(
                any(
                    item["rule"] == "aws-access-key" and item["source"] == "worktree"
                    for item in findings
                )
            )
            self.assertNotIn(token, json.dumps(report))

            clean = audit.audit_repository(root, scan_history=False)
            self.assertFalse(any(item["rule"] == "aws-access-key" for item in clean["findings"]))

    @unittest.skipUnless(shutil.which("git"), "git is required")
    def test_cli_json_and_fail_on(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "LICENSE").write_text("MIT License\n", encoding="utf-8")
            (root / "README.md").write_text("# Demo\n", encoding="utf-8")
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                code = audit.main([str(root), "--json", "--fail-on", "high"])
            self.assertEqual(code, 0, output.getvalue())
            payload = json.loads(output.getvalue())
            self.assertEqual(payload["counts"]["high"], 0)
            self.assertEqual(payload["root"], str(root.resolve()))

    @unittest.skipUnless(shutil.which("git"), "git is required")
    def test_cli_fails_on_high_finding(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "LICENSE").write_text("MIT License\n", encoding="utf-8")
            (root / "README.md").write_text(
                "https://" + "user:pass" + "@example.com/x\n", encoding="utf-8"
            )
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                code = audit.main([str(root), "--json", "--fail-on", "high"])
            self.assertEqual(code, 1)
            self.assertIn("url-basic-auth", output.getvalue())


if __name__ == "__main__":
    unittest.main()