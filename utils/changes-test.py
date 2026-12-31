"""Exercise the changelog CLI in disposable Git repositories."""

import concurrent.futures
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


class Changes(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="bca-changes-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env.update(
            GIT_CONFIG_GLOBAL=os.devnull,
            GIT_CONFIG_NOSYSTEM="1",
            GIT_AUTHOR_NAME="Test",
            GIT_AUTHOR_EMAIL="test@example.invalid",
            GIT_COMMITTER_NAME="Test",
            GIT_COMMITTER_EMAIL="test@example.invalid",
        )
        self.entries = self.root / "changes/entries"
        self.entries.mkdir(parents=True)
        self.log = self.root / "CHANGELOG.md"
        self.log.write_text(
            "# Changelog\n\n## [Unreleased]\n\nSee [pending entries and preview instructions](changes/README.md).\n\n"
            "## [2.7.0] - 2026-12-17\n\n- Original.\n\n"
            "[Unreleased]: https://github.com/dekobon/big-code-analysis/compare/v2.7.0...HEAD\n"
            "[2.7.0]: https://github.com/dekobon/big-code-analysis/compare/v2.6.0...v2.7.0\n"
        )
        self.manifest = self.root / "Cargo.toml"
        self.manifest.write_text('[workspace.package]\nversion = "2.7.1"\n')
        self.script = self.root / "utils/changes.py"
        self.script.parent.mkdir()
        shutil.copyfile(Path(__file__).with_name("changes.py"), self.script)
        self.git("init", "-q", "-b", "main")
        self.commit("initial")

    def invoke(self, *args, ok=True, stdin=None):
        result = subprocess.run(
            args,
            cwd=self.root,
            env=self.env,
            text=True,
            encoding="utf-8",
            capture_output=True,
            input=stdin,
        )
        self.assertEqual(
            result.returncode == 0, ok, (args, result.stdout, result.stderr)
        )
        return result.stdout if ok else result.stderr

    def git(self, *args):
        return self.invoke("git", *args).strip()

    def commit(self, message):
        self.git("add", "-A")
        self.git("commit", "-qm", message)
        return self.git("rev-parse", "HEAD")

    def cli(self, *args, **kwargs):
        return self.invoke(sys.executable, "-I", "-B", self.script, *args, **kwargs)

    def new(self, text, *flags):
        return self.root / self.cli("new", "same-slug", "fixed", text, *flags).strip()

    def prepare(self, version="2.7.1"):
        self.cli("prepare", version, "--date", "2026-12-30")
        return self.root / f"changes/releases/{version}.json"

    def test_concurrent_creation(self):
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            paths = list(pool.map(self.new, ["First.", "Second."]))
        self.assertNotEqual(*paths)
        self.assertEqual({p.read_text().strip() for p in paths}, {"First.", "Second."})
        self.assertEqual(self.cli("preview"), self.cli("preview"))

    def test_merge_and_late_arrival(self):
        self.git("switch", "-qc", "feature")
        self.new("Independent.")
        self.commit("feature")
        self.git("switch", "-q", "main")
        self.new("On main.")
        self.commit("main")
        self.git("merge", "--no-edit", "feature")
        self.git("switch", "-qc", "late")
        self.new("Late.")
        self.commit("late")
        self.git("switch", "-q", "main")
        self.prepare()
        release = self.commit("release")
        self.cli("verify-release", "2.7.1")
        self.git("merge", "--no-edit", "late")
        self.cli("validate", "--base", release)
        self.assertEqual(self.cli("preview").strip(), "### Fixed\n\n- Late.")
        for text in ("Independent.", "On main."):
            self.assertEqual(self.log.read_text().count(text), 1)

    def test_malformed_and_duplicate(self):
        for args in [
            ("../oops", "added", "X"),
            ("x", "invalid", "X"),
            ("x", "added", " "),
            ("x", "fixed", "X\n## [9.9.9]"),
            ("x", "fixed", "[X](../wrong.md)"),
        ]:
            self.cli("new", *args, ok=False)
        entry = self.new("Valid.")
        duplicate = entry.with_name(entry.name.replace("same-slug", "other"))
        duplicate.write_text("Other.\n")
        self.assertIn("duplicate", self.cli("validate", ok=False))
        duplicate.unlink()
        entry.rename(entry.with_suffix(".txt"))
        self.cli("validate", ok=False)

    def test_no_symlink_entries(self):
        entry = self.new("Valid.")
        entry.unlink()
        try:
            entry.symlink_to(self.manifest)
        except OSError:
            self.skipTest("symlinks unavailable")
        self.cli("validate", ok=False)

    def test_eligibility(self):
        self.new("Added a language.", "--impact", "additive")
        self.new("**(breaking)** Raised MSRV.", "--impact", "msrv")
        self.new("**(breaking)** Planned.", "--impact", "deferred")
        self.commit("changes")
        self.cli("receipt", "2.7.1", ok=False)
        receipt = self.cli("receipt", "2.8.0")
        self.assertIn("Raised MSRV", receipt)
        self.assertNotIn("Planned.", receipt)
        self.assertIn("Planned.", self.cli("preview"))
        self.new("**(breaking)** Removed an API.", "--impact", "breaking")
        self.commit("major")
        self.cli("receipt", "2.8.0", ok=False)
        self.assertIn("Removed an API", self.cli("receipt", "3.0.0"))

    def test_release_and_tampering(self):
        path = self.cli(
            "new", "unicode", "security", "--file", "-", stdin="Fixed α.\n\nSee #1.\n"
        ).strip()
        self.cli("receipt", "2.7.1", ok=False)
        source = self.commit("change")
        args = ("receipt", "2.7.1", "--date", "2026-12-30")
        expected = self.cli(*args)
        self.assertEqual(expected, self.cli(*args))
        self.assertEqual(json.loads(expected)["source_commit"], source)
        receipt = self.prepare()
        self.assertEqual(receipt.read_text(), expected)
        text = self.log.read_text()
        self.assertIn(
            "## [2.7.1] - 2026-12-30\n\n### Security\n\n- Fixed α.\n\n  See #1.", text
        )
        self.assertIn("compare/v2.7.0...v2.7.1", text)
        self.assertIn("compare/v2.7.1...HEAD", text)
        release = self.commit("release")
        self.cli("verify-release", "2.7.1")
        self.cli("prepare", "2.7.1", ok=False)
        for bad in [
            text.replace("Fixed α", "Edited"),
            text.replace("v2.7.1...HEAD", "main...HEAD"),
        ]:
            self.log.write_text(bad)
            self.cli("validate", ok=False)
        self.log.write_text(text)
        (self.root / path).write_text("Changed.\n")
        self.cli("validate", ok=False)
        receipt.unlink()
        self.cli("validate", "--base", release, ok=False)
        self.cli("verify-release", "2.7.1", ok=False)

    def test_prerelease_does_not_consume_entries(self):
        self.new("Pending.")
        self.commit("work")
        self.cli("prepare", "2.7.1-rc.1", ok=False)
        self.prepare("2.7.1-rc1")
        self.manifest.write_text('[workspace.package]\nversion = "2.7.1-rc1"\n')
        self.commit("candidate")
        self.cli("verify-release", "2.7.1-rc1")
        self.assertIn("Pending.", self.cli("preview"))
        self.prepare()
        self.manifest.write_text('[workspace.package]\nversion = "2.7.1"\n')
        self.commit("stable")
        self.cli("verify-release", "2.7.1")
        self.assertNotIn("Pending.", self.cli("preview"))

    def test_unstaged_repairs_cannot_mask_invalid_index(self):
        entry = self.new("Valid.")
        entry.write_text("\n")
        self.git("add", str(entry))
        entry.write_text("Valid.\n")
        self.cli("validate")
        self.assertIn("unstaged", self.cli("validate", "--hook", ok=False))
        self.git("add", str(entry))
        self.cli("validate", "--hook")

    def test_release_commit_cannot_change_even_unselected_entries(self):
        self.new("Active.")
        entry = self.new("Proposal.", "--impact", "deferred")
        self.commit("candidate")
        self.prepare()
        original = entry.read_bytes()
        entry.write_bytes(original + b"\nExtra text.\n")
        self.commit("modify deferred entry")
        self.cli("validate")
        self.assertIn(entry.name, self.cli("verify-release", "2.7.1", ok=False))
        entry.write_bytes(original)
        late = self.new("Late.")
        self.git("add", "--", "changes/entries")
        self.git("commit", "--amend", "--no-edit", "-q")
        self.cli("validate")
        self.assertIn(late.name, self.cli("verify-release", "2.7.1", ok=False))

    def test_staged_cutoff_and_interrupted_prepare(self):
        entry = self.new("First.")
        self.commit("candidate")
        old = self.log.read_bytes()
        receipt = self.prepare()
        expected = self.log.read_bytes()
        self.log.write_bytes(old)
        self.cli("validate", ok=False)
        self.cli("prepare", "2.7.1", "--resume")
        self.assertEqual(self.log.read_bytes(), expected)
        self.git("add", "CHANGELOG.md")
        self.assertIn("missing receipt", self.cli("validate", "--hook", ok=False))
        self.git("add", str(receipt))
        self.cli("validate", "--hook")
        self.commit("release")
        entry.unlink()
        self.assertIn("missing entry", self.cli("validate", ok=False))

    def test_history_detects_coordinated_rewrite(self):
        entry = self.new("First.")
        self.commit("candidate")
        receipt = self.prepare()
        released = self.commit("release")
        data = json.loads(receipt.read_text())
        data["source_commit"] = "a" * 40
        receipt.write_text(json.dumps(data, indent=2) + "\n")
        self.cli("validate")
        self.assertIn(
            "historical receipt changed",
            self.cli("validate", "--base", released, ok=False),
        )
        self.cli("validate", "--base", "missing-ref", ok=False)
        self.assertTrue(entry.is_file())

    def test_release_commit_must_match_candidate(self):
        self.new("First.")
        self.commit("candidate")
        self.prepare()
        (self.root / "source.rs").write_text("fn late_change() {}\n")
        self.commit("unexpected change")
        self.assertIn(
            "unexpected release-prep", self.cli("verify-release", "2.7.1", ok=False)
        )
        self.new("Late.")
        self.commit("later change")
        self.assertIn("parent", self.cli("verify-release", "2.7.1", ok=False))

    def test_version_pins_and_excluded_locks_in_preparation(self):
        self.new("Fixed an error.")
        paths = [
            "big-code-analysis-ast/src/langs.rs",
            ".role-coverage-baseline.txt",
            ".role-coverage-observed.txt",
            "tree-sitter-tcl/Cargo.lock",
            "enums/Cargo.lock",
            "fuzz/Cargo.lock",
        ]
        for name in paths:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('"2.7.1"\n')
        self.commit("candidate with grammar pins")
        self.prepare("2.8.0")
        for name in [*paths, "Cargo.toml"]:
            path = self.root / name
            path.write_text(path.read_text().replace("2.7.1", "2.8.0"))
        self.commit("update version pins")
        self.cli("verify-release", "2.8.0")
        (self.root / paths[0]).write_text('"2.8.0"\nfn unrelated() {}\n')
        self.git("add", "--", paths[0])
        self.git("commit", "--amend", "--no-edit", "-q")
        self.assertIn("version", self.cli("verify-release", "2.8.0", ok=False))

    def test_changed_history_and_shared_edits(self):
        old = self.log.read_text()
        self.log.write_text(old.replace("Original.", "Edited."))
        self.assertIn(
            "history changed", self.cli("validate", "--base", "HEAD", ok=False)
        )
        self.log.write_text(
            old.replace("## [Unreleased]", "## [Unreleased]\n\n- Shared.")
        )
        self.assertIn("pointer", self.cli("validate", ok=False))

    def test_ignored_input_and_invalid_release(self):
        self.new("First.")
        (self.root / ".gitignore").write_text("changes/ignored\n")
        self.commit("candidate")
        self.cli("receipt", "2.7.0", ok=False)
        self.cli("receipt", "2.8.0", "--date", "2026-02-30", ok=False)
        (self.root / "changes/ignored").write_text("ignored\n")
        self.assertIn("ignored", self.cli("prepare", "2.7.1", ok=False))

    def test_compatibility_exceptions(self):
        self.cli("new", "x", "changed", "**(breaking)** No metadata.", ok=False)
        self.cli(
            "new",
            "x",
            "changed",
            "**(breaking)** No reason.",
            "--impact",
            "exception",
            ok=False,
        )
        self.new(
            "**(breaking)** Exception.\n\nJustification: Avoid data loss.",
            "--impact",
            "exception",
        )
        self.commit("justified exception")
        self.cli("receipt", "2.7.1", ok=False)
        self.cli("receipt", "2.8.0")


if __name__ == "__main__":
    unittest.main()
