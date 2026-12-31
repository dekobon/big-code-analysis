"""Check the project's single-line skill metadata, local inline links and legacy lesson map."""

from graphlib import CycleError, TopologicalSorter
import os
import re
import subprocess
import sys
from pathlib import Path


def prose(text):
    fence = None
    for number, line in enumerate(text.splitlines(), 1):
        if fence:
            if line.strip().startswith(fence) and not line.strip().strip(fence[0]):
                fence = None
        elif match := re.match(r"\s*(`{3,}|~{3,})", line):
            fence = match[1]
        else:
            yield number, line


def valid_skill(name, text):
    # Keep a small plain-scalar subset so the gate needs no YAML dependency.
    header = re.fullmatch(
        r"---\nname: ([a-z0-9-]+)\ndescription: ([A-Za-z][^\n]*)\n---\n([\s\S]+)",
        text,
    )
    if not header or header[1] != name or not header[3].strip():
        return False
    description = header[2].strip()
    return not re.search(r":(?:\s|$)|\s#", description) and description.lower() not in {
        "null",
        "true",
        "false",
        "yes",
        "no",
        "on",
        "off",
    }


def hook_paths(root):
    # pre-commit hides unstaged tracked edits, but leaves untracked files visible.
    status = subprocess.run(["git", "diff", "--cached", "--quiet"], cwd=root)
    if status.returncode == 0:
        return None  # Manual run without a staged candidate.
    if status.returncode != 1:
        status.check_returncode()
    names = subprocess.check_output(["git", "ls-files", "--cached", "-z"], cwd=root)
    return {root / os.fsdecode(name) for name in names.split(b"\0") if name}


def links(root, path, text, tracked):
    for number, line in prose(text):
        for href in re.findall(r"\]\(([^)\s]+)\)", line):
            if href.startswith(("https://", "http://", "mailto:")):
                continue
            name, _, anchor = href.partition("#")
            target = (path.parent / name).resolve() if name else path
            location = f"{path.relative_to(root)}:{number}"
            if not target.is_relative_to(root) or not target.exists():
                yield f"{location}: missing or external target {href}"
            elif (
                tracked is not None
                and target not in tracked
                and not (
                    target.is_dir() and any(p.is_relative_to(target) for p in tracked)
                )
            ):
                yield f"{location}: target absent from index: {href}"
            elif anchor and target.suffix == ".md":
                lines = [s for _, s in prose(target.read_text(encoding="utf-8"))]
                if not any(
                    s.startswith("#") and s.endswith("{#" + anchor + "}") for s in lines
                ):
                    yield f"{location}: missing explicit anchor {href}"
                elif f'<a name="{anchor}"></a>' not in lines:
                    yield f"{location}: missing GitHub anchor {href}"


def lessons(root, count, tracked):
    path = root / "docs/development/lessons_learned.md"
    source = path.read_text(encoding="utf-8")
    yield from links(root, path, source, tracked)
    text = "\n".join(line for _, line in prose(source))
    entries = re.findall(r"^## (\d+)\. (.+)$", text, re.M)
    if [int(i) for i, _ in entries] != list(range(1, count + 1)):
        yield f"{path.name}: missing, duplicate or reordered legacy lesson ID"
    indexed = set()
    for block in re.split(r"(?m)^## (?=\d+\. )", text)[1:]:
        title = block.splitlines()[0]
        targets = re.findall(r"\]\((\.\./lessons/[^)]+\.md)\)", block)
        if len(targets) != 1:
            yield f"{title}: expected one lesson link"
            continue
        target = (path.parent / targets[0]).resolve()
        if not target.is_relative_to(root / "docs/lessons") or not target.is_file():
            yield f"{title}: missing lesson {targets[0]}"
            continue
        indexed.add(target)
        record = target.read_text(encoding="utf-8")
        yield from links(root, target, record, tracked)
        heading, _, body = record.partition("\n")
        if heading != f"# {title}" or not any(line.strip() for _, line in prose(body)):
            yield f"{title}: wrong or empty lesson {targets[0]}"
    for path in (root / "docs/lessons").rglob("*.md"):
        if path not in indexed and (tracked is None or path in tracked):
            record = path.read_text(encoding="utf-8")
            if re.match(r"# \d+\. ", record):
                yield f"{path.relative_to(root)}: unindexed numbered lesson"
            yield from links(root, path, record, tracked)


def instruction_checks(path, text, targets):
    headings = set()
    names = set()
    for number, line in prose(text):
        heading = re.fullmatch(r"#+ .+ \{#([^{}]+)\}", line)
        named = re.fullmatch(r'<a name="([^"]+)"></a>', line)
        if match := heading or named:
            seen = headings if heading else names
            if match[1] in seen:
                yield f"{path}:{number}: duplicate anchor {match[1]}"
            seen.add(match[1])
        for target in re.findall(r"`make (\w[\w-]*)(?=[ `])", line):
            if target not in targets:
                yield f"{path}:{number}: unknown Make target {target}"


def advice(root):
    """Report possible duplication and cycles. A reference need not invoke a skill."""
    routes = TopologicalSorter()
    paragraphs = {}
    skills = root / ".claude/skills"
    for path in sorted(skills.rglob("*.md")):
        name = path.relative_to(skills).as_posix()
        text = "\n".join(line for _, line in prose(path.read_text(encoding="utf-8")))
        if path.name == "SKILL.md" and path.parent.parent == skills:
            for target in re.findall(r"\]\(\.\./([a-z0-9-]+)/SKILL\.md\)", text):
                routes.add(target, path.parent.name)
        for paragraph in text.split("\n\n"):
            words = tuple(paragraph.split())
            if len(words) >= 20:
                previous = paragraphs.setdefault(words, name)
                if previous != name:
                    yield f"repeated paragraph in {previous} and {name}"
    try:
        routes.prepare()
    except CycleError as exc:
        yield "skill link cycle: " + " -> ".join(exc.args[1])


def check(root, count=122, *, hook=False):
    root = root.resolve()
    tracked = hook_paths(root) if hook else None
    skills = root / ".claude/skills"
    workflow = root / "docs/development/agent-workflow.md"
    catalog = "\n".join(line for _, line in prose(workflow.read_text(encoding="utf-8")))
    for directory in sorted(skills.iterdir()):
        if not directory.is_dir():
            continue
        path = directory / "SKILL.md"
        if tracked is not None and path not in tracked:
            continue
        if not path.is_file():
            yield f"{directory.name}: missing SKILL.md"
            continue
        if not valid_skill(directory.name, path.read_text(encoding="utf-8")):
            yield f"{directory.name}: invalid skill metadata or missing instructions"
        if f"](../../.claude/skills/{directory.name}/SKILL.md)" not in catalog:
            yield f"{directory.name}: missing skill catalog link"

    paths = [
        root / "AGENTS.md",
        workflow,
        root / "docs/development/agent_isolation.md",
        root / "docs/development/validation.md",
        *skills.rglob("*.md"),
        *(root / "docs/conventions").glob("*.md"),
        *(root / "tests/agent-instructions").glob("*.md"),
    ]
    makefile = (root / "Makefile").read_text(encoding="utf-8")
    targets = set(re.findall(r"^([\w-]+):(?!=)", makefile, re.M))
    for path in paths:
        if tracked is None or path in tracked:
            text = path.read_text(encoding="utf-8")
            yield from instruction_checks(path.relative_to(root), text, targets)
            yield from links(root, path, text, tracked)
    yield from lessons(root, count, tracked)


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[1]
    try:
        errors = list(check(root, hook="--hook" in sys.argv))
        if "--advice" in sys.argv:
            for item in advice(root):
                print(f"advisory: {item}")
    except (OSError, subprocess.CalledProcessError) as exc:
        sys.exit(str(exc))
    if errors:
        sys.exit("\n".join(errors))
