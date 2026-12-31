"""Manage permanent change entries. Shared by cargo xtask, local checks and release CI."""

import argparse
import base64
from dataclasses import dataclass
from datetime import date, datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
CHANGES = ROOT / "changes"
ENTRIES = CHANGES / "entries"
RELEASES = CHANGES / "releases"
LOG = ROOT / "CHANGELOG.md"
CATEGORIES = (
    "added",
    "changed",
    "deprecated",
    "removed",
    "fixed",
    "performance",
    "security",
)
IMPACTS = ("patch", "additive", "breaking", "msrv", "exception", "deferred")
SLUG = r"[a-z0-9]+(?:-[a-z0-9]+)*"
FILENAME = re.compile(rf"({SLUG})-([a-z2-7]{{16}})\.([a-z]+)\.md")
VERSION = (
    r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[a-zA-Z]+[0-9]*)?"
)
HEADER = re.compile(rf"^## \[({VERSION})\] - (\d{{4}}-\d{{2}}-\d{{2}})$", re.M)
COMPARE = "https://github.com/dekobon/big-code-analysis/compare/"
POINTER = "## [Unreleased]\n\nSee [pending entries and preview instructions](changes/README.md).\n\n"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def git(*args):
    result = subprocess.run(["git", *args], cwd=ROOT, capture_output=True)
    require(
        result.returncode == 0,
        f"git {args[0]} failed: {result.stderr.decode(errors='replace').strip()}",
    )
    return result.stdout.decode("utf-8")


def digest(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def read(path):
    require(not path.is_symlink() and path.is_file(), f"expected regular file: {path}")
    return path.read_bytes().decode("utf-8").replace("\r\n", "\n")


def files(directory, tracked=None):
    for parent in (CHANGES, directory):
        require(not parent.is_symlink(), f"refusing symlink: {parent}")
    if not directory.exists():
        return []
    return sorted(p for p in directory.iterdir() if tracked is None or p in tracked)


def write(path, text, *, replace=False):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=CHANGES, delete=False) as stream:
        tmp = Path(stream.name)
        try:
            stream.write(text.encode("utf-8"))
            stream.close()
            tmp.chmod(0o644)
            if replace:
                tmp.replace(path)
            else:
                os.link(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)


@dataclass(frozen=True)
class Entry:
    id: str
    path: str
    category: str
    impact: str
    text: str
    sha256: str

    @classmethod
    def parse(cls, path, source):
        match = FILENAME.fullmatch(path.name)
        require(
            match and len(match[1]) <= 64 and match[3] in CATEGORIES,
            f"invalid entry name: {path.name}",
        )
        impact = "patch"
        body = source.strip()
        if body.startswith("<!-- impact"):
            line, _, body = body.partition("\n")
            marker = re.fullmatch(r"<!-- impact: ([a-z]+) -->", line)
            require(marker and marker[1] in IMPACTS, f"invalid impact: {path.name}")
            impact = marker[1]
            body = body.strip()
        require(
            body and "\0" not in source and "\r" not in source,
            f"empty or invalid entry: {path.name}",
        )
        require(
            not re.search(r"^\s*#(?:#+)?(?:\s|$)|<!-- impact|^\s*\[.+?\]:", body, re.M),
            f"headings, extra metadata and link definitions are not allowed: {path.name}",
        )
        require(
            not re.search(r"\]\((?!https?://|mailto:)", body),
            f"use absolute links: {path.name}",
        )
        if impact != "deferred":
            require(
                ("(breaking)" in body.lower())
                == (impact in ("msrv", "breaking", "exception")),
                f"check impact and (breaking) marker: {path.name}",
            )
        if impact == "exception":
            require(
                re.search(r"^Justification: \S", body, re.M),
                f"missing Justification: {path.name}",
            )
        return cls(
            match[2],
            path.relative_to(ROOT).as_posix(),
            match[3],
            impact,
            body,
            digest(source),
        )


def load_entries(tracked=None):
    entries = {}
    for path in files(ENTRIES, tracked):
        entry = Entry.parse(path, read(path))
        require(
            entry.id not in entries,
            f"duplicate ID {entry.id}; recreate the unreleased entry with new",
        )
        entries[entry.id] = entry
    return entries


def new(args, entries):
    require(
        len(args.slug) <= 64 and re.fullmatch(SLUG, args.slug), "invalid change slug"
    )
    require(
        (args.text is None) != (args.file is None),
        "provide text or --file PATH (use - for stdin)",
    )
    body = args.text
    if args.file is not None:
        body = sys.stdin.read() if args.file == "-" else read(Path(args.file))
    text = body.strip() + "\n"
    if args.impact != "patch":
        text = f"<!-- impact: {args.impact} -->\n\n{text}"
    for _ in range(8):
        key = base64.b32encode(secrets.token_bytes(10)).decode().lower()
        if key in entries:
            continue
        path = ENTRIES / f"{args.slug}-{key}.{args.category}.md"
        entry = Entry.parse(path, text)
        try:
            write(path, text)
        except FileExistsError:
            continue
        print(entry.path)
        return
    raise ValueError("could not allocate a unique change ID")


def render(entries):
    groups = []
    for category in CATEGORIES:
        items = []
        for entry in sorted(entries, key=lambda item: item.id):
            if entry.category == category:
                lines = entry.text.splitlines()
                items.append(
                    "- "
                    + lines[0]
                    + "".join("\n  " + line if line else "\n" for line in lines[1:])
                )
        if items:
            groups.append(f"### {category.title()}\n\n" + "\n\n".join(items))
    return "\n\n".join(groups)


def version_key(version):
    require(re.fullmatch(VERSION, version), f"invalid release version: {version}")
    return tuple(map(int, version.split("-")[0].split(".")))


def release(version, day, previous, commit, entries):
    major, minor, patch = version_key(version)
    prior = version_key(previous)
    require(date.fromisoformat(day).isoformat() == day, "use a YYYY-MM-DD release date")
    require(
        re.fullmatch(r"[a-f0-9]{40}(?:[a-f0-9]{24})?", commit), "invalid source commit"
    )
    if "-" not in version:
        require((major, minor, patch) > prior, f"{version} must follow {previous}")
        for entry in entries:
            if entry.impact == "breaking":
                require(major > prior[0], f"{entry.path} requires a major release")
            elif entry.impact != "patch":
                require(
                    (major, minor) > prior[:2],
                    f"{entry.path} requires at least a minor release",
                )
    require(
        entries and all(e.impact != "deferred" for e in entries),
        "expected eligible release entries",
    )
    section = f"## [{version}] - {day}\n\n{render(entries)}\n\n"
    receipt = dict(
        schema=1,
        version=version,
        date=day,
        previous=previous,
        source_commit=commit,
        entries=[vars(e) for e in sorted(entries, key=lambda e: e.id)],
        section_sha256=digest(section),
    )
    return section, json.dumps(receipt, ensure_ascii=False, indent=2) + "\n"


def inspect_log(text):
    headings = list(HEADER.finditer(text))
    require(
        headings
        and text.count("## [Unreleased]") == 1
        and text[: headings[0].start()].endswith(POINTER),
        "keep the Unreleased pointer intact; use changes new",
    )
    versions = [m[1] for m in headings]
    require(len(set(versions)) == len(versions), "duplicate release heading")
    latest = next((v for v in versions if "-" not in v), None)
    link = f"[Unreleased]: {COMPARE}v{latest}...HEAD\n"
    require(latest and text.count(link) == 1, "incorrect Unreleased comparison link")
    return headings, latest, link


def validate(entries, text, ignore=None, tracked=None):
    headings, latest, _ = inspect_log(text)
    paths = {p.name: p for p in files(RELEASES, tracked) if p != ignore}
    released = set()
    previous = None
    for index in reversed(range(len(headings))):
        heading = headings[index]
        version, day = heading.groups()
        if previous is not None:
            path = paths.pop(f"{version}.json", None)
            require(path, f"missing receipt for {version}")
            raw = read(path)
            receipt = json.loads(raw)
            ids = [e["id"] for e in receipt["entries"]]
            require(
                len(set(ids)) == len(ids) and released.isdisjoint(ids),
                f"duplicate released ID in {version}",
            )
            require(all(i in entries for i in ids), f"missing entry for {version}")
            section, expected = release(
                version,
                day,
                previous,
                receipt["source_commit"],
                [entries[i] for i in ids],
            )
            require(raw == expected, f"receipt or entry changed for {version}")
            require(
                text[heading.start() : headings[index + 1].start()] == section,
                f"wrong release section for {version}",
            )
            link = f"[{version}]: {COMPARE}v{previous}...v{version}\n"
            require(text.count(link) == 1, f"wrong comparison link for {version}")
            if "-" not in version:
                released.update(ids)
        if version == "2.7.0" or previous is not None and "-" not in version:
            previous = version
    require(
        previous == latest and not paths,
        f"missing migration boundary or orphan receipts: {sorted(paths)}",
    )
    return [e for key, e in entries.items() if key not in released]


def frozen():
    require(
        Path(git("rev-parse", "--show-toplevel").strip()) == ROOT,
        "expected the repository root",
    )
    require(
        not git("status", "--porcelain", "--untracked-files=all"),
        "release requires a clean committed candidate",
    )
    require(
        not git("ls-files", "--others", "--", "changes", "CHANGELOG.md"),
        "untracked or ignored release inputs",
    )
    require(
        all(
            line.startswith("H ")
            for line in git(
                "ls-files", "-v", "--", "changes", "CHANGELOG.md"
            ).splitlines()
        ),
        "remove skip-worktree or assume-unchanged flags on release inputs",
    )
    return git("rev-parse", "HEAD").strip()


def assemble(text, version, day, source, pending):
    headings, previous, link = inspect_log(text)
    require(
        version not in [m[1] for m in headings], f"release {version} already exists"
    )
    selected = [e for e in pending if e.impact != "deferred"]
    section, receipt = release(version, day, previous, source, selected)
    new_link = f"[{version}]: {COMPARE}v{previous}...v{version}\n"
    latest = previous if "-" in version else version
    offset = headings[0].start()
    updated = (
        text[:offset]
        + section
        + text[offset:].replace(
            link, f"[Unreleased]: {COMPARE}v{latest}...HEAD\n{new_link}"
        )
    )
    return updated, receipt


def compare_history(base, text):
    revision = git(
        "rev-parse", "--verify", "--end-of-options", f"{base}^{{commit}}"
    ).strip()
    original = git("show", f"{revision}:CHANGELOG.md")
    # The first cutover replaces only the Unreleased contents. New releases prepend
    # sections and comparison links but retain all existing release text and links.
    first = HEADER.search(original)
    require(first, "base has no published history")
    history, marker, footer = original[first.start() :].partition("[Unreleased]: ")
    require(
        marker and history in text and text.endswith(footer.partition("\n")[2]),
        "released changelog history changed",
    )
    for name in git(
        "ls-tree", "-r", "--name-only", revision, "--", "changes/releases"
    ).splitlines():
        require(
            read(ROOT / name) == git("show", f"{revision}:{name}"),
            f"historical receipt changed: {name}",
        )


def check_preparation(source, filename, version):
    changed = git("diff", "--no-renames", "--name-only", "-z", source, "HEAD").split(
        "\0"
    )[:-1]
    require(filename in changed, "release receipt missing from preparation commit")
    previous = tomllib.loads(git("show", f"{source}:Cargo.toml"))["workspace"][
        "package"
    ]["version"]
    for name in changed:
        if (
            name in (filename, "CHANGELOG.md", "STABILITY.md")
            or name.startswith("big-code-analysis-book/src/")
            and name.endswith(".md")
            or name.startswith("tree-sitter-")
            and name.endswith("/bindings/rust/README.md")
        ):
            continue
        versioned = (
            Path(name).name in {"Cargo.toml", "Cargo.lock"}
            or name
            in {
                ".role-coverage-baseline.txt",
                ".role-coverage-observed.txt",
                "big-code-analysis-ast/src/langs.rs",
            }
            or name.startswith("man/")
            and name.endswith(".1")
            or "sarif" in name
            and name.endswith(".snap")
        )
        require(versioned, f"unexpected release-prep change: {name}")
        before = git("show", f"{source}:{name}").split("\n")
        after = git("show", f"HEAD:{name}").split("\n")
        require(
            len(before) == len(after)
            and all(
                old == new or old.replace(previous, version) == new
                for old, new in zip(before, after)
            ),
            f"expected only version changes in {name}",
        )


def verify_release(version, entries, text):
    version_key(version)
    frozen()
    actual = tomllib.loads(read(ROOT / "Cargo.toml"))["workspace"]["package"]["version"]
    require(actual == version, f"workspace version {actual} differs from {version}")
    parents = git("rev-list", "--parents", "-n", "1", "HEAD").split()
    require(
        len(parents) == 2,
        "need a single release-prep parent (fetch history if shallow)",
    )
    source = parents[1]
    filename = f"changes/releases/{version}.json"
    raw = read(ROOT / filename)
    receipt = json.loads(raw)
    require(
        source == receipt["source_commit"],
        "receipt source must be the release-prep parent",
    )
    check_preparation(source, filename, version)
    compare_history(source, text)
    prior = git("show", f"{source}:CHANGELOG.md")
    pending = validate(entries, prior, ignore=ROOT / filename)
    expected = assemble(prior, version, receipt["date"], source, pending)
    require((text, raw) == expected, "release does not match the frozen candidate")


def prepare(args, entries, text):
    version_key(args.version)
    target = RELEASES / f"{args.version}.json"
    if args.resume:
        raw = read(target)
        receipt = json.loads(raw)
        source = git("rev-parse", "HEAD").strip()
        require(
            source == receipt["source_commit"],
            "candidate moved; inspect interrupted preparation",
        )
        require(
            not git(
                "status",
                "--porcelain",
                "--",
                ".",
                f":(exclude){target.relative_to(ROOT).as_posix()}",
            ),
            "resume requires the original candidate and only its pending receipt",
        )
        day = receipt["date"]
    else:
        source = frozen()
        day = args.date or datetime.now(timezone.utc).date().isoformat()
    pending = validate(entries, text, ignore=target if args.resume else None)
    updated, expected = assemble(text, args.version, day, source, pending)
    if args.command == "receipt":
        print(expected, end="")
        return
    if args.resume:
        require(raw == expected, "interrupted receipt differs; refusing to overwrite")
    else:
        require(frozen() == source, "candidate moved during preparation")
        write(target, expected)
    require(read(LOG) == text, "changelog moved during preparation")
    write(LOG, updated, replace=True)
    print(
        f"Prepared {args.version}. Review CHANGELOG.md and changes/releases/{target.name}."
    )


def main():
    parser = argparse.ArgumentParser(prog="cargo xtask changes", description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser(
        "new", help="write one Markdown entry and print its path"
    )
    create.add_argument("slug")
    create.add_argument("category", choices=CATEGORIES)
    create.add_argument("text", nargs="?")
    create.add_argument(
        "--file", help="read a multiline entry from a file or - for stdin"
    )
    create.add_argument("--impact", choices=IMPACTS, default="patch")
    check = commands.add_parser(
        "validate", help="verify entries, receipts and published notes"
    )
    check.add_argument(
        "--base", help="check historical records against this Git revision"
    )
    check.add_argument("--hook", action="store_true", help=argparse.SUPPRESS)
    commands.add_parser(
        "preview", help="show pending changes, including deferred proposals"
    )
    for name in ("prepare", "receipt", "verify-release"):
        command = commands.add_parser(name)
        command.add_argument("version")
        if name != "verify-release":
            command.add_argument(
                "--date", help="release date YYYY-MM-DD (default: today in UTC)"
            )
            command.set_defaults(resume=False)
        if name == "prepare":
            command.add_argument(
                "--resume",
                action="store_true",
                help="finish a receipt-only interrupted write",
            )
    args = parser.parse_args()
    tracked = None
    if (
        args.command == "validate"
        and args.hook
        and git("diff", "--cached", "--name-only", "-z")
    ):
        # pre-commit hides unstaged tracked changes but leaves untracked files in place.
        require(
            not git(
                "diff",
                "--name-only",
                "--",
                "CHANGELOG.md",
                "changes/entries",
                "changes/releases",
            ),
            "unstaged changelog edits: validate the staged candidate separately",
        )
        tracked = {
            ROOT / path
            for path in git("ls-files", "-z", "--", "changes").split("\0")
            if path
        }
        args.base = "HEAD"
    entries = load_entries(tracked)
    if args.command == "new":
        new(args, entries)
        return
    text = read(LOG)
    if args.command in ("prepare", "receipt"):
        prepare(args, entries, text)
        return
    pending = validate(entries, text, tracked=tracked)
    if args.command == "preview":
        print(render([e for e in pending if e.impact != "deferred"]))
        deferred = [e for e in pending if e.impact == "deferred"]
        if deferred:
            print("\n## Deferred proposals\n\n" + render(deferred))
    elif args.command == "verify-release":
        verify_release(args.version, entries, text)
    elif args.base:
        compare_history(args.base, text)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, IndexError) as error:
        sys.exit(f"changes: {error}")
