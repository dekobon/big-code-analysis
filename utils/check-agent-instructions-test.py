"""Exercise the instruction checker against a small independent repository."""

import os
import runpy
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

api = runpy.run_path(str(Path(__file__).with_name("check-agent-instructions.py")))
check = api["check"]


class Instructions(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "Makefile").write_text("verify: check\ncheck:\n")
        self.dev = self.root / "docs/development"
        self.dev.mkdir(parents=True)
        self.skill = self.root / ".claude/skills/demo/SKILL.md"
        self.skill.parent.mkdir(parents=True)
        self.skill.write_text(
            "---\nname: demo\ndescription: Demonstrate a task\n---\n\n[Guide](../../../AGENTS.md#start)\n"
        )
        (self.dev / "agent-workflow.md").write_text(
            "[Demo](../../.claude/skills/demo/SKILL.md)\n"
        )
        (self.root / "AGENTS.md").write_text(
            '<a name="start"></a>\n\n# Guide {#start}\n\n```md\n[example](absent.md)\n```\n'
        )
        for name in ("agent_isolation", "validation"):
            (self.dev / f"{name}.md").write_text("# Instructions\n")
        self.index = self.dev / "lessons_learned.md"
        self.index.write_text("## 1. Example\n\n[Record](../lessons/example.md)\n")
        self.record = self.root / "docs/lessons/example.md"
        self.record.parent.mkdir()
        self.record.write_text("# 1. Example\n\nEvidence\n")
        self.assertEqual(list(check(self.root, 1)), [])

    def fails(self, message):
        self.assertIn(message, "\n".join(check(self.root, 1)))

    def test_metadata(self):
        for field in ("name: other", "description: "):
            original = self.skill.read_text()
            lines = original.splitlines()
            lines[1 if field.startswith("name") else 2] = field
            self.skill.write_text("\n".join(lines))
            self.fails("invalid skill metadata")
            self.skill.write_text(original)

    def test_hidden_links(self):
        self.skill.write_text(self.skill.read_text() + "[missing](missing.md)\n")
        self.fails("missing.md")

    def test_evaluation_guide_requires_its_scenario_file(self):
        guide = self.root / "tests/agent-instructions/README.md"
        guide.parent.mkdir(parents=True)
        guide.write_text("[Scenario definitions](scenarios.toml)\n")
        self.fails("scenarios.toml")
        guide.with_name("scenarios.toml").write_text("[test]\n")
        self.assertEqual(list(check(self.root, 1)), [])

    def test_untracked_phase_cannot_satisfy_a_staged_link(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        self.enterContext(patch.dict(os.environ, env, clear=True))

        def git(*args):
            subprocess.run(["git", *args], cwd=self.root, check=True)

        git("init", "-q")
        self.skill.write_text(self.skill.read_text() + "[Phase](phase.md)\n")
        git("add", "--", ".")
        phase = self.skill.with_name("phase.md")
        phase.write_text("# Phase\n")
        self.assertEqual(list(check(self.root, 1)), [])
        self.assertIn("phase.md", "\n".join(check(self.root, 1, hook=True)))
        git("add", "--", ".claude/skills/demo/phase.md")
        self.assertEqual(list(check(self.root, 1, hook=True)), [])

    def test_description_must_be_plain_text(self):
        original = self.skill.read_text()
        for value in ("# missing", "Bad: value", "[unfinished", "|", "null"):
            with self.subTest(value=value):
                self.skill.write_text(original.replace("Demonstrate a task", value))
                self.fails("invalid skill metadata")

    def test_github_anchor(self):
        (self.root / "AGENTS.md").write_text("# Guide {#start}\n")
        self.fails("missing GitHub anchor")

    def test_anchor_in_example_is_not_a_target(self):
        (self.root / "AGENTS.md").write_text("```md\n# Guide {#start}\n```\n")
        self.fails("missing explicit anchor")

    def test_wrong_fragment(self):
        self.skill.write_text(self.skill.read_text().replace("#start", "#wrong"))
        self.fails("missing explicit anchor ../../../AGENTS.md#wrong")

    def test_duplicate_active_anchors(self):
        guide = self.root / "AGENTS.md"
        text = guide.read_text()
        for duplicate in ('<a name="start"></a>', "## Other {#start}"):
            guide.write_text(text + "```md\n" + duplicate + "\n```\n")
            self.assertEqual(list(check(self.root, 1)), [])
            guide.write_text(text + duplicate + "\n")
            self.fails("duplicate anchor start")

    def test_unknown_make_target_in_prose(self):
        text = (
            self.skill.read_text()
            + "Run `make verify ARG=x` or `make --help`.\n```md\n`make missing`\n```\n"
        )
        self.skill.write_text(text)
        self.assertEqual(list(check(self.root, 1)), [])
        self.skill.write_text(text + "Run `make missing`.\n")
        self.fails("unknown Make target missing")

    def test_advice_identifies_repetition_and_cycles_without_blocking(self):
        other = self.skill.parent.parent / "other/SKILL.md"
        other.parent.mkdir()
        catalog = self.dev / "agent-workflow.md"
        catalog.write_text(
            catalog.read_text() + "[Other](../../.claude/skills/other/SKILL.md)\n"
        )
        paragraph = "word " * 24
        self.skill.write_text(
            self.skill.read_text() + "[Other](../other/SKILL.md)\n\n" + paragraph
        )
        other.write_text(
            "---\nname: other\ndescription: Other task\n---\n[Demo](../demo/SKILL.md)\n\n"
            + paragraph
        )
        self.assertEqual(list(check(self.root, 1)), [])
        advice = "\n".join(api["advice"](self.root))
        self.assertIn("repeated paragraph", advice)
        self.assertIn("skill link cycle", advice)

    def test_advice_covers_split_checklists_without_inventing_skill_cycles(self):
        paragraph = "Repeated instructions for two different checklists. " * 5
        for name in ("contracts.md", "runtime.md"):
            self.skill.with_name(name).write_text(
                "[Back to skill](../demo/SKILL.md)\n\n" + paragraph
            )
        advice = "\n".join(api["advice"](self.root))
        self.assertIn("demo/contracts.md", advice)
        self.assertIn("demo/runtime.md", advice)
        self.assertNotIn("cycle", advice)

    def test_uncatalogued_skill(self):
        catalog = self.dev / "agent-workflow.md"
        catalog.write_text("```md\n" + catalog.read_text() + "```\n")
        self.fails("demo: missing skill catalog link")

    def test_missing_skill(self):
        self.skill.unlink()
        self.fails("missing SKILL.md")
        self.skill.parent.rmdir()
        self.fails("missing or external target")

    def test_legacy_ids(self):
        self.index.write_text(self.index.read_text() * 2)
        self.fails("duplicate")
        self.index.write_text("")
        self.fails("missing")

    def test_wrong_record(self):
        self.record.write_text("# 1. Example\n\n```md\nOnly an example\n```\n")
        self.fails("wrong or empty lesson")
        self.record.write_text("# 2. Other\n\nEvidence\n")
        self.fails("wrong or empty lesson")
        self.record.unlink()
        self.fails("missing lesson")

    def test_legacy_example_does_not_count(self):
        self.index.write_text("```md\n" + self.index.read_text() + "```\n")
        self.fails("missing, duplicate or reordered legacy lesson ID")

    def test_only_one_canonical_record_per_legacy_id(self):
        other = self.record.with_name("other.md")
        other.write_text("# Another lesson\n\nEvidence\n")
        self.assertEqual(list(check(self.root, 1)), [])
        other.write_text("# 1. Duplicate\n\nOther evidence\n")
        self.fails("unindexed numbered lesson")


if __name__ == "__main__":
    unittest.main()
