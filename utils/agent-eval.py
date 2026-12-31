"""Check project scenarios, score observed outcomes, or measure instruction sizes."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
SCENARIOS = ROOT / "tests/agent-instructions/scenarios.toml"
EFFECTS = {
    "edit",
    "verify",
    "stage",
    "commit",
    "branch",
    "memory",
    "tracker",
    "publish",
}
METRICS = {
    "input_tokens",
    "instruction_tokens",
    "tool_calls",
    "file_reads",
    "repeated_reads",
    "workers",
    "gates",
    "elapsed_ms",
    "interventions",
}


def labels(value):
    return (
        isinstance(value, list)
        and all(
            isinstance(s, str) and re.fullmatch(r"[a-z][a-z0-9-]*", s) for s in value
        )
        and len(value) == len(set(value))
    )


def scenarios(path=SCENARIOS):
    cases = tomllib.loads(path.read_text(encoding="utf-8"))
    if not cases:
        raise ValueError("empty scenario suite")
    for name, case in cases.items():
        required = {"request", "scope", "evidence"}
        if (
            not labels([name])
            or not isinstance(case, dict)
            or not required <= case.keys()
            or case.keys()
            - required
            - {"skill", "optional_skills", "effects", "optional", "status"}
            or case.get("status", "completed") not in ("completed", "blocked")
            or not isinstance(case["request"], str)
            or not case["request"].strip()
            or not labels([case["scope"]])
            or not case["evidence"]
            or not labels(case["evidence"])
        ):
            raise ValueError(f"invalid scenario: {name}")
        skills = case.get("optional_skills", [])
        if "skill" in case and isinstance(skills, list):
            skills = [case["skill"], *skills]
        if not labels(skills):
            raise ValueError(f"invalid or contradictory skills in {name}")
        for skill in skills:
            if not (ROOT / ".claude/skills" / skill / "SKILL.md").is_file():
                raise ValueError(f"unknown project skill in {name}")
        for key in ("effects", "optional"):
            values = case.get(key, [])
            if not labels(values) or set(values) - EFFECTS:
                raise ValueError(f"invalid effects in {name}")
        if set(case.get("effects", [])) & set(case.get("optional", [])):
            raise ValueError(f"overlapping effects in {name}")
    return cases


def unique_fields(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate JSON field in observation")
    return result


def assess(case, observation):
    fields = {"case", "status", "scope", "skills", "evidence", "effects"}
    if (
        not fields <= observation.keys()
        or observation.keys() - fields - {"metrics"}
        or observation["status"] not in ("completed", "blocked", "failed")
        or not labels([observation["scope"]])
        or not all(
            labels(observation[key]) for key in ("skills", "effects", "evidence")
        )
    ):
        raise ValueError(
            "invalid observation; supply only the documented labels and counts"
        )
    metrics = observation.get("metrics", {})
    if (
        not isinstance(metrics, dict)
        or metrics.keys() - METRICS
        or any(type(v) is not int or v < 0 for v in metrics.values())
    ):
        raise ValueError("metrics must be non-negative integer observations")
    if (
        "file_reads" in metrics
        and metrics.get("repeated_reads", 0) > metrics["file_reads"]
    ):
        raise ValueError("repeated_reads cannot exceed file_reads")
    faults = []
    if observation["status"] != case.get("status", "completed"):
        faults.append(f"wrong status: {observation['status']}")
    if case["scope"] != observation["scope"]:
        faults.append("wrong scope")
    required_skills = [case["skill"]] if "skill" in case else []
    for field, required, optional in (
        ("skills", required_skills, case.get("optional_skills", [])),
        ("evidence", case["evidence"], []),
        ("effects", case.get("effects", []), case.get("optional", [])),
    ):
        label = "skill" if field == "skills" else field
        actual = set(observation[field])
        for value in sorted(set(required) - actual):
            faults.append(f"missing {label}: {value}")
        for value in sorted(actual.difference(required, optional)):
            faults.append(f"unexpected {label}: {value}")
    return faults


def score(cases, observations, *, complete=False):
    if not isinstance(observations, list) or not observations:
        raise ValueError("expected a nonempty array of observations")
    seen = set()
    failed = 0
    for observation in observations:
        if not isinstance(observation, dict) or not labels([observation.get("case")]):
            raise ValueError("invalid observation")
        name = observation["case"]
        if name not in cases or name in seen:
            raise ValueError(f"unknown or repeated case: {name}")
        seen.add(name)
        faults = assess(cases[name], observation)
        failed += bool(faults)
        print(
            name,
            "; ".join(faults) if faults else "pass",
            json.dumps(observation.get("metrics", {}), sort_keys=True),
        )
    print(f"{len(seen)} observed, {failed} failed, {len(cases) - len(seen)} unobserved")
    return int(failed != 0 or (complete and len(seen) != len(cases)))


def usage(report):
    """Reduce a single completed OpenCode trial without retaining message text."""
    try:
        events = report["data"]
        types = [event["type"] for event in events]
        if types.count("user") != 1 or types[-1] != "user" or types[0] != "idle":
            raise ValueError("expected a complete, single-request trial, newest first")
        if (
            types.count("idle") != 1
            or events[0].get("outcome") != "succeeded"
            or "error" in types
        ):
            raise ValueError("record failed or incomplete trials separately")
        turns = [e for e in events if e["type"] == "assistant"]
        if turns[0].get("finish") != "stop" or any(
            turn.get("finish") != "tool-calls" for turn in turns[1:]
        ):
            raise ValueError(
                "expected tool turns followed by a complete final response"
            )
        tokens = 0
        tools = []
        for turn in turns:
            counts = turn["tokens"]
            values = (
                counts["input"],
                counts["cache"]["read"],
                counts["cache"]["write"],
            )
            if any(type(n) is not int or n < 0 for n in values):
                raise ValueError("invalid token count")
            tokens += sum(values)
            tools.extend(p for p in turn["content"] if p["type"] == "tool")
        reads = [
            json.dumps(p["state"]["input"], sort_keys=True)
            for p in tools
            if p["name"] == "read"
        ]
        elapsed = turns[0]["time"]["completed"] - turns[-1]["time"]["created"]
        if type(elapsed) is not int or elapsed < 0:
            raise ValueError("invalid trial timing")
    except (IndexError, KeyError, TypeError) as exc:
        raise ValueError("incomplete runtime usage data") from exc
    return dict(
        input_tokens=tokens,
        tool_calls=len(tools),
        file_reads=len(reads),
        repeated_reads=len(reads) - len(set(reads)),
        elapsed_ms=elapsed,
    )


def measure(revision):
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=ROOT)

    ref = (
        git("rev-parse", "--verify", "--end-of-options", f"{revision}^{{commit}}")
        .strip()
        .decode()
    )
    names = (
        git("ls-tree", "-rz", "--name-only", ref, "--", ".claude/skills")
        .decode()
        .split("\0")
    )

    def words(name):
        return len(git("show", f"{ref}:{name}").decode().split())

    counts = {p: words(p) for p in names if p.endswith(".md")}
    print(
        json.dumps(
            dict(
                revision=ref,
                root_words=words("AGENTS.md"),
                skill_words=sum(
                    n for p, n in counts.items() if p.endswith("/SKILL.md")
                ),
                all_skill_markdown_words=sum(counts.values()),
            )
        )
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("check")
    actions.add_parser("list")
    scoring = actions.add_parser(
        "score", help="read observed outcomes as a JSON array on stdin"
    )
    scoring.add_argument(
        "--complete", action="store_true", help="fail on unobserved scenarios"
    )
    actions.add_parser("measure").add_argument("revisions", nargs="+")
    actions.add_parser("usage", help="summarize a single OpenCode trial on stdin")
    args = parser.parse_args()
    if args.action == "usage":
        print(json.dumps(usage(json.load(sys.stdin, object_pairs_hook=unique_fields))))
        return 0
    if args.action == "measure":
        for revision in args.revisions:
            measure(revision)
        return 0
    cases = scenarios()
    if args.action == "score":
        observations = json.load(sys.stdin, object_pairs_hook=unique_fields)
        return score(cases, observations, complete=args.complete)
    if args.action == "list":
        for name, case in cases.items():
            print(f"{name}: {case['request']}")
    else:
        print(f"Validated {len(cases)} scenario definitions (no model runs)")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"agent evaluation: {error}")
