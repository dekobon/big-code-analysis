#!/usr/bin/env python3
"""Verify bounded documentation producer perturbations and restore exact source.

Run from the repository root with --out pointing to an owned evidence directory.
The AST substitutions are temporary verification inputs, never shipped changes.

With --check-anchors it builds, mutates and records nothing: it checks that every
case's file is tracked, that `old != new`, and that `old` occurs exactly once, and
exits non-zero naming each case that fails. --out is not needed and a dirty tree is
allowed. Both modes refuse an empty case list.

Self-tested by `fuzz/check_documentation_producers-test.py`
(`python3 -B -m unittest -q fuzz/check_documentation_producers-test.py`).
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess


def cases():
    """Return unique producer anchors and independently expected rejection sites."""
    qualification = (
        "big-code-analysis-ast/src/documentation/collector/qualifications.rs"
    )
    collector = "big-code-analysis-ast/src/documentation/collector.rs"
    root = "self.index.canonical.nodes[0].evidence"
    yield (
        "candidate-root",
        qualification,
        "            let node =\n"
        "                self.index.canonical.nodes[self.index.owner_nodes[candidate.owner.0].0].evidence;",
        f"            let node = {root};",
        "qualification candidate evidence differs from owner",
    )
    yield (
        "reference-root",
        qualification,
        "        self.qualify(Qualified::Reference(document), node, qualification, budget)",
        f"        self.qualify(Qualified::Reference(document), {root}, qualification, budget)",
        "qualification reference evidence is not a document fragment",
    )
    for name, reason in [
        ("candidate-resolution", "Ambiguous"),
        ("reference-resolution", "Conditional"),
    ]:
        yield (
            name,
            collector,
            "    Ok(builder.index)\n}",
            "    for association in &mut builder.index.facts.associations {\n"
            f"        if association.resolution == Resolution::Unresolved(UnresolvedReason::{reason}) {{\n"
            "            association.resolution = Resolution::Resolved;\n        }\n    }\n    Ok(builder.index)\n}",
            "seed association resolution",
        )
    changes = {
        "repeat-slot": "for owner in &mut builder.index.facts.owners { if let Owner::Slot(slot) = owner { slot.role = SlotRole::Binding; } }",
        "repeat-binding": "for association in &mut builder.index.facts.associations { association.binding = Some(builder.index.canonical.nodes[0].evidence); }",
        "repeat-scope": "for association in &mut builder.index.facts.associations { let mut node = association.lexical_scope.node().as_tree_sitter(); node.edit(&tree_sitter::InputEdit { start_byte: 0, old_end_byte: 0, new_end_byte: 1, start_position: tree_sitter::Point::new(0, 0), old_end_position: tree_sitter::Point::new(0, 0), new_end_position: tree_sitter::Point::new(0, 1) }); association.lexical_scope = builder.index.source.node(node)?; }",
    }
    for name, change in changes.items():
        replacement = (
            "    thread_local! { static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }\n"
            "    let second = CALLS.with(|calls| { let n = calls.get() + 1; calls.set(n); n == 2 });\n"
            f"    if second {{ {change} }}\n    Ok(builder.index)\n}}"
        )
        yield (
            name,
            collector,
            "    Ok(builder.index)\n}",
            replacement,
            "nondeterministic slot fields"
            if name == "repeat-slot"
            else "nondeterministic node evidence",
        )


def run(out, name, test, mutation):
    """Rebuild and run one exact guard; retain complete output and return status."""
    command = [
        "cargo",
        "+nightly",
        "test",
        "--manifest-path",
        "fuzz/Cargo.toml",
        "--locked",
        "--lib",
        test,
        "--",
        "--exact",
        "--nocapture",
    ]
    env = os.environ.copy()
    env.pop("BCA_FUZZ_PRODUCER_TOKEN", None)
    # The case lives in a token file that exists only for this run, so the
    # variable, if a shell keeps it exported, names nothing afterwards and
    # cannot flip an ordinary run's expectations.
    token = out / f"{name}.token"
    if mutation:
        token.write_text(mutation)
        env["BCA_FUZZ_PRODUCER_TOKEN"] = str(token)
    try:
        result = subprocess.run(
            command, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
        )
    finally:
        token.unlink(missing_ok=True)
    output = result.stdout.decode(errors="replace")
    (out / f"{name}.log").write_bytes(result.stdout)
    if "error[E" in output or "could not compile" in output:
        raise RuntimeError(f"{name}: compilation failure is not a catch")
    return {
        "command": command,
        "mutation_env": mutation,
        "exit": result.returncode,
    }, output


def require(condition, *context):
    """Stop the run when a check fails; unlike `assert`, `-O` cannot remove it."""
    if not condition:
        raise SystemExit(f"producer check failed: {context!r}")


def anchor_failures(root, checked):
    """One line per case of `checked` whose file is untracked or whose
    anchor would not perturb exactly one site."""
    failures = []
    for name, filename, old, new, _message in checked:
        tracked = subprocess.run(
            ["git", "ls-files", "--error-unmatch", "--", filename],
            cwd=root,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if tracked.returncode != 0:
            failures.append(f"{name}: {filename} is not tracked by git")
            continue
        if old == new:
            failures.append(f"{name}: `old` equals `new`")
            continue
        found = (root / filename).read_bytes().count(old.encode())
        if found != 1:
            failures.append(f"{name}: `old` occurs {found} times in {filename}, need exactly 1")
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--check-anchors", action="store_true")
    args = parser.parse_args()
    checked = list(cases())
    if not checked:
        raise SystemExit("producer anchors: no cases to check")
    if args.check_anchors:
        # The case paths are repository-relative; `make` may run this from
        # another directory.
        failures = anchor_failures(Path(__file__).resolve().parent.parent, checked)
        for line in failures:
            print(line)
        if failures:
            raise SystemExit(f"producer anchors: {len(failures)} case(s) failed")
        print(f"producer anchors: all {len(checked)} cases match exactly once")
        return
    if args.out is None:
        parser.error("--out is required unless --check-anchors is given")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if subprocess.check_output(["git", "status", "--porcelain"]):
        raise SystemExit("producer verification requires a clean tracked checkpoint")
    head = subprocess.check_output(["git", "rev-parse", "HEAD"]).decode().strip()
    prefix = "documentation::tests::harness_contract::"
    records = []
    for name, filename, old, new, message in checked:
        path = Path(filename)
        subprocess.run(
            ["git", "ls-files", "--error-unmatch", filename],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        original = path.read_bytes()
        require(old != new and original.count(old.encode()) == 1, name, "anchor")
        (out / f"{name}.original").write_bytes(original)
        test = prefix + (
            "producer_second_collection_repeat_control"
            if name.startswith("repeat-")
            else "producer_qualification_runtime_and_registry_controls"
        )
        baseline, text = run(out, name + "-setup", test, None)
        require(baseline["exit"] == 0 and "1 passed" in text, name, "invalid setup")
        try:
            path.write_bytes(original.replace(old.encode(), new.encode()))
            controlled, text = run(out, name + "-controlled", test, name)
            require(
                controlled["exit"] == 0 and "1 passed" in text,
                name,
                "wrong controlled outcome",
            )
            ordinary_test = (
                test
                if name.startswith("repeat-")
                else "documentation::tests::registry_executes_every_dispatch_and_edge_assertion"
            )
            ordinary, text = run(out, name + "-ordinary", ordinary_test, None)
            require(
                ordinary["exit"] == 101
                and message in text
                and f"{ordinary_test} ... FAILED" in text,
                name,
                "wrong ordinary failure",
            )
            setup_guard = None
            if name == "candidate-resolution":
                guard = "documentation::tests::qualification_oracle_rejects_same_reasons_on_the_wrong_candidate"
                setup_guard, text = run(out, name + "-negative-setup", guard, None)
                require(
                    setup_guard["exit"] == 101
                    and f"{guard} ... FAILED" in text
                    and "wrong-candidate setup resolution" in text
                    and "candidate owner identity" not in text,
                    name,
                    "negative control swallowed invalid resolution setup",
                )
            records.append(
                {
                    "name": name,
                    "revision": head,
                    "baseline": baseline,
                    "controlled": controlled,
                    "ordinary": ordinary,
                    "negative_setup_guard": setup_guard,
                    "rejection": message,
                    "original_sha256": hashlib.sha256(original).hexdigest(),
                }
            )
        finally:
            path.write_bytes(original)
            require(path.read_bytes() == original, name, "source not restored")
            (out / "results.json").write_text(json.dumps(records, indent=2) + "\n")
        print(
            f"{name}: controlled rejection verified; ordinary guard failed at {message}",
            flush=True,
        )
    require(not subprocess.check_output(["git", "status", "--porcelain"]), "tree left dirty")
    require(
        subprocess.check_output(["git", "rev-parse", "HEAD"]).decode().strip() == head,
        "HEAD moved",
    )


if __name__ == "__main__":
    main()
