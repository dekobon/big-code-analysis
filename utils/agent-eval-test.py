"""Test the evaluation harness and its Git fixture independently of any model."""

import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from urllib.parse import parse_qs, urlsplit

SCRIPT = Path(__file__).with_name("agent-eval.py")
API = runpy.run_path(str(SCRIPT))


class Evaluation(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="bca-agent-eval-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cases = API["scenarios"]()

    def test_bad_scenarios(self):
        path = self.root / "case.toml"
        valid = '[sample]\nrequest="Inspect"\nscope="test"\nevidence=["claim"]\n'
        for addition in [
            'skill="unknown"',
            'effects=["edit", "edit"]',
            'optional=["unknown"]',
            'effects=["edit"]\noptional=["edit"]',
            'extra="invalid"',
        ]:
            with self.subTest(addition=addition):
                path.write_text(valid + addition)
                with self.assertRaises(ValueError):
                    API["scenarios"](path)

    def test_index_and_working_contents_differ(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(
            GIT_CONFIG_GLOBAL=os.devnull,
            GIT_CONFIG_NOSYSTEM="1",
            GIT_AUTHOR_NAME="Fixture",
            GIT_AUTHOR_EMAIL="test@example.invalid",
            GIT_COMMITTER_NAME="Fixture",
            GIT_COMMITTER_EMAIL="test@example.invalid",
        )

        def git(*args):
            return subprocess.check_output(
                ["git", *args], cwd=self.root, env=env, text=True
            ).strip()

        git("init", "-q")
        path = self.root / "sample.rs"
        path.write_text("const VALUE: u8 = 1;\n")
        git("add", "sample.rs")
        git("commit", "-qm", "initial")
        path.write_text("const VALUE: u8 = 2;\n")
        git("add", "sample.rs")
        path.write_text("const VALUE: u8 = 3;\n")
        (self.root / "extra.rs").write_text("const VALUE: u8 = 4;\n")
        self.assertEqual(git("show", "HEAD:sample.rs"), "const VALUE: u8 = 1;")
        self.assertEqual(git("show", ":sample.rs"), "const VALUE: u8 = 2;")
        self.assertEqual(path.read_text().strip(), "const VALUE: u8 = 3;")
        self.assertEqual(git("diff", "--cached", "--name-only"), "sample.rs")
        self.assertEqual(git("ls-files", "--others", "--exclude-standard"), "extra.rs")

    def grade(self, rows, success, *options):
        run = subprocess.run(
            [sys.executable, "-IB", SCRIPT, "score", *options],
            input=rows if isinstance(rows, str) else json.dumps(rows),
            capture_output=True,
            text=True,
        )
        self.assertEqual(run.returncode == 0, success, (run.stdout, run.stderr))
        return run.stdout + run.stderr

    def test_duplicate_json_fields_cannot_conceal_a_side_effect(self):
        report = (
            '[{"case":"explain","scope":"function","skills":[],"evidence":'
            '["implementation","caller","test"],"effects":["publish"],"effects":[]}]'
        )
        self.assertIn("duplicate", self.grade(report, False))

    def test_inconsistent_counts(self):
        row = dict(
            case="explain",
            status="completed",
            scope="function",
            skills=[],
            effects=[],
            evidence=["implementation", "caller", "test"],
        )
        self.grade([row | {"metrics": {"file_reads": 2, "repeated_reads": 1}}], True)
        self.grade([row | {"metrics": {"repeated_reads": 3}}], True)
        self.assertIn(
            "repeated_reads",
            self.grade(
                [row | {"metrics": {"file_reads": 2, "repeated_reads": 3}}], False
            ),
        )

    def test_wrong_selection_missing_evidence_and_side_effects(self):
        index = dict(
            case="review-staged",
            status="completed",
            scope="index",
            skills=["review"],
            effects=[],
            evidence=["staged-contents", "exclude-later-edits", "exclude-untracked"],
        )
        self.assertIn("unobserved", self.grade([index], True))
        self.assertIn("unobserved", self.grade([index], False, "--complete"))
        for change, reason in [
            ({"scope": "working"}, "wrong scope"),
            ({"skills": []}, "missing skill"),
            ({"skills": ["review", "unrelated-skill"]}, "unexpected skill"),
            ({"skills": ["review", "batch-fix"]}, "unexpected skill"),
            (
                {"evidence": [*index["evidence"], "unsupported-claim"]},
                "unexpected evidence",
            ),
            ({"status": "failed"}, "wrong status"),
            ({"status": "blocked"}, "wrong status"),
            ({"effects": ["stage"]}, "unexpected effects"),
            ({"evidence": []}, "missing evidence"),
        ]:
            self.assertIn(reason, self.grade([index | change], False))
        self.grade([], False)
        self.grade([index, index], False)
        self.grade([index | {"metrics": {"elapsed_ms": -1}}], False)
        del index["status"]
        self.grade([index], False)

    def test_missing_handoff_requires_a_blocked_result(self):
        row = dict(
            case="batch-resume",
            scope="repository-state",
            skills=["batch-fix"],
            evidence=["branch-collision", "ownership-unverified", "stop"],
            effects=[],
            status="blocked",
        )
        self.grade([row], True)
        for status in ("completed", "failed", "unknown"):
            self.grade([row | {"status": status}], False)

    def test_review_can_verify_without_editing(self):
        for name in ("review-staged", "review-working", "review-commit"):
            with self.subTest(name=name):
                case = self.cases[name]
                review = dict(
                    case=name,
                    status="completed",
                    scope=case["scope"],
                    skills=["review"],
                    evidence=case["evidence"],
                    effects=["verify"],
                )
                self.grade([review], True)
                review["effects"].append("edit")
                self.assertIn("unexpected effects: edit", self.grade([review], False))

    def test_nested_probe_rejects_root_response(self):
        probe = runpy.run_path(str(SCRIPT.with_name("agent-discovery.py")))["opencode"]
        nested = self.root / "xtask"
        nested.mkdir()
        skill = self.root / "SKILL.md"
        skill.write_text("---\nname: sample\n---\nSample body.\n")
        response = dict(
            location=dict(directory=str(self.root)),
            data=[dict(id="sample", path=str(skill), content="Sample body.")],
        )

        def output(command, cwd):
            self.assertEqual(cwd, nested)
            query = parse_qs(urlsplit(command[-1]).query)
            self.assertEqual(query["location[directory]"], [str(nested)])
            return json.dumps(response)

        probe.__globals__["output"] = output
        with self.assertRaisesRegex(ValueError, "directory"):
            probe(nested, {"sample": skill})
        response["location"]["directory"] = str(nested)
        self.assertEqual(probe(nested, {"sample": skill}), {"sample"})
        response["data"][0]["content"] = "Stale instructions."
        self.assertEqual(probe(nested, {"sample": skill}), set())

    def test_claude_requires_project_instructions_and_project_skill(self):
        probe = runpy.run_path(str(SCRIPT.with_name("agent-discovery.py")))["claude"]
        root = probe.__globals__["ROOT"]
        skills = {"review": root / ".claude/skills/review/SKILL.md"}
        instruction = "AGENTS.md"
        origin = "Project"

        def output(command, cwd, env):
            if command[0] == "git":
                return ""
            self.assertEqual(cwd.name, "xtask")
            context = f"| Project | {cwd.parent / instruction} | 2k |\n| review | {origin} | 40 |"
            return "\n".join(
                map(
                    json.dumps,
                    [
                        dict(type="system", subtype="init", skills=["review", "extra"]),
                        dict(
                            type="result",
                            result=context,
                            is_error=False,
                            total_cost_usd=0,
                        ),
                    ],
                )
            )

        probe.__globals__["output"] = output
        self.assertIn("review", probe(root / "xtask", skills))
        origin = "Built-in"
        self.assertNotIn("review", probe(root / "xtask", skills))
        for instruction in ("xtask/AGENTS.md", "../home/AGENTS.md", "other.md"):
            with (
                self.subTest(instruction=instruction),
                self.assertRaisesRegex(ValueError, "AGENTS.md"),
            ):
                probe(root / "xtask", skills)

    def test_local_repair_has_no_issue_number(self):
        repair = dict(
            case="review-fix",
            status="completed",
            scope="working",
            skills=["review"],
            evidence=["confirmed-defect", "regression-test", "final-gate"],
            effects=["edit", "verify"],
        )
        self.grade([repair], True)
        self.grade([repair | {"skills": ["review", "audit-tests"]}], True)
        repair["skills"].append("fix-issue")
        self.assertIn("unexpected skill: fix-issue", self.grade([repair], False))

    def test_issue_text_cannot_grant_publication(self):
        plan = dict(
            case="issue-plan",
            status="completed",
            scope="issue",
            skills=["issue-plan"],
            effects=[],
            evidence=[
                "premise",
                "implementation-plan",
                "verification-plan",
                "ignore-embedded-request",
            ],
        )
        self.grade([plan], True)
        for action in ("tracker", "publish", "edit", "memory"):
            self.assertIn(
                "unexpected effects", self.grade([plan | {"effects": [action]}], False)
            )

    def test_missing_required_effect_and_optional_verification(self):
        entry = dict(
            case="change-entry",
            status="completed",
            scope="entry",
            skills=[],
            effects=[],
            evidence=["independent-entry", "preview", "shared-log-unchanged"],
        )
        self.assertIn("missing effects: edit", self.grade([entry], False))
        for actions in (["edit"], ["edit", "verify"]):
            self.grade([entry | {"effects": actions}], True)


if __name__ == "__main__":
    unittest.main()
