#!/usr/bin/env python3
"""check-layering

Keep the lower layers of ``big-code-analysis-ast`` below its
``documentation`` module (#1654).

The parse-side modules (``node``, ``roles``, ``checker``,
``lang_helpers``), the work kernel (``work``), the source vocabulary
(``source``) and the recognition rules (``recognition``) serve the
released metrics. ``documentation`` builds on them. When one of them
imports ``documentation`` back, the crate has a module cycle. Rust
compiles such a cycle without complaint, so nothing else notices one
coming back.

Rule 1, no upward dependency. A file of the lower layers must not name
the module ``documentation``. The lower layers are ``node.rs``,
``node/**``, ``roles/**``, ``checker.rs``, ``checker/**``,
``lang_helpers.rs``, ``lang_helpers/**``, ``work.rs``, ``work/**``,
``source.rs``, ``source/**``, ``recognition.rs`` and ``recognition/**``,
under ``big-code-analysis-ast/src``. A name is any of:

* ``crate::documentation`` or ``$crate::documentation``;
* a ``crate::{…}`` or ``$crate::{…}`` group, on one line or several, one
  of whose top-level members is ``documentation`` or begins with
  ``documentation::``;
* a chain of ``super::`` followed by ``documentation`` or by such a
  group. A chain that reaches the crate root names the module directly:
  a file directly under ``src/`` reaches the root with one ``super::``, a
  file one directory down with two, and so on (``foo/mod.rs`` counts as
  ``foo.rs``). A shorter chain counts too. ``checker.rs`` imports the
  crate root with ``use crate::*;``, so in ``checker/php.rs``,
  ``super::documentation`` is the module as well, and no lower-layer
  module has a child of that name;
* a bare ``documentation::`` path, for the same reason: ``checker/*.rs``
  imports ``checker`` with ``use super::*;``, which carries the root's
  names.

Test modules are not exempt: a test that imports ``documentation`` from
a lower layer is still part of the cycle.

Rule 2, allow-lists for the two lowest layers. Every ``crate::<segment>``
and ``$crate::<segment>`` (members of a brace group included) and every
``super::`` chain that reaches the root must name an allowed module. In
``work.rs`` and ``work/**`` the allowed modules are ``observation`` and
``work``. In ``source.rs`` and ``source/**`` they are ``observation``,
``work``, ``node`` and ``source``. Rule 2 skips each item that a
``#[cfg(test)]`` or ``#[cfg(all(test, …))]`` attribute gates, at any
depth, from the attribute to the item's ``;`` or closing ``}``, because
the test modules of these files parse sources. A ``const``, ``static``,
``use``, ``type`` or ``extern crate`` item ends at its first ``;``
outside every bracket, so a brace pair in its value does not end it
early. Code after a test item is read again. The item's end is found with comments and literals masked,
so a brace inside one does not move it.

Scope and limits. The scan reads lines, not tokens. It skips a line
whose first non-blank characters are ``//``, which covers doc comments.
It does not skip block comments, string literals or trailing comments,
so a name in one of those is reported. Reporting too much is safe here,
and no such case exists in the tree.

Output: one line per violation, ``path:line: <rule>: <text>``, and exit
status 1. A clean tree prints nothing and exits 0. A missing source tree,
or one that holds no ``.rs`` file, exits 2.

Run with:
    python3 utils/check-layering.py [--root DIR]
"""

from __future__ import annotations

import argparse
import bisect
import pathlib
import re
import sys

# `parents[1]`, not `parent`: these gates live in `utils/` but every
# path they read is anchored at the repository root.
REPO_ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO_ROOT / "utils"))

import role_tables as rt  # noqa: E402

SRC = pathlib.PurePosixPath("big-code-analysis-ast/src")

UPWARD = "upward-dependency"
ALLOW_LIST = "allow-list"

FORBIDDEN = "documentation"

# Module name -> whether it is a lower layer. A file belongs to the
# module named by its first path component under `src/` (`node.rs`,
# `node/…`).
LOWER_MODULES = frozenset(
    {"node", "roles", "checker", "lang_helpers", "work", "source", "recognition"}
)

ALLOWED = {
    "work": frozenset({"observation", "work"}),
    "source": frozenset({"observation", "work", "node", "source"}),
}

TEST_ATTR = re.compile(
    r"#\[\s*cfg\(\s*(?:test|all\(\s*test\b[^\[\]]*?\))\s*\)\s*\](?:\s*#\[[^\]]*\])*"
)
# An item that ends in a `;` and may hold a brace pair before it: a
# `const` (not a `const fn`), a `static`, a `use`, a `type` alias or an
# `extern crate`, after an optional visibility.
SEMICOLON_ITEM = re.compile(
    r"\s*(?:pub\s*(?:\([^()]*\)\s*)?)?"
    r"(?:const\b(?!\s*(?:fn|unsafe|async|extern)\b)|static\b|use\b|type\b|extern\s+crate\b)"
)
CRATE_ROOT = re.compile(r"(?<![\w$])(?:\$crate|crate)\s*::")
SUPER_CHAIN = re.compile(r"(?<![\w$])((?:super\s*::\s*)+)")
BARE_PATH = re.compile(r"(?<![\w:$.])documentation\s*::")
SEGMENT = re.compile(r"\s*(\*|[A-Za-z_]\w*)")


def module_of(rel: pathlib.PurePosixPath) -> str:
    """The top-level module a file under `src/` belongs to."""
    first = rel.parts[0]
    return first[: -len(".rs")] if len(rel.parts) == 1 and first.endswith(".rs") else first


def depth_of(rel: pathlib.PurePosixPath) -> int:
    """How many `super::` reach the crate root from the top of `rel`."""
    parts = list(rel.parts)
    if parts[-1] == "mod.rs":
        parts.pop()
    return len(parts)


def _line_starts(text: str) -> list[int]:
    starts = [0]
    pos = text.find("\n")
    while pos != -1:
        starts.append(pos + 1)
        pos = text.find("\n", pos + 1)
    return starts


def _skip_trivia(code: str, i: int) -> int:
    """Index of the first character at or after `i` that is not blank or a comment."""
    n = len(code)
    while i < n:
        if code[i].isspace():
            i += 1
        elif code.startswith("//", i):
            nl = code.find("\n", i)
            i = n if nl == -1 else nl
        elif code.startswith("/*", i):
            end = code.find("*/", i + 2)
            i = n if end == -1 else end + 2
        else:
            break
    return i


def group_members(code: str, brace: int) -> list[tuple[int, str]]:
    """`(offset, first segment)` of each top-level member of the group at `brace`."""
    members: list[tuple[int, str]] = []
    depth = 0
    i = brace
    n = len(code)
    expect_member = False
    while i < n:
        ch = code[i]
        if code.startswith("//", i) or code.startswith("/*", i):
            i = _skip_trivia(code, i)
            continue
        if ch == "{":
            depth += 1
            if depth == 1:
                expect_member = True
                i += 1
                continue
        elif ch == "}":
            depth -= 1
            if depth == 0:
                break
        elif ch == "," and depth == 1:
            expect_member = True
            i += 1
            continue
        if expect_member and depth == 1:
            start = _skip_trivia(code, i)
            match = SEGMENT.match(code, start)
            if match is not None:
                members.append((match.start(1), match.group(1)))
            expect_member = False
            i = start
            continue
        i += 1
    return members


def _named(code: str, after: int) -> list[tuple[int, str]]:
    """`(offset, segment)` pairs a root path names, starting at index `after`."""
    start = _skip_trivia(code, after)
    if start < len(code) and code[start] == "{":
        return group_members(code, start)
    match = SEGMENT.match(code, start)
    return [] if match is None else [(match.start(1), match.group(1))]


def _item_end(masked: str, i: int) -> int:
    """Index just after the item that starts at `i`. An item that ends in
    a `;` (`SEMICOLON_ITEM`) ends at its first `;` outside every `(…)`,
    `[…]` and `{…}`; any other item at its first `;` or at the `}` that
    closes its first `{`, outside any `(…)` or `[…]`."""
    depth = 0
    n = len(masked)
    if SEMICOLON_ITEM.match(masked, i):
        while i < n:
            ch = masked[i]
            if ch in "([{":
                depth += 1
            elif ch in ")]}":
                depth -= 1
                if depth < 0:
                    return i
            elif depth == 0 and ch == ";":
                return i + 1
            i += 1
        return n
    while i < n:
        ch = masked[i]
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth -= 1
        elif depth == 0 and ch == ";":
            return i + 1
        elif depth == 0 and ch == "{":
            level = 0
            for j in range(i, n):
                if masked[j] == "{":
                    level += 1
                elif masked[j] == "}":
                    level -= 1
                    if level == 0:
                        return j + 1
            return n
        i += 1
    return n


def test_item_spans(code: str) -> list[tuple[int, int]]:
    """`(start, end)` of each item that a `#[cfg(test)]` or
    `#[cfg(all(test, …))]` attribute gates, at any depth. Comments and
    literals are masked first, so a brace in one does not move an end."""
    masked = rt.mask_dead(code)
    spans = []
    for match in TEST_ATTR.finditer(masked):
        if spans and match.start() < spans[-1][1]:
            continue
        spans.append((match.start(), _item_end(masked, match.end())))
    return spans


def scan_text(rel: pathlib.PurePosixPath, text: str) -> list[tuple[int, str, str]]:
    """`(line number, rule, line text)` for each violation in one file."""
    module = module_of(rel)
    if module not in LOWER_MODULES:
        return []
    allowed = ALLOWED.get(module)
    lines = text.split("\n")
    code = "\n".join("" if line.lstrip().startswith("//") else line for line in lines)
    starts = _line_starts(code)
    tests = test_item_spans(code) if allowed is not None else []

    def in_test(offset: int) -> bool:
        return any(start <= offset < end for start, end in tests)

    depth = depth_of(rel)
    # Segments a path names at the crate root, and segments named after a
    # `super::` chain too short to reach it.
    roots: list[tuple[int, str]] = []
    nested: list[tuple[int, str]] = []
    for match in CRATE_ROOT.finditer(code):
        roots.extend(_named(code, match.end()))
    for match in SUPER_CHAIN.finditer(code):
        reaches_root = match.group(1).count("super") >= depth
        (roots if reaches_root else nested).extend(_named(code, match.end()))

    found: dict[tuple[int, str], str] = {}

    def report(offset: int, rule: str) -> None:
        index = bisect.bisect_right(starts, offset) - 1
        found.setdefault((index + 1, rule), lines[index].strip())

    for offset, segment in roots + nested:
        if segment == FORBIDDEN:
            report(offset, UPWARD)
    for offset, segment in roots:
        if allowed is not None and segment not in allowed and not in_test(offset):
            report(offset, ALLOW_LIST)
    for match in BARE_PATH.finditer(code):
        report(match.start(), UPWARD)
    return [(line, rule, shown) for (line, rule), shown in sorted(found.items())]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument(
        "--root",
        type=pathlib.Path,
        default=REPO_ROOT,
        help="repository root to check (default: this script's repository)",
    )
    args = parser.parse_args(argv)
    src = args.root / SRC
    if not src.is_dir():
        print(f"check-layering: error: {src} is not a directory", file=sys.stderr)
        return 2
    files = sorted(src.rglob("*.rs"))
    if not files:
        print(f"check-layering: error: no .rs file under {src}", file=sys.stderr)
        return 2
    violations = []
    for path in files:
        rel = pathlib.PurePosixPath(path.relative_to(src).as_posix())
        for line, rule, shown in scan_text(rel, path.read_text(encoding="utf-8")):
            violations.append(f"{SRC / rel}:{line}: {rule}: {shown}")
    for violation in violations:
        print(violation)
    return 1 if violations else 0


if __name__ == "__main__":
    sys.exit(main())
