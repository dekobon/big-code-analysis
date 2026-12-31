# Keep independent change entries and record release membership

**Accepted.** Parallel contributors frequently conflict in the shared Unreleased section.
Each contributor now owns a [change entry](../../changes/README.md). A release coordinator selects
entries from a frozen revision. An immutable JSON receipt records their IDs, paths, text, categories,
compatibility declarations and SHA-256 digests. The coordinator commits the receipt and rendered
notes with the version bump in one direct child of the frozen source. The parent identifies the
source without a circular commit reference.

Release history through 2.7.0 stays in [CHANGELOG.md](../../CHANGELOG.md). Later releases retain
each recorded entry in place. Stable receipts consume entries, while pre-release receipts preserve
their eligibility. This keeps release archives and note extraction compatible. It costs a growing
set of small files. Measure validation cost before introducing a shared index. Revisit release
membership before supporting independent maintenance branches.
