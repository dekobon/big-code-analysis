#!/usr/bin/env python3
"""Tests for check-doc-kinds.py.

Each test writes a small source tree under a temporary directory: two or
three generated grammar files and the Rust files under test. It runs the
gate's ``main`` with ``--root`` and a ``Config`` naming the tree's files.
A tree that should fail asserts the exit status and the reported
``path:line`` with the reason, so a gate that fails for the wrong reason
or on the wrong line does not pass.

The false-clean direction is the one that matters. A gate that reads no
site is clean on any tree, so ``RealRepository`` checks both that the
real tree is clean and that the gate reads every ``.kind()`` call of the
production files.

Run with:
    python3 -m unittest -q utils/check-doc-kinds-test.py
"""

from __future__ import annotations

import contextlib
import importlib.util
import io
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest

UTILS_DIR = pathlib.Path(__file__).resolve().parent
REPO_ROOT = UTILS_DIR.parent
SCRIPT_SRC = UTILS_DIR / "check-doc-kinds.py"
SRC = "big-code-analysis-ast/src"


def _load_module():  # type: ignore[no-untyped-def]
    spec = importlib.util.spec_from_file_location("check_doc_kinds", SCRIPT_SRC)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    # Registered before execution so its dataclasses can resolve their
    # annotations through `sys.modules`.
    sys.modules["check_doc_kinds"] = module
    spec.loader.exec_module(module)
    return module


GATE = _load_module()


def grammar(name: str, kinds: list[tuple[str, bool]]) -> str:
    """A generated ``language_<lang>.rs`` holding ``kinds`` (string,
    visible) and the ERROR sentinel, in the generator's shape."""
    variants = [f"K{i}" for i in range(len(kinds))]
    enum = "".join(f"    {v} = {i},\n" for i, v in enumerate(variants))
    enum += f"    Error = {len(kinds)},\n"
    flags = "".join(f"    ({i}, true, {str(vis).lower()}),\n" for i, (_, vis) in enumerate(kinds))
    arms = "".join(f'            {name}::{v} => "{k}",\n' for v, (k, _) in zip(variants, kinds))
    return (
        "// Code generated; DO NOT EDIT.\n\n"
        f"pub enum {name} {{\n{enum}}}\n\n"
        f"pub const {name.upper()}_KIND_FLAGS: &[(u16, bool, bool)] = &[\n{flags}];\n\n"
        f"impl From<{name}> for &'static str {{\n"
        f"    fn from(tok: {name}) -> Self {{\n        match tok {{\n{arms}"
        f'            {name}::Error => "ERROR",\n        }}\n    }}\n}}\n'
    )


GRAMMARS = {
    "languages/language_alpha.rs": grammar(
        "Alpha",
        [("comment", True), ("identifier", True), ("call", True), ("(", True), ("_hidden", False)],
    ),
    "languages/language_beta.rs": grammar(
        "Beta",
        [("comment", True), ("block", True), ("function_declarator", True), ("beta_only", True)],
    ),
}


def config(**overrides):  # type: ignore[no-untyped-def]
    """A config over `doc/`: `doc/alpha.rs` is Alpha's, `doc/shared.rs`
    is shared, unless a test overrides the lists."""
    fields = {
        "scope": ("doc/",),
        "language_files": {"doc/alpha.rs": ("Alpha",)},
        "shared_files": ("doc/shared.rs",),
    }
    fields.update(overrides)
    return GATE.Config(**fields)


class DocKindsGate(unittest.TestCase):
    def _run(
        self,
        files: dict[str, str],
        cfg=None,
        args: tuple[str, ...] = (),  # type: ignore[no-untyped-def]
    ) -> tuple[int, list[str]]:
        """Exit status and output lines of the gate over a tree of `files`."""
        cfg = cfg or config()
        tree = dict(GRAMMARS)
        for rel in list(cfg.language_files) + list(cfg.shared_files):
            tree.setdefault(rel, "")
        tree.update(files)
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for rel, text in tree.items():
                path = root / SRC / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                code = GATE.main(["--root", str(root), *args], config=cfg)
        return code, out.getvalue().splitlines() + err.getvalue().splitlines()

    def _findings(self, lines: list[str]) -> list[str]:
        return [line for line in lines if line.startswith(SRC)]

    def _assert_fails(self, files: dict[str, str], *expected: str, cfg=None) -> None:  # type: ignore[no-untyped-def]
        """The gate fails with exactly the given `path:line: reason` prefixes."""
        code, lines = self._run(files, cfg)
        self.assertEqual(code, 1, lines)
        found = self._findings(lines)
        self.assertEqual(len(found), len(expected), found)
        for line, prefix in zip(sorted(found), sorted(expected)):
            self.assertTrue(line.startswith(f"{SRC}/{prefix}"), (line, prefix))

    def _assert_passes(self, files: dict[str, str], cfg=None) -> None:  # type: ignore[no-untyped-def]
        code, lines = self._run(files, cfg)
        self.assertEqual((code, self._findings(lines)), (0, []), lines)

    def _sites(self, files: dict[str, str], cfg=None) -> list[str]:  # type: ignore[no-untyped-def]
        """`file:line: "string" (shape)` of every site `--list` prints."""
        _, lines = self._run(files, cfg, ("--list",))
        return [
            line.split(" tier ")[0].removeprefix(f"{SRC}/")
            for line in lines
            if " tier " in line and "[" in line
        ]

    # -- each site shape is found --------------------------------------

    def test_01_clean_tree_passes(self) -> None:
        self._assert_passes(
            {
                "doc/alpha.rs": 'fn f(n: N) -> bool { n.kind() == "call" }\n',
                "doc/shared.rs": 'fn g(n: N) -> bool { n.kind() == "block" }\n',
            }
        )

    def test_02_equality_in_either_order_and_inequality(self) -> None:
        text = (
            "fn f(n: N, m: N) -> bool {\n"
            '    n.kind() == "call"\n'
            '        || "identifier" == m.kind()\n'
            '        || n.parent().unwrap().kind() != "comment"\n'
            "}\n"
        )
        self.assertEqual(
            self._sites({"doc/alpha.rs": text}),
            [
                'doc/alpha.rs:2: "call" (==)',
                'doc/alpha.rs:3: "identifier" (==)',
                'doc/alpha.rs:4: "comment" (!=)',
            ],
        )

    def test_03_matches_pattern_over_lines_with_its_guard_dropped(self) -> None:
        text = (
            "fn f(n: N) -> bool {\n"
            "    matches!(\n"
            "        n.kind(),\n"
            '        "call"\n'
            '            | "identifier" if n.flag("x")\n'
            "    )\n"
            "}\n"
        )
        self.assertEqual(
            self._sites({"doc/alpha.rs": text}),
            ['doc/alpha.rs:4: "call" (matches!)', 'doc/alpha.rs:5: "identifier" (matches!)'],
        )

    def test_04_match_arms_with_alternatives_and_guards(self) -> None:
        text = (
            "fn f(n: N) -> u8 {\n"
            "    match n.kind() {\n"
            '        "call"\n'
            '        | "identifier" => 1,\n'
            '        "comment" if n.at("x") => { 2 }\n'
            "        _ => 3,\n"
            "    }\n"
            "}\n"
        )
        self.assertEqual(
            self._sites({"doc/alpha.rs": text}),
            [
                'doc/alpha.rs:3: "call" (match)',
                'doc/alpha.rs:4: "identifier" (match)',
                'doc/alpha.rs:5: "comment" (match)',
            ],
        )

    def test_05_tuple_match_reads_only_the_kind_element(self) -> None:
        text = (
            "fn f(n: N, k: &str) -> u8 {\n"
            "    match (k, n.kind()) {\n"
            '        ("not_a_kind", "call") => 1,\n'
            "        _ => 2,\n"
            "    }\n"
            "}\n"
        )
        self.assertEqual(self._sites({"doc/alpha.rs": text}), ['doc/alpha.rs:3: "call" (match)'])

    def test_06_const_array_tested_with_contains(self) -> None:
        text = (
            'const KINDS: [&str; 2] = ["call", "identifier"];\n'
            'const OTHER: [&str; 1] = ["not_a_kind"];\n'
            "fn f(n: N) -> bool { KINDS.contains(&n.kind()) }\n"
        )
        self.assertEqual(
            self._sites({"doc/alpha.rs": text}),
            [
                'doc/alpha.rs:1: "call" (contains KINDS)',
                'doc/alpha.rs:1: "identifier" (contains KINDS)',
            ],
        )

    def test_07_local_bound_by_let_and_by_map(self) -> None:
        text = (
            "fn f(n: N, a: A) -> bool {\n"
            "    let kind = n.kind();\n"
            "    let parent = a.parent(n).map(|node| node.kind());\n"
            '    kind == "call" || matches!(parent, Some("identifier"))\n'
            "}\n"
        )
        self.assertEqual(
            self._sites({"doc/alpha.rs": text}),
            ['doc/alpha.rs:4: "call" (==)', 'doc/alpha.rs:4: "identifier" (matches!)'],
        )

    def test_08_ends_with_needs_a_kind_with_that_suffix(self) -> None:
        text = 'fn f(n: N) -> bool { n.kind().ends_with("declarator") }\n'
        self.assertEqual(
            self._sites({"doc/shared.rs": text}), ['doc/shared.rs:1: "declarator" (ends_with)']
        )
        self._assert_passes({"doc/shared.rs": text})
        self._assert_fails(
            {"doc/shared.rs": 'fn f(n: N) -> bool { n.kind().ends_with("nowhere") }\n'},
            'doc/shared.rs:1: "nowhere": tier 2: no kind ends with it',
        )

    def test_09_kind_parameter_is_checked_in_the_defining_file(self) -> None:
        # `alpha.rs` passes a kind to `shared.rs`'s `wraps`: its strings
        # are checked under the shared tier, where they are written.
        cfg = config(parameters=(GATE.KindParameter("doc/shared.rs", "wraps", "kind"),))
        files = {
            "doc/alpha.rs": "fn f(n: N) -> bool { super::shared::wraps(1, n.kind()) }\n",
            "doc/shared.rs": 'pub fn wraps(p: u8, kind: &str) -> bool { kind == "beta_only" }\n',
        }
        self._assert_passes(files, cfg)
        files["doc/shared.rs"] = 'pub fn wraps(p: u8, kind: &str) -> bool { kind == "nowhere" }\n'
        self._assert_fails(files, 'doc/shared.rs:1: "nowhere": tier 2', cfg=cfg)

    def test_10_kind_function_calls_resolve_like_kind_calls(self) -> None:
        cfg = config(
            language_files={"doc/alpha.rs": ("Alpha",), "doc/alpha_user.rs": ("Alpha",)},
            functions=(GATE.KindFunction("doc/alpha.rs", "kind"),),
        )
        files = {
            "doc/alpha.rs": "pub fn kind(c: &C, id: Id) -> &'static str {\n    c.node(id).kind()\n}\n",
            "doc/alpha_user.rs": (
                "use super::alpha::kind;\n"
                'fn f(c: &C, id: Id) -> bool { kind(c, id) == "beta_only" }\n'
            ),
        }
        self._assert_fails(files, 'doc/alpha_user.rs:2: "beta_only": tier 1', cfg=cfg)

    def test_11_tuple_local_strings_are_checked_at_their_binding(self) -> None:
        cfg = config(tuples=(GATE.KindTuple("doc/alpha.rs", "f", ("element",)),))
        text = (
            "fn f(n: N, m: N) -> bool {\n"
            '    let (element, role) = if m.flag() { ("call", 1) } else { ("beta_only", 2) };\n'
            "    n.kind() == element\n"
            "}\n"
        )
        self._assert_fails({"doc/alpha.rs": text}, 'doc/alpha.rs:2: "beta_only": tier 1', cfg=cfg)

    # -- offences by tier ----------------------------------------------

    def test_12_tier_1_string_of_another_language_is_an_offence(self) -> None:
        self._assert_fails(
            {"doc/alpha.rs": 'fn f(n: N) -> bool { n.kind() == "beta_only" }\n'},
            'doc/alpha.rs:1: "beta_only": tier 1: not a kind of Alpha',
        )

    def test_13_tier_1_set_accepts_a_kind_of_any_listed_language(self) -> None:
        cfg = config(language_files={"doc/alpha.rs": ("Alpha", "Beta")})
        self._assert_passes(
            {"doc/alpha.rs": 'fn f(n: N) -> bool { n.kind() == "beta_only" }\n'}, cfg
        )

    def test_14_tier_2_string_of_no_grammar_is_an_offence(self) -> None:
        self._assert_fails(
            {"doc/shared.rs": 'fn f(n: N) -> bool { matches!(n.kind(), "call" | "nowhere") }\n'},
            'doc/shared.rs:1: "nowhere": tier 2: not a kind of any of the 2 pinned grammars',
        )

    def test_15_hidden_rule_is_no_kind_and_error_is_one(self) -> None:
        self._assert_fails(
            {
                "doc/shared.rs": 'fn f(n: N) -> bool { n.kind() == "_hidden" || n.kind() == "ERROR" }\n'
            },
            'doc/shared.rs:1: "_hidden": tier 2',
        )

    def test_16_every_string_of_a_site_is_checked(self) -> None:
        # The dead arm the gate exists for: one good and one bad spelling.
        text = 'fn f(n: N) -> u8 {\n    match n.kind() {\n        "identifier" | "simple_identifier" => 1,\n        _ => 0,\n    }\n}\n'
        self._assert_fails({"doc/alpha.rs": text}, 'doc/alpha.rs:3: "simple_identifier": tier 1')

    # -- what is not scanned -------------------------------------------

    def test_17_comments_and_ordinary_strings_are_ignored(self) -> None:
        text = (
            '// n.kind() == "nowhere"\n'
            '/* matches!(n.kind(), "nowhere") */\n'
            '/// A doc comment: `n.kind() == "nowhere"`.\n'
            "fn f(n: N, s: &str) -> bool {\n"
            '    let message = "n.kind() == \\"nowhere\\"";\n'
            '    s == "nowhere" && n.name() == "nowhere" && n.kind() == "call"\n'
            "}\n"
        )
        self._assert_passes({"doc/alpha.rs": text})

    def test_18_inline_test_modules_are_ignored(self) -> None:
        for gate in ("#[cfg(test)]", '#[cfg(all(test, feature = "alpha"))]'):
            with self.subTest(gate=gate):
                text = (
                    'fn f(n: N) -> bool { n.kind() == "call" }\n'
                    f'{gate}\nmod tests {{\n    fn g(n: N) -> bool {{ n.kind() == "nowhere" }}\n}}\n'
                )
                self._assert_passes({"doc/alpha.rs": text})

    def test_19_test_only_files_are_not_scanned(self) -> None:
        # `alpha.rs` loads `alpha_tests.rs` under `cfg(test)`, which loads
        # `deeper.rs` with no gate of its own: both are test code. A
        # `#[path]` module under the gate is test code too.
        files = {
            "doc/alpha.rs": (
                "#[cfg(test)]\nmod alpha_tests;\n"
                '#[cfg(test)]\n#[path = "elsewhere.rs"]\nmod moved;\n'
            ),
            "doc/alpha/alpha_tests.rs": 'mod deeper;\nfn g(n: N) -> bool { n.kind() == "nowhere" }\n',
            "doc/alpha/alpha_tests/deeper.rs": 'fn h(n: N) -> bool { n.kind() == "nowhere" }\n',
            "doc/elsewhere.rs": 'fn h(n: N) -> bool { n.kind() == "nowhere" }\n',
        }
        self._assert_passes(files)

    def test_20_a_module_without_a_test_gate_is_scanned(self) -> None:
        files = {
            "doc/alpha.rs": "mod inner;\n",
            "doc/alpha/inner.rs": 'fn h(n: N) -> bool { n.kind() == "nowhere" }\n',
        }
        cfg = config(language_files={"doc/alpha.rs": ("Alpha",), "doc/alpha/inner.rs": ("Alpha",)})
        self._assert_fails(files, 'doc/alpha/inner.rs:1: "nowhere": tier 1', cfg=cfg)

    # -- what fails without a verdict on a string ----------------------

    def test_21_unresolved_shapes_are_reported(self) -> None:
        cases = {
            "a field": "fn f(n: N) -> S { S { kind: n.kind() } }\n",
            "a variable compare": "fn f(n: N, k: &str) -> bool { n.kind() == k }\n",
            "an unlisted callee": "fn f(n: N) -> bool { classify(n.kind()) }\n",
            "a method": "fn f(n: N, v: Vec<&str>) -> bool { v.contains(&n.kind()) }\n",
            "a non-literal affix": "fn f(n: N, s: &str) -> bool { n.kind().ends_with(s) }\n",
            "a local's later use": "fn f(n: N) -> V {\n    let kind = n.kind();\n    v.push(kind);\n    v\n}\n",
        }
        for name, text in cases.items():
            with self.subTest(case=name):
                line = 3 if name == "a local's later use" else 1
                self._assert_fails({"doc/alpha.rs": text}, f"doc/alpha.rs:{line}: unresolved")

    def test_22_unclassified_file_is_reported(self) -> None:
        self._assert_fails(
            {"doc/new.rs": "fn f() {}\n"},
            "doc/new.rs: unclassified: in neither LANGUAGE_FILES nor SHARED_FILES",
        )

    def test_23_listed_file_outside_the_scan_is_stale(self) -> None:
        # `_run` writes every listed file, so the scope leaves one out.
        cfg = config(scope=("doc/alpha.rs",))
        self._assert_fails({}, "doc/shared.rs: stale", cfg=cfg)

    def test_24_table_naming_a_missing_function_is_a_setup_error(self) -> None:
        cfg = config(parameters=(GATE.KindParameter("doc/shared.rs", "nothing", "kind"),))
        code, lines = self._run({}, cfg)
        self.assertEqual(code, 2, lines)
        self.assertTrue(any("functions named `nothing`" in line for line in lines), lines)

    def test_25_unknown_language_in_the_table_is_a_setup_error(self) -> None:
        cfg = config(language_files={"doc/alpha.rs": ("Gamma",)})
        code, lines = self._run({}, cfg)
        self.assertEqual(code, 2, lines)
        self.assertTrue(any("`Gamma`" in line for line in lines), lines)

    def test_26_missing_source_tree_is_an_error_not_a_pass(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            err = io.StringIO()
            with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
                code = GATE.main(["--root", tmp])
        self.assertEqual(code, 2)
        self.assertIn("is not a directory", err.getvalue())

    def test_27_offence_line_names_file_line_string_tier_and_languages(self) -> None:
        cfg = config(language_files={"doc/alpha.rs": ("Alpha", "Beta")})
        code, lines = self._run(
            {"doc/alpha.rs": 'fn f(n: N) -> bool {\n    n.kind() == "nowhere"\n}\n'}, cfg
        )
        self.assertEqual(code, 1)
        self.assertEqual(
            self._findings(lines),
            [f'{SRC}/doc/alpha.rs:2: "nowhere": tier 1: not a kind of Alpha, Beta'],
        )

    def test_28_a_pattern_binding_is_followed_into_its_guard_and_body(self) -> None:
        cases = {
            "matches! guard": (
                'fn f(n: N) -> bool { matches!(n.kind(), k if k == "nowhere") }\n',
                'doc/shared.rs:1: "nowhere": tier 2',
            ),
            "Option binding in a matches! guard": (
                "fn f(n: N, a: A) -> bool {\n"
                "    let parent = a.parent(n).map(|node| node.kind());\n"
                '    matches!(parent, Some(k) if k.ends_with("nowhere"))\n'
                "}\n",
                'doc/shared.rs:3: "nowhere": tier 2: no kind ends with it',
            ),
            "match arm guard": (
                'fn f(n: N) -> u8 {\n    match n.kind() {\n        k if k == "nowhere" => 1,\n        _ => 0,\n    }\n}\n',
                'doc/shared.rs:3: "nowhere": tier 2',
            ),
            "match arm body": (
                'fn f(n: N) -> bool {\n    match n.kind() {\n        "call" => true,\n        other => other == "nowhere",\n    }\n}\n',
                'doc/shared.rs:4: "nowhere": tier 2',
            ),
            "match arm body passing it on": (
                'fn f(n: N) -> u8 {\n    match n.kind() {\n        "call" => 1,\n        other => {\n            g(other)\n        }\n    }\n}\n',
                "doc/shared.rs:5: unresolved",
            ),
            "binding with a subpattern": (
                'fn f(n: N) -> bool { matches!(n.kind(), k @ ("call" | "block") if k != "nowhere") }\n',
                'doc/shared.rs:1: "nowhere": tier 2',
            ),
            "tuple element": (
                'fn f(n: N, s: &str) -> u8 {\n    match (s, n.kind()) {\n        ("x", k) if k == "nowhere" => 1,\n        _ => 0,\n    }\n}\n',
                'doc/shared.rs:3: "nowhere": tier 2',
            ),
        }
        for name, (text, expected) in cases.items():
            with self.subTest(case=name):
                self._assert_fails({"doc/shared.rs": text}, expected)

    def test_29_a_binding_that_is_not_the_kind_is_not_followed(self) -> None:
        # Element 0 of the tuple is not the kind value, so `x` is not one
        # either; a binding the arm never uses has nothing to check.
        text = (
            "fn f(n: N, s: &str) -> u8 {\n"
            "    match (s, n.kind()) {\n"
            '        (x, "call") if x == "not_a_kind" => 1,\n'
            "        _ => 0,\n"
            "    }\n"
            "}\n"
            'fn g(n: N) -> u8 { match n.kind() { "call" => 1, unused => 0 } }\n'
        )
        self._assert_passes({"doc/shared.rs": text})

    def test_30_a_renamed_import_of_a_kind_function_is_a_kind_value(self) -> None:
        cfg = config(
            language_files={"doc/alpha.rs": ("Alpha",), "doc/alpha_user.rs": ("Alpha",)},
            functions=(GATE.KindFunction("doc/alpha.rs", "kind"),),
        )
        definition = "pub fn kind(c: &C, id: Id) -> &'static str {\n    c.node(id).kind()\n}\n"
        cases = {
            "function alias": "use super::alpha::kind as node_kind;\n",
            "alias in a group": "use super::alpha::{self, kind as node_kind};\n",
            "module alias": "use super::alpha as syntax;\n",
            "glob import": "use super::alpha::*;\n",
        }
        for name, header in cases.items():
            call = {"module alias": "syntax::kind", "glob import": "kind"}.get(name, "node_kind")
            with self.subTest(case=name):
                files = {
                    "doc/alpha.rs": definition,
                    "doc/alpha_user.rs": (
                        f'{header}fn f(c: &C, id: Id) -> bool {{ {call}(c, id) == "beta_only" }}\n'
                    ),
                }
                self._assert_fails(files, 'doc/alpha_user.rs:2: "beta_only": tier 1', cfg=cfg)

    def test_31_contains_reads_the_array_in_scope_at_the_use(self) -> None:
        def two_modules(first: str, second: str, first_use: str = "n.kind()") -> str:
            return (
                "mod first {\n"
                f'    const KINDS: [&str; 1] = ["{first}"];\n'
                f"    fn f(n: N, s: &str) -> bool {{ KINDS.contains(&{first_use}) }}\n"
                "}\n"
                "mod second {\n"
                f'    const KINDS: [&str; 1] = ["{second}"];\n'
                "    fn f(n: N) -> bool { KINDS.contains(&n.kind()) }\n"
                "}\n"
            )

        self._assert_fails(
            {"doc/shared.rs": two_modules("comment", "no_such_kind")},
            'doc/shared.rs:6: "no_such_kind": tier 2',
        )
        reverse = two_modules("no_such_kind", "comment")
        self._assert_fails({"doc/shared.rs": reverse}, 'doc/shared.rs:2: "no_such_kind": tier 2')
        self.assertEqual(
            self._sites({"doc/shared.rs": reverse}),
            [
                'doc/shared.rs:2: "no_such_kind" (contains KINDS)',
                'doc/shared.rs:6: "comment" (contains KINDS)',
            ],
        )
        # The first array is no kind array at all: only the second is read.
        self._assert_passes({"doc/shared.rs": two_modules("not_a_kind", "comment", "s")})

    def test_32_contains_on_an_array_it_cannot_place_is_unresolved(self) -> None:
        # An inline module does not see its parent's items without a
        # `use`, which the gate does not follow; a block's item is not
        # seen outside the block.
        none = "no const or static array of this name declared around the use"
        cases = {
            "the parent module's array": (
                'const KINDS: [&str; 1] = ["comment"];\n'
                "mod inner {\n"
                "    use super::KINDS;\n"
                "    fn f(n: N) -> bool { KINDS.contains(&n.kind()) }\n"
                "}\n",
                4,
                none,
            ),
            "another function's array": (
                'fn g() { const KINDS: [&str; 1] = ["comment"]; }\n'
                "fn f(n: N) -> bool { KINDS.contains(&n.kind()) }\n",
                2,
                none,
            ),
            "an associated array": (
                "impl S {\n"
                '    const KINDS: [&str; 1] = ["comment"];\n'
                "    fn f(n: N) -> bool { KINDS.contains(&n.kind()) }\n"
                "}\n",
                3,
                none,
            ),
            "a qualified path": (
                'const KINDS: [&str; 1] = ["comment"];\n'
                "fn f(n: N) -> bool { other::KINDS.contains(&n.kind()) }\n",
                2,
                "a qualified path the gate does not follow",
            ),
        }
        for name, (text, line, reason) in cases.items():
            with self.subTest(case=name):
                self._assert_fails(
                    {"doc/shared.rs": text},
                    f"doc/shared.rs:{line}: unresolved: contains on `KINDS`, {reason}",
                )

    def test_33_an_inner_scope_array_shadows_an_outer_one(self) -> None:
        text = (
            'const KINDS: [&str; 1] = ["no_such_kind"];\n'
            "fn f(n: N) -> bool {\n"
            '    const KINDS: [&str; 1] = ["comment"];\n'
            "    KINDS.contains(&n.kind())\n"
            "}\n"
            "fn g(n: N) -> bool {\n"
            "    if n.flag() { KINDS.contains(&n.kind()) } else { false }\n"
            "}\n"
        )
        self.assertEqual(
            self._sites({"doc/shared.rs": text}),
            [
                'doc/shared.rs:1: "no_such_kind" (contains KINDS)',
                'doc/shared.rs:3: "comment" (contains KINDS)',
            ],
        )

    def test_34_cfg_alternatives_of_one_array_are_each_read(self) -> None:
        text = (
            '#[cfg(feature = "x")]\n'
            'const KINDS: [&str; 1] = ["comment"];\n'
            '#[cfg(not(feature = "x"))]\n'
            'const KINDS: [&str; 1] = ["no_such_kind"];\n'
            "fn f(n: N) -> bool { KINDS.contains(&n.kind()) }\n"
        )
        self._assert_fails({"doc/shared.rs": text}, 'doc/shared.rs:4: "no_such_kind": tier 2')


class RealRepository(unittest.TestCase):
    def test_gate_passes_on_this_repository(self) -> None:
        result = subprocess.run(
            [sys.executable, "-B", str(SCRIPT_SRC)],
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

    def test_gate_reads_every_kind_call_of_the_production_files(self) -> None:
        # A gate that skips a site is clean on any tree. Every `.kind()`
        # call of a scanned file must be a kind value the gate resolved.
        report = GATE.check(REPO_ROOT, GATE.CONFIG)
        self.assertEqual(report.errors, [])
        self.assertTrue(all(hit.resolved for hit in report.hits), report.findings)
        read = {(hit.rel, hit.line) for hit in report.hits}
        src = REPO_ROOT / SRC
        files, _ = GATE.scope_files(src, GATE.CONFIG.scope)
        test_only = GATE.test_only_files(files)
        calls = set()
        for path in files:
            if path.resolve() in test_only:
                continue
            rel = path.relative_to(src).as_posix()
            source = GATE.parse_source(path.read_text(encoding="utf-8"), rel)
            for match in re.finditer(r"\.kind\(\)", source.masked):
                calls.add((rel, source.line(match.start())))
        self.assertGreater(len(calls), 100)
        self.assertEqual(sorted(calls - read), [])

    def test_planted_offences_fail_in_both_tiers(self) -> None:
        # `function_definition` is a kind of other grammars but not of
        # Rust; `no_such_kind` is a kind of none.
        src = REPO_ROOT / SRC
        for rel, planted, tier in (
            (
                "documentation/collector/rust.rs",
                "function_definition",
                "tier 1: not a kind of Rust",
            ),
            ("documentation/forms.rs", "no_such_kind", "tier 2: not a kind of any of the"),
        ):
            with self.subTest(rel=rel):
                text = (src / rel).read_text(encoding="utf-8")
                line = text.count("\n") + 2
                text += f'\nfn planted(n: Node) -> bool {{ n.kind() == "{planted}" }}\n'
                report = GATE.check(REPO_ROOT, GATE.CONFIG, {rel: text})
                self.assertEqual(report.errors, [])
                added = set(report.findings) - set(GATE.check(REPO_ROOT, GATE.CONFIG).findings)
                self.assertEqual(len(added), 1, report.findings)
                self.assertTrue(
                    added.pop().startswith(f'{SRC}/{rel}:{line}: "{planted}": {tier}'),
                    report.findings,
                )


if __name__ == "__main__":
    unittest.main()
