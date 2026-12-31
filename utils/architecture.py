"""Check package dependencies and selected source boundaries in docs/architecture.md."""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "utils"))
from role_tables import mask_dead

LIB = "big-code-analysis"
AST = f"{LIB}-ast"
CLI = f"{LIB}-cli"
WEB = f"{LIB}-web"
ALLOWED = {
    AST: set(),
    LIB: {AST},
    CLI: {LIB},
    WEB: {LIB},
    f"{LIB}-py": {LIB},
    f"{LIB}-bench": {LIB, AST},
    "xtask": {CLI, WEB},
}

# Lexical checks cover inline tests as well. Keep each list narrow enough
# that every matching identifier warrants inspection, even in a grouped use.
RULES = (
    (
        "Git backend in scoring",
        (
            "src/vcs/score",
            "src/vcs/stats",
            "src/vcs/hotspot",
            "src/vcs/entropy",
            "src/vcs/jit",
            "src/vcs/classify",
            "src/vcs/bus_factor",
        ),
        re.compile(r"\b(?:git|gix)\b"),
    ),
    (
        "terminal output in analysis",
        ("src/metrics", "src/spaces", "src/ops"),
        re.compile(r"\b(?:(?:termcolor|stdout|stderr)\b|(?:e?print(?:ln)?|dbg)\s*!)"),
    ),
    (
        "process exit in file processing",
        tuple(f"{CLI}/src/{name}" for name in ("walk", "operation", "dispatch")),
        re.compile(r"\b(?:die|exit)\s*\("),
    ),
)


def source_violations(root: Path) -> list[str]:
    errors = []
    for rule, modules, pattern in RULES:
        for module in modules:
            base = root / module
            files = [base.with_suffix(".rs"), *base.rglob("*.rs")]
            if not (files[0].is_file() or (base / "mod.rs").is_file()):
                errors.append(f"missing module: {module}")
            for path in files:
                if not path.is_file():
                    continue
                code = mask_dead(path.read_text(encoding="utf-8"))
                line = 1
                previous = 0
                for match in pattern.finditer(code):
                    line += code.count("\n", previous, match.start())
                    previous = match.start()
                    errors.append(f"{path.relative_to(root).as_posix()}:{line}: {rule}")
    return sorted(errors)


def violations(root: Path) -> list[str]:
    # Cargo resolves inherited definitions and exposes the package name even
    # for renamed, optional and target-specific dependencies.
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--offline", "--no-deps", "--format-version", "1"],
        cwd=root,
    )
    packages = json.loads(metadata)["packages"]
    names = {package["name"] for package in packages}
    errors = [f"missing workspace member: {name}" for name in ALLOWED.keys() - names]
    for package in packages:
        owner = package["name"]
        if owner not in ALLOWED:
            errors.append(f"unclassified workspace member: {owner}")
            continue
        for dep in package["dependencies"]:
            name = dep["name"]
            if dep["kind"] != "dev" and name in names and name not in ALLOWED[owner]:
                errors.append(f"{owner} -> {name}: forbidden workspace dependency")
    return sorted(errors)


if __name__ == "__main__":
    problems = violations(ROOT) + source_violations(ROOT)
    for problem in problems:
        print(problem, file=sys.stderr)
    sys.exit(bool(problems))
