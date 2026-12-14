//! Inherent and `Debug` impl blocks for [`super::Ast`].
//!
//! Split out of `spaces.rs` to keep that module focused on the public
//! API type definitions. The blocks are moved verbatim; method
//! resolution is by type, so `crate::spaces::Ast::parse` (and every
//! other `Ast` method) resolves unchanged.

use super::*;

use big_code_analysis_ast::documentation::{
    CollectionError, DocumentationContext, DocumentationIndex, DocumentationOptions,
};

use crate::langs::AnyParser;
use crate::macros::with_any_parser;
use crate::ops::ops_inner;

impl fmt::Debug for Ast {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The held parser owns a `tree_sitter::Tree` and a `Vec<u8>`;
        // neither has a meaningful `Debug` projection (one is an opaque
        // C handle, the other is raw source). Reporting language + name
        // keeps the public `Ast: Debug` promise without forcing `Debug`
        // onto every per-language `*Code` tag.
        f.debug_struct("Ast")
            .field("language", &self.language())
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Ast {
    /// Parse `source` into a reusable [`Ast`]. Equivalent to the parse half
    /// of [`analyze`]: every [`Ast::metrics`] call on the returned handle
    /// produces the same [`FuncSpace`] as a freshly-issued
    /// `analyze(source, options)` would.
    ///
    /// # Errors
    ///
    /// Returns [`MetricsError::LanguageDisabled`] when the source language's
    /// per-language Cargo feature is not enabled in this build.
    pub fn parse(source: Source<'_>) -> Result<Self, MetricsError> {
        let Source {
            lang,
            code,
            name,
            preproc_path,
            preproc,
        } = source;
        let inner = AnyParser::parse(lang, code.into_owned(), preproc_path, preproc)?;
        Ok(Self {
            inner,
            name,
            provenance: None,
        })
    }

    /// Adopt a caller-built [`tree_sitter::Tree`], reusing it instead of
    /// running the bundled parser, with `name: Option<String>` carried
    /// end-to-end.
    ///
    /// The supplied `tree` must have been produced from `code` with the
    /// [`tree_sitter::Language`] returned by
    /// [`LANG::tree_sitter_language`] for `lang`. A mismatch is not
    /// `unsafe`, but it is a precondition violation, not merely a
    /// garbage-in/garbage-out one: the walk slices `code` by node byte
    /// ranges, so a tree built from *longer* source than `code` indexes
    /// out of bounds and panics. Mismatches that stay in bounds yield
    /// nonsensical metric values instead.
    ///
    /// The pinned Kotlin grammar never finishes parsing some source whose
    /// last line holds an annotation, and nothing can cancel it.
    /// [`Ast::parse`] appends a `\n` to such source; a caller building its
    /// own Kotlin tree must apply the same rule before parsing (see
    /// [Choose source coordinates and a profile](https://dekobon.github.io/big-code-analysis/library/documentation.html#source-and-profiles)).
    /// With included ranges the grammar reads only the included bytes, so
    /// the rule applies to them, joined in order.
    ///
    /// # Errors
    ///
    /// Returns [`MetricsError::LanguageDisabled`] when `lang`'s
    /// per-language Cargo feature is not enabled in this build.
    pub fn from_tree_sitter(
        lang: LANG,
        tree: tree_sitter::Tree,
        code: Vec<u8>,
        name: Option<String>,
    ) -> Result<Self, MetricsError> {
        let inner = AnyParser::from_tree(lang, tree, code)?;
        Ok(Self {
            inner,
            name,
            provenance: None,
        })
    }

    /// Read `path`, detect its language, and parse it into a reusable
    /// [`Ast`] — the file-backed counterpart to [`Ast::parse`].
    ///
    /// The file is read through the same text reader [`analyze`] uses, so
    /// the bytes (after end-of-line normalization and UTF-8 BOM stripping)
    /// are byte-identical and `from_path(p)?.metrics(opts)` equals
    /// `analyze` over the same file. The detected language follows the same
    /// extension / shebang / mode-line rules as the CLI and `analyze`.
    ///
    /// Unlike [`analyze`], `from_path` is *no-magic*: it does **not** skip
    /// generated files — the caller asked for *this* file's tree, so a
    /// generated file is parsed like any other. It also does not run the
    /// C/C++ preprocessor pass (matching the in-memory parse path); the
    /// tree reflects the source as written.
    ///
    /// # Errors
    ///
    /// Returns a [`FromPathError`](crate::FromPathError) variant for each
    /// distinct failure: a real I/O fault
    /// ([`Io`](crate::FromPathError::Io)), a non-UTF-8 path
    /// ([`NonUtf8Path`](crate::FromPathError::NonUtf8Path)), a file the
    /// text reader declines — empty, three bytes or fewer, a UTF-16 BOM, a
    /// non-UTF-8 leading window — ([`Skipped`](crate::FromPathError::Skipped),
    /// carrying the reader's [`SkipReason`](crate::SkipReason)), an unrecognized
    /// language ([`UnknownLanguage`](crate::FromPathError::UnknownLanguage)),
    /// or a disabled-language build
    /// ([`Parse`](crate::FromPathError::Parse)). `from_path` never silently
    /// returns a tree-less success.
    pub fn from_path(path: &std::path::Path) -> Result<Self, crate::FromPathError> {
        use crate::FromPathError;

        // The path doubles as the FuncSpace name (an identifier); reject a
        // lossy conversion rather than corrupting it, matching `analyze`'s
        // strict default.
        let name = path.to_str().ok_or(FromPathError::NonUtf8Path)?.to_owned();
        let provenance = PathProvenance::of(&name);
        let code = crate::read_file_with_eol_classified(path)
            .map_err(FromPathError::Io)?
            .map_err(FromPathError::Skipped)?;
        let lang = crate::guess_language(&code, path)
            .0
            .ok_or(FromPathError::UnknownLanguage)?;
        let mut ast = Self::parse(Source::from_bytes(lang, code).with_name(Some(name)))?;
        ast.provenance = provenance;
        Ok(ast)
    }

    /// Collect source documentation from the held parse.
    ///
    /// The index borrows this `Ast`, and its offsets refer to [`Ast::source`]. A
    /// `context` that names a logical filename is passed on as it is. One that
    /// names none receives the final component of the path [`Ast::from_path`]
    /// read this `Ast` from. An `Ast` built any other way has no such path, and
    /// its display name is never used in its place.
    ///
    /// Excluded parse ranges are not part of the returned source spelling. A
    /// form the selected profile's adapter cannot resolve is reported as a
    /// pending assessment in the returned index, not as an error.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "rust")]
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use big_code_analysis::{Ast, LANG, Source, documentation::{DocumentationContext, DocumentationOptions}};
    /// let ast = Ast::parse(Source::new(LANG::Rust, b"///audit\nfn f() {}"))?;
    /// let index = ast.documentation(DocumentationContext::default(), DocumentationOptions::default())?;
    /// assert_eq!(index.source(), ast.source());
    /// assert_eq!(index.documents().len(), 1);
    /// let document = index.documents().next().ok_or("missing document")?;
    /// assert_eq!(index.complete_text(document)?.ok_or("missing text")?.text(), "audit");
    /// # Ok(())
    /// # }
    /// # #[cfg(not(feature = "rust"))]
    /// # fn main() {}
    /// ```
    ///
    /// ```compile_fail,E0505
    /// use big_code_analysis::{Ast, LANG, Source, documentation::{DocumentationContext, DocumentationOptions}};
    /// let ast = Ast::parse(Source::new(LANG::Rust, b"///audit\nfn f() {}")).unwrap();
    /// let index = ast.documentation(DocumentationContext::default(), DocumentationOptions::default()).unwrap();
    /// drop(ast); // the borrowed index must not outlive its Ast
    /// assert_eq!(index.documents().len(), 1);
    /// ```
    ///
    /// # Errors
    ///
    /// - [`CollectionError::Cancelled`]: the parse or the collection was
    ///   cancelled through a [`crate::ParseCancel`] scope.
    /// - [`CollectionError::LanguageDisabled`]: the language's Cargo feature
    ///   is off in this build.
    /// - [`CollectionError::UnsupportedProfile`]: the profile does not
    ///   belong to the language.
    /// - [`CollectionError::GrammarMismatch`], [`CollectionError::SourceBounds`]
    ///   and [`CollectionError::Source`]: a tree adopted through
    ///   [`Ast::from_tree_sitter`] does not match its grammar or its bytes.
    #[allow(clippy::needless_pass_by_value)] // By value, as `Ast::metrics` takes its options; the collector only borrows them.
    pub fn documentation(
        &self,
        context: DocumentationContext,
        options: DocumentationOptions,
    ) -> Result<DocumentationIndex<'_>, CollectionError> {
        // Only the missing filename is filled in: `DocumentationContext` is
        // `#[non_exhaustive]`, and any other field the caller set must reach
        // the collector unchanged.
        let context = match &self.provenance {
            Some(PathProvenance(filename)) if context.logical_filename().is_none() => {
                context.with_logical_filename(filename.as_str())
            }
            _ => context,
        };
        self.inner.documentation(&context, &options)
    }

    /// Run the metric walker against the held parse. Safe to call
    /// repeatedly — the tree is reused.
    ///
    /// Two `metrics` calls with different [`MetricsOptions::with_only`]
    /// selections walk the tree twice; the savings versus [`analyze`] come
    /// from not re-parsing the source.
    ///
    /// # Errors
    ///
    /// The return type carries [`MetricsError::EmptyRoot`] for forward
    /// compatibility, but the walker always pushes a synthetic top-level
    /// [`SpaceKind::Unit`] [`FuncSpace`] before walking, so this method
    /// does not return `Err` in practice today.
    pub fn metrics(&self, options: MetricsOptions) -> Result<FuncSpace, MetricsError> {
        with_any_parser!(&self.inner, |p| metrics_inner(
            p,
            self.name.clone(),
            options
        ))
    }

    /// Return every operator and operand of each space in the held parse.
    ///
    /// The top-level [`crate::Ops::name`] is the `Source::name` supplied
    /// to [`Ast::parse`] / [`Ast::from_tree_sitter`] — carried explicitly
    /// rather than derived from a filesystem path via lossy UTF-8
    /// conversion, so [`crate::Ops::name_was_lossy`] is never set on this
    /// path. Safe to call repeatedly; the tree is reused.
    ///
    /// # Errors
    ///
    /// The return type carries [`MetricsError::EmptyRoot`] for forward
    /// compatibility, but the walker always pushes a synthetic top-level
    /// space before walking, so this method does not return `Err` in
    /// practice today (see the variant doc).
    ///
    /// # Examples
    ///
    /// ```
    /// use big_code_analysis::{Ast, LANG, Source};
    ///
    /// let ops = Ast::parse(
    ///     Source::new(LANG::Cpp, b"int a = 42;")
    ///         .with_name(Some("foo.c".to_owned())),
    /// )
    /// .expect("cpp feature enabled")
    /// .ops()
    /// .expect("walker succeeds");
    /// assert_eq!(ops.name.as_deref(), Some("foo.c"));
    /// assert!(!ops.name_was_lossy);
    /// ```
    pub fn ops(&self) -> Result<crate::ops::Ops, MetricsError> {
        with_any_parser!(&self.inner, |p| ops_inner(p, self.name.clone()))
    }

    /// Source language of the parsed tree.
    #[must_use]
    #[inline]
    pub fn language(&self) -> LANG {
        self.inner.language()
    }

    /// Source bytes the held tree was parsed from. For [`LANG::Cpp`] with
    /// preprocessor inputs supplied to [`Ast::parse`], these are the
    /// *expanded* bytes (see the type-level "C++ preprocessor" note).
    ///
    /// For [`LANG::Kotlin`] they can end with one `\n` the parser appended,
    /// because the pinned grammar never finishes some input without it. The
    /// parser appends it when a line in the text after the last `\n` begins,
    /// after optional whitespace, with an annotation that the grammar cannot
    /// finish reading at the end of input, and also, conservatively, when
    /// that text holds both an `@` and a byte outside ASCII. The book states
    /// the full rule under
    /// [Choose source coordinates and a profile](https://dekobon.github.io/big-code-analysis/library/documentation.html#source-and-profiles).
    #[must_use]
    #[inline]
    pub fn source(&self) -> &[u8] {
        self.inner.code()
    }

    /// Display name carried through to [`FuncSpace::name`] by every
    /// [`Ast::metrics`] call.
    #[must_use]
    #[inline]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Borrow the underlying [`tree_sitter::Tree`] for callers that want
    /// to drive their own traversal alongside the metric walker.
    ///
    /// The returned reference is valid only while `self` lives; nodes
    /// obtained from it must be resolved against [`Ast::source`] (the
    /// `tree_sitter::Tree` is lazy and lifetime-bound to that byte
    /// buffer).
    #[must_use]
    #[inline]
    pub fn as_tree_sitter(&self) -> &tree_sitter::Tree {
        self.inner.ts_tree()
    }

    /// Strip non-doc comments from the held parse, returning
    /// [`Ast::source`] with those byte ranges removed, so Kotlin source the
    /// parser gave a final `\n` keeps that byte. `None` when there is
    /// nothing to strip. Safe to call repeatedly; the tree is reused.
    ///
    /// # Examples
    ///
    /// ```
    /// use big_code_analysis::{Ast, LANG, Source};
    ///
    /// let stripped = Ast::parse(Source::new(LANG::Rust, b"// gone\nfn f() {}\n"))
    ///     .expect("rust feature enabled")
    ///     .strip_comments()
    ///     .expect("a comment was present");
    /// assert!(!stripped.windows(2).any(|w| w == b"//"));
    /// ```
    #[must_use]
    pub fn strip_comments(&self) -> Option<Vec<u8>> {
        self.inner.strip_comments()
    }

    /// Detect the span of every function in the held parse. Safe to call
    /// repeatedly; the tree is reused.
    ///
    /// # Examples
    ///
    /// ```
    /// use big_code_analysis::{Ast, LANG, Source};
    ///
    /// let funcs = Ast::parse(Source::new(LANG::Rust, b"fn a() {}\nfn b() {}\n"))
    ///     .expect("rust feature enabled")
    ///     .functions();
    /// assert_eq!(funcs.len(), 2);
    /// ```
    #[must_use]
    pub fn functions(&self) -> Vec<crate::FunctionSpan> {
        with_any_parser!(&self.inner, |p| crate::function::function(p))
    }

    /// Build the [`AstResponse`](crate::AstResponse) node tree for the held
    /// parse under `cfg`. The `Source`-based counterpart of the deprecated
    /// `AstCallback` dispatch. Safe to call repeatedly; the tree is reused.
    ///
    /// Walks the tree with one cursor — the export [`dump_cursor`] names
    /// explicitly. A cursor steps between siblings in amortised constant
    /// time whatever the parent's shape, so enumerating the tree is never
    /// quadratic; [`dump_indexed`] is the explicit alternative that reaches each
    /// child by index, which is the same tree at a cost that is quadratic
    /// in the width of a flat recovery `ERROR` node (#1684).
    ///
    /// [`dump_cursor`]: Self::dump_cursor
    /// [`dump_indexed`]: Self::dump_indexed
    ///
    /// # Examples
    ///
    /// ```
    /// use big_code_analysis::{Ast, AstCfg, LANG, Source};
    ///
    /// let resp = Ast::parse(Source::new(LANG::Rust, b"fn f() {}"))
    ///     .expect("rust feature enabled")
    ///     .dump(AstCfg {
    ///         id: String::new(),
    ///         language: "rust".to_owned(),
    ///         comment: false,
    ///         span: false,
    ///     });
    /// assert_eq!(resp.language, "rust");
    /// assert_eq!(resp.root.expect("root node").r#type, "source_file");
    /// ```
    #[must_use]
    pub fn dump(&self, cfg: crate::AstCfg) -> crate::AstResponse {
        self.inner.dump(cfg)
    }

    /// [`dump`](Self::dump), naming its strategy: the tree is walked
    /// with one cursor. Prefer this over [`dump_indexed`] for any whole-
    /// tree export; the two agree on every node and this one enumerates
    /// children in amortised constant time each (#1684).
    ///
    /// [`dump_indexed`]: Self::dump_indexed
    ///
    /// # Examples
    ///
    /// ```
    /// use big_code_analysis::{Ast, AstCfg, LANG, Source};
    ///
    /// let cfg = || AstCfg {
    ///     id: "req-1".to_owned(),
    ///     language: "rust".to_owned(),
    ///     comment: false,
    ///     span: true,
    /// };
    /// let ast = Ast::parse(Source::new(LANG::Rust, b"fn f() {}")).expect("rust feature enabled");
    /// let by_cursor = ast.dump_cursor(cfg());
    /// let by_index = ast.dump_indexed(cfg());
    /// assert_eq!(by_cursor.id, "req-1");
    /// assert_eq!(
    ///     serde_json::to_string(&by_cursor).unwrap(),
    ///     serde_json::to_string(&by_index).unwrap(),
    /// );
    /// ```
    #[must_use]
    pub fn dump_cursor(&self, cfg: crate::AstCfg) -> crate::AstResponse {
        self.inner.dump_cursor(cfg)
    }

    /// [`dump`](Self::dump) by child index: each child is reached
    /// through [`Node::child`](crate::Node::child) and its grammar field
    /// through [`Node::field_name_for_child`](crate::Node::field_name_for_child).
    ///
    /// Produces the same tree as [`dump_cursor`]. The difference is
    /// cost: both index lookups scan the parent's child array, so
    /// enumerating a flat node this way is quadratic in its width,
    /// and the `ERROR` recovery builds from a run of skipped tokens can
    /// be such a node (#1684; see the cost note on
    /// [`Node::child`](crate::Node::child)). It is kept as a supported,
    /// explicit choice for a consumer that wants index-addressed
    /// export, and as the independent implementation the parity tests
    /// hold the default to.
    ///
    /// [`dump_cursor`]: Self::dump_cursor
    ///
    /// # Examples
    ///
    /// ```
    /// use big_code_analysis::{Ast, AstCfg, LANG, Source};
    ///
    /// let resp = Ast::parse(Source::new(LANG::Rust, b"fn f() {}"))
    ///     .expect("rust feature enabled")
    ///     .dump_indexed(AstCfg {
    ///         id: String::new(),
    ///         language: "rust".to_owned(),
    ///         comment: false,
    ///         span: false,
    ///     });
    /// assert_eq!(resp.root.expect("root node").r#type, "source_file");
    /// ```
    #[must_use]
    pub fn dump_indexed(&self, cfg: crate::AstCfg) -> crate::AstResponse {
        self.inner.dump_indexed(cfg)
    }

    /// Count `(matching, total)` nodes in the held parse, where a node
    /// matches when its kind is named in `filters` (the same vocabulary
    /// the `bca count` CLI accepts — `all`, `call`, `comment`, `error`,
    /// `string`, `function`, a numeric `kind_id`, or an exact
    /// `node.kind()`). Safe to call repeatedly; the tree is reused.
    ///
    /// # Examples
    ///
    /// ```
    /// use big_code_analysis::{Ast, LANG, Source};
    ///
    /// let (matching, total) = Ast::parse(Source::new(LANG::Rust, b"fn f() {}"))
    ///     .expect("rust feature enabled")
    ///     .count(&["function_item".to_owned()]);
    /// assert_eq!(matching, 1);
    /// assert!(total > matching);
    /// ```
    #[must_use]
    pub fn count(&self, filters: &[String]) -> (usize, usize) {
        self.inner.count(filters)
    }

    /// Find every node in the held parse whose kind is named in
    /// `filters`. The returned [`Node`]s borrow the held tree, so they
    /// must be resolved against [`Ast::source`]. Safe to call
    /// repeatedly; the tree is reused.
    ///
    /// # Errors
    ///
    /// Currently infallible; the [`Result`] wrapper is reserved for a
    /// future strict-parsing mode (matching the other `Ast` walkers).
    pub fn find(&self, filters: &[String]) -> Result<Vec<Node<'_>>, MetricsError> {
        self.inner.find(filters)
    }

    /// Collect every in-source suppression marker (`// bca: suppress …`)
    /// in the held parse, sorted by line. Safe to call repeatedly; the
    /// tree is reused.
    #[must_use]
    pub fn suppressions(&self) -> Vec<crate::SuppressionMarker> {
        with_any_parser!(&self.inner, |p| crate::suppression::suppression_markers(p))
    }

    /// Borrow the root [`Node`] of the held parse for callers that drive
    /// their own traversal (e.g. rendering an AST dump). Nodes obtained
    /// from it must be resolved against [`Ast::source`].
    #[must_use]
    #[inline]
    pub fn root_node(&self) -> Node<'_> {
        self.inner.root_node()
    }
}

impl PathProvenance {
    /// `None` where the path has no final component, as `..` and a root have
    /// none. `utf8_path` is the string [`Ast::from_path`] has already converted
    /// with an error, so its final component converts as well.
    fn of(utf8_path: &str) -> Option<Self> {
        let filename = Path::new(utf8_path)
            .file_name()?
            .to_str()
            .expect("invariant: a component of a UTF-8 path is UTF-8");
        Some(Self(filename.to_owned()))
    }
}
