# 37. CPython `OSError(errno, msg, filename)` dispatches to the right subclass

**Lesson:** Every PyO3 binding surfacing a Rust `std::io::Error` must
build the Python exception with the 3-tuple `(errno, msg, filename)`
form — `errno` from `io::Error::raw_os_error()`, `filename` from the
path that triggered the failure. This requires capturing the `Path` at
the failure site, not just the `io::Error`; a blanket `From<io::Error>`
impl drops it. Verify with a round-trip test inspecting `err.errno` and
`err.filename`, not just the exception class — a test catching `OSError`
passes against the buggy code.

The constructor is overloaded by arity. `OSError(errno, message,
filename)` dispatches to the matching subclass (`FileNotFoundError` for
`ENOENT`, `PermissionError` for `EACCES`) and populates `err.errno` /
`err.filename`. `OSError(message)` loses the dispatch entirely: every
I/O failure surfaces as bare `OSError` with `errno is None`. The 1-arg
form is the natural shape when bridging `io::Error::to_string()` and the
default everyone reaches for first.

**`bca.analyze(missing_path)` raised bare `OSError`** (#265 batch,
`f91fac0`). Python callers writing `except FileNotFoundError as e:
e.filename` never matched the subclass and never saw the path. The fix
carries the originating `PathBuf` through `AnalysisError::Io { source,
path }` and constructs `PyOSError::new_err((source.raw_os_error(),
source.to_string(), path.display().to_string()))`.
