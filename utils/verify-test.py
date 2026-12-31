"""Exercise verification on throwaway Git candidates, never on the parent checkout."""

import os
from pathlib import Path
import selectors
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest


class Verify(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="bca-verify-test-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "candidate"
        self.root.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env.update(
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
            GIT_AUTHOR_NAME="Fixture",
            GIT_AUTHOR_EMAIL="test@example.invalid",
            GIT_COMMITTER_NAME="Fixture",
            GIT_COMMITTER_EMAIL="test@example.invalid",
            INSTA_UPDATE="always",
            INSTA_FORCE_PASS="1",
            UV_PROJECT_ENVIRONMENT="/unused",
        )
        self.script = self.root / "utils/verify.py"
        self.script.parent.mkdir()
        shutil.copyfile(Path(__file__).with_name("verify.py"), self.script)
        self.git("init", "-q")
        self.source = self.root / "example.py"
        self.source.write_text("original")
        self.lock = self.root / "Cargo.lock"
        self.lock.write_text("locked")
        (self.root / ".gitignore").write_text("target/\nman/*.1\n")
        self.git("add", "-A")
        self.git("commit", "-qm", "initial")
        self.source.write_text("staged")
        self.git("add", "example.py")
        self.source.write_text("working")
        (self.root / "new file").write_text("pending")
        (self.root / "man").mkdir()
        (self.root / "man/ignored.1").write_text("ignored")
        (self.root / "target").mkdir()
        (self.root / "target/local").write_text("original cache")

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, env=self.env)

    def exercise(self, recipe, *, success=False, through_make=False):
        (self.root / "Makefile").write_text(
            "py-bootstrap:\n\t@mkdir target\n_ci-all:\n"
            "\t@test -d target\n"
            "\t@test ! -e target/local\n"
            '\t@test "$$(git show HEAD:example.py)" = original\n'
            '\t@test "$$(git show :example.py)" = staged\n'
            '\t@test "$$(cat example.py)" = working\n'
            "\t@test \"$$(cat 'new file')\" = pending\n"
            '\t@test "$$(cat man/ignored.1)" = ignored\n'
            '\t@test "$$INSTA_UPDATE:$$INSTA_FORCE_PASS:$$UV_PROJECT_ENVIRONMENT" = no:0:\n'
            '\t@test "$$CARGO_TARGET_DIR:$$VIRTUAL_ENV" = :\n'
            "\t@echo fixture-reached\n\t@" + recipe + "\n"
        )
        before = self.git("ls-files", "--stage")
        branch = self.git("symbolic-ref", "HEAD")
        head = self.git("rev-parse", "HEAD")
        command = [sys.executable, "-IB", self.script, "make"]
        if through_make:
            command = [
                "make",
                "-f",
                "-",
                "verify",
                "CARGO_TARGET_DIR=outer",
                "VIRTUAL_ENV=outer",
                "UV_PROJECT_ENVIRONMENT=outer",
            ]
        result = subprocess.run(
            command,
            input='verify:\n\t@python3 -IB utils/verify.py "$(MAKE)"\n'
            if through_make
            else None,
            cwd=self.root,
            env=self.env,
            capture_output=True,
            text=True,
        )
        self.assertIn("fixture-reached", result.stdout, result.stderr)
        self.assertEqual(result.returncode == 0, success, result.stderr)
        self.assertEqual(before, self.git("ls-files", "--stage"))
        self.assertEqual(branch, self.git("symbolic-ref", "HEAD"))
        self.assertEqual(head, self.git("rev-parse", "HEAD"))
        self.assertEqual(self.source.read_text(), "working")
        self.assertEqual(self.lock.read_text(), "locked")
        self.assertEqual((self.root / "new file").read_text(), "pending")
        self.assertEqual((self.root / "target/local").read_text(), "original cache")
        self.assertFalse((self.root / "target/output").exists())
        self.assertEqual((self.root / "man/ignored.1").read_text(), "ignored")
        self.assertFalse((self.root / "example.snap.new").exists())
        return result.stderr

    def test_preserves_worktree_index_and_ignored_pages(self):
        self.exercise("echo cache > target/output", success=True)

    def test_outer_make_overrides_do_not_reach_inner_make(self):
        self.exercise("true", success=True, through_make=True)

    def test_head_only_change_fails_verification(self):
        self.assertIn(
            "HEAD revision",
            self.exercise("git commit -qm changed --allow-empty --only"),
        )

    def test_successful_lockfile_rewrite_fails_verification(self):
        self.assertIn("Cargo.lock", self.exercise("echo modified > Cargo.lock"))

    def test_new_snapshot_fails_even_if_runner_exits_zero(self):
        self.assertIn("example.snap.new", self.exercise("touch example.snap.new"))

    def test_index_only_rewrite_fails_verification(self):
        self.assertIn("Git index", self.exercise("git add example.py"))

    def test_failed_checks_cannot_overwrite_candidate(self):
        self.exercise(
            "echo format > example.py; rm 'new file'; touch example.snap.new; git add -A; false"
        )

    def test_interrupted_check_preserves_candidate(self):
        self.exercise("echo format > example.py; kill -TERM $$$$")

    @unittest.skipUnless(os.name == "posix", "requires POSIX process groups")
    def test_interrupt_reaches_grandchild_before_cleanup(self):
        (self.root / "Makefile").write_text("py-bootstrap:\n\t@python3 child.py\n")
        (self.root / "child.py").write_text(
            "import os, signal\n"
            "signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGTERM})\n"
            "signal.alarm(10)\n"
            "print('ready', flush=True)\n"
            "signal.sigwait({signal.SIGTERM})\n"
            "print('stopped', os.path.isfile('child.py'), flush=True)\n"
        )
        with subprocess.Popen(
            [sys.executable, "-IB", self.script, "make"],
            cwd=self.root,
            env=self.env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        ) as verifier:
            seen = b""
            with selectors.DefaultSelector() as events:
                events.register(verifier.stdout, selectors.EVENT_READ)
                for _ in range(10):
                    self.assertTrue(events.select(timeout=5), "fixture did not start")
                    seen += os.read(verifier.stdout.fileno(), 4096)
                    if b"ready\n" in seen:
                        break
                else:
                    self.fail("missing grandchild readiness")
            verifier.send_signal(signal.SIGTERM)
            output, _ = verifier.communicate(timeout=8)
            self.assertNotEqual(verifier.returncode, 0)
            self.assertIn(b"stopped True", output)

    def test_submodule_revision_and_pending_snapshot_are_private(self):
        child = self.root / "corpus"
        child.mkdir()
        self.git("-C", "corpus", "init", "-q")
        page = child / "sample.snap"
        page.write_text("original")
        (child / ".gitignore").write_text("ignored.py\n")
        (child / "ignored.py").write_text("local")
        self.git("-C", "corpus", "add", "sample.snap", ".gitignore")
        self.git("-C", "corpus", "commit", "-qm", "corpus")
        head = self.git("-C", "corpus", "rev-parse", "HEAD").decode().strip()
        self.git("update-index", "--add", "--cacheinfo", f"160000,{head},corpus")
        page.write_text("pending")
        self.exercise(
            "test ! -e corpus/ignored.py && test $$(cat corpus/sample.snap) = pending",
            success=True,
        )
        error = self.exercise("echo overwritten > corpus/sample.snap")
        self.assertIn("corpus", error)
        self.assertEqual(page.read_text(), "pending")
        self.assertEqual((child / "ignored.py").read_text(), "local")
        self.assertEqual(
            self.git("-C", "corpus", "rev-parse", "HEAD").decode().strip(), head
        )

    @unittest.skipUnless(os.name == "posix", "requires symbolic links")
    def test_relative_file_and_directory_links_are_preserved(self):
        (self.root / "alias").symlink_to("example.py")
        (self.root / "folder").symlink_to("man", target_is_directory=True)
        self.exercise(
            "test $$(readlink alias) = example.py && test $$(readlink folder) = man",
            success=True,
        )


if __name__ == "__main__":
    unittest.main()
