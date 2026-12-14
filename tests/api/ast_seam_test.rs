//! Integration tests for the public [`Ast`] parse-once seam (#264).
//!
//! Two correctness guarantees underpin every test here:
//!
//! 1. **Concrete metric values flow end-to-end.** `Ast::parse` /
//!    `Ast::from_tree_sitter` must produce a [`FuncSpace`] whose
//!    headline metrics match a hand-computed expected value for the
//!    fixture source — not just match whatever the one-shot entry
//!    points happen to produce. Asserting against `analyze` here
//!    would be tautological because the production code makes
//!    `analyze` delegate to `Ast::parse(s)?.metrics(o)`.
//! 2. **Reuse is real.** A single `Ast` must support repeated
//!    [`Ast::metrics`] calls with different
//!    [`MetricsOptions::with_only`] selections; the resulting `FuncSpace`
//!    objects must carry only the requested metric families (and their
//!    declared dependencies).
//!
//! Per-language smoke tests are gated on the relevant Cargo feature so
//! the minimal-langs CI matrix entry
//! (`--no-default-features --features rust,typescript`) still compiles
//! and runs.

#![allow(clippy::float_cmp)]

#[cfg(any(feature = "rust", feature = "c", feature = "cpp"))]
use std::path::PathBuf;

use big_code_analysis::Ast;
#[cfg(feature = "rust")]
use big_code_analysis::Metric;
#[cfg(not(feature = "javascript"))]
use big_code_analysis::MetricsError;
#[cfg(any(feature = "rust", feature = "python", feature = "c", feature = "cpp"))]
use big_code_analysis::MetricsOptions;
#[cfg(feature = "rust")]
use big_code_analysis::SpaceKind;
// Deliberately the bare language list, with no `not(feature =
// "javascript")` arm (#1426). The two `LanguageDisabled` tests below also
// need these names, and with no language enabled at all, so the union used
// to carry that arm too — but it is true in every *single*-language build,
// which satisfied the union on its own and left the language arms below
// never load-bearing. `feature = "c"` had silently gone missing from them
// for exactly that reason. Those two tests now import the names
// themselves, so a dropped arm here is a hard error on that language's own
// feature-matrix leg.
#[cfg(any(
    feature = "rust",
    feature = "python",
    feature = "c",
    feature = "cpp",
    feature = "tcl",
    feature = "irules"
))]
use big_code_analysis::{LANG, Source};

// ----- End-to-end smoke tests, per language ------------------------------
//
// These previously asserted parity between `Ast::parse(s)?.metrics(o)` and
// `analyze(s, o)`, but since the production refactor makes the latter a
// thin delegate of the former (`src/spaces.rs`: `analyze` is literally
// `Ast::parse(source)?.metrics(options)`), that comparison reduced to
// `x == x` and would have passed under any mutation that broke both
// paths identically. The tests now anchor on concrete expected values
// per [`docs/development/lessons_learned.md`] lesson 2 — a mutation that
// drops the name, ignores `options.metrics`, or miscounts CCN would
// flip at least one of these assertions.

#[cfg(feature = "rust")]
#[test]
fn parse_then_metrics_rust_matches_hand_computed_values() {
    // `fn f` has CCN base 1 + the `if` branch = 2; rolled up under the
    // synthetic Unit FuncSpace the file-level base of 1 adds → 3.
    // Cognitive complexity of one non-nested `if` is 1 on the function
    // and 1 propagated up = 2.
    let source = b"fn f(x: i32) -> i32 { if x > 0 { 1 } else { -1 } }".as_slice();
    let space =
        Ast::parse(Source::new(LANG::Rust, source).with_name(Some("snippet.rs".to_owned())))
            .expect("rust feature enabled")
            .metrics(MetricsOptions::default())
            .expect("walker succeeds");

    assert_eq!(space.name.as_deref(), Some("snippet.rs"));
    assert_eq!(space.kind, SpaceKind::Unit);
    assert_eq!(space.metrics.cyclomatic.cyclomatic_sum(), 3);
    assert_eq!(space.metrics.cognitive.cognitive_sum(), 2);
}

#[cfg(feature = "python")]
#[test]
fn parse_then_metrics_python_matches_hand_computed_values() {
    // Class `C` with one method `m` containing one `if`. Python rolls
    // every scope (file + class + method) through the CCN sum, so
    // method-1 + class-1 + file-1 + if-1 = 4. NOM counts the single
    // user-defined function.
    let source =
        b"class C:\n    def m(self, x):\n        if x:\n            return 1\n        return 0\n"
            .as_slice();
    let space = Ast::parse(Source::new(LANG::Python, source))
        .expect("python feature enabled")
        .metrics(MetricsOptions::default())
        .expect("walker succeeds");

    assert_eq!(space.metrics.cyclomatic.cyclomatic_sum(), 4);
    assert_eq!(space.metrics.nom.functions_sum(), 1);
}

#[cfg(feature = "cpp")]
#[test]
fn parse_then_metrics_cpp_with_preproc_matches_hand_computed_values() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use big_code_analysis::{PreprocFile, PreprocResults};

    // `DBG` is declared as a macro, so `c_macro::replace` runs before
    // the parser sees the source and substitutes `DBG` → `$$$`. The
    // resulting `int f(int x) { return $$$ ? x : 0; }` still has one
    // ternary, so cyclomatic_sum = file-1 + fn-1 + ?:-1 = 3.
    let source = b"int f(int x) { return DBG ? x : 0; }".as_slice();
    let path = PathBuf::from("foo.c");
    let files = HashMap::from([(path.clone(), PreprocFile::new_macros(&["DBG"]))]);
    let pr = Arc::new(PreprocResults { files });

    let space = Ast::parse(
        Source::new(LANG::Cpp, source)
            .with_name(Some("foo.c".to_owned()))
            .with_preproc_path(Some(&path))
            .with_preproc(Some(pr)),
    )
    .expect("cpp feature enabled")
    .metrics(MetricsOptions::default())
    .expect("walker succeeds");

    assert_eq!(space.name.as_deref(), Some("foo.c"));
    assert_eq!(space.metrics.cyclomatic.cyclomatic_sum(), 3);
}

/// The C-family preprocessor arm in `get_fake_code` (#721) runs
/// `c_macro::replace` for the dedicated `LANG::C` too, not just the C++
/// dialects — a `#define`d identifier is substituted before the C parser
/// sees the source. This mirrors the `Cpp` preproc test above so the new
/// C arm of that `match` has direct coverage.
///
/// The `cyclomatic_sum` assertion alone does *not* provide that
/// coverage, which is why the source-bytes assertion below exists.
/// `DBG ? x : 0` and `$$$ ? x : 0` have the same complexity, so the
/// metric holds whether or not the arm ran: measured by disabling the
/// `LANG::C | LANG::Cpp | LANG::Mozcpp` arm in `get_fake_code`, against
/// which this test passed unchanged while
/// `cpp_ast_source_reflects_preproc_expansion` correctly failed. The
/// `Cpp` sibling above has the same blind spot but is covered by that
/// test; the `C` arm had nothing (#1154).
#[cfg(feature = "c")]
#[test]
fn parse_then_metrics_c_with_preproc_matches_hand_computed_values() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use big_code_analysis::{PreprocFile, PreprocResults};

    // `DBG` is declared as a macro, so `c_macro::replace` runs before the
    // C parser sees the source and substitutes `DBG` → `$$$`. The
    // resulting `int f(int x) { return $$$ ? x : 0; }` still has one
    // ternary, so cyclomatic_sum = unit-1 + fn-1 + ?:-1 = 3.
    let source = b"int f(int x) { return DBG ? x : 0; }".as_slice();
    let path = PathBuf::from("foo.c");
    let files = HashMap::from([(path.clone(), PreprocFile::new_macros(&["DBG"]))]);
    let pr = Arc::new(PreprocResults { files });

    let ast = Ast::parse(
        Source::new(LANG::C, source)
            .with_name(Some("foo.c".to_owned()))
            .with_preproc_path(Some(&path))
            .with_preproc(Some(pr)),
    )
    .expect("c feature enabled");

    // The discriminating assertion: the C arm ran and rewrote the bytes.
    assert!(ast.source().windows(3).any(|w| w == b"$$$"));
    assert!(!ast.source().windows(3).any(|w| w == b"DBG"));

    let space = ast
        .metrics(MetricsOptions::default())
        .expect("walker succeeds");

    assert_eq!(space.name.as_deref(), Some("foo.c"));
    assert_eq!(space.metrics.cyclomatic.cyclomatic_sum(), 3);
}

// ----- Reuse: two with_only calls against the same parse -----------------

#[cfg(feature = "rust")]
#[test]
fn metrics_can_be_recomputed_with_different_selections() {
    let source_bytes = b"fn f(x: i32) -> i32 { if x > 0 { 1 } else { -1 } }".as_slice();
    let ast = Ast::parse(Source::new(LANG::Rust, source_bytes)).expect("rust feature enabled");

    let loc_only = ast
        .metrics(MetricsOptions::default().with_only(&[Metric::Loc]))
        .expect("walker succeeds");
    let cyc_only = ast
        .metrics(MetricsOptions::default().with_only(&[Metric::Cyclomatic]))
        .expect("walker succeeds");

    // `Loc` was requested in the first call, `Cyclomatic` in the
    // second. Each call's `FuncSpace` should carry a populated value
    // for the requested family and a `Default` (zero) for the other —
    // confirms `MetricsOptions::with_only` is honored per call rather
    // than carried over from a previous walk.
    assert!(loc_only.metrics.loc.ploc() > 0);
    assert_eq!(loc_only.metrics.cyclomatic.cyclomatic_sum(), 0);

    assert!(cyc_only.metrics.cyclomatic.cyclomatic_sum() > 0);
    assert_eq!(cyc_only.metrics.loc.ploc(), 0);
}

// ----- Static `Send + Sync` contract -------------------------------------
//
// `big-code-analysis-book/src/library/parse-once.md` advertises `Ast` as
// `Send + Sync`. Both traits are auto-derived from the held
// `AstInner` (which currently wraps a per-language `Parser<T>` containing
// only `Vec<u8>` + `tree_sitter::Tree` + `PhantomData<T>`) plus
// `Option<String>`. A future field on `AstInner` or `Parser<T>` carrying
// `Rc<T>`, `RefCell<T>`, a raw `*mut`, or any non-`Sync` smart pointer
// would silently strip the auto-trait — and this assertion would then
// fail to compile, alerting the author before the docs go out of sync.
#[cfg(feature = "rust")]
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Ast>();
};

// ----- Tree-adoption path produces the same headline values --------------
//
// Previously compared against `metrics_from_tree`, but the production
// refactor made that function a thin delegate of `ast_from_tree_dispatch
// + AstInner::run_metrics` — i.e. exactly what `Ast::from_tree_sitter`
// dispatches through — so the comparison was tautological. The test now
// asserts the adoption path against the same hand-computed CCN as the
// `Ast::parse` Rust test above; if either path diverges from those
// values, the assertion fires.

// Differential check that the user-supplied tree is the one the metric
// walker reads — not a silent re-parse of `code` inside
// `Ast::from_tree_sitter`. The tree is built with
// `set_included_ranges` so it sees only the first two of the three
// top-level functions in `code`; a silent re-parse would see all three
// and `nom.functions_sum()` would jump from 2 to 3.
#[cfg(feature = "rust")]
#[test]
fn from_tree_sitter_walks_supplied_tree_not_a_reparse() {
    let code = b"fn a() {} fn b() {} fn c() {}".to_vec();
    let restricted_end = b"fn a() {} fn b() {}".len();

    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(
            &LANG::Rust
                .tree_sitter_language()
                .expect("rust feature enabled"),
        )
        .expect("rust grammar compatible");
    parser
        .set_included_ranges(&[tree_sitter::Range {
            start_byte: 0,
            end_byte: restricted_end,
            start_point: tree_sitter::Point { row: 0, column: 0 },
            end_point: tree_sitter::Point {
                row: 0,
                column: restricted_end,
            },
        }])
        .expect("range covers a single contiguous slice");
    let tree = parser
        .parse(&code, None)
        .expect("parser has a language and a range set");

    let space = Ast::from_tree_sitter(LANG::Rust, tree, code, None)
        .expect("rust feature enabled")
        .metrics(MetricsOptions::default())
        .expect("walker succeeds");

    assert_eq!(space.metrics.nom.functions_sum(), 2);
}

#[cfg(feature = "rust")]
#[test]
fn from_tree_sitter_adopts_caller_built_tree() {
    let source = b"fn f(x: i32) -> i32 { if x > 0 { 1 } else { -1 } }".to_vec();
    let path = PathBuf::from("foo.rs");

    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(
            &LANG::Rust
                .tree_sitter_language()
                .expect("rust feature enabled"),
        )
        .expect("rust grammar compatible");
    let tree = parser
        .parse(&source, None)
        .expect("parser has a language set");

    let space = Ast::from_tree_sitter(
        LANG::Rust,
        tree,
        source,
        Some(path.to_string_lossy().into_owned()),
    )
    .expect("rust feature enabled")
    .metrics(MetricsOptions::default())
    .expect("walker succeeds");

    // Same fixture as `parse_then_metrics_rust_matches_hand_computed_values`
    // — adoption must produce the same CCN as bytes-based parsing.
    assert_eq!(space.name.as_deref(), Some("foo.rs"));
    assert_eq!(space.kind, SpaceKind::Unit);
    assert_eq!(space.metrics.cyclomatic.cyclomatic_sum(), 3);
}

// ----- `as_tree_sitter` + `source` are consistent ------------------------

#[cfg(feature = "rust")]
#[test]
fn as_tree_sitter_walks_held_source() {
    let source_bytes = b"fn f() { 42 }".as_slice();
    let ast = Ast::parse(Source::new(LANG::Rust, source_bytes)).expect("rust feature enabled");

    let root = ast.as_tree_sitter().root_node();
    assert_eq!(root.kind(), "source_file");

    // The held bytes the tree references must round-trip through
    // every node's byte range — if `source()` ever returned a
    // different buffer than `as_tree_sitter()` was built against,
    // `utf8_text` would either panic or return mojibake.
    let text = root.utf8_text(ast.source()).expect("source is valid utf-8");
    assert_eq!(text, "fn f() { 42 }");
}

// ----- `LanguageDisabled` propagation ------------------------------------

// Mirror `langs::tests::disabled_language_dispatch_returns_language_disabled`:
// gated on the per-language feature being OFF, so it only fires under
// the minimal-langs CI matrix entry.
#[cfg(not(feature = "javascript"))]
#[test]
fn ast_parse_returns_language_disabled_for_off_feature() {
    // Imported here rather than taken from the shared `use` above: this
    // test runs with no language feature enabled at all, which that
    // import's union deliberately no longer covers.
    use big_code_analysis::{LANG, Source};

    let err = Ast::parse(Source::new(LANG::Javascript, b"")).unwrap_err();
    assert!(matches!(
        err,
        MetricsError::LanguageDisabled(LANG::Javascript)
    ));
}

#[cfg(all(feature = "rust", not(feature = "javascript")))]
#[test]
fn ast_from_tree_sitter_returns_language_disabled_for_off_feature() {
    use big_code_analysis::LANG;

    // The dispatch arm rejects the disabled language *before* touching
    // the tree, so it is fine to hand it a tree built from an enabled
    // grammar (Rust here). This exercises the `Err(LanguageDisabled)`
    // arm of `ast_from_tree_dispatch` directly, instead of the proxy
    // assertion on `LANG::tree_sitter_language` that an earlier
    // version of this test used.
    let source = b"fn f() {}".to_vec();
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(
            &LANG::Rust
                .tree_sitter_language()
                .expect("rust feature enabled"),
        )
        .expect("rust grammar compatible");
    let tree = parser
        .parse(&source, None)
        .expect("parser has a language set");

    let err = Ast::from_tree_sitter(LANG::Javascript, tree, source, None).unwrap_err();
    assert!(matches!(
        err,
        MetricsError::LanguageDisabled(LANG::Javascript)
    ));
}

// ----- C++ preprocessor: `Ast::source` returns expanded bytes ------------

#[cfg(feature = "cpp")]
#[test]
fn cpp_ast_source_reflects_preproc_expansion() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use big_code_analysis::{PreprocFile, PreprocResults};

    // `DBG` is a macro; `c_macro::replace` blanks every macro
    // identifier to `$`-padded sentinels before the parser sees it.
    // The parsed (and held) source bytes are therefore not the
    // original input.
    let original = b"int f(int x) { return DBG ? x : 0; }".as_slice();
    let path = PathBuf::from("foo.c");

    let mut files = HashMap::new();
    files.insert(path.clone(), PreprocFile::new_macros(&["DBG"]));
    let pr = Arc::new(PreprocResults { files });

    let ast = Ast::parse(
        Source::new(LANG::Cpp, original)
            .with_preproc_path(Some(&path))
            .with_preproc(Some(pr)),
    )
    .expect("cpp feature enabled");

    let expanded = ast.source();
    // The exact replacement is `c_macro::replace`'s contract: macro
    // identifiers become same-length `$` runs. We avoid duplicating
    // the algorithm in the test by asserting the observable
    // properties:
    //
    // 1. The buffer length is preserved (replacement is in-place
    //    same-width substitution).
    // 2. `DBG` no longer appears.
    // 3. The same number of `$` bytes appear as the macro's length.
    assert_eq!(expanded.len(), original.len());
    assert!(!expanded.windows(3).any(|w| w == b"DBG"));
    #[allow(clippy::naive_bytecount)]
    let dollars = expanded.iter().filter(|&&b| b == b'$').count();
    assert_eq!(dollars, "DBG".len());
}

// ----- `language()` + `name()` accessors ---------------------------------

#[cfg(feature = "rust")]
#[test]
fn language_and_name_accessors_match_constructors() {
    let named =
        Ast::parse(Source::new(LANG::Rust, b"fn f() {}").with_name(Some("snippet.rs".to_owned())))
            .expect("rust feature enabled");
    assert_eq!(named.language(), LANG::Rust);
    assert_eq!(named.name(), Some("snippet.rs"));

    let nameless = Ast::parse(Source::new(LANG::Rust, b"fn f() {}")).expect("rust feature enabled");
    assert_eq!(nameless.name(), None);
}

// ----- `Ast::ops` seam (#509) --------------------------------------------
//
// The single public operator/operand entry point. The name is carried
// straight from `Source::name` — including the `None` case. (The former
// `get_ops` path-positional shim that always derived a `Some(lossy-path)`
// was retired in #570; the byte-for-byte walk-parity tests against it went
// with it. Value coverage now lives in the per-language `check_ops` tests
// in `src/ops.rs`, which drive the `Ast::ops` seam directly.)

// Does `op` appear as an operator anywhere in the `Ops` tree? Operators
// live on whichever space owns them, so a fixture's operator may sit in a
// nested function space rather than the file-level `Ops`.
#[cfg(feature = "rust")]
fn ops_tree_contains_operator(ops: &big_code_analysis::Ops, op: &str) -> bool {
    ops.operators.iter().any(|o| o == op)
        || ops.spaces.iter().any(|s| ops_tree_contains_operator(s, op))
}

// A `None` source name flows through to a `None` top-level `Ops::name`,
// and the walk still produces operators.
#[cfg(feature = "rust")]
#[test]
fn ops_nameless_source_yields_none_name() {
    let ops = Ast::parse(Source::new(LANG::Rust, b"fn f() { let x = 1 + 2; }"))
        .expect("rust feature enabled")
        .ops()
        .expect("walker succeeds");
    assert_eq!(ops.name, None);
    assert!(!ops.name_was_lossy);
    // The walk still ran: an addition contributes the `+` operator.
    assert!(ops.operators.iter().any(|op| op == "+"));
}

// `Ast::from_tree_sitter(...).ops()` carries the explicit name end-to-end
// from a caller-built tree, with no path involved at any step.
#[cfg(feature = "rust")]
#[test]
fn ops_from_tree_sitter_carries_explicit_name() {
    let code = b"fn f() { let x = 1 + 2; }".to_vec();
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(
            &LANG::Rust
                .tree_sitter_language()
                .expect("rust feature enabled"),
        )
        .expect("rust grammar pinned to a compatible version");
    let tree = parser
        .parse(&code, None)
        .expect("parser has a language set");

    let ops = Ast::from_tree_sitter(LANG::Rust, tree, code, Some("from-tree.rs".to_owned()))
        .expect("rust feature enabled")
        .ops()
        .expect("walker succeeds");
    assert_eq!(ops.name.as_deref(), Some("from-tree.rs"));
    assert!(!ops.name_was_lossy);
    // Anchor: the walk actually ran over the adopted tree (`from_tree_sitter`
    // is the only ops path exercised here, not via the `Ast::parse` parity
    // tests), so guard against a named-but-empty `Ops`. The `+` sits in the
    // function space for this fixture.
    assert!(
        ops_tree_contains_operator(&ops, "+"),
        "walk must run over the adopted tree"
    );
}

// ----- `Ast::strip_comments` / `functions` / `dump` seams (#567) ---------
//
// The `Ast`-based counterparts of the parser-generic `rm_comments` /
// `function` free fns and the `AstCallback` dispatch (all retired in the
// 2.0 reshape, #570). Anchored on concrete expectations rather than
// parity against the soon-to-be-deleted paths, so the assertions survive
// the removal (lesson #2).

#[cfg(feature = "rust")]
#[test]
fn strip_comments_removes_comment_bytes() {
    // A line comment precedes a function whose body is comment-free.
    let source = b"// drop me\nfn f() { let x = 1; }\n";
    let stripped = Ast::parse(Source::new(LANG::Rust, source))
        .expect("rust feature enabled")
        .strip_comments()
        .expect("a strippable comment is present");
    // The comment text is gone; the code survives.
    assert!(!stripped.windows(2).any(|w| w == b"//"));
    assert!(!stripped.windows(7).any(|w| w == b"drop me"));
    assert!(stripped.windows(4).any(|w| w == b"fn f"));
}

#[cfg(feature = "rust")]
#[test]
fn strip_comments_returns_none_when_nothing_to_strip() {
    // No comments → nothing to remove → None (not Some(unchanged)).
    let stripped = Ast::parse(Source::new(LANG::Rust, b"fn f() {}\n"))
        .expect("rust feature enabled")
        .strip_comments();
    assert!(stripped.is_none());
}

#[cfg(feature = "rust")]
#[test]
fn functions_returns_each_span_with_name() {
    // Two top-level functions on known lines.
    let source = b"fn alpha() {}\nfn beta() {}\n";
    let funcs = Ast::parse(Source::new(LANG::Rust, source))
        .expect("rust feature enabled")
        .functions();
    let names: Vec<&str> = funcs.iter().filter_map(|f| f.name.as_deref()).collect();
    assert_eq!(names, vec!["alpha", "beta"]);
    // `alpha` is line 1, `beta` is line 2 (1-based, per `function`).
    assert_eq!(funcs[0].start_line, 1);
    assert_eq!(funcs[1].start_line, 2);
}

#[cfg(feature = "rust")]
#[test]
fn dump_returns_root_node_tree() {
    use big_code_analysis::AstCfg;

    let resp = Ast::parse(Source::new(LANG::Rust, b"fn f() {}"))
        .expect("rust feature enabled")
        .dump(AstCfg {
            id: "req-1".to_owned(),
            language: "rust".to_owned(),
            comment: false,
            span: false,
        });
    assert_eq!(resp.id, "req-1");
    assert_eq!(resp.language, "rust", "the dump echoes the language slug");
    let root = resp.root.expect("a root node is produced");
    // Rust's grammar roots at `source_file`; the lone `fn` is a child.
    assert_eq!(root.r#type, "source_file");
    assert!(
        root.children.iter().any(|c| c.r#type == "function_item"),
        "the function declaration must appear as a child node"
    );
    // `span: false` ⇒ no positions materialized on the root.
    assert!(root.span.is_none());
}

#[cfg(feature = "rust")]
#[test]
fn count_matches_named_kinds() {
    // Two `function_item`s among the file's nodes.
    let ast = Ast::parse(Source::new(LANG::Rust, b"fn a() {}\nfn b() {}\n"))
        .expect("rust feature enabled");
    let (matching, total) = ast.count(&["function_item".to_owned()]);
    assert_eq!(matching, 2);
    assert!(total > matching, "total must include non-matching nodes");
    // The `function` keyword filter resolves to the same callable
    // predicate, so it agrees with the exact-kind count here.
    let (by_keyword, _) = ast.count(&["function".to_owned()]);
    assert_eq!(by_keyword, 2);
}

#[cfg(feature = "rust")]
#[test]
fn find_returns_named_nodes() {
    // `find` returns nodes borrowing the `Ast`, so it must outlive them.
    let ast = Ast::parse(Source::new(LANG::Rust, b"fn a() {}\nfn b() {}\n"))
        .expect("rust feature enabled");
    let found = ast
        .find(&["function_item".to_owned()])
        .expect("find is infallible today");
    // Both function declarations surface; `count` and `find` agree.
    assert_eq!(found.len(), 2);
    // Negative control: a non-matching kind yields nothing — proves `find`
    // actually applies the filter rather than returning every node.
    let none = ast
        .find(&["no_such_node_kind".to_owned()])
        .expect("find is infallible today");
    assert!(none.is_empty());
}

#[cfg(feature = "rust")]
#[test]
fn node_accessors_are_reachable_through_the_root_crate() {
    // #1376 moved `Node` into `big-code-analysis-ast` and made the
    // accessors the metric walk uses public; they are part of this
    // crate's escape-hatch surface now (STABILITY.md), so pin that a
    // caller of `big_code_analysis` alone can reach every one of them.
    // The values are the pinned grammar's and are not asserted beyond
    // what any tree-sitter-rust release must agree on.
    let source = b"fn a(x: u8) {}
";
    let ast = Ast::parse(Source::new(LANG::Rust, source)).expect("rust feature enabled");
    let root = ast.root_node();
    assert_eq!(root.kind(), "source_file");
    assert!(root.is_named());
    assert_eq!(root.start_byte(), 0);
    assert_eq!(root.end_byte(), source.len());
    assert_eq!(root.start_position(), (0, 0));
    assert_eq!(root.start_row(), 0);
    assert!(root.parent().is_none());

    let item = root.child(0).expect("the file has one item");
    assert_eq!(item.kind(), "function_item");
    assert_eq!(
        item.kind_id(),
        root.children().next().expect("same child").kind_id()
    );
    assert_eq!(
        item.child_count(),
        root.children_with(&mut root.cursor())
            .next()
            .expect("same child")
            .child_count()
    );
    assert_ne!(item.id(), root.id());
    assert!(item.previous_sibling().is_none());
    assert_eq!(item.end_line(), 1);

    let name = item
        .child_by_field_name("name")
        .expect("function_item has a name field");
    assert_eq!(name.utf8_text(source), Some("a"));
    assert_eq!(name.parent().map(|p| p.id()), Some(item.id()));
    assert_eq!((name.start_row(), name.end_row()), (0, 0));
    assert_eq!(name.end_position(), (0, 4));
}

#[cfg(feature = "rust")]
#[test]
fn node_byte_range_and_tree_sitter_round_trip_through_the_root_crate() {
    // expected: `fn a(x: u8) {}` puts the name `a` at bytes 3..4 and the
    // item at 0..14; the root also spans the trailing newline.
    let source = b"fn a(x: u8) {}\n";
    let ast = Ast::parse(Source::new(LANG::Rust, source)).expect("rust feature enabled");
    let root = ast.root_node();
    assert_eq!(root.byte_range(), 0..source.len());
    let item = root.child(0).expect("the file has one item");
    assert_eq!(item.byte_range(), 0..14);
    let name = item
        .child_by_field_name("name")
        .expect("function_item has a name field");
    assert_eq!(name.byte_range(), 3..4);
    assert_eq!(name.byte_range(), name.start_byte()..name.end_byte());

    let raw = name.as_tree_sitter();
    let wrapped = big_code_analysis::Node::from_tree_sitter(raw);
    assert_eq!(wrapped.as_tree_sitter(), raw);
    assert_eq!(wrapped.id(), name.id());
    assert_eq!(wrapped.byte_range(), 3..4);
}

#[cfg(feature = "rust")]
#[test]
fn suppressions_collects_in_source_markers() {
    use big_code_analysis::{Metric, SuppressionScope};

    // A function-scoped marker naming one metric on line 1.
    let source = b"// bca: suppress(cyclomatic)\nfn f() { if true {} }\n";
    let markers = Ast::parse(Source::new(LANG::Rust, source))
        .expect("rust feature enabled")
        .suppressions();
    assert_eq!(markers.len(), 1);
    assert_eq!(markers[0].line, 1);
    // The scope is the exact named set written (`cyclomatic`), not the `All`
    // wildcard and not some other metric — asserting only `Some(_)` would
    // pass even if the marker parsed to the wrong metric.
    let SuppressionScope::Some(metrics) = &markers[0].scope else {
        panic!("expected a named-metric scope, not the `All` wildcard");
    };
    assert_eq!(metrics.len(), 1);
    assert!(metrics.contains(&Metric::Cyclomatic));
}

/// The public preprocessor pipeline, end to end: `preprocess` harvests
/// `#define`s from a buffer, and attaching the result to a `Source`
/// routes the *same* buffer through the macro-masking pass so a defined
/// identifier is replaced by `$$$` before the parser ever sees it.
///
/// The sibling `..._with_preproc_...` tests above hand-build a
/// `PreprocFile::new_macros(&["DBG"])`, so they pin the masking half
/// while leaving the harvest half — and the join between them — with no
/// end-to-end coverage. Nothing else in the workspace chains
/// `preprocess` into `Ast::parse`.
///
/// This is also the exact chain the `preproc_macro` fuzz target walks
/// (#1154), and the only route by which `c_macro::replace`'s nine
/// `#[allow(clippy::indexing_slicing)]` sites are reachable. Verified by
/// perturbation: a `panic!` at the top of `replace` fires for this
/// construction and does *not* fire for the same bytes parsed without
/// preprocessor results attached, which is the second assertion below.
#[cfg(feature = "cpp")]
#[test]
fn preprocess_harvest_feeds_the_macro_masking_pass() {
    use std::sync::Arc;

    use big_code_analysis::{PreprocResults, preprocess};

    // `DBG` appears twice: in the directive that defines it and in the
    // body that uses it. Masking rewrites both, so asserting its total
    // absence below cannot pass on a partial substitution.
    let source = b"#define DBG 1\nint f(int x) { return DBG ? x : 0; }\n".as_slice();
    let path = PathBuf::from("foo.cpp");

    let mut results = PreprocResults::default();
    preprocess(source.to_vec(), &path, &mut results);

    // Harvest half: the directive was recognised and recorded under the
    // key the lookup will use.
    let harvested = results
        .files
        .get(&path)
        .expect("preprocess records the file it was handed");
    assert!(harvested.macros.contains("DBG"));

    // Masking half: the expanded bytes carry `$$$` and no longer carry
    // the identifier.
    let masked = Ast::parse(
        Source::from_bytes(LANG::Cpp, source.to_vec())
            .with_preproc_path(Some(&path))
            .with_preproc(Some(Arc::new(results))),
    )
    .expect("cpp feature enabled");
    assert!(masked.source().windows(3).any(|w| w == b"$$$"));
    assert!(!masked.source().windows(3).any(|w| w == b"DBG"));

    // The negative half, which is what makes the two-line assertion
    // above a claim about the preprocessor rather than about `$$$`
    // appearing for some unrelated reason: with no results attached the
    // very same bytes reach the parser untouched.
    let untouched =
        Ast::parse(Source::from_bytes(LANG::Cpp, source.to_vec())).expect("cpp feature enabled");
    assert_eq!(untouched.source(), source);
}

/// A `proc` body (the script) holding a quoted word, plus a braced word
/// (the two literals). Shared by both tests below so the `find` list and
/// the `count` total describe the same bytes.
///
/// The quoted word sits **inside** the body deliberately. With it
/// outside, deleting the whole `proc` line left the expected list
/// unchanged and the fixture could lose its entire subject with no test
/// failing (`docs/development/testing.md`, "Perturb the fixture as well as
/// the production line"). Inside, the `proc` is load-bearing for the
/// expected sequence.
#[cfg(feature = "tcl")]
const TCL_SCRIPT_AND_LITERALS: &str = "proc p {x} { puts \"q\" }\nlappend l {a b}\n";

/// The iRules twin, which already had the quoted word inside the body.
#[cfg(feature = "irules")]
const IRULES_SCRIPT_AND_LITERALS: &str =
    "when HTTP_REQUEST { log local0. \"hi\" }\nlappend l {x y}\n";

/// The texts `Ast::find` reports for `--type string`, in source order.
///
/// Returning the texts rather than a count is what lets the callers below
/// assert *which* nodes were reported. A count alone cannot tell "the
/// script body dropped out" from "the literal dropped out and something
/// else appeared", and the two failures want opposite fixes.
#[cfg(any(feature = "tcl", feature = "irules"))]
fn strings_found(lang: LANG, code: &str) -> Vec<String> {
    let ast = Ast::parse(Source::new(lang, code.as_bytes())).expect("language feature enabled");
    let source = ast.source();
    ast.find(&["string".to_owned()])
        .expect("find is infallible")
        .iter()
        .map(|node| {
            std::str::from_utf8(&source[node.start_byte()..node.end_byte()])
                .expect("fixture is ASCII")
                .to_owned()
        })
        .collect()
}

/// `bca find --type string` must not report a Tcl-family script body,
/// and must still report a braced literal (#1381).
///
/// `braced_word` is both, and `Checker::is_string`'s kind table cannot
/// separate them, so before the fix every `proc` body and every iRules
/// `when` handler came back as a string literal. The `"string"` filter
/// now asks `is_string_with_code`, which resolves the role from the
/// enclosing command's leading word.
///
/// Each fixture holds a script body *and* a literal, and the assertion is
/// on the exact reported list rather than on the body's absence: an
/// absence assertion also passes when the whole filter stops matching,
/// which is the over-correction this rule invites
/// (`docs/development/testing.md`).
#[cfg(any(feature = "tcl", feature = "irules"))]
#[test]
fn find_string_reports_tcl_family_literals_and_not_script_bodies() {
    let mut ran = 0;
    #[cfg(feature = "tcl")]
    {
        ran += 1;
        // `{ puts "q" }` is the proc body and must not appear; `"q"`
        // (inside it) and `{a b}` are the literals. The quoted word
        // anchors the list on a second kind, so a rule that suppressed
        // *every* braced word would still fail here rather than quietly
        // reduce the test to one assertion — and, sitting inside the
        // body, it also proves dropping the body did not drop its
        // contents.
        assert_eq!(
            strings_found(LANG::Tcl, TCL_SCRIPT_AND_LITERALS),
            vec!["\"q\"", "{a b}"],
        );
    }
    #[cfg(feature = "irules")]
    {
        ran += 1;
        // The iRules twin: the `when` handler body is the script, the
        // `"hi"` inside it and `{x y}` are the literals. The quoted word
        // sits *inside* the body, so it also pins that dropping the body
        // did not drop its contents with it.
        assert_eq!(
            strings_found(LANG::Irules, IRULES_SCRIPT_AND_LITERALS),
            vec!["\"hi\"", "{x y}"],
        );
    }
    assert!(
        ran > 0,
        "neither tcl nor irules is enabled; this test asserted nothing"
    );
}

/// `bca count --type string` reads the same `Filter`, so it must report
/// the number of nodes `find` returns (#1381).
///
/// The two walks are separate functions over one predicate list, and only
/// one of them is exercised above.
///
/// The per-language calls are `#[cfg]` blocks rather than rows of a table
/// the test loops over, matching the sibling above. A cfg-gated row list
/// reduces to a single element whenever exactly one of the two features
/// is enabled, which `clippy::single_element_loop` denies under the
/// workspace's `-D warnings` — so the loop shape compiled only in builds
/// that happened to enable both (#1426).
#[cfg(any(feature = "tcl", feature = "irules"))]
#[test]
fn count_string_agrees_with_find_on_tcl_family_bodies() {
    fn check(lang: LANG, code: &str) {
        let found = strings_found(lang, code).len();
        assert_eq!(found, 2, "{lang:?}: fixture must report both literals");
        let (matching, total) = Ast::parse(Source::new(lang, code.as_bytes()))
            .expect("language feature enabled")
            .count(&["string".to_owned()]);
        assert_eq!(matching, found, "{lang:?}: count and find disagree");
        // The script body is among the nodes `total` counts and
        // `matching` does not, so this is the file-level shape of the
        // same claim rather than the `total > matching` truism (which
        // holds for any fixture with more than two nodes).
        assert!(
            total > 20,
            "{lang:?}: {total} nodes is too few for the fixture to still \
             contain a script body"
        );
    }

    let mut ran = 0;
    #[cfg(feature = "tcl")]
    {
        ran += 1;
        check(LANG::Tcl, TCL_SCRIPT_AND_LITERALS);
    }
    #[cfg(feature = "irules")]
    {
        ran += 1;
        check(LANG::Irules, IRULES_SCRIPT_AND_LITERALS);
    }
    assert!(
        ran > 0,
        "neither tcl nor irules is enabled; this test asserted nothing"
    );
}

/// `Ast::source` returns the bytes the parser read. For Kotlin those can
/// end in one `\n` the parser appended, by the rule of
/// `kotlin_needs_final_newline`; every other input comes back unchanged.
#[cfg(feature = "kotlin")]
#[test]
fn kotlin_source_gains_one_final_newline_only_where_the_guard_asks() {
    use big_code_analysis::{LANG, Source};

    for (code, padded) in [
        // An `@` and a byte outside ASCII after the last `\n`: padded
        // without simulating the scanner, though the string is valid.
        ("val s = \"é@x\"", true),
        // The same line in ASCII: no `@` leads a line, so nothing is added.
        ("val s = \"a@b\"", false),
        // A line-leading annotation the grammar cannot finish at the end.
        ("class C\n@Ann", true),
    ] {
        let ast =
            Ast::parse(Source::new(LANG::Kotlin, code.as_bytes())).expect("kotlin feature enabled");
        let expected = if padded {
            format!("{code}\n")
        } else {
            code.to_owned()
        };
        assert_eq!(ast.source(), expected.as_bytes(), "{code:?}");
    }
}
