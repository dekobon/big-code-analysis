# 27. Share a private walker across deprecation shims to keep them thin

**Lesson:** Any deprecation cycle where the old and new APIs share most
of the work should land a **single private worker with the union shape**,
fronted by two thin public shims. Avoid "leave the old code alone, fork
a copy": it ships two implementations, doubles the surface where future
fixes must land, and lets the deprecated-on-paper path silently drift.
The same applies when adding a `from_X` constructor next to `new` —
extract the common construction body rather than copying it.

**`Source` and `analyze` kept the old walker thin via `metrics_inner`**
(#254, `41d5005`, `8b460fb`). Landing `Source<'a>` and
`analyze(source, options) -> Result<FuncSpace, MetricsError>` alongside
the deprecated `metrics` / `metrics_with_options` / `get_function_spaces*`
entry points used `pub(crate) fn metrics_inner(name: Option<String>, …)`
to carry the actual walk; the deprecated shims build
`name = Some(path.to_string_lossy().into_owned())` and call it, and
`analyze` destructures `Source` and calls the same. The follow-up
dropped a redundant `diagnostic_path` parameter once the path/name
relationship was consolidated — the diagnostic string now derives from
`name.as_deref().unwrap_or("<input>")`, eliminating one parameter and a
double allocation at every shim.
