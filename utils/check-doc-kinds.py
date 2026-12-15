#!/usr/bin/env python3
"""check-doc-kinds

Every node-kind string the documentation collector compares with a
``kind()`` result must be a kind that a pinned grammar emits (#1654,
ARCH-6). When a grammar bump renames a kind, such a comparison becomes
false and nothing reports it. This gate reports it instead.

The rule has two tiers, and nothing in the Rust sources marks a string:

- Tier 1. A file that belongs to one language, or to a fixed small set
  of languages, is listed in ``LANGUAGE_FILES`` with those languages. A
  kind string in it must be a kind of at least one of them.
- Tier 2. A file that many languages share is listed in
  ``SHARED_FILES``. A kind string in it must be a kind of at least one
  pinned grammar.

Every scanned file must be in exactly one of the two lists, so a new
file fails the gate until it is classified. A listed file that is not
scanned is reported as stale.

Kinds. A grammar's kinds are read from its generated
``languages/language_<lang>.rs`` through ``role_tables.parse_enum``:
every string that a ``Lang::Variant => "kind"`` arm maps to, named or
anonymous, whose id the ``<LANG>_KIND_FLAGS`` sidecar marks visible,
plus ``ERROR``. An id that is not visible is a hidden ``_rule``, a
supertype, an auxiliary ``_repeatN`` / ``_tokenN`` symbol or the end
symbol. Tree-sitter never puts one in a tree, so ``node.kind()`` never
returns its name (``docs/development/grammar_dispatch.md`` §2). An alias
is a visible id of its own and is included. ``ERROR`` is the generator's
sentinel, which has no flags entry, and is what ``kind()`` returns for a
recovered node. A missing node has the kind of the token it stands for,
which is already in the set.

Scope. Non-test Rust code in ``documentation.rs`` and under
``documentation/`` of ``big-code-analysis-ast/src``, and the
``lang_helpers`` modules that ``lang_helpers.rs`` says only the source
documentation view reads (``HELPER_SCOPE``). A file that only a
``#[cfg(test)]`` or ``#[cfg(all(test, …))]`` ``mod x;`` loads, directly
or through another such file, is test code and is not scanned. Neither
is an inline test module. Comments and string and char literals are
masked before the scan, so a ``kind()`` inside one is not read.

Kind values. Each ``.kind()`` call, and each call of a function that
``KIND_FUNCTIONS`` lists, is a kind value. A call of such a function is
read under its own name in its file, under any name a ``use`` binds to
it (``kind as node_kind``, a glob of its module), and through its
module's name or any name a ``use`` binds to the module
(``syntax::kind``, ``elixir_syntax::kind``). A kind value is resolved
when it is:

- compared with ``==`` or ``!=``, in either operand order, to a string
  literal;
- the first argument of ``matches!``: the strings of the pattern;
- the scrutinee of a ``match``, alone or as an element of a tuple: the
  strings of each arm's pattern, or of that tuple element, over any
  number of lines and ``|`` alternatives;
- the argument of ``NAME.contains(&…)``, where ``NAME`` is a ``const`` or
  ``static`` array that the innermost block or module around the use
  declares, searched outwards up to the enclosing inline ``mod`` or the
  file: the strings of the array, and of each ``cfg`` alternative
  declared beside it. An imported, qualified or associated name is
  reported as unresolved;
- the receiver of ``ends_with`` or ``starts_with`` with a string
  literal: some kind must end or start with it;
- bound by ``let`` to a local, or through ``.map(|n| n.kind())`` to an
  optional local: each later use of the local in its block must resolve
  in turn;
- passed to a parameter that ``KIND_PARAMETERS`` lists: each use of the
  parameter in that function must resolve in turn, under the tier of the
  file that defines the function;
- the tail of a function that ``KIND_FUNCTIONS`` lists;
- compared with a local that ``KIND_TUPLES`` lists: the strings that the
  tuple binding gives the local are checked at the binding.

A name that the pattern of ``matches!`` or of a ``match`` arm binds
(``k``, ``Some(k)``, ``k @ (…)``, the kind's element of a tuple arm) is
the kind value too: each use of it in the guard (``if …``) and the arm
body must resolve in turn, as a ``let`` local's does. A tuple arm that
binds the whole tuple to one name is reported as unresolved. Any other
use is reported as unresolved and fails the gate. The three tables name
a file and a function, never a string.

Limits. The scan reads text, not types: it treats every ``.kind()`` as
a node kind. A pattern name is read as a binding unless it starts with a
capital letter, so a lower-case constant in a pattern is followed as if
it were one. A local is tracked through ``let`` bindings and pattern
bindings only, so a local shadowed by a closure parameter (``|kind|``)
or an ``if let`` binding is still read as the kind value. A kind that
reaches a comparison by any other path (a struct field, a collection, a
return value) is reported as unresolved, not followed.

Output: one line per offence, ``path:line: "string": tier N: …`` with
the languages checked, and one line per unresolved value, unclassified
file and stale list entry. The exit status is 1 if there is any of
them, 2 on a setup error (no source tree, no grammar, a table that names
a missing function), and 0 otherwise. A summary goes to stderr.
``--list`` prints every site with its tier and the grammars that emit
the string; ``--hits`` prints every kind value with the shape that
resolved it.

Run with:
    python3 utils/check-doc-kinds.py [--root DIR] [--list] [--hits]
"""

from __future__ import annotations

import argparse
import bisect
import json
import pathlib
import re
import sys
from dataclasses import dataclass, field

UTILS_DIR = pathlib.Path(__file__).resolve().parent
REPO_ROOT = UTILS_DIR.parent
sys.path.insert(0, str(UTILS_DIR))

import role_tables as rt  # noqa: E402

SRC = pathlib.PurePosixPath("big-code-analysis-ast/src")


@dataclass(frozen=True)
class KindParameter:
    """A parameter that receives a kind value: ``function`` is ``name``
    for a free function or ``Type::name`` for an associated one."""

    file: str
    function: str
    parameter: str


@dataclass(frozen=True)
class KindFunction:
    """A function whose result is a kind value."""

    file: str
    function: str


@dataclass(frozen=True)
class KindTuple:
    """Locals that a tuple ``let`` binds to kind strings, compared with a
    kind value later in the function."""

    file: str
    function: str
    names: tuple[str, ...]


@dataclass(frozen=True)
class Config:
    scope: tuple[str, ...]
    language_files: dict[str, tuple[str, ...]]
    shared_files: tuple[str, ...]
    parameters: tuple[KindParameter, ...] = ()
    functions: tuple[KindFunction, ...] = ()
    tuples: tuple[KindTuple, ...] = ()


# Paths under `big-code-analysis-ast/src`. A path ending in `/` is a
# directory, read recursively.
SCOPE = ("documentation.rs", "documentation/")

# `lang_helpers.rs` says of these two modules that only the source
# documentation view reads them: the collector, and for `shdoc` also the
# Bash arms of `recognition.rs`, which `SourceProfileRules` runs for
# the collector alone. The scope follows who reads them, so both stay in
# it.
# Neither compares a kind string today; they are scanned so that a later
# one is checked.
HELPER_SCOPE = (
    "lang_helpers/shdoc.rs",
    "lang_helpers/shdoc/",
    "lang_helpers/tcl_scan.rs",
    "lang_helpers/tcl_scan/",
)

_C_FAMILY = ("C", "Cpp", "Mozcpp", "Objc")
_TCL_FAMILY = ("Tcl", "Irules")

# Tier 1: each file with the `LANG` variants its code is reached for.
# The evidence for each entry is in the comment above its group.
LANGUAGE_FILES: dict[str, tuple[str, ...]] = {
    # `elixir_attributes` runs only under `Profile::Elixir`
    # (`collect_typed`); `body` and `syntax` serve it alone.
    "documentation/collector/elixir.rs": ("Elixir",),
    "documentation/collector/elixir/body.rs": ("Elixir",),
    "documentation/collector/elixir/syntax.rs": ("Elixir",),
    # `irules_register`, `irules_body_assessment`, `irules_unbound` and
    # `irules_continued_middle` run only under `Profile::Irules`.
    "documentation/collector/irules.rs": ("Irules",),
    "documentation/collector/irules/body.rs": ("Irules",),
    "documentation/collector/irules/command.rs": ("Irules",),
    "documentation/collector/irules/leading.rs": ("Irules",),
    "documentation/collector/irules/registration.rs": ("Irules",),
    "documentation/collector/irules/unbound.rs": ("Irules",),
    # `pod_node` runs only under `Profile::Pod`, and `pod_end` and
    # `pod_pending_text` act only under it; `pod_doubt` is fed by
    # `pod_node`, and `pod_format` and `pod_literal` serve `pod_doubt`.
    "documentation/collector/pod.rs": ("Perl",),
    "documentation/collector/pod_doubt.rs": ("Perl",),
    "documentation/collector/pod_format.rs": ("Perl",),
    "documentation/collector/pod_literal.rs": ("Perl",),
    # `python_string` runs only under `Profile::Python`; the rest acts
    # on a `FragmentForm::Literal`, which only it creates.
    # `text::python::render` is called from there alone.
    "documentation/collector/python.rs": ("Python",),
    "documentation/text/python.rs": ("Python",),
    # `rust_carrier` runs from `rust_attribute`, only under
    # `Profile::Rust`; `rust_content` reads its attribute drafts. The
    # `text::rust` renderer is called from `rust_content` and from
    # `comments::render` under `Profile::Rust`.
    "documentation/collector/rust.rs": ("Rust",),
    "documentation/text/rust.rs": ("Rust",),
    "documentation/text/rust/literal.rs": ("Rust",),
    # `Reading::enter` and `leave` run only under `Profile::Shdoc`; the
    # other methods answer the defaults while no Bash scan is open. The
    # helpers read `roles::bash` and are called from `recognition.rs`
    # under `LANG::Bash` and from `collector/shdoc.rs`.
    "documentation/collector/shdoc.rs": ("Bash",),
    "lang_helpers/shdoc.rs": ("Bash",),
    "lang_helpers/shdoc/scan.rs": ("Bash",),
    "lang_helpers/shdoc/scan/forms.rs": ("Bash",),
    # `ruff_enter`, `ruff_procedure` and `ruff_pending_forms` run only
    # under `Profile::Ruff`; `preamble` serves `tcl.rs` alone.
    "documentation/collector/tcl.rs": ("Tcl",),
    "documentation/collector/tcl/nested.rs": ("Tcl",),
    "documentation/collector/tcl/preamble.rs": ("Tcl",),
    # `declarations` answers only for `Profile::Ruff` and
    # `Profile::Irules`; `tcl_rows` is read by `tcl.rs`, `tcl/preamble.rs`
    # and `irules.rs`; `tcl_scan` is the command scan of both collectors.
    "documentation/collector/tcl/hidden.rs": _TCL_FAMILY,
    "documentation/collector/tcl_rows.rs": _TCL_FAMILY,
    "lang_helpers/tcl_scan.rs": _TCL_FAMILY,
    "lang_helpers/tcl_scan/machine.rs": _TCL_FAMILY,
    # The search behind a recovery node, started from `pod.rs` and
    # `tcl/hidden.rs`.
    "documentation/collector/unread.rs": ("Perl", *_TCL_FAMILY),
    # Names are inserted by the Doxygen projections alone
    # (`index_name`, `index_recovered_name`) and resolved by
    # `named_document` under `Profile::Doxygen`.
    "documentation/names.rs": _C_FAMILY,
    "documentation/names/grammar.rs": _C_FAMILY,
    "documentation/names/tokens.rs": _C_FAMILY,
}

# Tier 2: the walk, the projections of many profiles, and the
# language-neutral index, text and streaming layers.
SHARED_FILES = (
    "documentation.rs",
    "documentation/budget.rs",
    "documentation/byte_scan.rs",
    "documentation/canonical.rs",
    "documentation/collector.rs",
    "documentation/collector/assembly.rs",
    "documentation/collector/projections.rs",
    "documentation/collector/qualifications.rs",
    "documentation/content.rs",
    "documentation/forms.rs",
    "documentation/index.rs",
    "documentation/options.rs",
    "documentation/ordering.rs",
    "documentation/owner_sets.rs",
    "documentation/owners.rs",
    "documentation/qualifications.rs",
    "documentation/recognition.rs",
    "documentation/render_probe.rs",
    "documentation/source.rs",
    "documentation/streaming.rs",
    "documentation/streaming/markers.rs",
    "documentation/streaming/positional.rs",
    "documentation/text.rs",
    "documentation/text/cleanup.rs",
    "documentation/text/comments.rs",
    "documentation/text/literals.rs",
    "documentation/text/source_cursor.rs",
    # Outside the scope: listed for `conditional_kind` below, which the
    # collector calls for every profile.
    "recognition.rs",
)

KIND_PARAMETERS = (
    KindParameter("documentation/collector.rs", "is_wrapper", "kind"),
    KindParameter("documentation/collector.rs", "fields_needed", "kind"),
    KindParameter("documentation/collector.rs", "transparent_doc_context", "kind"),
    KindParameter("documentation/forms.rs", "slot_candidate", "kind"),
    KindParameter("documentation/collector/pod_literal.rs", "Quote::of", "kind"),
    KindParameter("recognition.rs", "conditional_kind", "kind"),
)

KIND_FUNCTIONS = (KindFunction("documentation/collector/elixir/syntax.rs", "kind"),)

KIND_TUPLES = (
    KindTuple(
        "documentation/collector/projections.rs",
        "php_single_name",
        ("element_kind", "name_kind"),
    ),
)

CONFIG = Config(
    scope=SCOPE + HELPER_SCOPE,
    language_files=LANGUAGE_FILES,
    shared_files=SHARED_FILES,
    parameters=KIND_PARAMETERS,
    functions=KIND_FUNCTIONS,
    tuples=KIND_TUPLES,
)

# ---------------------------------------------------------------------------
# Text
# ---------------------------------------------------------------------------

IDENT = r"[A-Za-z_][A-Za-z0-9_]*"
IDENT_CHARS = frozenset("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_")
OPEN = frozenset("([{")
CLOSE = frozenset(")]}")
# How far back a left-context pattern may reach.
WINDOW = 400

KIND_CALL_RE = re.compile(r"\.\s*kind\s*\(\s*\)")
FN_RE = re.compile(r"\bfn\s+(" + IDENT + r")")
IMPL_RE = re.compile(r"\bimpl\b")
LET_RE = re.compile(r"\blet\s+(?:mut\s+)?(" + IDENT + r")\s*(?::[^=;{}]*)?=\s*\Z")
MAP_RE = re.compile(r"\.\s*map\s*\(\s*\|\s*(" + IDENT + r")\s*\|\s*\Z")
CONTAINS_RE = re.compile(r"(" + IDENT + r")\s*\.\s*contains\s*\(\s*&\s*\Z")
MATCHES_RE = re.compile(r"\bmatches!\s*\(\s*\Z")
MATCH_RE = re.compile(r"\bmatch\s*\Z")
AFFIX_RE = re.compile(r"\.\s*(ends_with|starts_with)\s*\(")
CALLEE_RE = re.compile(r"((?:" + IDENT + r"\s*::\s*)*" + IDENT + r")\s*\Z")
TEST_CFG = r"#\[\s*cfg\(\s*(?:test|all\(\s*test\b[^\[\]]*?\))\s*\)\s*\]"
TEST_MOD_RE = re.compile(
    TEST_CFG + r"\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+" + IDENT + r"\s*\{"
)
MOD_DECL_RE = re.compile(
    r"((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?\bmod\s+(" + IDENT + r")\s*([;{])"
)
PATH_ATTR_RE = re.compile(r'#\[\s*path\s*=\s*"([^"]*)"\s*\]')


def skip_ws(m: str, i: int) -> int:
    n = len(m)
    while i < n and m[i].isspace():
        i += 1
    return i


def skip_ws_back(m: str, i: int) -> int:
    while i >= 0 and m[i].isspace():
        i -= 1
    return i


def close_of(m: str, i: int) -> int:
    """Index just after the bracket that closes the one at ``i``."""
    depth = 0
    for j in range(i, len(m)):
        if m[j] in OPEN:
            depth += 1
        elif m[j] in CLOSE:
            depth -= 1
            if depth == 0:
                return j + 1
    return len(m)


def open_of(m: str, i: int) -> int:
    """Index of the bracket that opens the one that closes at ``i``."""
    depth = 0
    for j in range(i, -1, -1):
        if m[j] in CLOSE:
            depth += 1
        elif m[j] in OPEN:
            depth -= 1
            if depth == 0:
                return j
    return -1


def skip_angles(m: str, i: int) -> int:
    """Index just after the ``>`` that closes the ``<`` at ``i``."""
    depth = 0
    while i < len(m):
        if m[i] == "<":
            depth += 1
        elif m[i] == ">" and m[i - 1] not in "-=":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return i


def split_top(m: str, a: int, b: int, sep: str, angles: bool = False) -> list[tuple[int, int]]:
    """Spans of ``m[a:b]`` between the separators at bracket depth 0."""
    if not m[a:b].strip():
        return []
    parts = []
    depth = 0
    start = a
    for i in range(a, b):
        c = m[i]
        if c in OPEN or (angles and c == "<"):
            depth += 1
        elif c in CLOSE or (angles and c == ">" and m[i - 1] not in "-="):
            depth -= 1
        elif c == sep and depth == 0:
            parts.append((start, i))
            start = i + 1
    parts.append((start, b))
    return parts


def chain_start(m: str, dot: int) -> int:
    """Start of the postfix chain (``a.b(c)[d].e``) whose segment
    begins with the ``.`` at ``dot``."""
    pos = dot
    while True:
        j = skip_ws_back(m, pos - 1)
        start = j + 1
        while j >= 0 and m[j] in CLOSE:
            start = open_of(m, j)
            j = start - 1
        k = j
        while k >= 0 and m[k] in IDENT_CHARS:
            k -= 1
        if k < j:
            start = k + 1
        s = skip_ws_back(m, start - 1)
        if s >= 0 and m[s] == "." and not (s >= 1 and m[s - 1] == "."):
            pos = s
        elif s >= 1 and m[s - 1 : s + 1] == "::":
            pos = s - 1
        else:
            return start


def whole_element(m: str, start: int, end: int) -> tuple[int, int] | None:
    """``(open paren, element index)`` when ``m[start:end]`` is a whole
    element of a parenthesised list: a call's argument or a tuple's."""
    b = skip_ws_back(m, start - 1)
    a = skip_ws(m, end)
    if b < 0 or m[b] not in "(," or a >= len(m) or m[a] not in ",)":
        return None
    depth = 0
    commas = 0
    for i in range(start - 1, -1, -1):
        c = m[i]
        if c in CLOSE:
            depth += 1
        elif c in OPEN:
            if depth == 0:
                return (i, commas) if c == "(" else None
            depth -= 1
        elif c == "," and depth == 0:
            commas += 1
    return None


def guard_start(m: str, a: int, b: int) -> int:
    """Where the ``if`` guard of the pattern ``m[a:b]`` starts, else ``b``."""
    depth = 0
    for i in range(a, b):
        c = m[i]
        if c in OPEN:
            depth += 1
        elif c in CLOSE:
            depth -= 1
        elif (
            depth == 0
            and m.startswith("if", i)
            and (i == 0 or m[i - 1] not in IDENT_CHARS)
            and (i + 2 >= len(m) or m[i + 2] not in IDENT_CHARS)
        ):
            return i
    return b


def match_arms(m: str, a: int, b: int) -> list[tuple[int, int, int]]:
    """``(pattern start, pattern end, body end)`` of each arm of the
    ``match`` body ``m[a:b]``. The pattern span holds the guard."""
    arms = []
    arm_start = skip_ws(m, a)
    depth = 0
    i = arm_start
    while i < b:
        c = m[i]
        if c in OPEN:
            depth += 1
        elif c in CLOSE:
            depth -= 1
        elif depth == 0 and m.startswith("=>", i):
            j = skip_ws(m, i + 2)
            if j < b and m[j] == "{":
                j = close_of(m, j)
            else:
                d = 0
                while j < b:
                    if m[j] in OPEN:
                        d += 1
                    elif m[j] in CLOSE:
                        d -= 1
                    elif m[j] == "," and d == 0:
                        break
                    j += 1
            arms.append((arm_start, i, j))
            while j < b and (m[j].isspace() or m[j] == ","):
                j += 1
            arm_start = i = j
            continue
        i += 1
    return arms


PATTERN_WORDS = frozenset({"_", "ref", "mut", "box", "true", "false"})
BINDING_RE = re.compile(r"(?<![\w$'.:])[a-z_][A-Za-z0-9_]*\b")


def pattern_bindings(m: str, a: int, b: int) -> list[tuple[int, int]]:
    """Spans of the names the pattern ``m[a:b]`` binds. A name is taken
    as a binding unless it starts with a capital (a constant or a unit
    variant, by Rust's naming convention), is a path segment, a field
    name, a tuple-struct name or a literal's prefix (``b"…"``,
    ``r#"…"#``), or is ``_``, ``ref``, ``mut`` or the like."""
    out = []
    for bm in BINDING_RE.finditer(m, a, b):
        if bm.group(0) in PATTERN_WORDS or m[bm.end() : bm.end() + 1] in ("~", "#"):
            continue
        nxt = skip_ws(m, bm.end())
        if nxt < len(m) and m[nxt] in "({!:":
            continue
        out.append(bm.span())
    return out


USE_RE = re.compile(r"\buse\s+([^;]*);")


def use_leaves(tree: str, prefix: tuple[str, ...] = ()) -> list[tuple[tuple[str, ...], str]]:
    """``(path, bound name)`` of each leaf of the use tree ``tree``: for
    ``a::{self, b as c, d::*}``, ``(a, a)``, ``(a::b, c)`` and
    ``(a::d::*, *)``."""
    leaves = []
    for a, b in split_top(tree, 0, len(tree), ","):
        item = tree[a:b].strip()
        brace = item.find("{")
        if brace != -1 and item.endswith("}"):
            head = tuple(s.strip() for s in item[:brace].split("::") if s.strip())
            leaves.extend(use_leaves(item[brace + 1 : -1], (*prefix, *head)))
            continue
        renamed = re.fullmatch(r"(.*?)\s+as\s+(" + IDENT + r")", item, re.S)
        if renamed:
            item = renamed.group(1)
        segments = tuple(s.strip() for s in item.split("::") if s.strip())
        path = prefix if segments == ("self",) else (*prefix, *segments)
        if path:
            leaves.append((path, renamed.group(2) if renamed else path[-1]))
    return leaves


BLOCK_OWNER_RE = re.compile(r"\b(mod|impl|trait|fn)\b")


def block_owner(m: str, brace: int) -> str | None:
    """``mod``, ``impl``, ``trait`` or ``fn`` when the ``{`` at ``brace``
    opens the body of that item, else ``None``: the first of these
    keywords in the text since the previous ``;``, ``{`` or ``}``, so
    ``fn f() -> impl T {`` is a function."""
    start = max(m.rfind(c, 0, brace) for c in ";{}") + 1
    owner = BLOCK_OWNER_RE.search(m, start, brace)
    return owner.group(1) if owner else None


def statement_end(m: str, i: int) -> int:
    """Index just after the ``;`` at bracket depth 0 from ``i``."""
    depth = 0
    for j in range(i, len(m)):
        if m[j] in OPEN:
            depth += 1
        elif m[j] in CLOSE:
            depth -= 1
            if depth < 0:
                return j
        elif m[j] == ";" and depth == 0:
            return j + 1
    return len(m)


def blank(text: str) -> str:
    return "".join(c if c == "\n" else " " for c in text)


@dataclass
class Function:
    name: str
    qualname: str
    start: int
    params: list[str | None]
    body: tuple[int, int] | None


@dataclass
class Source:
    rel: str
    text: str
    masked: str
    # Start of each plain or raw string literal -> (end, decoded value).
    strings: dict[int, tuple[int, str | None]]
    ends: dict[int, int]
    order: list[int]
    line_starts: list[int]
    blocks: list[tuple[int, int]]
    functions: list[Function]

    def line(self, idx: int) -> int:
        return bisect.bisect_right(self.line_starts, idx)

    def literals_in(self, a: int, b: int) -> list[int]:
        lo = bisect.bisect_left(self.order, a)
        hi = bisect.bisect_left(self.order, b)
        return [s for s in self.order[lo:hi] if self.strings[s][0] <= b]

    def block_end(self, idx: int) -> int:
        """End of the innermost ``{ … }`` holding ``idx``."""
        best = (0, len(self.masked))
        for a, b in self.blocks:
            if a <= idx < b and b - a < best[1] - best[0]:
                best = (a, b)
        return best[1]

    def enclosing_blocks(self, idx: int) -> list[tuple[int, int]]:
        """Every ``{ … }`` holding ``idx``, innermost first."""
        return sorted(
            ((a, b) for a, b in self.blocks if a < idx < b - 1),
            key=lambda block: block[1] - block[0],
        )

    def function_at(self, idx: int) -> Function | None:
        best = None
        for fn in self.functions:
            if fn.body and fn.start <= idx < fn.body[1]:
                if best is None or fn.start > best.start:
                    best = fn
        return best


def test_module_spans(masked: str) -> list[tuple[int, int]]:
    return [(m.start(), close_of(masked, m.end() - 1)) for m in TEST_MOD_RE.finditer(masked)]


def parse_functions(m: str) -> list[Function]:
    impls = []
    for im in IMPL_RE.finditer(m):
        i = skip_ws(m, im.end())
        if i < len(m) and m[i] == "<":
            i = skip_angles(m, i)
        brace = m.find("{", i)
        semi = m.find(";", i)
        if brace == -1 or (semi != -1 and semi < brace):
            continue
        header = m[i:brace]
        for_kw = re.search(r"\bfor\b", header)
        if for_kw:
            header = header[for_kw.end() :]
        owner = re.search(r"(?<!['\w])(" + IDENT + r")", header)
        if owner:
            impls.append((im.start(), close_of(m, brace), owner.group(1)))
    functions = []
    for fm in FN_RE.finditer(m):
        i = skip_ws(m, fm.end())
        if i < len(m) and m[i] == "<":
            i = skip_ws(m, skip_angles(m, i))
        if i >= len(m) or m[i] != "(":
            continue
        params_end = close_of(m, i)
        params: list[str | None] = []
        for a, b in split_top(m, i + 1, params_end - 1, ",", angles=True):
            text = m[a:b].strip()
            if re.fullmatch(r"&?\s*(?:'\w+\s+)?(?:mut\s+)?self\b.*", text, re.S):
                continue
            name = re.match(r"(?:mut\s+)?(" + IDENT + r")\s*:", text)
            params.append(name.group(1) if name else None)
        body = None
        for j in range(params_end, len(m)):
            if m[j] == "{":
                body = (j, close_of(m, j))
                break
            if m[j] == ";":
                break
        owner = None
        for a, b, name in impls:
            if a <= fm.start() < b and (owner is None or a > owner[0]):
                owner = (a, name)
        name = fm.group(1)
        qualname = f"{owner[1]}::{name}" if owner else name
        functions.append(Function(name, qualname, fm.start(), params, body))
    return functions


def mask(text: str, dead: list[tuple[int, int]]) -> str:
    """``text`` with comments blanked and literals filled with ``~``, so
    a literal still stands where it stood and is not read as blank."""
    chars = list(text)
    for a, b in dead:
        fill = " " if text.startswith(("//", "/*"), a) else "~"
        for i in range(a, min(b, len(chars))):
            if chars[i] != "\n":
                chars[i] = fill
    return "".join(chars)


def parse_source(text: str, rel: str) -> Source:
    dead = rt.dead_spans(text)
    masked = mask(text, dead)
    tests = test_module_spans(masked)
    for a, b in tests:
        masked = masked[:a] + blank(masked[a:b]) + masked[b:]
    strings: dict[int, tuple[int, str | None]] = {}
    for a, b in rt.literal_spans(text, spans=dead):
        if any(s <= a < e for s, e in tests):
            continue
        try:
            value: str | None = rt.decode_literal(text[a:b])
        except rt.RoleTableError:
            value = None
        strings[a] = (b, value)
    stack = []
    blocks = []
    for i, c in enumerate(masked):
        if c == "{":
            stack.append(i)
        elif c == "}" and stack:
            blocks.append((stack.pop(), i + 1))
    line_starts = [0] + [i + 1 for i, c in enumerate(text) if c == "\n"]
    return Source(
        rel,
        text,
        masked,
        strings,
        {end: start for start, (end, _) in strings.items()},
        sorted(strings),
        line_starts,
        blocks,
        parse_functions(masked),
    )


# ---------------------------------------------------------------------------
# Scope
# ---------------------------------------------------------------------------


def scope_files(src: pathlib.Path, scope: tuple[str, ...]) -> tuple[list[pathlib.Path], list[str]]:
    """Every ``.rs`` file the scope names, and each scope entry that
    names nothing."""
    files: list[pathlib.Path] = []
    missing = []
    for entry in scope:
        path = src / entry
        if entry.endswith("/"):
            if path.is_dir():
                files.extend(sorted(path.rglob("*.rs")))
            else:
                missing.append(entry)
        elif path.is_file():
            files.append(path)
        else:
            missing.append(entry)
    return sorted(set(files)), missing


def test_only_files(files: list[pathlib.Path]) -> set[pathlib.Path]:
    """Files that a test-gated ``mod x;`` loads, directly or through a
    file that is itself test-only."""
    decls: dict[pathlib.Path, list[tuple[bool, pathlib.Path | None]]] = {}
    for f in files:
        text = f.read_text(encoding="utf-8")
        masked = rt.mask_dead(text)
        inline = []
        for m in MOD_DECL_RE.finditer(masked):
            if m.group(3) == "{":
                brace = m.end() - 1
                test = bool(re.search(TEST_CFG, m.group(1)))
                inline.append((m.start(), close_of(masked, brace), m.group(2), test))
        out = []
        for m in MOD_DECL_RE.finditer(masked):
            if m.group(3) != ";":
                continue
            outer = sorted((a, b, n, t) for a, b, n, t in inline if a <= m.start() < b)
            test = bool(re.search(TEST_CFG, m.group(1))) or any(t for *_, t in outer)
            path_attr = PATH_ATTR_RE.search(text[m.start(1) : m.end(1)])
            base = (
                f.parent
                if (path_attr or f.name in ("mod.rs", "lib.rs", "main.rs"))
                else f.with_suffix("")
            )
            for *_, n, _ in outer:
                base = base / n
            if path_attr:
                candidates = [base / path_attr.group(1)]
            else:
                candidates = [base / f"{m.group(2)}.rs", base / m.group(2) / "mod.rs"]
            target = next((c.resolve() for c in candidates if c.is_file()), None)
            out.append((test, target))
        decls[f.resolve()] = out
    test_only: set[pathlib.Path] = set()
    changed = True
    while changed:
        changed = False
        for f, out in decls.items():
            for test, target in out:
                if target is not None and (test or f in test_only) and target not in test_only:
                    test_only.add(target)
                    changed = True
    return test_only


def grammars(src: pathlib.Path) -> dict[str, frozenset[str]]:
    out = {}
    for path in sorted((src / "languages").glob("language_*.rs")):
        name, kinds, _ = rt.parse_enum(path)
        out[name] = frozenset({k.kind for k in kinds if k.visible} | {"ERROR"})
    return out


# ---------------------------------------------------------------------------
# Analysis
# ---------------------------------------------------------------------------


@dataclass
class Site:
    rel: str
    offset: int
    line: int
    value: str | None
    shape: str


@dataclass
class Hit:
    rel: str
    line: int
    expr: str
    shape: str

    @property
    def resolved(self) -> bool:
        return not self.shape.startswith("unresolved")


@dataclass
class Report:
    errors: list[str] = field(default_factory=list)
    findings: list[str] = field(default_factory=list)
    listing: list[str] = field(default_factory=list)
    hits: list[Hit] = field(default_factory=list)
    sites: int = 0
    files: int = 0


class SetupError(Exception):
    pass


class Analyzer:
    def __init__(
        self, src: pathlib.Path, config: Config, texts: dict[str, str] | None = None
    ) -> None:
        self.src = src
        self.config = config
        self.texts = texts or {}
        self.sources: dict[str, Source] = {}
        self.sites: dict[tuple[str, int], Site] = {}
        self.hits: list[Hit] = []
        self.parameters: list[tuple[KindParameter, int]] = []
        self.kind_functions = {(f.file, f.function) for f in config.functions}
        self.tuple_locals = {(t.file, t.function, n) for t in config.tuples for n in t.names}

    def source(self, rel: str) -> Source:
        if rel not in self.sources:
            path = self.src / rel
            if rel in self.texts:
                text = self.texts[rel]
            elif path.is_file():
                text = path.read_text(encoding="utf-8")
            else:
                raise SetupError(f"{SRC / rel} does not exist")
            self.sources[rel] = parse_source(text, rel)
        return self.sources[rel]

    def function(self, rel: str, qualname: str) -> tuple[Source, Function]:
        src = self.source(rel)
        found = [fn for fn in src.functions if fn.qualname == qualname and fn.body]
        if len(found) != 1:
            raise SetupError(
                f"{SRC / rel}: {len(found)} functions named `{qualname}`, expected one"
            )
        return src, found[0]

    # -- recording ---------------------------------------------------------

    def site(self, src: Source, offset: int, shape: str) -> None:
        key = (src.rel, offset)
        if key not in self.sites:
            self.sites[key] = Site(src.rel, offset, src.line(offset), src.strings[offset][1], shape)

    def literals(self, src: Source, a: int, b: int, shape: str) -> None:
        for offset in src.literals_in(a, b):
            self.site(src, offset, shape)

    def value(self, src: Source, start: int, end: int) -> None:
        shape = self.resolve(src, start, end)
        expr = " ".join(src.text[start:end].split())
        self.hits.append(Hit(src.rel, src.line(start), expr, shape))

    # -- resolution --------------------------------------------------------

    def resolve(self, src: Source, start: int, end: int) -> str:
        # bca: suppress(cognitive, cyclomatic) -- one ordered test per site shape.
        m = src.masked
        after = skip_ws(m, end)
        before = skip_ws_back(m, start - 1)
        lo = max(0, start - WINDOW)
        left = m[lo:start]
        if m.startswith(("==", "!="), after):
            return self.compared(src, start, skip_ws(m, after + 2), m[after : after + 2], True)
        if before >= 1 and m[before - 1 : before + 1] in ("==", "!="):
            op = m[before - 1 : before + 1]
            return self.compared(src, start, skip_ws_back(m, before - 2), op, False)
        affix = AFFIX_RE.match(m, after)
        if affix:
            k = skip_ws(m, affix.end())
            if k in src.strings and m.startswith(")", skip_ws(m, src.strings[k][0])):
                self.site(src, k, affix.group(1))
                return affix.group(1)
            return f"unresolved: {affix.group(1)} of something other than a string literal"
        if MATCHES_RE.search(left) and m.startswith(",", after):
            close = close_of(m, before) - 1
            guard = guard_start(m, after + 1, close)
            self.pattern(src, [(after + 1, guard)], guard, close, "matches!")
            return "matches!"
        if MATCH_RE.search(left) and m.startswith("{", after):
            return self.arms(src, after, None)
        element = whole_element(m, start, end)
        if element is not None:
            o, index = element
            c = skip_ws(m, close_of(m, o))
            if MATCH_RE.search(m[max(0, o - WINDOW) : o]) and m.startswith("{", c):
                return self.arms(src, c, index)
        contains = CONTAINS_RE.search(left)
        if contains and m.startswith(")", after):
            return self.const(src, lo + contains.start(1), contains.group(1))
        let = LET_RE.search(left)
        if let and m.startswith(";", after):
            return self.local(src, let.group(1), lo + let.start(), after + 1, "let")
        mapped = MAP_RE.search(left)
        if (
            mapped
            and m.startswith(")", after)
            and "".join(m[start:end].split()) == f"{mapped.group(1)}.kind()"
        ):
            outer = chain_start(m, lo + mapped.start())
            return "map, " + self.resolve(src, outer, after + 1)
        if element is not None:
            return self.argument(src, *element)
        fn = src.function_at(start)
        if (
            fn is not None
            and fn.body
            and (src.rel, fn.qualname) in self.kind_functions
            and skip_ws(m, fn.body[0] + 1) == start
            and after == fn.body[1] - 1
        ):
            return f"returned by {fn.qualname}"
        return "unresolved: a use of the kind value that the gate does not follow"

    def compared(self, src: Source, at: int, k: int, op: str, ahead: bool) -> str:
        m = src.masked
        if ahead:
            if k in src.strings:
                self.site(src, k, op)
                return op
            name = re.match(IDENT, m[k:])
        else:
            if k + 1 in src.ends:
                self.site(src, src.ends[k + 1], op)
                return op
            name = re.search(IDENT + r"\Z", m[max(0, k - 80) : k + 1])
        fn = src.function_at(at)
        if name and fn and (src.rel, fn.qualname, name.group(0)) in self.tuple_locals:
            return f"{op} {name.group(0)}"
        return f"unresolved: {op} with something other than a string literal"

    def pattern(
        self, src: Source, spans: list[tuple[int, int]], guard: int, end: int, shape: str
    ) -> None:
        """Checks the strings of the pattern ``spans`` of a kind value,
        and follows each name they bind through ``m[guard:end]``: the
        guard and the arm body."""
        seen = set()
        for a, b in spans:
            self.literals(src, a, b, shape)
            for start, stop in pattern_bindings(src.masked, a, b):
                name = src.masked[start:stop]
                if name not in seen:
                    seen.add(name)
                    self.local(src, name, start, guard, "binding", end)

    def arms(self, src: Source, brace: int, index: int | None) -> str:
        m = src.masked
        for a, b, end in match_arms(m, brace + 1, close_of(m, brace) - 1):
            b = guard_start(m, a, b)
            if index is None:
                self.pattern(src, [(a, b)], b, end, "match")
                continue
            spans = []
            for alt_a, alt_b in split_top(m, a, b, "|"):
                alt_a = skip_ws(m, alt_a)
                alt_b = skip_ws_back(m, alt_b - 1) + 1
                if alt_a < alt_b and m[alt_a] == "(" and close_of(m, alt_a) == alt_b:
                    elements = split_top(m, alt_a + 1, alt_b - 1, ",")
                    if index < len(elements):
                        spans.append(elements[index])
                        continue
                if src.literals_in(alt_a, alt_b):
                    return "unresolved: a tuple arm whose pattern the gate cannot split"
                if pattern_bindings(m, alt_a, alt_b):
                    return "unresolved: a tuple arm that binds the whole tuple"
            self.pattern(src, spans, b, end, "match")
        return "match" if index is None else "match (tuple)"

    def const(self, src: Source, at: int, name: str) -> str:
        """Resolves ``name`` at ``at`` to the arrays that the innermost
        block or module around the use declares under that name, as Rust
        resolves an item, without crossing an inline ``mod``. Several in
        one scope are ``cfg`` alternatives, and each is read. An
        associated item of an ``impl`` or ``trait`` is never in scope
        under its bare name, and an import is not followed."""
        m = src.masked
        unresolved = f"unresolved: contains on `{name}`, "
        prv = skip_ws_back(m, at - 1)
        if prv >= 0 and (m[prv] == "." or (prv >= 1 and m[prv - 1 : prv + 1] == "::")):
            return unresolved + "a qualified path the gate does not follow"
        declared: dict[tuple[int, int] | None, list[int]] = {}
        pattern = r"\b(?:const|static)\s+" + re.escape(name) + r"\s*:[^=\n]*=\s*&?\s*\["
        for found in re.finditer(pattern, m):
            scope = next(iter(src.enclosing_blocks(found.start())), None)
            if scope is None or block_owner(m, scope[0]) not in ("impl", "trait"):
                declared.setdefault(scope, []).append(found.end() - 1)
        for scope in [*src.enclosing_blocks(at), None]:
            if scope in declared:
                for bracket in declared[scope]:
                    self.literals(src, bracket + 1, close_of(m, bracket) - 1, f"contains {name}")
                return f"contains {name}"
            if scope is not None and block_owner(m, scope[0]) == "mod":
                break
        return unresolved + "no const or static array of this name declared around the use"

    def argument(self, src: Source, paren: int, index: int) -> str:
        m = src.masked
        lo = max(0, paren - WINDOW)
        callee = CALLEE_RE.search(m[lo:paren])
        if callee is None or m[skip_ws_back(m, lo + callee.start(1) - 1)] == ".":
            return "unresolved: an argument of a call the gate does not follow"
        path = re.sub(r"\s+", "", callee.group(1))
        for entry, position in self.parameters:
            if "::" in entry.function:
                hit = path == entry.function or path.endswith("::" + entry.function)
            else:
                hit = path.split("::")[-1] == entry.function
            if hit:
                if position == index:
                    return f"argument of {entry.function}"
                return f"unresolved: argument {index} of `{path}`, not its kind parameter"
        return f"unresolved: passed to `{path}`, which KIND_PARAMETERS does not list"

    def local(
        self,
        src: Source,
        name: str,
        decl: int,
        binding_end: int,
        how: str,
        scope_end: int | None = None,
    ) -> str:
        """Resolves each use of a local bound at ``decl``, up to
        ``scope_end`` or else to the end of its block."""
        m = src.masked
        if scope_end is None:
            scope_end = src.block_end(decl)
        fn = src.function_at(decl)
        lo, hi = (fn.body[0], fn.body[1]) if fn and fn.body else (decl, scope_end)
        lets = [(decl, binding_end, scope_end)]
        for lm in re.finditer(r"\blet\s+(?:mut\s+)?" + re.escape(name) + r"\b", m[lo:hi]):
            at = lo + lm.start()
            if at != decl:
                lets.append((at, statement_end(m, lo + lm.end()), src.block_end(at)))
        word = re.compile(r"(?<![\w.$'])" + re.escape(name) + r"(?!\w)")
        for wm in word.finditer(m, binding_end, scope_end):
            i = wm.start()
            nxt = skip_ws(m, wm.end())
            prv = skip_ws_back(m, i - 1)
            if (
                m.startswith(("::", "("), nxt)
                or (m.startswith("!", nxt) and not m.startswith("!=", nxt))
                or (prv >= 1 and m[prv - 1 : prv + 1] == "::")
                or re.search(r"\blet\s+(?:mut\s+)?\Z", m[max(0, i - 20) : i])
            ):
                continue
            governing = max(
                (entry for entry in lets if entry[1] <= i < entry[2]),
                key=lambda entry: entry[1],
                default=None,
            )
            if governing is not None and governing[0] == decl:
                self.value(src, i, wm.end())
        return f"{how} {name}"

    # -- entries -----------------------------------------------------------

    def prepare(self) -> None:
        for entry in self.config.parameters:
            _, fn = self.function(entry.file, entry.function)
            if entry.parameter not in fn.params:
                raise SetupError(
                    f"{SRC / entry.file}: `{entry.function}` has no parameter `{entry.parameter}`"
                )
            self.parameters.append((entry, fn.params.index(entry.parameter)))
        for entry in self.config.functions:
            self.function(entry.file, entry.function)

    def run_parameters(self) -> None:
        for entry, _ in self.parameters:
            src, fn = self.function(entry.file, entry.function)
            assert fn.body is not None
            self.local(src, entry.parameter, fn.body[0], fn.body[0] + 1, "parameter")

    def run_tuples(self) -> None:
        for entry in self.config.tuples:
            src, fn = self.function(entry.file, entry.function)
            assert fn.body is not None
            m = src.masked
            found = None
            for lm in re.finditer(r"\blet\s*\(", m[fn.body[0] : fn.body[1]]):
                paren = fn.body[0] + lm.end() - 1
                names = [
                    m[a:b].strip() for a, b in split_top(m, paren + 1, close_of(m, paren) - 1, ",")
                ]
                if all(n in names for n in entry.names):
                    found = (paren, names)
                    break
            if found is None:
                raise SetupError(
                    f"{SRC / entry.file}: `{entry.function}` binds no tuple of {', '.join(entry.names)}"
                )
            paren, names = found
            init = skip_ws(m, close_of(m, paren))
            init_end = statement_end(m, init)
            positions = [names.index(n) for n in entry.names]
            tuples = 0
            for i in range(init, init_end):
                if m[i] != "(":
                    continue
                elements = split_top(m, i + 1, close_of(m, i) - 1, ",")
                if len(elements) != len(names):
                    continue
                tuples += 1
                for p in positions:
                    a, b = elements[p]
                    a, b = skip_ws(m, a), skip_ws_back(m, b - 1) + 1
                    if a in src.strings and src.strings[a][0] == b:
                        self.site(src, a, "let (tuple)")
                    else:
                        self.hits.append(
                            Hit(
                                src.rel,
                                src.line(a),
                                " ".join(src.text[a:b].split()),
                                f"unresolved: element {p} of the tuple bound to {names[p]} is no string literal",
                            )
                        )
            if tuples == 0:
                raise SetupError(
                    f"{SRC / entry.file}: `{entry.function}` binds its tuple from no tuple literal"
                )

    def scan(self, rel: str) -> None:
        src = self.source(rel)
        m = src.masked
        for km in KIND_CALL_RE.finditer(m):
            self.value(src, chain_start(m, km.start()), km.end())
        leaves = [leaf for um in USE_RE.finditer(m) for leaf in use_leaves(um.group(1))]
        for entry in self.config.functions:
            module = pathlib.PurePosixPath(entry.file).stem
            # The names a bare call can use, and the names a call can
            # qualify it with: the defining module's own name anywhere,
            # and what each `use` of the function or its module binds.
            bare = {entry.function} if rel == entry.file else set()
            modules = {module}
            for path, bound in leaves:
                if path[-1] == entry.function:
                    bare.add(bound)
                elif path[-1] == module:
                    modules.add(bound)
                elif path[-1] == "*" and path[-2:-1] == (module,):
                    bare.add(entry.function)
            qualified = r"\b(?:" + "|".join(map(re.escape, sorted(modules))) + r")\s*::\s*"
            name = re.escape(entry.function)
            calls = [qualified + name]
            if bare:
                calls.append(r"(?<![\w.:$])(?:" + "|".join(map(re.escape, sorted(bare))) + r")")
            call = re.compile(r"(?:" + "|".join(calls) + r")\s*\(")
            for cm in call.finditer(m):
                if re.search(r"\bfn\s+\Z", m[max(0, cm.start() - 10) : cm.start()]):
                    continue
                self.value(src, cm.start(), close_of(m, cm.end() - 1))


def check(root: pathlib.Path, config: Config, texts: dict[str, str] | None = None) -> Report:
    """The findings over ``root``. ``texts`` replaces the text of the
    files it names, which must exist, for a planted test."""
    report = Report()
    src = root / SRC
    if not src.is_dir():
        report.errors.append(f"{src} is not a directory")
        return report
    try:
        kinds = grammars(src)
    except rt.RoleTableError as exc:
        report.errors.append(str(exc))
        return report
    if not kinds:
        report.errors.append(f"no generated grammar under {src / 'languages'}")
        return report
    for rel, langs in config.language_files.items():
        for lang in langs:
            if lang not in kinds:
                report.errors.append(
                    f"LANGUAGE_FILES names `{lang}` for {rel}, which has no generated grammar"
                )
    both = set(config.language_files) & set(config.shared_files)
    for rel in sorted(both):
        report.errors.append(f"{rel} is in both LANGUAGE_FILES and SHARED_FILES")
    files, missing = scope_files(src, config.scope)
    for entry in missing:
        report.errors.append(f"the scope entry {entry} names no file")
    if report.errors:
        return report
    skipped = test_only_files(files)
    scanned = [f.relative_to(src).as_posix() for f in files if f.resolve() not in skipped]
    analyzer = Analyzer(src, config, texts)
    try:
        analyzer.prepare()
        for rel in scanned:
            analyzer.scan(rel)
        analyzer.run_parameters()
        analyzer.run_tuples()
    except SetupError as exc:
        report.errors.append(str(exc))
        return report

    # A table entry's file is read even outside the scope, so it is
    # classified too.
    defining = {e.file for e in (*config.parameters, *config.functions, *config.tuples)}
    listed = set(config.language_files) | set(config.shared_files)
    for rel in scanned + sorted(defining - set(scanned)):
        if rel not in listed:
            report.findings.append(
                f"{SRC / rel}: unclassified: in neither LANGUAGE_FILES nor SHARED_FILES"
            )
    for rel in sorted(listed - set(scanned) - defining):
        report.findings.append(
            f"{SRC / rel}: stale: listed, but no scanned file and no table entry's file"
        )

    every = sorted(kinds)
    for hit in analyzer.hits:
        if not hit.resolved:
            src_ = analyzer.sources[hit.rel]
            code = src_.text.split("\n")[hit.line - 1].strip()
            report.findings.append(f"{SRC / hit.rel}:{hit.line}: {hit.shape}: {code}")
    for site in sorted(analyzer.sites.values(), key=lambda s: (s.rel, s.offset)):
        langs = config.language_files.get(site.rel)
        pool = list(langs) if langs else every
        tier = 1 if langs else 2
        text = json.dumps(site.value) if site.value is not None else "<undecodable literal>"

        def emitted(lang: str, value: str | None = site.value, shape: str = site.shape) -> bool:
            if value is None:
                return False
            if shape == "ends_with":
                return any(k.endswith(value) for k in kinds[lang])
            if shape == "starts_with":
                return any(k.startswith(value) for k in kinds[lang])
            return value in kinds[lang]

        emitters = [lang for lang in every if emitted(lang)]
        checked = ", ".join(pool) if tier == 1 else f"any of the {len(every)} pinned grammars"
        report.listing.append(
            f"{SRC / site.rel}:{site.line}: {text} ({site.shape}) tier {tier} [{checked}]: "
            f"{', '.join(emitters) or 'no grammar'}"
        )
        if not any(emitted(lang) for lang in pool):
            how = {"ends_with": "no kind ends with it", "starts_with": "no kind starts with it"}
            what = how.get(site.shape, "not a kind")
            report.findings.append(
                f"{SRC / site.rel}:{site.line}: {text}: tier {tier}: {what} of {checked}"
            )
    report.hits = analyzer.hits
    report.sites = len(analyzer.sites)
    report.files = len(scanned)
    return report


def main(argv: list[str] | None = None, config: Config = CONFIG) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    parser.add_argument(
        "--root",
        type=pathlib.Path,
        default=REPO_ROOT,
        help="repository root to check (default: this script's repository)",
    )
    parser.add_argument(
        "--list", action="store_true", help="print every site and the grammars that emit it"
    )
    parser.add_argument(
        "--hits", action="store_true", help="print every kind value and how it resolved"
    )
    args = parser.parse_args(argv)
    report = check(args.root, config)
    if report.errors:
        for error in report.errors:
            print(f"check-doc-kinds: error: {error}", file=sys.stderr)
        return 2
    if args.hits:
        for hit in report.hits:
            print(f"{SRC / hit.rel}:{hit.line}: {hit.shape}: {hit.expr}")
    if args.list:
        for line in report.listing:
            print(line)
    for finding in report.findings:
        print(finding)
    verdict = "FAIL" if report.findings else "OK"
    print(
        f"check-doc-kinds: {verdict}, {len(report.findings)} finding(s); "
        f"{report.sites} kind strings from {len(report.hits)} kind values in {report.files} files",
        file=sys.stderr,
    )
    return 1 if report.findings else 0


if __name__ == "__main__":
    sys.exit(main())
