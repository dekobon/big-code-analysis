"""Opt-in project skill discovery probes. Never print raw runtime responses."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlencode

ROOT = Path(__file__).resolve().parents[1]


def output(command, cwd, env=None):
    result = subprocess.run(command, cwd=cwd, env=env, capture_output=True, timeout=30)
    if result.returncode:
        raise ValueError(
            f"{command[0]} exited {result.returncode}; discovery incomplete"
        )
    return result.stdout.decode("utf-8")


def opencode(directory, skills):
    query = urlencode({"location[directory]": str(directory)})
    result = json.loads(
        output(["opencode", "api", "get", "/api/skill?" + query], directory)
    )
    if Path(result["location"]["directory"]).resolve() != directory:
        raise ValueError("skill catalog returned for a different directory")
    found = set()
    for row in result["data"]:
        path = skills.get(row["id"])
        if path and Path(row["path"]) == path:
            body = path.read_text(encoding="utf-8").split("---\n", 2)[2].strip()
            if row["content"].strip() == body:
                found.add(row["id"])
    return found


def loaded_catalog(directory, skills):
    """Record cold discovery separately; the service can return a partial catalog during load."""
    for delay in (0, 0.25, 0.5, 1, 2):
        if delay:
            time.sleep(delay)
        found = opencode(directory, skills)
        if found == skills.keys():
            return found
        print(f"OpenCode sampled {len(found)}/{len(skills)} matching skills")
    return found


def fixture(directory, skills, runtime, extended=False):
    # Never inherit credentials, user configuration or project hooks. Only ask
    # for local context, with a non-network API URL and no configured MCP servers.
    with tempfile.TemporaryDirectory(prefix="bca-discovery-") as tmp:
        home = Path(tmp) / "home"
        home.mkdir()
        root = Path(tmp).resolve() / "project"
        for path in skills.values():
            target = root / path.relative_to(ROOT)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)
        shutil.copyfile(ROOT / "AGENTS.md", root / "AGENTS.md")
        env = dict(
            HOME=str(home),
            PATH=os.environ["PATH"],
            CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
            DISABLE_AUTOUPDATER="1",
            ANTHROPIC_BASE_URL="file:///disabled",
            ANTHROPIC_API_KEY="offline-fixture",
        )
        output(["git", "init", "-q"], root, env)
        if extended:
            linked = root.parent / "linked"
            output(["git", "add", "--", "."], root, env)
            output(
                [
                    "git",
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "-qm",
                    "probe",
                ],
                root,
                env,
            )
            output(["git", "worktree", "add", "--detach", str(linked)], root, env)
            root = linked
        cwd = root / directory.relative_to(ROOT)
        cwd.mkdir(exist_ok=True)
        if runtime == "opencode":
            local = {
                name: root / path.relative_to(ROOT) for name, path in skills.items()
            }
            if local.keys() - loaded_catalog(cwd, local):
                raise ValueError("missing skills in linked worktree")
            with local["review"].open("a", encoding="utf-8") as stream:
                stream.write("\nReload probe.\n")
            if local.keys() - loaded_catalog(cwd, local):
                raise ValueError(
                    "linked worktree catalog did not reflect the edited skill after bounded retries"
                )
            return set(local)
        response = claude_context(root, cwd, home, env, False)
        loaded = claude_skills(response, root, skills, False)
        if extended:
            # Measure the unshadowed linked checkout separately from the collision.
            response = claude_context(root, cwd, home, env, True)
            claude_skills(response, root, skills, True)
        return loaded


def claude_context(root, cwd, home, env, extended):
    settings = []
    if extended:
        (root / "CLAUDE.local.md").write_text("Local fixture.\n", encoding="utf-8")
        collision = home / ".claude/skills/batch-fix"
        collision.mkdir(parents=True)
        (collision / "SKILL.md").write_text(
            "---\nname: batch-fix\ndescription: Collision fixture\n---\n\nNo actions.\n",
            encoding="utf-8",
        )
        settings = [
            "--settings",
            json.dumps(
                {
                    "pluginConfigs": {
                        "cc-plugin-agents-md@builtin": {
                            "options": {"instructionFiles": "claude-md-and-agents-md"}
                        }
                    }
                }
            ),
        ]
    return output(
        [
            "claude",
            "--print",
            "--verbose",
            "--output-format",
            "stream-json",
            "--no-session-persistence",
            "--setting-sources",
            "user,project,local" if extended else "project",
            *settings,
            "--strict-mcp-config",
            "/context",
        ],
        cwd,
        env,
    )


def claude_skills(response, root, skills, extended):
    events = [json.loads(line) for line in response.splitlines() if line.strip()]
    result = next(e for e in events if e.get("type") == "result")
    rows = [
        [cell.strip() for cell in line.strip("|").split("|")]
        for line in result["result"].splitlines()
        if line.startswith("|")
    ]
    if (
        result.get("is_error")
        or not any(row[:2] == ["Project", str(root / "AGENTS.md")] for row in rows)
        or result.get("total_cost_usd") != 0
    ):
        raise ValueError("expected a local context report including AGENTS.md")
    init = next(e for e in events if e.get("subtype") == "init")
    project = {row[0] for row in rows if row[1:2] == ["Project"]}
    loaded = project.intersection(init["skills"])
    for row in rows:
        if (
            len(row) >= 3
            and row[:2] == ["Project", str(root / "AGENTS.md")]
            and row[2].replace(".", "").removesuffix("k").isdigit()
        ):
            print(f"Claude reports {row[2]} tokens for AGENTS.md")
    if extended:
        origins = [row[1] for row in rows if row[:1] == ["batch-fix"] and len(row) > 1]
        if origins not in (["User"], ["Project"]):
            raise ValueError("ambiguous collision result")
        print(f"Claude batch-fix collision: {origins[0]} skill selected")
        if origins == ["User"]:
            if "batch-fix" not in init["skills"]:
                raise ValueError("shadowed skill missing from inventory")
            skills = {k: v for k, v in skills.items() if k != "batch-fix"}
        if not any(row[:2] == ["Local", str(root / "CLAUDE.local.md")] for row in rows):
            raise ValueError("local override not loaded")
        if skills.keys() - loaded:
            raise ValueError("unexpected missing project skills in linked worktree")
    return loaded


def claude(directory, skills):
    return fixture(directory, skills, "claude")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    probes = {"opencode": loaded_catalog, "claude": claude}
    parser.add_argument("runtime", choices=probes)
    parser.add_argument(
        "--extended",
        action="store_true",
        help="also probe a disposable linked checkout",
    )
    args = parser.parse_args()
    name = args.runtime
    skills = {p.parent.name: p for p in ROOT.glob(".claude/skills/*/SKILL.md")}
    if not skills:
        raise ValueError("missing project skills")
    for directory in (ROOT, ROOT / "xtask"):
        actual = probes[name](directory, skills)
        missing = skills.keys() - actual
        print(
            f"{name} {directory.relative_to(ROOT)}: {len(skills) - len(missing)}/{len(skills)} project skills"
        )
        if missing:
            raise ValueError("missing or mismatched: " + ", ".join(sorted(missing)))

    if args.extended:
        actual = fixture(ROOT / "xtask", skills, name, extended=True)
        missing = skills.keys() - actual
        if missing:
            raise ValueError(
                "missing in linked checkout: " + ", ".join(sorted(missing))
            )
        print(f"{name} linked checkout: {len(skills)}/{len(skills)} project skills")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError) as exc:
        sys.exit(f"discovery: {exc}")
    except (StopIteration, KeyError, IndexError, TypeError, subprocess.TimeoutExpired):
        sys.exit("discovery: incomplete runtime response or timeout")
