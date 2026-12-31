# Writing a changelog entry

For each user-visible change, include one file in [entries](entries/) with the implementation.
Describe what users observe. Include known changes to metric values, such as a corrected argument
count for PHP constructors. Pure refactors, internal tooling, tests and documentation changes need
no entry. Only release preparation edits [CHANGELOG.md](../CHANGELOG.md).

## Create an entry

From the repository root, replace the example with your change:

```console
cargo xtask changes new perl-lines fixed 'Fixed line counting in Perl heredocs (#123).'
cargo xtask changes preview
make check-changes
```

`new` creates `changes/entries/<slug>-<id>.<category>.md` and prints the path. Review the file
and include it in the same commit as the change.
The commands use [Python](https://www.python.org/) 3.11 or newer and the standard
library. `python3 -I -B utils/changes.py` accepts the same arguments after `changes` without a
[Cargo](https://doc.rust-lang.org/cargo/) build. `cargo xtask changes validate` checks local
entries, receipts and generated sections. `make check-changes` also runs the tool's tests.

- Choose a slug of up to 64 lowercase ASCII letters, digits and single separating hyphens.
  The tool supplies a random ID. Two workers can use the same slug independently.
- Use `added`, `changed`, `deprecated`, `removed`, `fixed`, `performance` or `security`.
  Follow [coordinated disclosure](../SECURITY.md) before putting sensitive information in a public file.
- Supply the text as one argument, `--file PATH` or `--file -` for standard input. Write Markdown
  paragraphs without an outer bullet or headings. Use absolute inline links because the rendered
  text moves to the repository root. The renderer supplies indentation and category headings.
- To revise a pending entry, edit its file. If an unreleased change is reverted, withdraw its
  unrecorded entry with it. After a receipt records the entry, keep its path and content unchanged.
  Describe a correction or reversal in a new entry and cite the original ID.
- If a branch predates this workflow, convert its additions under Unreleased to individual files.
  Preserve the target branch's changelog and check the preview against the original wording.
  On an ID collision recreate only the unrecorded entry with `new` and check the merged tree.

## Declare compatibility

Use `--impact` according to [STABILITY.md](../STABILITY.md). The default is `patch`. Impact and
category are independent. For example, a new language uses `added` with `--impact additive`.
To change an impact before the first receipt, edit the first line of the file,
such as `<!-- impact: additive -->`, and leave a blank line before the text.

| Impact | Eligibility |
| --- | --- |
| `patch` | Any stable release. Include all known value changes. |
| `additive` | Minor or major release for an additive interface change. |
| `breaking` | Major release only. Mark the text `**(breaking)**`. |
| `msrv` | Minor or major release for a minimum Rust version increase. Include `**(breaking)**`. |
| `exception` | Reviewed minor-release exception or major release. Include `**(breaking)**` and a `Justification: ...` paragraph. |
| `deferred` | Proposal only. Preview lists it separately. Activate with the correct impact when implemented. |

Never defer an implemented incompatibility to make a release pass. Review the actual code against
the declarations. An incompatible pending entry blocks stable preparation. A pre-release can preview
the complete active set without consuming stable eligibility.

## Prepare a release

Only the release coordinator runs these steps, once per candidate. Use a clean, committed source
revision on `main` before editing version pins. Substitute the actual version and UTC date:

```console
cargo xtask changes validate --base <previous-release-commit>
cargo xtask changes preview
cargo xtask changes receipt <version> --date YYYY-MM-DD
cargo xtask changes prepare <version> --date YYYY-MM-DD
```

`receipt` prints deterministic JSON without writing files. `prepare` writes `changes/releases/<version>.json`, then
inserts the dated section and updates comparison links. Both commands default to the current UTC
date. Never redirect output into `changes/`. Review the selected IDs and compare the prepared
receipt with the preview from the same revision and date. An empty release fails. Entries remain
in place. A later change belongs to the next release.

Follow the [release checklist](../RELEASING.md) for version pins and generated artifacts. Commit
preparation as one direct child of the frozen source. Run `make release-check VERSION=<version>`
before tagging. It includes `make verify-changelog VERSION=<version>`, which runs
`cargo xtask changes verify-release <version>` through the shared Python implementation.
This checks the parent, version, preparation paths, previous records, selection and rendered output.
A shallow checkout needs at least the parent. No change command commits, tags or publishes.

For a rehearsal use the project's pre-release syntax, such as `2.8.0-rc1`. Its receipt freezes the
included text. Stable preparation lists those IDs again until their first stable release. This
workflow assumes a single mainline. Define a separate release-line policy before using maintenance
branches or backports.

## Recover or retry

If preparation stops after writing only the receipt, inspect it and run
`cargo xtask changes prepare <version> --resume` with the original source and no other edits.
The tool recomputes the receipt and refuses mismatches. If both outputs exist, validate them and
continue the checklist. Preserve unexpected changes and stop on a moved candidate. For a different
candidate, start fresh from a verified clean revision. Never replace an existing release receipt.

After a publication failure, follow [release recovery](../RELEASING.md) for the same tagged
revision. A receipt describes the selected changes. Confirm delivery separately for each registry.
See the [design decision](../docs/decisions/permanent-change-entries.md) for the historical boundary.
