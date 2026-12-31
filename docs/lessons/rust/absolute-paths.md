# 20. `PathBuf::join(absolute)` silently replaces the base

**Lesson:** When normalizing a path for "place this under a base",
iterate `Path::components()` and discriminate by the `Component` enum
(`Prefix`, `RootDir`, `CurDir`, `ParentDir`, `Normal`) rather than
stripping prefix bytes. `Component` is cross-platform — it surfaces the
Windows `Prefix` variant explicitly, so one code path handles
`/tmp/a/b`, `./a/b`, and `D:\a\b`. Whenever a normalized path is about
to reach `PathBuf::join`, assert (or design so) it cannot be absolute on
**any** platform.

`PathBuf::from("/tmp").join("/etc/passwd")` returns `/etc/passwd`. The
behaviour is documented and easy to miss: a normalizer stripping Unix
`/` or `./` prefixes leaves the Windows `Prefix` component (`D:\`)
intact, after which `join` treats the path as absolute and drops the
base. Invisible on Unix.

**`bca metrics -o tmpdir` wrote files to the drive root on Windows**
(`4113bc6`). `handle_path` stripped Unix-style prefixes before
`output_path.join(cleaned)`. Input `D:\a\src\foo.rs` left `cleaned`
starting with `D:\`, so output landed under `D:\a\src\…` instead of the
requested base. Three Windows smoke tests caught it; Unix CI was clean.
Windows-only coverage is load-bearing here — a fix verified only on Unix
can ship a regression that wipes out user output.
