"""Opt-in project skill discovery probes. Never print raw runtime responses."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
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


def claude(directory, skills):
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
        cwd = root / directory.relative_to(ROOT)
        cwd.mkdir(exist_ok=True)
        env = dict(
            HOME=str(home),
            PATH=os.environ["PATH"],
            CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
            DISABLE_AUTOUPDATER="1",
            ANTHROPIC_BASE_URL="file:///disabled",
            ANTHROPIC_API_KEY="offline-fixture",
        )
        output(["git", "init", "-q"], root, env)
        response = output(
            [
                "claude",
                "--print",
                "--verbose",
                "--output-format",
                "stream-json",
                "--no-session-persistence",
                "--setting-sources",
                "project",
                "--strict-mcp-config",
                "/context",
            ],
            cwd,
            env,
        )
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
        return project.intersection(init["skills"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    probes = {"opencode": opencode, "claude": claude}
    parser.add_argument("runtime", choices=probes)
    name = parser.parse_args().runtime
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


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError) as exc:
        sys.exit(f"discovery: {exc}")
    except (StopIteration, KeyError, IndexError, TypeError, subprocess.TimeoutExpired):
        sys.exit("discovery: incomplete runtime response or timeout")
