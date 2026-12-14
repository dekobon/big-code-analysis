#!/usr/bin/env python3
"""Self-tests for `fuzz/check_documentation_producers.py --check-anchors`.

Each test replaces the script's case list and points it at a scratch git
repository, so nothing is built and the real collector is not read. A
check that reads no case, or misses a broken one, looks the same as a
clean run; each test therefore asserts the exit status and the line
that names the case.

Run: ``python3 -B -m unittest -q fuzz/check_documentation_producers-test.py``.
"""

from __future__ import annotations

import contextlib
import importlib.util
import io
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

FUZZ_DIR = pathlib.Path(__file__).resolve().parent
SCRIPT = FUZZ_DIR / "check_documentation_producers.py"


def _load():  # type: ignore[no-untyped-def]
    spec = importlib.util.spec_from_file_location("check_documentation_producers", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


producers = _load()

TARGET = "src/collector.rs"
SOURCE = "fn collect() {\n    let a = 1;\n    let b = 2;\n    let b = 2;\n}\n"


def case(name: str, old: str, new: str, filename: str = TARGET) -> tuple[str, str, str, str, str]:
    return (name, filename, old, new, "a rejection")


class CheckAnchors(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.root = pathlib.Path(self._tmp.name)
        env = {
            **os.environ,
            "GIT_AUTHOR_NAME": "t",
            "GIT_AUTHOR_EMAIL": "t@t",
            "GIT_COMMITTER_NAME": "t",
            "GIT_COMMITTER_EMAIL": "t@t",
        }
        (self.root / "src").mkdir()
        (self.root / TARGET).write_text(SOURCE)
        (self.root / "src" / "untracked.rs").write_text(SOURCE)
        for argv in (
            ["git", "init", "-q", "-b", "main"],
            ["git", "config", "commit.gpgsign", "false"],
            ["git", "add", TARGET],
            ["git", "commit", "-q", "-m", "init"],
        ):
            subprocess.run(argv, cwd=self.root, check=True, env=env)

    def _check(self, cases: list[tuple[str, str, str, str, str]]) -> tuple[int, str]:
        """The exit status and printed lines of `--check-anchors` over
        `cases` in the scratch repository."""
        # The script finds the repository as the parent of its own
        # directory, so it is pointed at a script path inside the scratch
        # one.
        fake = self.root / "fuzz" / SCRIPT.name
        out = io.StringIO()
        with (
            mock.patch.object(producers, "cases", lambda: iter(cases)),
            mock.patch.object(producers, "__file__", str(fake)),
            mock.patch.object(sys, "argv", [str(fake), "--check-anchors"]),
            contextlib.redirect_stdout(out),
        ):
            try:
                producers.main()
                code = 0
            except SystemExit as stop:
                code = stop.code if isinstance(stop.code, int) else 1
                out.write(f"{stop.code}\n")
        return code, out.getvalue()

    def test_every_good_case_passes_and_is_counted(self) -> None:
        code, out = self._check([case("one", "let a = 1;", "let a = 2;"), case("two", "fn collect()", "fn other()")])
        self.assertEqual(code, 0, out)
        self.assertIn("all 2 cases match exactly once", out)

    def test_no_cases_is_a_failure_not_a_pass(self) -> None:
        code, out = self._check([])
        self.assertNotEqual(code, 0, out)
        self.assertIn("no cases", out)
        self.assertNotIn("all 0 cases", out)

    def test_each_broken_case_is_named(self) -> None:
        for label, broken, needle in (
            ("missing anchor", case("gone", "let c = 3;", "let c = 4;"), "gone: `old` occurs 0 times"),
            ("duplicate anchor", case("twice", "let b = 2;", "let b = 3;"), "twice: `old` occurs 2 times"),
            ("no-op replacement", case("same", "let a = 1;", "let a = 1;"), "same: `old` equals `new`"),
            ("untracked file", case("loose", "let a = 1;", "let a = 2;", "src/untracked.rs"), "loose: src/untracked.rs is not tracked"),
        ):
            with self.subTest(label):
                code, out = self._check([case("fine", "let a = 1;", "let a = 2;"), broken])
                self.assertNotEqual(code, 0, out)
                self.assertIn(needle, out)
                self.assertIn("1 case(s) failed", out)
                self.assertNotIn("fine:", out)


class RealCases(unittest.TestCase):
    def test_the_real_case_list_is_not_empty_and_is_read_once(self) -> None:
        calls = []
        real = producers.cases

        def counted():  # type: ignore[no-untyped-def]
            calls.append(1)
            return real()

        out = io.StringIO()
        with (
            mock.patch.object(producers, "cases", counted),
            mock.patch.object(sys, "argv", [str(SCRIPT), "--check-anchors"]),
            contextlib.redirect_stdout(out),
        ):
            producers.main()
        self.assertEqual(len(calls), 1, "the case list is built once and counted from that copy")
        self.assertRegex(out.getvalue(), r"all [1-9]\d* cases match exactly once")


if __name__ == "__main__":
    unittest.main()
