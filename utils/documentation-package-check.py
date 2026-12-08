#!/usr/bin/env python3
"""Compile AST test-support with nothing from the checkout outside its package.

Fallback when unpublished grammar dependencies prevent cargo package verification.
Copies the AST crate's tracked sources (plus current edits), the grammar crates it
depends on by path, and `Cargo.lock` to a temporary directory, under a generated
single-member workspace manifest that keeps the root's shared tables. A file the
crate reads from anywhere else in the checkout (the documentation fixtures, a
README, another crate) is therefore absent, as it is from a published package.
Runs all-features check and rustdoc. --baseline REV substitutes only the old
documentation helper and passes only when its external fixture include is what
fails. This does not verify registry resolution or Cargo's normalized package
manifest.
"""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib

PACKAGE = "big-code-analysis-ast"
# Root manifest tables the member inherits through `workspace = true`.
SHARED_TABLES = ("[workspace.package]", "[workspace.dependencies]", "[workspace.lints", "[profile")
HELPER = "big-code-analysis-ast/src/test_support/documentation.rs"
FIXTURES = "tests/fixtures/documentation"


def grammar_dirs(root_manifest: str) -> list[str]:
    """The grammar crates the AST crate depends on by path: every path entry in
    the root `[workspace.dependencies]`."""
    dependencies = tomllib.loads(root_manifest)["workspace"]["dependencies"]
    return sorted(
        str(Path(dependency["path"]))
        for dependency in dependencies.values()
        if isinstance(dependency, dict) and "path" in dependency
    )


def workspace_manifest(root_manifest: str, grammars: list[str]) -> str:
    """Return a one-member workspace manifest carrying the root's shared tables."""
    kept, keep = [], False
    for line in root_manifest.splitlines():
        if line.startswith("["):
            keep = line.startswith(SHARED_TABLES)
        if keep:
            kept.append(line)
    return "\n".join(
        [
            "[workspace]",
            'resolver = "3"',
            f'members = ["{PACKAGE}"]',
            # Each grammar crate carries its own `[workspace]` table, as at the root.
            "exclude = [" + ", ".join(f'"{grammar}"' for grammar in grammars) + "]",
            "",
            *kept,
            "",
        ]
    )


def copy_tracked(root: Path, isolated: Path, grammars: list[str]) -> None:
    """Copy the tracked files of the package and its grammar dependencies."""
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "--", PACKAGE, *grammars, "Cargo.lock"], cwd=root
    ).split(b"\0")
    for raw in files:
        if not raw:
            continue
        relative = Path(os.fsdecode(raw))
        source = root / relative
        if not source.is_file():
            continue
        target = isolated / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", help="revision whose documentation helper must fail to compile")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    with tempfile.TemporaryDirectory(prefix="bca-documentation-package-") as directory:
        isolated = Path(directory)
        root_manifest = (root / "Cargo.toml").read_text()
        grammars = grammar_dirs(root_manifest)
        copy_tracked(root, isolated, grammars)
        (isolated / "Cargo.toml").write_text(workspace_manifest(root_manifest, grammars))
        if (isolated / FIXTURES).exists():
            raise SystemExit(f"isolation copied {FIXTURES}")
        if args.baseline:
            old = subprocess.check_output(["git", "show", f"{args.baseline}:{HELPER}"], cwd=root)
            (isolated / HELPER).write_bytes(old)
        env = {**os.environ, "CARGO_TARGET_DIR": str(root / "target/documentation-package-check"),
               "RUSTDOCFLAGS": "-D warnings"}
        # `--locked` would refuse the lock file a one-member workspace prunes. The
        # versions stay the copied lock's, because the member's graph is a subset
        # of it and cargo keeps locked entries; `--offline` only stops fetching.
        for action in ("check", "doc"):
            command = ["cargo", action, "--offline", "-p", PACKAGE, "--all-features"]
            command += ["--lib"] if action == "check" else ["--no-deps"]
            print("+", " ".join(command), flush=True)
            result = subprocess.run(command, cwd=isolated, env=env, capture_output=True, text=True)
            sys.stderr.write(result.stderr)
            if args.baseline:
                if result.returncode and FIXTURES in result.stderr and "couldn't read" in result.stderr:
                    print(f"baseline {args.baseline}: the fixture include fails outside the checkout")
                    return 0
                if result.returncode:
                    print(f"baseline {args.baseline}: failed for another reason", file=sys.stderr)
                    return 1
                continue
            if result.returncode:
                return result.returncode
        if args.baseline:
            print(f"baseline {args.baseline}: compiled, so the check cannot tell a fixture include apart",
                  file=sys.stderr)
            return 1
    print(f"{PACKAGE}: check and rustdoc pass with nothing outside the package")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
