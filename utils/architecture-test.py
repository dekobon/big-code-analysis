"""Exercise Cargo's dependency naming and package selection in an isolated workspace."""

import tempfile
import unittest
from pathlib import Path

from utils.architecture import AST, CLI, LIB, RULES, WEB, source_violations, violations


class ArchitectureTest(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        (self.root / "Cargo.toml").write_text(
            '[workspace]\nmembers = ["members/*"]\nresolver = "3"\n'
            f'[workspace.dependencies]\nrenamed = {{ package = "{CLI}", path = "members/{CLI}" }}\n'
        )
        for name in (AST, LIB, WEB, CLI, f"{LIB}-py", f"{LIB}-bench", "xtask"):
            self.member(name)

    def member(self, name, extra=""):
        path = self.root / "members" / name
        path.mkdir(parents=True, exist_ok=True)
        (path / "lib.rs").touch()
        (path / "Cargo.toml").write_text(
            f'[package]\nname = "{name}"\nversion = "0.1.0"\n'
            '[lib]\npath = "lib.rs"\n' + extra
        )

    def test_allowed_production_and_development_edges(self):
        self.member("xtask", "[dependencies]\nrenamed.workspace = true")
        self.member(LIB, f'[dependencies]\n{AST} = {{ path = "../{AST}" }}')
        self.member(WEB, "[dev-dependencies]\nrenamed.workspace = true")
        self.assertEqual(violations(self.root), [])

    def test_conditional_inherited_alias(self):
        self.member(
            AST,
            "[target.'cfg(windows)'.dependencies]\n"
            "renamed = { workspace = true, optional = true }",
        )
        self.assertEqual(
            violations(self.root), [f"{AST} -> {CLI}: forbidden workspace dependency"]
        )

    def test_tools_and_adapter_bypass(self):
        self.member(LIB, '[build-dependencies]\nxtask = { path = "../xtask" }')
        self.member(CLI, f'[dependencies]\n{AST} = {{ path = "../{AST}" }}')
        self.assertEqual(
            violations(self.root),
            sorted(
                [
                    f"{LIB} -> xtask: forbidden workspace dependency",
                    f"{CLI} -> {AST}: forbidden workspace dependency",
                ]
            ),
        )

    def test_inventory(self):
        (self.root / "members" / WEB).rename(self.root / "removed")
        self.member("another")
        self.assertEqual(
            violations(self.root),
            [
                f"missing workspace member: {WEB}",
                "unclassified workspace member: another",
            ],
        )

    def test_source_boundaries(self):
        self.assertIn("missing module: src/vcs/score", source_violations(self.root))
        for _, modules, _ in RULES:
            for module in modules:
                path = self.root / module / "mod.rs"
                path.parent.mkdir(parents=True)
                path.write_text(
                    '// die("error");\nconst SOURCE: &str = r#"println!(git)"#;'
                )
        self.assertEqual(source_violations(self.root), [])
        for module, code, rule in [
            (
                "src/vcs/score",
                "use super::{stats, git as backend};",
                "Git backend in scoring",
            ),
            ("src/metrics", "use std::io::stdout;", "terminal output in analysis"),
            ("src/spaces", "fn f() { dbg!(1); }", "terminal output in analysis"),
            (
                f"{CLI}/src/walk",
                "fn fail() { std::process::exit(1); }",
                "process exit in file processing",
            ),
        ]:
            path = self.root / module / "child.rs"
            path.write_text("\n" + code)
            self.assertEqual(
                source_violations(self.root), [f"{module}/child.rs:2: {rule}"]
            )
            path.unlink()
