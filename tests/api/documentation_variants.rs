//! Collects every enabled LANG variant's primary documentation through the root Ast
//! and checks independent inventory rows and discriminating in-memory controls.

#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
    feature = "c-family-helpers"
))]
use big_code_analysis::{Ast, LANG, Source};
#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
    feature = "c-family-helpers"
))]
use big_code_analysis_ast::documentation::{
    Capability, DocumentationContext, DocumentationIndex, DocumentationOptions, Owner, Profile,
    Resolution,
};
#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
    feature = "c-family-helpers"
))]
use big_code_analysis_ast::test_support::documentation::{
    assert_primary_extraction, inventory, primary, source,
};

#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
    feature = "c-family-helpers"
))]
fn projection(index: &DocumentationIndex<'_>) -> serde_json::Value {
    serde_json::Value::Array(
        index
            .documents()
            .map(|document| {
                let fragments: Vec<_> = (0..document.get().fragment_count())
                    .map(|at| {
                        let fragment = index.document_fragment(document, at).unwrap();
                        let [piece] = fragment.get().source().pieces() else {
                            panic!("one source piece per fragment")
                        };
                        let range = piece.range();
                        serde_json::json!([range.start, range.end])
                    })
                    .collect();
                let text = index
                    .complete_text(document)
                    .unwrap()
                    .map(|complete| complete.text().to_owned());
                let associations: Vec<_> = index
                    .associations()
                    .filter(|association| {
                        index.associated_document(*association).unwrap() == document
                    })
                    .collect();
                let [association] = associations.as_slice() else {
                    panic!("one association per document")
                };
                let node = if association.get().resolution() == Resolution::Resolved
                    && association.get().owner_count() == 1
                {
                    match index.associated_owner(*association, 0).unwrap().get() {
                        Owner::Node(declared) => Some(declared.node()),
                        Owner::Group(group)
                            if index.profile() == Some(Profile::Elixir)
                                && group.pieces().len() == 1 =>
                        {
                            Some(group.pieces()[0].node().unwrap().node())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let owner = node.map(|node| {
                    let range = node.byte_range();
                    serde_json::json!([range.start, range.end])
                });
                let owner_kind = node.map(|node| node.kind());
                serde_json::json!({
                    "fragments": fragments,
                    "text": text,
                    "owner": owner,
                    "owner_kind": owner_kind,
                })
            })
            .collect(),
    )
}

#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
    feature = "c-family-helpers"
))]
#[derive(Clone, Copy)]
enum Expectation {
    Row(Profile),
    // The inventory row names the owner of a profile that is not the default one.
    FileDocument(Profile),
    Helper,
}

#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "c-family-helpers",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
))]
fn check_file_document(index: &DocumentationIndex<'_>, lang: LANG) {
    let row = &inventory()[lang.to_string()];
    assert_eq!(
        projection(index),
        serde_json::json!([{
            "fragments": row["fragments"], "text": row["text"],
            "owner": null, "owner_kind": null
        }]),
        "{lang}"
    );
    let associations: Vec<_> = index.associations().collect();
    let [association] = associations.as_slice() else {
        panic!("{lang}: one association")
    };
    assert_eq!(association.get().resolution(), Resolution::Resolved);
    assert_eq!(association.get().owner_count(), 1);
    let owner = index.associated_owner(*association, 0).unwrap();
    assert!(matches!(owner.get(), Owner::File(_)), "{lang}");
}

#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
    feature = "c-family-helpers"
))]
fn check_policy(ast: &Ast, lang: LANG, expected: Expectation, filename: Option<&str>) {
    let result = ast.documentation(
        DocumentationContext::default(),
        DocumentationOptions::default(),
    );
    match expected {
        Expectation::Row(profile) | Expectation::FileDocument(profile) => {
            let index = result.unwrap();
            assert_eq!(index.profile(), Some(profile), "{lang}");
            assert_eq!(index.capability(), Capability::Partial, "{lang}");
            assert_eq!(index.assessments().len(), 0, "{lang}");
            assert_eq!(index.context().logical_filename(), filename, "{lang}");
            if matches!(expected, Expectation::Row(_)) {
                assert_primary_extraction(lang, Ok(projection(&index)));
            } else {
                check_file_document(&index, lang);
            }
        }
        Expectation::Helper => {
            let index = result.unwrap();
            assert_eq!(index.profile(), None, "{lang}");
            assert_eq!(index.capability(), Capability::NoDeclarationModel, "{lang}");
            assert_eq!(index.documents().len(), 0, "{lang}");
            assert_eq!(index.associations().len(), 0, "{lang}");
            assert_eq!(index.assessments().len(), 0, "{lang}");
            assert_primary_extraction(lang, Err("NoDeclarationModel"));
        }
    }
}

#[cfg(any(
    feature = "bash",
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "elixir",
    feature = "go",
    feature = "groovy",
    feature = "irules",
    feature = "java",
    feature = "javascript",
    feature = "kotlin",
    feature = "lua",
    feature = "mozcpp",
    feature = "mozjs",
    feature = "objc",
    feature = "perl",
    feature = "php",
    feature = "python",
    feature = "ruby",
    feature = "rust",
    feature = "tcl",
    feature = "typescript",
    feature = "c-family-helpers"
))]
#[test]
fn every_language_variant_meets_its_documentation_policy_through_the_root_ast() {
    use Expectation::{FileDocument, Helper, Row};
    let directory = tempfile::tempdir().unwrap();
    let mut counts = (0, 0, 0, 0);
    for lang in LANG::into_enum_iter().filter(LANG::is_enabled) {
        let expected = match lang {
            LANG::Rust => Row(Profile::Rust),
            LANG::Python => Row(Profile::Python),
            LANG::Java => Row(Profile::Javadoc),
            LANG::Kotlin => Row(Profile::Kdoc),
            LANG::Groovy => Row(Profile::Groovydoc),
            LANG::Csharp => Row(Profile::CsharpXml),
            LANG::Php => Row(Profile::BcaPhpSource),
            LANG::Javascript | LANG::Mozjs => Row(Profile::Jsdoc),
            LANG::Typescript | LANG::Tsx => Row(Profile::BcaTypescriptSource),
            LANG::C | LANG::Cpp | LANG::Mozcpp | LANG::Objc => Row(Profile::Doxygen),
            LANG::Go => Row(Profile::GoDoc),
            LANG::Ruby => Row(Profile::Yard),
            LANG::Lua => Row(Profile::Ldoc),
            LANG::Perl => FileDocument(Profile::Pod),
            LANG::Elixir => Row(Profile::Elixir),
            LANG::Bash => Row(Profile::Shdoc),
            LANG::Tcl => Row(Profile::Ruff),
            LANG::Irules => Row(Profile::Irules),
            LANG::Ccomment | LANG::Preproc => Helper,
        };
        match expected {
            Row(_) => counts.0 += 1,
            Helper => counts.2 += 1,
            FileDocument(_) => counts.3 += 1,
        }
        let filename = primary(lang);
        let bytes = source(filename);
        let ast = Ast::parse(Source::new(lang, &bytes)).unwrap();
        assert_eq!(ast.language(), lang);
        check_policy(&ast, lang, expected, None);
        // Mozcpp, Ccomment and Preproc have no filename that selects their grammar.
        if !matches!(lang, LANG::Mozcpp | LANG::Ccomment | LANG::Preproc) {
            // The fixture is shared with Javascript; `.jsm` is the extension Mozjs owns.
            let filename = if lang == LANG::Mozjs {
                "primary.jsm"
            } else {
                filename
            };
            let path = directory.path().join(filename);
            std::fs::write(&path, &bytes).unwrap();
            let from_path = Ast::from_path(&path).unwrap();
            assert_eq!(from_path.language(), lang);
            check_policy(&from_path, lang, expected, Some(filename));
        }
    }
    let ran = counts.0 + counts.1 + counts.2 + counts.3;
    assert_eq!(ran, LANG::into_enum_iter().filter(LANG::is_enabled).count());
    assert!(ran > 0);
    #[cfg(feature = "all-languages")]
    assert_eq!(counts, (22, 0, 2, 1));
}

#[cfg(feature = "irules")]
#[test]
fn irules_promised_leading_procedure_form_is_available() {
    let source = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/documentation/sources/tcl-ruff.irule"),
    )
    .unwrap();
    let ast = Ast::parse(Source::new(LANG::Irules, &source)).unwrap();
    let index = ast
        .documentation(
            DocumentationContext::default(),
            DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.profile(), Some(Profile::Irules));
    assert_eq!(index.capability(), Capability::Partial);
    let docs: Vec<_> = index.documents().collect();
    assert_eq!(docs.len(), 1);
    let fragment = index.document_fragment(docs[0], 0).unwrap();
    assert_eq!(fragment.get().source().pieces()[0].range(), 0..7);
    assert_eq!(
        index.complete_text(docs[0]).unwrap().unwrap().text(),
        "audit"
    );
    let edges: Vec<_> = index.associations().collect();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].get().resolution(), Resolution::Resolved);
    let owner = index.associated_owner(edges[0], 0).unwrap();
    let Owner::Node(owner) = owner.get() else {
        panic!("procedure owner")
    };
    assert_eq!(owner.node().kind(), "procedure");
    assert_eq!(&source[owner.node().byte_range()], b"proc f {} {}");
}

#[cfg(feature = "rust")]
#[test]
fn the_projection_tells_rust_results_apart() {
    let controls = [
        // expected: the primary comment is owned by the following function.
        (
            "///audit\nfn f() {}",
            serde_json::json!([{"fragments":[[0,8]],"owner":[9,18],"owner_kind":"function_item","text":"audit"}]),
        ),
        // expected: the same ranges but other comment text.
        (
            "///other\nfn f() {}",
            serde_json::json!([{"fragments":[[0,8]],"owner":[9,18],"owner_kind":"function_item","text":"other"}]),
        ),
        // expected: a longer declaration moves the owner's end to byte 23.
        (
            "///audit\nfn g(a: u8) {}",
            serde_json::json!([{"fragments":[[0,8]],"owner":[9,23],"owner_kind":"function_item","text":"audit"}]),
        ),
        // expected: two distinct documents are returned in source order.
        (
            "///audit\nfn f() {}\n///b\nfn g() {}",
            serde_json::json!([
                {"fragments":[[0,8]],"owner":[9,18],"owner_kind":"function_item","text":"audit"},
                {"fragments":[[19,23]],"owner":[24,33],"owner_kind":"function_item","text":"b"}
            ]),
        ),
        // expected: no comment means no document.
        ("fn f() {}", serde_json::json!([])),
        // expected: the computed #[doc = concat!("a")] value has no complete text.
        (
            "#[doc = concat!(\"a\")]\nfn f() {}",
            serde_json::json!([{"fragments":[[0,21]],"owner":[22,31],"owner_kind":"function_item","text":null}]),
        ),
        // expected: the inner comment belongs to the file, not a node owner.
        (
            "//!audit\nfn f() {}",
            serde_json::json!([{"fragments":[[0,8]],"owner":null,"owner_kind":null,"text":"audit"}]),
        ),
        // expected: two comment rows make two fragments but one complete text.
        (
            "///audit\n///b\nfn f() {}",
            serde_json::json!([{"fragments":[[0,8],[9,13]],"owner":[14,23],"owner_kind":"function_item","text":"audit\nb"}]),
        ),
    ];
    for (bytes, expected) in controls {
        let ast = Ast::parse(Source::new(LANG::Rust, bytes.as_bytes())).unwrap();
        let index = ast
            .documentation(
                DocumentationContext::default(),
                DocumentationOptions::default(),
            )
            .unwrap();
        assert_eq!(projection(&index), expected, "{bytes}");
        if bytes.starts_with("//!") {
            let association = index.associations().next().unwrap();
            assert_eq!(association.get().resolution(), Resolution::Resolved);
            let owner = index.associated_owner(association, 0).unwrap();
            assert!(matches!(owner.get(), Owner::File(_)), "{bytes}");
        }
    }
}

#[cfg(feature = "cpp")]
#[test]
fn the_projection_names_no_owner_for_an_unresolved_or_slot_association() {
    use big_code_analysis_ast::documentation::UnresolvedReason;
    let controls = [
        (
            "/**@fn void g()\n * audit*/\nvoid f();",
            serde_json::json!([{"fragments":[[0,26]],"owner":null,"owner_kind":null,"text":"@fn void g()\naudit"}]),
        ),
        (
            "/**a*/\nint x, y;",
            serde_json::json!([{"fragments":[[0,6]],"owner":null,"owner_kind":null,"text":"a"}]),
        ),
    ];
    for (at, (bytes, expected)) in controls.into_iter().enumerate() {
        let ast = Ast::parse(Source::new(LANG::Cpp, bytes.as_bytes())).unwrap();
        let index = ast
            .documentation(
                DocumentationContext::default(),
                DocumentationOptions::default(),
            )
            .unwrap();
        assert_eq!(projection(&index), expected, "{bytes}");
        let associations: Vec<_> = index.associations().collect();
        let [association] = associations.as_slice() else {
            panic!("one association per C++ control")
        };
        if at == 0 {
            assert_eq!(
                association.get().resolution(),
                Resolution::Unresolved(UnresolvedReason::MissingName)
            );
        } else {
            assert_eq!(association.get().resolution(), Resolution::Resolved);
            assert_eq!(association.get().owner_count(), 2);
            for ordinal in 0..2 {
                let owner = index.associated_owner(*association, ordinal).unwrap();
                assert!(matches!(owner.get(), Owner::Slot(_)));
            }
        }
    }
}
/// Every JSON file in the checkout outside hidden, build, corpus and
/// submodule trees, so a manifest is found wherever it lives.
fn json_files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            if !name.starts_with('.')
                && !matches!(
                    name,
                    "target" | "repositories" | "corpus" | "corpus-work" | "node_modules" | "book"
                )
            {
                json_files(&path, found);
            }
        } else if path.extension().is_some_and(|ext| ext == "json") {
            found.push(path);
        }
    }
}

#[test]
fn every_perturbation_manifest_anchor_matches_uniquely() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    json_files(root, &mut files);
    let mut manifests = 0;
    let mut cases = 0;
    // A manifest is any JSON object whose `cases` rows carry an `old` anchor,
    // wherever it lives and whatever it is named; results records hold
    // `sweeps` and fixtures hold other rows, so neither matches. A file that
    // fails to parse would drop its rows silently, so only the two JSONC files
    // the check-json hook exempts may, and a file named like a manifest must
    // be one.
    let jsonc = [
        root.join("enums/templates/json.json"),
        root.join("big-code-analysis-py/pyrightconfig.json"),
    ];
    for path in files {
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let parsed = serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap());
        let manifest = match parsed {
            Ok(manifest) => manifest,
            Err(_) if jsonc.contains(&path) => continue,
            Err(error) => panic!("{relative}: {error}"),
        };
        let named = relative.contains("perturb") && !relative.contains("-results-");
        let Some(rows) = manifest
            .get("cases")
            .and_then(serde_json::Value::as_array)
            .filter(|rows| rows.first().is_some_and(|row| row.get("old").is_some()))
        else {
            assert!(
                !named,
                "{relative} is named like a manifest but has no anchored cases"
            );
            continue;
        };
        let manifest_root = root.join(
            manifest
                .get("cwd")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("."),
        );
        manifests += 1;
        for row in rows {
            let target = manifest_root.join(row["file"].as_str().unwrap());
            let old = row["old"].as_str().unwrap();
            let new = row["new"].as_str().unwrap();
            let content = std::fs::read_to_string(&target).unwrap();
            assert!(!old.is_empty(), "{}: {}", path.display(), target.display());
            assert_ne!(old, new, "{}: {}", path.display(), target.display());
            assert_eq!(
                content.matches(old).count(),
                1,
                "{}: {}: {}",
                path.display(),
                row["name"],
                target.display()
            );
            cases += 1;
        }
    }
    // expected: the 84 manifests under utils/, fuzz/ and the bench's
    // perturbations/ when discovery by content replaced the directory list.
    assert!(manifests >= 84 && cases > 0, "{manifests} manifests");
}

// test-lang-gates: hand-written(c,cpp,mozcpp,objc,rust,java,lua,javascript,mozjs,groovy,csharp,php) — fixture filename selects enabled parser.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "mozcpp",
    feature = "objc",
    feature = "rust",
    feature = "java",
    feature = "lua",
    feature = "javascript",
    feature = "mozjs",
    feature = "groovy",
    feature = "csharp",
    feature = "php",
    feature = "python",
    feature = "perl",
    feature = "tcl",
    feature = "irules"
))]
fn form_languages(row: &serde_json::Value) -> Vec<LANG> {
    let file = row.get("path").and_then(serde_json::Value::as_str).unwrap();
    if let Some(names) = row.get("languages").and_then(serde_json::Value::as_array) {
        return names
            .iter()
            .map(|name| match name.as_str().unwrap() {
                "javascript" => LANG::Javascript,
                "mozjs" => LANG::Mozjs,
                "c" => LANG::C,
                "cpp" => LANG::Cpp,
                "mozcpp" => LANG::Mozcpp,
                "objc" => LANG::Objc,
                other => panic!("unknown form language {other}"),
            })
            .collect();
    }
    vec![match file.rsplit('.').next().unwrap() {
        "rs" => LANG::Rust,
        "py" => LANG::Python,
        "java" => LANG::Java,
        "lua" => LANG::Lua,
        "php" => LANG::Php,
        "pl" => LANG::Perl,
        "tcl" => LANG::Tcl,
        "irule" => LANG::Irules,
        "groovy" => LANG::Groovy,
        "cs" => LANG::Csharp,
        other => panic!("unknown form extension {other}"),
    }]
}

// test-lang-gates: hand-written(c,cpp,mozcpp,objc,rust,java,lua,javascript,mozjs,groovy,csharp,php) — only enabled fixture rows call this helper.
#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "mozcpp",
    feature = "objc",
    feature = "rust",
    feature = "java",
    feature = "lua",
    feature = "javascript",
    feature = "mozjs",
    feature = "groovy",
    feature = "csharp",
    feature = "php",
    feature = "python",
    feature = "perl",
    feature = "tcl",
    feature = "irules"
))]
#[allow(clippy::too_many_lines)]
fn check_form_documents(
    index: &DocumentationIndex<'_>,
    source: &[u8],
    promised: &[serde_json::Value],
    path: &str,
) {
    use big_code_analysis_ast::documentation::UnresolvedReason;
    let docs: Vec<_> = index.documents().collect();
    assert_eq!(docs.len(), promised.len(), "{path}");
    for (doc, expected) in docs.into_iter().zip(promised) {
        let fragments: Vec<_> = (0..doc.get().fragment_count())
            .map(|at| {
                let fragment = index.document_fragment(doc, at).unwrap();
                let pieces = fragment.get().source().pieces();
                assert_eq!(pieces.len(), 1, "{path}");
                let span = pieces[0].range();
                assert!(span.start <= span.end && span.end <= source.len(), "{path}");
                [span.start, span.end]
            })
            .collect();
        if let Some(ranges) = expected.get("fragments") {
            assert_eq!(serde_json::json!(fragments), *ranges, "{path}");
        } else {
            let spellings: Vec<&str> = expected
                .get("fragment_spellings")
                .and_then(serde_json::Value::as_array)
                .map_or_else(
                    || vec![expected["fragment_spelling"].as_str().unwrap()],
                    |array| array.iter().map(|v| v.as_str().unwrap()).collect(),
                );
            assert_eq!(fragments.len(), spellings.len(), "{path}");
            for (span, spelling) in fragments.iter().zip(spellings) {
                assert_eq!(&source[span[0]..span[1]], spelling.as_bytes(), "{path}");
            }
        }
        let text = index.complete_text(doc).unwrap();
        if let Some(value) = expected.get("text") {
            assert_eq!(text.unwrap().text(), value.as_str().unwrap(), "{path}");
        } else if expected
            .get("availability")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|v| v.starts_with("unavailable"))
        {
            assert!(text.is_none(), "{path}");
        }
        let associations: Vec<_> = index
            .associations()
            .filter(|association| index.associated_document(*association).unwrap() == doc)
            .collect();
        assert_eq!(associations.len(), 1, "{path}");
        let association = associations[0];
        let resolution = match expected
            .get("association")
            .and_then(serde_json::Value::as_str)
        {
            Some("unresolved macro expansion") => {
                Resolution::Unresolved(UnresolvedReason::Expansion)
            }
            Some("resolved") | None if expected.get("owner").is_some_and(|v| !v.is_null()) => {
                Resolution::Resolved
            }
            Some(other) => panic!("{path}: unknown promised association {other}"),
            None => panic!("{path}: a promised document names no association and no owner"),
        };
        assert_eq!(association.get().resolution(), resolution, "{path}");
        if let Some(owner) = expected.get("owner") {
            if owner.is_null() {
                assert_eq!(association.get().owner_count(), 0, "{path}");
            } else if owner == "file" {
                assert_eq!(association.get().owner_count(), 1, "{path}");
                let binding = index.associated_owner(association, 0).unwrap();
                assert!(matches!(binding.get(), Owner::File(_)), "{path}");
            } else if let Some(range) = owner.as_array() {
                assert_eq!(association.get().owner_count(), 1, "{path}");
                let node = index.associated_owner(association, 0).unwrap();
                let Owner::Node(node) = node.get() else {
                    panic!("{path}: expected node owner")
                };
                assert_eq!(
                    serde_json::json!([node.node().start_byte(), node.node().end_byte()]),
                    serde_json::Value::Array(range.clone()),
                    "{path}"
                );
            } else {
                assert_eq!(association.get().owner_count(), 1, "{path}");
                let name = owner.as_str().unwrap();
                let binding = index.associated_owner(association, 0).unwrap();
                if path == "groovy-spaces.groovy" && name == "field C.x" {
                    let Owner::Slot(slot) = binding.get() else {
                        panic!("{path}: expected field slot")
                    };
                    assert_eq!(
                        slot.role(),
                        big_code_analysis_ast::documentation::SlotRole::Field
                    );
                    assert_eq!(slot.ordinal(), 0);
                    assert_eq!(slot.source().pieces()[0].range(), 107..108);
                    let Owner::Node(declaration) = index.slot_enclosing(binding).unwrap().get()
                    else {
                        panic!("{path}: expected enclosing field declaration")
                    };
                    assert_eq!(declaration.node().byte_range(), 103..108);
                } else {
                    let Owner::Node(node) = binding.get() else {
                        panic!("{path}: expected node owner")
                    };
                    let span = node.node().byte_range();
                    assert!(span.end <= source.len(), "{path}");
                    let bytes = &source[span];
                    let spelling = match (path, name) {
                        ("groovy-spaces.groovy", "constructor C()") => "C()",
                        ("groovy-spaces.groovy", "method C.f") => "def f()",
                        _ => name,
                    };
                    assert!(
                        bytes.starts_with(spelling.as_bytes()),
                        "{path}: {name} vs {bytes:?}"
                    );
                }
            }
        }
    }
}

#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "mozcpp",
    feature = "objc",
    feature = "rust",
    feature = "java",
    feature = "lua",
    feature = "javascript",
    feature = "mozjs",
    feature = "groovy",
    feature = "csharp",
    feature = "php",
    feature = "python",
    feature = "perl",
    feature = "tcl",
    feature = "irules"
))]
#[test]
#[allow(clippy::too_many_lines)]
fn promised_form_fixtures_match_their_expected_outcomes() {
    use big_code_analysis_ast::documentation::{CandidateDisposition, CollectionError};
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/documentation");
    let forms: serde_json::Value =
        serde_json::from_slice(&std::fs::read(directory.join("forms.json")).unwrap()).unwrap();
    let rows = forms["cases"].as_array().unwrap();
    assert_eq!(rows.len(), 31);
    let mut checked = 0;
    for row in rows {
        let paths: Vec<&str> = if let Some(paths) = row.get("paths") {
            paths
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_str().unwrap())
                .collect()
        } else {
            vec![row["path"].as_str().unwrap()]
        };
        for path in paths {
            let bytes = std::fs::read(directory.join("sources").join(path)).unwrap();
            let languages = if row.get("paths").is_some() {
                let ext = std::path::Path::new(path)
                    .extension()
                    .unwrap()
                    .to_str()
                    .unwrap();
                vec![match ext {
                    "tcl" => "tcl".parse::<LANG>().unwrap(),
                    "irule" => "irules".parse::<LANG>().unwrap(),
                    other => panic!("unknown form extension {other}"),
                }]
            } else {
                form_languages(row)
            };
            for language in languages.into_iter().filter(LANG::is_enabled) {
                let ast = Ast::parse(Source::new(language, &bytes)).unwrap();
                let options = DocumentationOptions::default().with_unbound_evidence(true);
                let result = ast.documentation(DocumentationContext::default(), options);
                let index = result.unwrap();
                if path == "php-define.php" {
                    let alternate =
                        DocumentationOptions::default().with_profile(Profile::PhpDocumentor);
                    assert!(
                        matches!(ast.documentation(DocumentationContext::default(), alternate),
                        Err(CollectionError::AdapterUnavailable {
                            language: got, profile: Profile::PhpDocumentor, ..
                        }) if got == language),
                        "{path}: promised alternate profile is pending"
                    );
                }
                let promised = row
                    .get("profiles")
                    .map_or(&row["documents"], |v| &v["BcaPhpSource"]);
                let promised = promised.as_array().unwrap();
                match path {
                    // These promises are pending or differ at the evidence base. Keep the
                    // distinction visible rather than treating missing docs as conformance.
                    "python-chained.py" => {
                        assert_eq!(promised.len(), 1, "{path}: binding-owner promise remains");
                        assert_eq!(index.documents().len(), 0, "{path}");
                        assert_eq!(index.associations().len(), 0, "{path}");
                        let assessments: Vec<_> = index.assessments().collect();
                        let [assessment] = assessments.as_slice() else {
                            panic!("{path}: one pending attribute-run assessment")
                        };
                        assert_eq!(
                            assessment.get().axis(),
                            big_code_analysis_ast::documentation::AssessmentAxis::Owner,
                            "{path}"
                        );
                        assert_eq!(
                            assessment.get().reason(),
                            "Python attribute docstring awaits binding-owner projection",
                            "{path}"
                        );
                        assert_eq!(
                            assessment.get().node().map(|node| node.node().byte_range()),
                            Some(10..17),
                            "{path}"
                        );
                    }
                    "python-chained-comment.py" => {
                        assert_eq!(promised.len(), 1, "{path}: Sphinx promise remains");
                        assert_eq!(index.documents().len(), 0, "{path}");
                        assert_eq!(index.associations().len(), 0, "{path}");
                        // expected: the `#:` comment is reported, not dropped:
                        // one pending owner for the binding it documents.
                        let pending: Vec<_> = index.assessments().collect();
                        assert_eq!(pending.len(), 1, "{path}");
                        assert_eq!(
                            pending[0].get().axis(),
                            big_code_analysis_ast::documentation::AssessmentAxis::Owner,
                            "{path}"
                        );
                        assert_eq!(
                            pending[0].get().node().map(|node| node.node().byte_range()),
                            Some(0..8),
                            "{path}"
                        );
                    }
                    "python-runs.py"
                    | "python-extras.py"
                    | "python-paren.py"
                    | "python-named.py"
                    | "python-continuation.py" => {
                        let body = if path == "python-runs.py" {
                            assert_eq!(promised.len(), 4, "{path}: later forms remain promised");
                            assert_eq!(promised[2]["role"], "Sphinx", "{path}");
                            assert_eq!(promised[3]["role"], "attribute-binding", "{path}");
                            &promised[..2]
                        } else {
                            promised.as_slice()
                        };
                        // The fixture calls the function owner "f"; the index owns the whole
                        // function_definition, which starts with "def f".
                        let mut unit1 = body.to_vec();
                        for expected in &mut unit1 {
                            assert_eq!(expected["owner"], "f", "{path}");
                            expected["owner"] = serde_json::json!("def f");
                        }
                        check_form_documents(&index, &bytes, &unit1, path);
                        if path == "python-runs.py" {
                            // expected: one pending owner each for the `#: setting`
                            // comment (86..96) and the string after `x = 1` (103..114).
                            let mut pending: Vec<_> = index
                                .assessments()
                                .map(|assessment| {
                                    let assessment = assessment.get();
                                    assert_eq!(
                                        assessment.axis(),
                                        big_code_analysis_ast::documentation::AssessmentAxis::Owner,
                                        "{path}"
                                    );
                                    (
                                        assessment.node().map(|node| node.node().byte_range()),
                                        assessment.reason(),
                                    )
                                })
                                .collect();
                            pending
                                .sort_by_key(|(range, _)| range.as_ref().map(|range| range.start));
                            assert_eq!(
                                pending,
                                [
                                    (
                                        Some(86..96),
                                        "Sphinx #: attribute comment awaits binding-owner projection"
                                    ),
                                    (
                                        Some(103..114),
                                        "Python attribute docstring awaits binding-owner projection"
                                    ),
                                ],
                                "{path}"
                            );
                        }
                    }
                    "perl-mixed.pl" => {
                        assert_eq!(index.profile(), Some(Profile::Pod), "{path}");
                        let documents: Vec<_> = index.documents().collect();
                        let [document] = documents.as_slice() else {
                            panic!("{path}: only the mixed POD block is selected")
                        };
                        let fragment = index.document_fragment(*document, 0).unwrap();
                        let [piece] = fragment.get().source().pieces() else {
                            panic!("{path}: one mixed POD fragment")
                        };
                        assert_eq!(piece.range(), 0..62, "{path}");
                        assert!(index.complete_text(*document).unwrap().is_none(), "{path}");
                        let associations: Vec<_> = index.associations().collect();
                        let [association] = associations.as_slice() else {
                            panic!("{path}: one file association")
                        };
                        assert_eq!(
                            association.get().resolution(),
                            Resolution::Resolved,
                            "{path}"
                        );
                        assert_eq!(association.get().owner_count(), 1, "{path}");
                        assert!(matches!(
                            index.associated_owner(*association, 0).unwrap().get(),
                            Owner::File(_)
                        ));
                        let assessments: Vec<_> = index.assessments().collect();
                        assert_eq!(assessments.len(), 2, "{path}");
                        assert!(assessments.iter().any(|assessment| {
                            assessment.get().axis() == big_code_analysis_ast::documentation::AssessmentAxis::Composition
                                && assessment.get().node().is_some_and(|node| node.node().byte_range() == (0..62))
                                && index.assessed_document(*assessment).unwrap() == Some(*document)
                        }), "{path}: mixed POD composition is pending");
                        assert!(assessments.iter().any(|assessment| {
                            assessment.get().axis() == big_code_analysis_ast::documentation::AssessmentAxis::Occurrence
                                && assessment.get().node().is_some_and(|node| node.node().byte_range() == (91..121))
                                && index.assessed_document(*assessment).unwrap().is_none()
                        }), "{path}: data section occurrence is pending");
                    }
                    "php-define.php" => {
                        // expected: both blocks are documents with their promised text,
                        // and neither has an owner yet: each carries one pending owner
                        // assessment on the `define` statement that follows it.
                        assert_eq!(index.documents().len(), promised.len(), "{path}");
                        assert_eq!(index.associations().len(), 0, "{path}");
                        let calls = ["define('X', 1);", "define('Y', 2);"];
                        for ((document, expected), call) in
                            index.documents().zip(promised).zip(calls)
                        {
                            assert_eq!(
                                index.complete_text(document).unwrap().unwrap().text(),
                                expected["text"].as_str().unwrap(),
                                "{path}"
                            );
                            let pending: Vec<_> = index
                                .assessments()
                                .filter(|assessment| {
                                    index.assessed_document(*assessment).unwrap() == Some(document)
                                })
                                .collect();
                            let [assessment] = pending.as_slice() else {
                                panic!("{path}: one pending owner for {call}")
                            };
                            assert_eq!(
                                assessment.get().axis(),
                                big_code_analysis_ast::documentation::AssessmentAxis::Owner,
                                "{path}"
                            );
                            let statement = assessment.get().node().unwrap().node().byte_range();
                            assert_eq!(&bytes[statement], call.as_bytes(), "{path}");
                        }
                    }
                    "groovy-spaces.groovy" => {
                        assert_eq!(index.assessments().len(), 0, "{path}");
                        check_form_documents(&index, &bytes, promised, path);
                    }
                    "rust-reach.rs" => {
                        check_form_documents(&index, &bytes, promised, path);
                        // expected: the computed carrier keeps its document's composition
                        // pending.
                        let document = index.documents().next().unwrap();
                        assert!(
                            index.assessments().any(|assessment| {
                                assessment.get().axis()
                                    == big_code_analysis_ast::documentation::AssessmentAxis::Composition
                                    && index.assessed_document(assessment).unwrap()
                                        == Some(document)
                            }),
                            "{path}"
                        );
                    }
                    "doxygen-quoted.h" => {
                        assert_eq!(
                            index
                                .documents()
                                .map(|d| index.complete_text(d).unwrap().unwrap().text().to_owned())
                                .collect::<Vec<_>>(),
                            [
                                "\"@file\"\n<![CDATA[ @file ]]>\n\"x\" @file",
                                "first\nsecond"
                            ],
                            "{path}"
                        );
                        // The fixture calls the function owner "f"; the index owns the whole
                        // function_definition, which starts with "int f".
                        let mut owned = promised.clone();
                        assert_eq!(owned[1]["owner"], "f", "{path}");
                        owned[1]["owner"] = serde_json::json!("int f");
                        check_form_documents(&index, &bytes, &owned, path);
                    }
                    _ => check_form_documents(&index, &bytes, promised, path),
                }
                let selected: Vec<_> = index
                    .evidence()
                    .filter(|candidate| {
                        candidate.get().disposition() == CandidateDisposition::Superseded
                    })
                    .map(|candidate| {
                        let fragment = index.evidence_fragment(candidate).unwrap();
                        let [piece] = fragment.get().source().pieces() else {
                            panic!("{path}: expected one retained superseded spelling")
                        };
                        let span = piece.range();
                        [span.start, span.end]
                    })
                    .collect();
                assert_eq!(
                    serde_json::json!(selected),
                    row.get("superseded")
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!([])),
                    "{path}"
                );
                if !row
                    .get("evidence")
                    .is_some_and(serde_json::Value::is_string)
                {
                    let evidence = row.get("evidence").and_then(serde_json::Value::as_array);
                    let candidates: Vec<_> = index.evidence().collect();
                    let unattached: Vec<_> = candidates
                        .into_iter()
                        .filter(|candidate| {
                            candidate.get().disposition() == CandidateDisposition::Unattached
                        })
                        .collect();
                    assert_eq!(unattached.len(), evidence.map_or(0, Vec::len), "{path}");
                    for (candidate, expected) in
                        unattached.into_iter().zip(evidence.into_iter().flatten())
                    {
                        assert_eq!(
                            candidate.get().disposition(),
                            CandidateDisposition::Unattached,
                            "{path}"
                        );
                        let fragment = index.evidence_fragment(candidate).unwrap();
                        let pieces = fragment.get().source().pieces();
                        assert_eq!(pieces.len(), 1, "{path}");
                        let span = pieces[0].range();
                        assert!(span.end <= bytes.len(), "{path}");
                        if let Some(range) = expected.get("fragments") {
                            assert_eq!(
                                serde_json::json!([[span.start, span.end]]),
                                *range,
                                "{path}"
                            );
                        } else {
                            assert_eq!(
                                &bytes[span],
                                expected["fragment_spelling"].as_str().unwrap().as_bytes(),
                                "{path}"
                            );
                        }
                    }
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
}

#[cfg(any(
    feature = "c",
    feature = "cpp",
    feature = "csharp",
    feature = "javascript",
    feature = "php",
    feature = "rust",
    feature = "typescript",
    feature = "go"
))]
#[test]
#[allow(clippy::too_many_lines)]
fn representative_corpus_files_collect_valid_documentation_and_preserve_metrics() {
    use big_code_analysis::{Metric, MetricsOptions, analyze, guess_language};
    use big_code_analysis_ast::documentation::{CollectionError, Origin, OriginView, SourcePiece};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/repositories");
    let mut examined = 0;
    let mut selected_all = Vec::new();
    for corpus in ["serde", "pdf.js", "DeepSpeech", "big-code-analysis-output"] {
        let directory = root.join(corpus);
        if !directory.is_dir() || std::fs::read_dir(&directory).unwrap().next().is_none() {
            continue;
        }
        let mut selected = Vec::new();
        for entry in walkdir::WalkDir::new(&directory)
            .max_depth(8)
            .sort_by_file_name()
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.file_name() != ".git")
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !entry.metadata().is_ok_and(|m| m.len() <= 131_072) {
                continue;
            }
            if !matches!(
                path.extension().and_then(|s| s.to_str()),
                Some(
                    "rs" | "js"
                        | "ts"
                        | "go"
                        | "java"
                        | "py"
                        | "c"
                        | "cc"
                        | "cpp"
                        | "h"
                        | "hh"
                        | "php"
                        | "rb"
                        | "cs"
                        | "lua"
                        | "groovy"
                        | "m"
                )
            ) {
                continue;
            }
            let Ok(Some(bytes)) = big_code_analysis::read_file_with_eol(path) else {
                continue;
            };
            if !bytes
                .windows(3)
                .any(|v| matches!(v, b"///" | b"/**" | b"--["))
            {
                continue;
            }
            let Some(language) = guess_language(&bytes, path).0 else {
                continue;
            };
            if !language.is_enabled() {
                continue;
            }
            selected.push(path.to_path_buf());
            if selected.len() == 3 {
                break;
            }
        }
        selected_all.extend(selected);
    }
    // An archive has no submodules. Exercise the same assertions on a real in-tree
    // fixture so the metrics guard does not disappear from archive-only sweeps.
    if selected_all.is_empty() {
        let fixture = if cfg!(feature = "rust") {
            "rust-attribute.rs"
        } else if cfg!(feature = "go") {
            "primary.go"
        } else if cfg!(feature = "cpp") {
            "primary.cpp"
        } else if cfg!(feature = "c") {
            "primary.c"
        } else if cfg!(feature = "csharp") {
            "primary.cs"
        } else if cfg!(feature = "javascript") {
            "primary.js"
        } else if cfg!(feature = "php") {
            "primary.php"
        } else {
            "primary.ts"
        };
        selected_all.push(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/documentation/sources")
                .join(fixture),
        );
    }
    let mut documents = 0;
    for path in selected_all {
        let ast = Ast::from_path(&path).unwrap();
        let metrics = || {
            let space = analyze(
                Source::new(ast.language(), ast.source()),
                MetricsOptions::default().with_only(&[Metric::Loc]),
            )
            .unwrap();
            (space.metrics.loc.dloc(), space.metrics.loc.cloc())
        };
        let before = metrics();
        let index = match ast.documentation(
            DocumentationContext::default(),
            DocumentationOptions::default(),
        ) {
            Ok(index) => index,
            Err(CollectionError::AdapterUnavailable { .. }) => continue,
            Err(error) => panic!("{}: {error:?}", path.display()),
        };
        assert_eq!(index.source(), ast.source());
        let len = ast.source().len();
        documents += index.documents().len();
        for document in index.documents() {
            assert!(document.get().fragment_count() > 0, "{}", path.display());
            for ordinal in 0..document.get().fragment_count() {
                let fragment = index.document_fragment(document, ordinal).unwrap();
                for piece in fragment.get().source().pieces() {
                    let span = piece.range();
                    assert!(
                        span.start < span.end && span.end <= len,
                        "{}",
                        path.display()
                    );
                }
                if let Some(node) = fragment.get().node() {
                    assert!(
                        node.node().start_byte() <= node.node().end_byte()
                            && node.node().end_byte() <= len,
                        "{}",
                        path.display()
                    );
                }
            }
            if let Some(complete) = index.complete_text(document).unwrap() {
                let mut end = 0;
                for mapping in complete.mappings() {
                    let output = mapping.output().range();
                    assert_eq!(output.start, end, "{}", path.display());
                    end = output.end;
                    let pieces = match mapping.origin() {
                        Origin::Copied(piece) => Some(std::slice::from_ref(piece)),
                        Origin::Decoded(p) | Origin::Expanded(p) => Some(p.pieces()),
                        Origin::Synthetic => None,
                        other => panic!("unexpected origin {other:?}"),
                    };
                    for piece in pieces.into_iter().flatten() {
                        let span = piece.range();
                        assert!(
                            span.start < span.end && span.end <= len,
                            "{}",
                            path.display()
                        );
                    }
                }
                assert_eq!(end, complete.text().len(), "{}", path.display());
                for portion in complete.origins(0..complete.text().len()).unwrap() {
                    assert!(
                        portion.output().range().start <= portion.output().range().end
                            && portion.output().range().end <= complete.text().len(),
                        "{}",
                        path.display()
                    );
                    let spans: Option<Vec<_>> = match portion.origin() {
                        OriginView::Copied(piece) => Some(vec![piece.range()]),
                        OriginView::Decoded(pieces) | OriginView::Expanded(pieces) => {
                            Some(pieces.iter().map(SourcePiece::range).collect())
                        }
                        OriginView::Synthetic => None,
                        other => panic!("unexpected origin view {other:?}"),
                    };
                    for span in spans.into_iter().flatten() {
                        assert!(
                            span.start < span.end && span.end <= len,
                            "{}",
                            path.display()
                        );
                    }
                }
            }
        }
        for association in index.associations() {
            let scope = association.get().lexical_scope().node().byte_range();
            assert!(
                scope.start <= scope.end && scope.end <= len,
                "{}",
                path.display()
            );
            if let Some(binding) = association.get().binding() {
                let span = binding.node().byte_range();
                assert!(
                    span.start <= span.end && span.end <= len,
                    "{}",
                    path.display()
                );
            }
            for ordinal in 0..association.get().owner_count() {
                let owner = index.associated_owner(association, ordinal).unwrap();
                match owner.get() {
                    Owner::Node(n) | Owner::File(n) => {
                        let span = n.node().byte_range();
                        assert!(
                            span.start <= span.end && span.end <= len,
                            "{}",
                            path.display()
                        );
                    }
                    Owner::Slot(s) => {
                        for piece in s.source().pieces() {
                            assert!(piece.range().end <= len, "{}", path.display());
                        }
                    }
                    _ => {}
                }
            }
        }
        let after = metrics();
        assert_eq!(before, after, "{}", path.display());
        examined += 1;
    }
    assert!(examined > 0);
    // Every file was selected for a documentation marker, so the bounds checks above
    // read at least one document.
    assert!(documents > 0);
}
