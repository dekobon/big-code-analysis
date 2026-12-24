#!/usr/bin/env python3
"""Keep vendored C++ scanner deserializers aligned with upstream PR 370.

Only the deserialize functions are checked. The published tree-sitter-cpp
dependency is intentionally outside this lint until an upstream release.
"""

from pathlib import Path
import re
import sys


ROOT = Path(__file__).resolve().parent.parent
SCANNERS = {
    "tree-sitter-ccomment/src/scanner.cc": "tree_sitter_ccomment",
    "tree-sitter-mozcpp/src/scanner.c": "tree_sitter_mozcpp",
    "tree-sitter-mozjs/src/scanner.c": "tree_sitter_mozjs",
    "tree-sitter-preproc/src/scanner.cc": "tree_sitter_preproc",
    "tree-sitter-tcl/src/scanner.c": "tree_sitter_tcl",
}
CPP = "tree-sitter-mozcpp/src/scanner.c"

# Complete fixed deserialize body from tree-sitter/tree-sitter-cpp 32e7aa4d
# (PR 370). Comments and whitespace are irrelevant, but no code is omitted.
FIXED_BODY = """
    Scanner *scanner = (Scanner *)payload;
    reset(scanner);
    if (length == 0 || length > sizeof scanner->delimiter || length % sizeof(wchar_t) != 0) {
        return;
    }
    scanner->delimiter_length = (uint8_t)(length / sizeof(wchar_t));
    memcpy(&scanner->delimiter[0], buffer, length);
"""

TOKEN = re.compile(
    r'\s+|//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'|[A-Za-z_]\w*|\d+|==|!=|<=|>=|->|&&|\|\||[^\s]',
    re.DOTALL,
)
PARAMS = (
    "(",
    "void",
    "*",
    "payload",
    ",",
    "const",
    "char",
    "*",
    "buffer",
    ",",
    "unsigned",
    "length",
    ")",
)
PARAM_NAMES = (3, 8, 11)


def tokens(source: str) -> tuple[str, ...]:
    result = []
    pos = 0
    while pos < len(source):
        match = TOKEN.match(source, pos)
        if match is None or (
            source.startswith("/*", pos) and not match[0].startswith("/*")
        ):
            raise ValueError("unrecognized scanner syntax")
        token = match[0]
        if token in ('"', "'"):
            raise ValueError("unterminated scanner literal")
        if not token.isspace() and not token.startswith(("//", "/*")):
            result.append(token)
        pos = match.end()
    return tuple(result)


def deserialize_body(source: str, symbol: str) -> tuple[str, ...]:
    code = tokens(source)
    name = f"{symbol}_external_scanner_deserialize"
    sites = [index for index, token in enumerate(code) if token == name]
    if len(sites) != 1:
        raise ValueError(f"expected exactly one {name} function")
    index = sites[0]
    if index == 0 or code[index - 1] != "void":
        raise ValueError(f"invalid {name} return type")
    end = index + 1 + len(PARAMS)
    params = code[index + 1 : end]
    if len(params) != len(PARAMS) or code[end : end + 1] != ("{",):
        raise ValueError(f"invalid {name} signature")
    expected = list(PARAMS)
    if symbol != "tree_sitter_mozcpp":
        for position in PARAM_NAMES:
            if not re.fullmatch(r"[A-Za-z_]\w*", params[position]):
                raise ValueError(f"invalid {name} signature")
            expected[position] = params[position]
    if list(params) != expected:
        raise ValueError(f"invalid {name} signature")
    start = end + 1
    depth = 1
    for end in range(start, len(code)):
        depth += (code[end] == "{") - (code[end] == "}")
        if depth == 0:
            return code[start:end]
    raise ValueError(f"unterminated {name} function")


def check_sources(root: Path) -> None:
    found = {}
    for crate in root.glob("tree-sitter-*"):
        if crate.is_symlink() or not crate.is_dir():
            raise ValueError(f"invalid vendored grammar: {crate}")
        src = crate / "src"
        if src.is_symlink():
            raise ValueError(f"invalid scanner directory: {src}")
        for path in src.glob("scanner.*"):
            if path.is_symlink() or not path.is_file():
                raise ValueError(f"invalid scanner source: {path}")
            found[path.relative_to(root).as_posix()] = path
    if found.keys() != SCANNERS.keys():
        raise ValueError(
            "vendored scanner inventory changed: "
            f"missing {sorted(SCANNERS.keys() - found.keys())}; "
            f"new {sorted(found.keys() - SCANNERS.keys())}; "
            "review the scanner entries in utils/check-cpp-scanner.py"
        )
    for path, symbol in SCANNERS.items():
        body = deserialize_body(found[path].read_text(encoding="utf-8"), symbol)
        if body != (tokens(FIXED_BODY) if path == CPP else ()):
            raise ValueError(
                f"{path}: deserialize body differs from the expected implementation"
            )


def main() -> int:
    try:
        check_sources(ROOT)
    except (OSError, UnicodeError, ValueError) as error:
        print(f"C++ scanner lint failed: {error}", file=sys.stderr)
        return 1
    print("C++ scanner lint passed (vendored deserialize bodies)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
