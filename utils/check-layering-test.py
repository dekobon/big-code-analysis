#!/usr/bin/env python3
"""Tests for check-layering.py.

Each test writes a small source tree under a temporary directory and runs
the gate's ``main`` with ``--root`` pointing at it. A tree that should
fail asserts the exit status and the reported ``path:line: rule``, so a
gate that fails for the wrong reason, or on the wrong line, does not pass.

The false-clean direction is the one that matters: a gate that reports a
clean tree because it read nothing looks the same as a tree with nothing
to find. ``RealRepository`` therefore checks both that the real tree is
clean and that the gate, run through its file discovery on a copy of
the real tree, reports what is planted in it.

Run with:
    python3 -m unittest -q utils/check-layering-test.py
"""

from __future__ import annotations

import contextlib
import importlib.util
import io
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

UTILS_DIR = pathlib.Path(__file__).resolve().parent
REPO_ROOT = UTILS_DIR.parent
SCRIPT_SRC = UTILS_DIR / "check-layering.py"
SRC = "big-code-analysis-ast/src"


def _load_module():  # type: ignore[no-untyped-def]
    spec = importlib.util.spec_from_file_location("check_layering", SCRIPT_SRC)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


GATE = _load_module()

# A tree that follows every rule: each lower layer names only what it may.
CLEAN = {
    "lib.rs": "pub mod documentation;\npub(crate) mod work;\n",
    "work.rs": "pub(crate) mod budget;\nuse crate::observation::counter;\n",
    "work/budget.rs": "use crate::work::SourceError;\n",
    "source.rs": "use crate::work::budget::WorkBudget;\nuse crate::{node::Node, observation};\n",
    "checker.rs": "use crate::recognition::UnresolvedReason;\nuse crate::*;\n",
    "checker/a.rs": "use super::*;\nuse crate::source::SourceContext;\n",
    "roles/a.rs": "macro_rules! m { () => { $crate::recognition::X }; }\n",
    "lang_helpers/a.rs": "use crate::{node::Node, work::budget};\n",
    "documentation.rs": "pub(crate) mod collector;\n",
    "documentation/collector.rs": "use crate::checker::Checker;\n",
}


class LayeringGate(unittest.TestCase):
    def _run(self, files: dict[str, str]) -> tuple[int, list[str]]:
        """Exit status and output lines of the gate over a tree of `files`."""
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for rel, text in files.items():
                path = root / SRC / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = GATE.main(["--root", str(root)])
        return code, out.getvalue().splitlines()

    def _assert_fails(self, files: dict[str, str], *expected: str) -> None:
        """The gate fails and reports exactly the `path:line: rule` prefixes given."""
        code, lines = self._run(files)
        self.assertEqual(code, 1, lines)
        self.assertCountEqual([":".join(line.split(":")[:3]) for line in lines], expected)

    def _assert_passes(self, files: dict[str, str]) -> None:
        code, lines = self._run(files)
        self.assertEqual((code, lines), (0, []))

    def test_01_clean_tree_passes(self) -> None:
        self._assert_passes(CLEAN)

    def test_02_use_in_lang_helpers_fails(self) -> None:
        self._assert_fails(
            {"lang_helpers/a.rs": "use crate::node::Node;\nuse crate::documentation::X;\n"},
            f"{SRC}/lang_helpers/a.rs:2: upward-dependency",
        )

    def test_03_dollar_crate_in_a_macro_body_fails(self) -> None:
        text = (
            "macro_rules! row {\n"
            "    ($lang:ident) => {\n"
            "        fn f() -> Option<$crate::documentation::X> { None }\n"
            "    };\n"
            "}\n"
        )
        self._assert_fails({"roles/a.rs": text}, f"{SRC}/roles/a.rs:3: upward-dependency")

    def test_04_group_member_on_one_line_fails(self) -> None:
        self._assert_fails(
            {"checker.rs": "use crate::{documentation::X, node::Y};\n"},
            f"{SRC}/checker.rs:1: upward-dependency",
        )

    def test_05_group_member_on_a_later_line_fails(self) -> None:
        # The line reported is the member's, not the line of `use`.
        text = "use crate::{\n    node::Y,\n    documentation::X,\n};\n"
        self._assert_fails({"checker.rs": text}, f"{SRC}/checker.rs:3: upward-dependency")

    def test_05b_bare_group_member_fails(self) -> None:
        # A member that is the module itself, not a path into it.
        self._assert_fails(
            {"checker.rs": "use crate::{node, documentation};\n"},
            f"{SRC}/checker.rs:1: upward-dependency",
        )

    def test_05c_member_of_a_nested_group_passes(self) -> None:
        # `node::documentation` would be a child of `node`, not the module.
        self._assert_passes({"checker.rs": "use crate::{node::{documentation, Y}, work};\n"})

    def test_06_super_chain_that_reaches_the_root_fails(self) -> None:
        self._assert_fails(
            {
                "checker/a.rs": "use super::super::documentation::X;\n",
                "checker.rs": "use super::documentation::X;\n",
            },
            f"{SRC}/checker.rs:1: upward-dependency",
            f"{SRC}/checker/a.rs:1: upward-dependency",
        )

    def test_06b_mod_rs_counts_as_its_directory(self) -> None:
        self._assert_fails(
            {"checker/mod.rs": "use super::documentation::X;\n"},
            f"{SRC}/checker/mod.rs:1: upward-dependency",
        )

    def test_06c_root_chain_from_a_mod_rs_meets_the_allow_list(self) -> None:
        # `work/mod.rs` is `work.rs`: one `super::` reaches the root, so
        # `super::node` is the module `node`, which `work` may not name.
        self._assert_fails(
            {"work/mod.rs": "use super::node::Node;\n"},
            f"{SRC}/work/mod.rs:1: allow-list",
        )

    def test_07_documentation_itself_is_not_a_lower_layer(self) -> None:
        self._assert_passes({"documentation/collector/a.rs": "use super::documentation::X;\n"})

    def test_08_comment_line_passes(self) -> None:
        self._assert_passes(
            {"node/a.rs": "// See crate::documentation::X.\n/// And crate::documentation::Y.\n"}
        )

    def test_09_test_module_is_not_exempt(self) -> None:
        text = "#[cfg(test)]\nmod tests {\n    use crate::documentation::X;\n}\n"
        self._assert_fails({"roles/a.rs": text}, f"{SRC}/roles/a.rs:3: upward-dependency")

    def test_10_work_may_not_name_node(self) -> None:
        self._assert_fails(
            {"work/a.rs": "use crate::node::Node;\n"},
            f"{SRC}/work/a.rs:1: allow-list",
        )

    def test_10b_work_group_member_outside_the_list_fails(self) -> None:
        self._assert_fails(
            {"work.rs": "use crate::{observation, source::SourceContext};\n"},
            f"{SRC}/work.rs:1: allow-list",
        )

    def test_11_source_may_not_name_checker_outside_its_tests(self) -> None:
        self._assert_fails(
            {"source.rs": "use crate::checker::Checker;\n"},
            f"{SRC}/source.rs:1: allow-list",
        )

    def test_11b_source_may_name_checker_in_its_tests(self) -> None:
        for gate in ("#[cfg(test)]", "#[cfg(all(test, feature = \"rust\"))]"):
            with self.subTest(gate=gate):
                self._assert_passes(
                    {
                        "source.rs": (
                            "use crate::work::budget::WorkBudget;\n"
                            f"{gate}\nmod tests {{\n    use crate::checker::Checker;\n}}\n"
                        )
                    }
                )

    def test_11d_production_code_after_a_test_module_meets_the_allow_list(self) -> None:
        # The test item is skipped, not the rest of the file.
        for rel, gate in (("source.rs", "#[cfg(test)]"), ("work/budget.rs", '#[cfg(all(test, feature = "rust"))]')):
            with self.subTest(rel=rel):
                text = (
                    "use crate::work::SourceError;\n"
                    f"{gate}\nmod tests {{\n    use crate::checker::Checker;\n}}\n"
                    "pub fn production() -> crate::checker::Checker { todo!() }\n"
                )
                self._assert_fails({rel: text}, f"{SRC}/{rel}:6: allow-list")

    def test_11e_braces_in_literals_and_comments_do_not_move_the_test_item_end(self) -> None:
        # A `}` in a test string must not end the skipped item early, and
        # a `{` must not carry it past its end.
        early = (
            "#[cfg(test)]\nmod tests {\n"
            '    const S: &str = "}";\n'
            "    // }\n"
            "    use crate::checker::Checker;\n"
            "}\n"
        )
        self._assert_passes({"source.rs": early})
        late = (
            "#[cfg(test)]\nmod tests {\n"
            "    const S: &str = \"{\";\n"
            "    const C: char = '{';\n"
            "    /* { */\n"
            "}\n"
            "use crate::checker::Checker;\n"
        )
        self._assert_fails({"source.rs": late}, f"{SRC}/source.rs:7: allow-list")

    def test_11f_a_test_item_inside_an_impl_is_skipped_alone(self) -> None:
        text = (
            "impl X {\n"
            "    #[cfg(test)]\n"
            "    fn for_tests() { crate::checker::f(); }\n"
            "    fn production() { crate::checker::g(); }\n"
            "}\n"
        )
        self._assert_fails({"source.rs": text}, f"{SRC}/source.rs:4: allow-list")

    def test_11g_a_test_item_that_ends_in_a_semicolon_is_skipped_to_it(self) -> None:
        # A brace pair inside a `const` or `static` does not end the item:
        # the `;` after it does, outside every bracket.
        for keyword in ("const", "pub(crate) static"):
            with self.subTest(keyword=keyword):
                item = f"#[cfg(test)]\n{keyword} N: usize = {{ 1 }} + crate::checker::VALUE;\n"
                self._assert_passes({"source.rs": item})
                self._assert_passes({"source.rs": item.replace("{ 1 }", "[{ 1 }; 2][0]")})
                # The production code after it is read again.
                self._assert_fails(
                    {"source.rs": item + "pub fn production() -> crate::checker::Checker { todo!() }\n"},
                    f"{SRC}/source.rs:3: allow-list",
                )
        # `const fn` is a function: its body's `}` ends it.
        self._assert_fails(
            {
                "source.rs": (
                    "#[cfg(test)]\nconst fn n() -> usize { crate::checker::f() }\n"
                    "const M: usize = crate::checker::VALUE;\n"
                )
            },
            f"{SRC}/source.rs:3: allow-list",
        )

    def test_11c_upward_dependency_in_a_source_test_still_fails(self) -> None:
        # The cut lifts rule 2 only: rule 1 has no test exemption.
        text = "#[cfg(test)]\nmod tests {\n    use crate::documentation::X;\n}\n"
        self._assert_fails({"source.rs": text}, f"{SRC}/source.rs:3: upward-dependency")

    def test_12_parser_is_not_a_lower_layer(self) -> None:
        self._assert_passes({"parser.rs": "use crate::documentation::X;\n"})

    def test_bare_path_in_a_checker_child_fails(self) -> None:
        # `checker.rs` imports the root with `use crate::*;`, so a child's
        # `use super::*;` makes a bare `documentation::` the module.
        self._assert_fails(
            {"checker/a.rs": "use super::*;\nfn f() -> documentation::X { todo!() }\n"},
            f"{SRC}/checker/a.rs:2: upward-dependency",
        )

    def test_recognition_is_a_lower_layer(self) -> None:
        self._assert_fails(
            {"recognition/view.rs": "use crate::documentation::X;\n"},
            f"{SRC}/recognition/view.rs:1: upward-dependency",
        )

    def test_violation_line_carries_the_offending_text(self) -> None:
        code, lines = self._run({"node/a.rs": "    use crate::documentation::X;\n"})
        self.assertEqual(code, 1)
        self.assertEqual(
            lines, [f"{SRC}/node/a.rs:1: upward-dependency: use crate::documentation::X;"]
        )

    def test_missing_source_tree_is_an_error_not_a_pass(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            err = io.StringIO()
            with contextlib.redirect_stderr(err):
                code = GATE.main(["--root", tmp])
        self.assertEqual(code, 2)
        self.assertIn("is not a directory", err.getvalue())

    def test_empty_source_tree_is_an_error_not_a_pass(self) -> None:
        # A directory that holds no Rust file is a gate that read nothing.
        with tempfile.TemporaryDirectory() as tmp:
            (pathlib.Path(tmp) / SRC / "node").mkdir(parents=True)
            (pathlib.Path(tmp) / SRC / "notes.txt").write_text("crate::documentation\n")
            err = io.StringIO()
            with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
                code = GATE.main(["--root", tmp])
        self.assertEqual(code, 2)
        self.assertIn("no .rs file", err.getvalue())


class RealRepository(unittest.TestCase):
    def test_gate_passes_on_this_repository(self) -> None:
        result = subprocess.run(
            [sys.executable, str(SCRIPT_SRC)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(
            (result.returncode, result.stdout),
            (0, ""),
            f"gate failed on the real tree:\n{result.stdout}\n{result.stderr}",
        )

    def test_gate_reads_the_real_lower_layers(self) -> None:
        # A gate that skips every file is clean on any tree. The real tree
        # names `crate::recognition` in `checker.rs`, and `source.rs`
        # names `crate::work`, so reading them must find root paths.
        src = REPO_ROOT / SRC
        for rel in ("checker.rs", "source.rs", "lang_helpers/doc_comment.rs"):
            with self.subTest(rel=rel):
                text = (src / rel).read_text(encoding="utf-8")
                planted = text + "\nuse crate::documentation::Planted;\n"
                found = GATE.scan_text(pathlib.PurePosixPath(rel), planted)
                self.assertIn("upward-dependency", [rule for _, rule, _ in found])

    def test_gate_finds_violations_planted_in_a_copy_of_the_real_tree(self) -> None:
        # Through `main`, so file discovery is exercised too: a file at the
        # root, one nested, and production code after the real test
        # module of `source.rs`.
        src = REPO_ROOT / SRC
        checker_child = sorted((src / "checker").glob("*.rs"))[0].relative_to(src).as_posix()
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(src, root / SRC)
            expected = []
            for rel, line in (
                ("checker.rs", "use crate::documentation::Planted;"),
                (checker_child, "use crate::documentation::Planted;"),
                ("lang_helpers/doc_comment.rs", "use crate::documentation::Planted;"),
                ("source.rs", "pub fn planted() -> crate::checker::Planted { todo!() }"),
            ):
                path = root / SRC / rel
                text = path.read_text(encoding="utf-8")
                path.write_text(f"{text}{line}\n", encoding="utf-8")
                rule = "allow-list" if rel == "source.rs" else "upward-dependency"
                expected.append(f"{SRC}/{rel}:{text.count(chr(10)) + 1}: {rule}: {line}")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = GATE.main(["--root", str(root)])
        self.assertEqual(code, 1)
        self.assertCountEqual(out.getvalue().splitlines(), expected)


if __name__ == "__main__":
    unittest.main()
