use crate::documentation::*;
use crate::{AnyParser, LANG};

#[cfg(feature = "cpp")]
#[test]
fn narrow_signature_grammar_defers_malformed_and_unsupported_references() {
    for reference in [
        "void f(,)",
        "void f(int,)",
        "void f(,int)",
        "void f(int,,int)",
        "void f(int x int y)",
        "void f(12)",
        "void f(int 12)",
        "void f(int x y)",
        "void f(void x)",
        "void f(void,int)",
        "void f((int))",
        "void f(int",
        "void f(int x[2])",
        "void f(int x = 1)",
        "void A::f()",
        "void f(...)",
        "void f() const",
        "void int()",
        "static f()",
        "void f(unsigned float)",
        "void f(int & &&)",
        "void f(int * const const)",
        "void f(const)",
        "void f(void &)",
    ] {
        let source = format!("void f(int x);\n/**@fn {reference}*/");
        let parser = AnyParser::parse(LANG::Cpp, source.into_bytes(), None, None).unwrap();
        for retain_unbound in [false, true] {
            let context = DocumentationContext::default();
            let options = DocumentationOptions {
                retain_unbound,
                ..DocumentationOptions::default()
            };
            for index in [
                parser.documentation(&context, &options).unwrap(),
                collect(
                    LANG::Cpp,
                    parser.ts_tree(),
                    parser.code(),
                    &context,
                    &options,
                )
                .unwrap(),
            ] {
                assert_eq!(index.documents().len(), 1, "{reference}");
                assert_eq!(index.associations().len(), 0, "{reference}");
                let document = index.documents().next().unwrap();
                assert_eq!(
                    index.complete_text(document).unwrap().unwrap().text(),
                    format!("@fn {reference}")
                );
                assert!(
                    index
                        .assessments()
                        .any(|a| index.assessed_document(a).unwrap() == Some(document)),
                    "{reference}"
                );
            }
        }
    }
}

#[cfg(feature = "cpp")]
#[test]
fn narrow_signature_grammar_keeps_supported_types_exact() {
    for signature in [
        "void f()",
        "void f(void)",
        "int f(int)",
        "int f(int x)",
        "T f(T x)",
        "unsigned long long int f(const T * volatile x)",
        "long double f(void *p, T const &x, volatile int &&y)",
        "const T * const * f(T volatile * const p)",
        "bool f(signed char x, unsigned short int, char16_t)",
    ] {
        let source = format!("{signature};\n/**@fn {signature}*/");
        let parser = AnyParser::parse(LANG::Cpp, source.into_bytes(), None, None).unwrap();
        assert!(!parser.root_node().has_error(), "{signature}");
        for retain_unbound in [false, true] {
            let context = DocumentationContext::default();
            let options = DocumentationOptions {
                retain_unbound,
                ..DocumentationOptions::default()
            };
            for index in [
                parser.documentation(&context, &options).unwrap(),
                collect(
                    LANG::Cpp,
                    parser.ts_tree(),
                    parser.code(),
                    &context,
                    &options,
                )
                .unwrap(),
            ] {
                assert_eq!(index.associations().len(), 1, "{signature}");
                assert_eq!(
                    index.associations().next().unwrap().get().resolution,
                    Resolution::Resolved,
                    "{signature}"
                );
                assert_eq!(index.qualifications().len(), 0);
            }
        }
    }
}

/// The `structcmd.h` example of the Doxygen manual: each `\fn` names its parameters
/// and the declarations do not.
#[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "objc"))]
const STRUCTCMD: &str = concat!(
    "/*! \\fn int open(const char *pathname,int flags)\n",
    "    \\brief Opens a file descriptor.\n*/\n\n",
    "/*! \\fn int close(int fd)\n",
    "    \\brief Closes the file descriptor \\a fd.\n*/\n\n",
    "/*! \\fn size_t write(int fd,const char *buf, size_t count)\n",
    "    \\brief Writes \\a count bytes from \\a buf to the filedescriptor \\a fd.\n*/\n\n",
    "/*! \\fn int read(int fd,char *buf,size_t count)\n",
    "    \\brief Read bytes from a file descriptor.\n*/\n\n",
    "int open(const char *,int);\n",
    "int close(int);\n",
    "size_t write(int,const char *, size_t);\n",
    "int read(int,char *,size_t);\n",
);

/// Doxygen's `matchArguments2` compares a `\fn` signature with a declaration by
/// parameter types: a parameter name is no part of a type, `()` is `(void)`, and
/// `stripIrrelevantConstVolatile` drops a `const` or `volatile` that no `*` or `&`
/// follows, which qualifies the parameter itself. expected: each association's owner
/// declaration, or `None` for a reference with no matching target.
#[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "objc"))]
fn fn_signatures_match_parameters_by_type(language: LANG) {
    for (source, expected) in [
        (
            STRUCTCMD,
            &[
                Some("int open(const char *,int);"),
                Some("int close(int);"),
                Some("size_t write(int,const char *, size_t);"),
                Some("int read(int,char *,size_t);"),
            ][..],
        ),
        (
            "void f(int x);\n/**@fn void f(int)*/",
            &[Some("void f(int x);")],
        ),
        (
            "void f(int);\n/**@fn void f(int x)*/",
            &[Some("void f(int);")],
        ),
        (
            "void f(int x);\n/**@fn void f(int y)*/",
            &[Some("void f(int x);")],
        ),
        ("void f(void);\n/**@fn void f()*/", &[Some("void f(void);")]),
        ("void f();\n/**@fn void f(void)*/", &[Some("void f();")]),
        (
            "void f(const int x);\n/**@fn void f(int x)*/",
            &[Some("void f(const int x);")],
        ),
        (
            "void f(int * const x);\n/**@fn void f(int *x)*/",
            &[Some("void f(int * const x);")],
        ),
        // A qualifier that a `*` follows qualifies what the pointer points to.
        ("void f(const int *x);\n/**@fn void f(int *x)*/", &[None]),
        ("void f(int * const *x);\n/**@fn void f(int **x)*/", &[None]),
        // expected: Doxygen 1.9.1 puts the `\fn int f1(const char *p)` brief
        // on `int f1(char const *p);`.
        (
            "int f1(char const *p);\n/**@fn int f1(const char *p)*/",
            &[Some("int f1(char const *p);")],
        ),
        // expected: Doxygen 1.9.1 puts the `\fn int g(int const *p)` brief on
        // `int g(const int *p);`.
        (
            "int g(const int *p);\n/**@fn int g(int const *p)*/",
            &[Some("int g(const int *p);")],
        ),
        // expected: Doxygen 1.9.1 puts the `\fn int g(const volatile int *p)`
        // brief on `int g(volatile const int *p);`, not on `int g(long);`.
        (
            "int g(volatile const int *p);\nint g(long);\n/**@fn int g(const volatile int *p)*/",
            &[Some("int g(volatile const int *p);")],
        ),
        // expected: Doxygen 1.9.1 puts the `\fn const int r(void)` brief on
        // `int const r(void);`.
        (
            "int const r(void);\n/**@fn const int r(void)*/",
            &[Some("int const r(void);")],
        ),
        // expected: Doxygen 1.9.1 puts the `\fn void m(int *const *p)` brief
        // on no member.
        ("void m(int **p);\n/**@fn void m(int *const *p)*/", &[None]),
        // expected: Doxygen 1.9.1 puts the `\fn int u(unsigned x)` brief on no
        // member.
        (
            "int u(unsigned int x);\n/**@fn int u(unsigned x)*/",
            &[None],
        ),
        // expected: Doxygen 1.9.1 puts the `\fn int h(char *const p)` brief on
        // `int h(char *p);`.
        (
            "int h(char *p);\n/**@fn int h(char *const p)*/",
            &[Some("int h(char *p);")],
        ),
        // expected: Doxygen 1.9.1 puts the `\fn int k(const char *const *p)`
        // brief on `int k(char const *const *p);`.
        (
            "int k(char const *const *p);\n/**@fn int k(const char *const *p)*/",
            &[Some("int k(char const *const *p);")],
        ),
        // expected: a known difference. Doxygen 1.9.1 puts the
        // `\fn int k(char *const *p)` brief on `int k(const char **p);`, as its
        // `stripIrrelevantString` moves each kept qualifier to the front of the
        // type; the key keeps a qualifier on its pointer level.
        (
            "int k(const char **p);\n/**@fn int k(char *const *p)*/",
            &[None],
        ),
    ] {
        let parser = AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
        assert!(!parser.root_node().has_error(), "{source}");
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let owners: Vec<_> = index
            .associations()
            .map(|association| match association.get().resolution {
                Resolution::Resolved => {
                    assert_eq!(association.get().owner_count(), 1, "{source}");
                    let owner = index.facts().associated_owner(association, 0).unwrap();
                    let Owner::Node(node) = owner.get() else {
                        panic!("a declaration owns {source}")
                    };
                    Some(std::str::from_utf8(&source.as_bytes()[node.node().byte_range()]).unwrap())
                }
                resolution => {
                    assert_eq!(
                        resolution,
                        Resolution::Unresolved(UnresolvedReason::NoMatchingTarget),
                        "{source}"
                    );
                    None
                }
            })
            .collect();
        assert_eq!(owners, expected, "{source}");
    }
}
#[cfg(feature = "c")]
#[test]
fn c_fn_signatures_match_parameters_by_type() {
    fn_signatures_match_parameters_by_type(LANG::C);
}
#[cfg(feature = "cpp")]
#[test]
fn cpp_fn_signatures_match_parameters_by_type() {
    fn_signatures_match_parameters_by_type(LANG::Cpp);
}
#[cfg(feature = "mozcpp")]
#[test]
fn mozcpp_fn_signatures_match_parameters_by_type() {
    fn_signatures_match_parameters_by_type(LANG::Mozcpp);
}
#[cfg(feature = "objc")]
#[test]
fn objc_fn_signatures_match_parameters_by_type() {
    fn_signatures_match_parameters_by_type(LANG::Objc);
}

/// C++ only: a qualifier that a `&` follows qualifies what the reference refers to.
#[cfg(feature = "cpp")]
#[test]
fn cpp_fn_signature_keeps_the_qualifier_of_a_referent() {
    for source in [
        "void f(const int &x);\n/**@fn void f(int &x)*/",
        "void f(int * const &x);\n/**@fn void f(int *&x)*/",
    ] {
        let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
        assert!(!parser.root_node().has_error(), "{source}");
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let association = index.associations().next().unwrap();
        assert_eq!(
            association.get().resolution,
            Resolution::Unresolved(UnresolvedReason::NoMatchingTarget),
            "{source}"
        );
    }
}

#[cfg(feature = "cpp")]
#[test]
fn unsupported_declared_signature_keeps_owner_and_blocks_false_unique_match() {
    let source = "/**local*/\nint f(int values[2]);\nint f(int x);\n/**@fn int f(int x)*/";
    let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let associations: Vec<_> = index.associations().collect();
    assert_eq!(associations.len(), 2);
    assert_eq!(associations[0].get().resolution, Resolution::Resolved);
    assert_eq!(
        associations[1].get().resolution,
        Resolution::Unresolved(UnresolvedReason::Ambiguous)
    );
    assert_eq!(associations[1].get().owner_count(), 2);
    let reference = index.facts().associated_document(associations[1]).unwrap();
    assert!(
        index
            .assessments()
            .any(|a| index.assessed_document(a).unwrap() == Some(reference))
    );
    assert_eq!(index.qualifications().len(), 0);
}

/// A function that a declaration of several declarators names has no owner,
/// and the declaration's projection stays pending; the name still competes.
/// `first` declares `f` alone; `same` is a redeclaration of it in the
/// language, which needs no signature grammar.
#[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "objc"))]
fn multi_declarator_function_blocks_a_unique_match(language: LANG, first: &str, same: &str) {
    // A signature reference that matches `first` exactly still meets the
    // declaration without an owner, as it meets a complex candidate.
    let signature = first.trim_end_matches(';');
    for (declaration, reference, recovered) in [
        (format!("int a, {same};"), "f", false),
        (format!("int a, {same};"), signature, false),
        ("int a, f(int x = );".to_owned(), "f", true),
        (format!("int {same}, (*p)(void);"), "f", false),
    ] {
        let source = format!("{first}\n{declaration}\n/** @fn {reference} */\n");
        let parser = AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
        assert_eq!(parser.root_node().has_error(), recovered, "{source}");
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let associations: Vec<_> = index.associations().collect();
        assert_eq!(associations.len(), 1, "{source}");
        // expected: `f` has two declarations, the first with an owner and the
        // second with none, so the reference is ambiguous and lists the one
        // owner; the declaration without an owner counts as a complex
        // candidate does and leaves the reference pending.
        assert_eq!(
            associations[0].get().resolution,
            Resolution::Unresolved(UnresolvedReason::Ambiguous),
            "{source}"
        );
        assert_eq!(associations[0].get().owner_count(), 1, "{source}");
        let Owner::Node(owner) = index
            .facts()
            .associated_owner(associations[0], 0)
            .unwrap()
            .get()
        else {
            panic!("a declaration owns {source}")
        };
        assert_eq!(owner.node().byte_range(), 0..first.len(), "{source}");
        let document = index.facts().associated_document(associations[0]).unwrap();
        assert!(
            index
                .assessments()
                .any(|a| index.assessed_document(a).unwrap() == Some(document)),
            "{source}"
        );
        // expected: the declaration's own results are those it has without
        // the reference: a pending projection, no owner of its own, no
        // association, and only its own projection assessment.
        assert_eq!(index.facts().owners().len(), 2, "{source}");
        let query = index
            .node_associations(parser.root_node().child(1).unwrap())
            .unwrap();
        assert!(query.projection_pending(), "{source}");
        assert_eq!(query.associations().count(), 0, "{source}");
        assert_eq!(
            query
                .assessments()
                .map(|a| a.get().reason)
                .collect::<Vec<_>>(),
            ["Recognized declaration requires a semantic projection"],
            "{source}"
        );
    }
    // expected: with no other declaration of `f`, the reference reaches one
    // declaration without an owner: pending, as a lone complex candidate
    // leaves it, and not a reference with no matching target.
    for declaration in [format!("int a, {same};"), "int a, f(int x = );".to_owned()] {
        let source = format!("int g(void);\n{declaration}\n/** @fn f */\n");
        let parser = AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        assert_eq!(index.associations().len(), 0, "{source}");
        let document = index.documents().next().unwrap();
        assert!(
            index.assessments().any(|a| {
                index.assessed_document(a).unwrap() == Some(document)
                    && a.get().axis == AssessmentAxis::Owner
            }),
            "{source}"
        );
    }
}
#[cfg(feature = "c")]
#[test]
fn c_multi_declarator_function_blocks_a_unique_match() {
    multi_declarator_function_blocks_a_unique_match(LANG::C, "int f(void);", "f(void)");
}
#[cfg(feature = "cpp")]
#[test]
fn cpp_multi_declarator_function_blocks_a_unique_match() {
    multi_declarator_function_blocks_a_unique_match(LANG::Cpp, "int f(int);", "f(double)");
}
#[cfg(feature = "mozcpp")]
#[test]
fn mozcpp_multi_declarator_function_blocks_a_unique_match() {
    multi_declarator_function_blocks_a_unique_match(LANG::Mozcpp, "int f(int);", "f(double)");
}
#[cfg(feature = "objc")]
#[test]
fn objc_multi_declarator_function_blocks_a_unique_match() {
    multi_declarator_function_blocks_a_unique_match(LANG::Objc, "int f(void);", "f(void)");
}

#[cfg(feature = "cpp")]
#[test]
#[allow(clippy::too_many_lines)] // Candidate and reference matrices pin independent qualification axes.
fn ambiguous_candidates_keep_structured_qualification_and_reference_identity() {
    for (source, expected) in [
        ("void f(void); void f(void);\n/**@fn f*/", vec![]),
        (
            "#if FLAG\nvoid f(void);\n#endif\nvoid f(void);\n/**@fn f*/",
            vec![UnresolvedReason::Conditional],
        ),
        (
            "void f(int x = );\nvoid f(void);\n/**@fn f*/",
            vec![UnresolvedReason::GrammarBoundary],
        ),
        (
            "#if FLAG\nvoid f(int x = );\n#endif\nvoid f(void);\n/**@fn f*/",
            vec![
                UnresolvedReason::Conditional,
                UnresolvedReason::GrammarBoundary,
            ],
        ),
        (
            "#if FLAG\nvoid f(void) {}\n#endif\nvoid f(void) {}\n/**@fn f*/",
            vec![UnresolvedReason::Conditional],
        ),
    ] {
        let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
        assert_eq!(parser.root_node().has_error(), source.contains("= )"));
        for retain_unbound in [false, true] {
            let context = DocumentationContext::default();
            let options = DocumentationOptions {
                retain_unbound,
                ..DocumentationOptions::default()
            };
            for index in [
                parser.documentation(&context, &options).unwrap(),
                collect(
                    LANG::Cpp,
                    parser.ts_tree(),
                    parser.code(),
                    &context,
                    &options,
                )
                .unwrap(),
            ] {
                let association = index.associations().next().unwrap();
                assert_eq!(
                    association.get().resolution,
                    Resolution::Unresolved(UnresolvedReason::Ambiguous)
                );
                assert_eq!(association.get().owner_count(), 2);
                let document = index.facts().associated_document(association).unwrap();
                // expected: candidate qualifications are read through the
                // association's owners, and the document's own list holds
                // only qualifications of its reference: none here.
                assert_eq!(index.document_qualifications(document).unwrap().len(), 0);
                let qualifications: Vec<_> = (0..association.get().owner_count())
                    .flat_map(|position| {
                        let owner = index.facts().associated_owner(association, position);
                        let view = index.owner_associations(owner.unwrap()).unwrap();
                        view.qualifications().collect::<Vec<_>>()
                    })
                    .collect();
                assert_eq!(
                    qualifications
                        .iter()
                        .map(|q| q.get().reason)
                        .collect::<Vec<_>>(),
                    expected,
                    "{source}"
                );
                assert_eq!(index.qualifications().collect::<Vec<_>>(), qualifications);
                for qualification in qualifications {
                    assert_eq!(qualification.get().subject, QualificationSubject::Candidate);
                    assert_eq!(index.qualified_document(qualification).unwrap(), None);
                    let owner = index.qualified_owner(qualification).unwrap().unwrap();
                    let Owner::Node(node) = owner.get() else {
                        panic!("candidate")
                    };
                    assert_eq!(
                        node.node().as_tree_sitter(),
                        qualification.get().node.node().as_tree_sitter()
                    );
                    assert!(
                        index
                            .node_associations(node.node())
                            .unwrap()
                            .qualifications()
                            .any(|q| q == qualification)
                    );
                    assert!(
                        index
                            .owner_associations(owner)
                            .unwrap()
                            .qualifications()
                            .any(|q| q == qualification)
                    );
                }
                let ordinary = index.facts().associated_owner(association, 0).unwrap();
                let ordinary = if expected.is_empty() {
                    ordinary
                } else {
                    index.facts().associated_owner(association, 1).unwrap()
                };
                assert_eq!(
                    index
                        .owner_associations(ordinary)
                        .unwrap()
                        .qualifications()
                        .count(),
                    0
                );
                if !source.contains("= )") {
                    assert!(
                        !index
                            .owner_associations(ordinary)
                            .unwrap()
                            .projection_pending()
                    );
                    assert!(
                        !index
                            .assessments()
                            .any(|a| index.assessed_document(a).unwrap() == Some(document))
                    );
                }
                let foreign = parser.documentation(&context, &options).unwrap();
                assert!(matches!(
                    foreign.document_qualifications(document),
                    Err(FactError::ForeignIndex)
                ));
                // expected: a foreign candidate handle is rejected, not
                // answered with the `None` a candidate gets at home.
                if let Some(q) = index.qualifications().next() {
                    assert_eq!(q.get().subject, QualificationSubject::Candidate);
                    assert!(matches!(
                        foreign.qualified_document(q),
                        Err(FactError::ForeignIndex)
                    ));
                    assert!(matches!(
                        foreign.qualified_owner(q),
                        Err(FactError::ForeignIndex)
                    ));
                }
            }
        }
    }
    let parser = AnyParser::parse(
        LANG::Cpp,
        b"void f(); void f();\n#if FLAG\n/**@fn f*/\n#endif".to_vec(),
        None,
        None,
    )
    .unwrap();
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let association = index.associations().next().unwrap();
    assert_eq!(
        association.get().resolution,
        Resolution::Unresolved(UnresolvedReason::Ambiguous)
    );
    let q = index.qualifications().next().unwrap();
    assert_eq!(q.get().subject, QualificationSubject::Reference);
    assert_eq!(q.get().reason, UnresolvedReason::Conditional);
    assert_eq!(
        &index.source()[q.get().node.node().byte_range()],
        b"/**@fn f*/"
    );
    assert!(index.qualified_owner(q).unwrap().is_none());
    let document = index.associated_document(association).unwrap();
    assert_eq!(index.qualified_document(q).unwrap(), Some(document));
    assert_eq!(
        index
            .document_qualifications(document)
            .unwrap()
            .collect::<Vec<_>>(),
        [q]
    );
    for position in 0..2 {
        let owner = index
            .facts()
            .associated_owner(association, position)
            .unwrap();
        assert_eq!(
            index
                .owner_associations(owner)
                .unwrap()
                .qualifications()
                .count(),
            0
        );
    }
}

#[cfg(feature = "cpp")]
#[test]
fn two_references_to_one_conditional_candidate_share_its_one_qualification() {
    fn send_sync<T: Send + Sync>() {}
    let source = "/**@fn f*/\n#if FLAG\nvoid f();\n#endif\n/**@fn f*/";
    let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let documents: Vec<_> = index.documents().collect();
    let qualifications: Vec<_> = index.qualifications().collect();
    assert_eq!(documents.len(), 2);
    // expected: the conditional `f` is one subject, so the two references
    // reach one candidate record; neither reference is conditional.
    assert_eq!(qualifications.len(), 1);
    let qualification = qualifications[0];
    assert_eq!(qualification.get().subject, QualificationSubject::Candidate);
    assert_eq!(qualification.get().reason, UnresolvedReason::Conditional);
    assert_eq!(index.qualified_document(qualification).unwrap(), None);
    let owner = index.qualified_owner(qualification).unwrap().unwrap();
    for document in &documents {
        assert_eq!(index.document_qualifications(*document).unwrap().len(), 0);
    }
    assert_eq!(index.associations().len(), 2);
    for association in index.associations() {
        assert_eq!(association.get().owner_count(), 1);
        let reached = index.associated_owner(association, 0).unwrap();
        assert_eq!(reached, owner);
        assert_eq!(
            index
                .owner_associations(reached)
                .unwrap()
                .qualifications()
                .collect::<Vec<_>>(),
            [qualification]
        );
    }
    send_sync::<Qualification<'static>>();
    send_sync::<DocumentationIndex<'static>>();
}

#[cfg(feature = "cpp")]
#[test]
fn overlapping_single_candidate_keeps_both_reasons_and_complex_assessment() {
    let source = "#if FLAG\nvoid f(int x = );\n#endif\n/**@fn f*/";
    let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let association = index.associations().next().unwrap();
    assert_eq!(
        association.get().resolution,
        Resolution::Unresolved(UnresolvedReason::GrammarBoundary)
    );
    let owner = index.facts().associated_owner(association, 0).unwrap();
    let query = index.owner_associations(owner).unwrap();
    assert_eq!(query.associations().len(), 1);
    assert!(query.assessments().next().is_some());
    assert_eq!(
        query
            .qualifications()
            .map(|q| q.get().reason)
            .collect::<Vec<_>>(),
        [
            UnresolvedReason::Conditional,
            UnresolvedReason::GrammarBoundary
        ]
    );
    let mut moved = Vec::new();
    moved.push(index);
    let index = moved.pop().unwrap();
    assert_eq!(index.qualifications().len(), 2);
}

// A block in the header of a function definition, a union or a lambda is a
// child of that node, not of its body, and its `\fn` resolves in the scope
// around it. Resolving in the node's own scope, as `inherit_context` does for
// declarations, would leave each of these unresolved.
#[cfg(feature = "cpp")]
#[test]
fn fn_reference_in_a_declaration_header_resolves_in_the_enclosing_scope() {
    for source in [
        "void f(int x);\nvoid g() /**@fn void f(int)*/ {}\n",
        "void f(int x);\nunion /**@fn void f(int)*/ U { int a; };\n",
        "void f(int x);\nauto l = [] /**@fn void f(int)*/ () {};\n",
    ] {
        let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
        assert!(!parser.root_node().has_error(), "{source}");
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let resolutions: Vec<_> = index
            .associations()
            .map(|association| {
                let association = association.get();
                (association.resolution, association.owner_count())
            })
            .collect();
        // expected: one association, resolved to the one `void f(int x);`.
        assert_eq!(resolutions, [(Resolution::Resolved, 1)], "{source}");
    }
}

#[cfg(feature = "cpp")]
#[test]
fn qualification_order_is_range_then_subject_then_position_then_reason() {
    let source = "#if A\n/**@fn f*/\nvoid f(int x = );\n/**@fn f*/\n#endif\n";
    let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let rows: Vec<_> = index
        .qualifications()
        .map(|q| {
            let record = q.get();
            (
                q.ordinal,
                record.subject,
                record.reason,
                record.node.node().byte_range(),
            )
        })
        .collect();
    // expected: the two references are created first (0, 1), as their
    // documents are composed, and the recovered conditional `f` at 17..34
    // after the drafts (2, 3). Ordered by node range, the first reference at
    // 6..16 precedes the candidate, whose `Conditional` precedes its
    // `GrammarBoundary`, and the second reference at 35..45 comes last.
    assert_eq!(
        rows,
        [
            (
                0,
                QualificationSubject::Reference,
                UnresolvedReason::Conditional,
                6..16
            ),
            (
                2,
                QualificationSubject::Candidate,
                UnresolvedReason::Conditional,
                17..34
            ),
            (
                3,
                QualificationSubject::Candidate,
                UnresolvedReason::GrammarBoundary,
                17..34
            ),
            (
                1,
                QualificationSubject::Reference,
                UnresolvedReason::Conditional,
                35..45
            ),
        ]
    );
    let documents: Vec<_> = index.documents().collect();
    for (document, ordinal) in documents.iter().zip([0, 1]) {
        let listed: Vec<_> = index
            .document_qualifications(*document)
            .unwrap()
            .map(|q| q.ordinal)
            .collect();
        assert_eq!(listed, [ordinal]);
    }
}

// A candidate's node is a declaration and a reference's a comment, so no
// collected source gives the two equal ranges. The records are built by hand
// on an index whose qualifications are empty, all on one node, and ordered by
// the collector's own pass.
#[cfg(feature = "cpp")]
#[test]
fn qualifications_on_one_range_put_candidates_first() {
    let source = "void f(int a);\nvoid f(long a);\n/** @fn f */\n";
    let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
    let mut index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.qualifications().len(), 0);
    assert_eq!(index.facts().owners().len(), 3);
    let node = index.canonical.nodes[0].evidence;
    let (candidate, reference) = (
        crate::documentation::qualifications::Qualified::Candidate,
        crate::documentation::qualifications::Qualified::Reference,
    );
    let (conditional, boundary) = (
        UnresolvedReason::Conditional,
        UnresolvedReason::GrammarBoundary,
    );
    for (of, reason, rank) in [
        (reference(DocumentId(0)), conditional, 0),
        (candidate(OwnerId(2)), boundary, 1),
        (candidate(OwnerId(1)), boundary, 1),
        (candidate(OwnerId(1)), conditional, 0),
    ] {
        index
            .qualifications
            .push(Qualification::new(of, reason, rank, node));
    }
    let ranks = vec![0; index.facts.documents.len()];
    let mut builder = super::Builder::new(index);
    builder
        .order_qualifications(
            &ranks,
            &crate::documentation::budget::CollectionBudget::default(),
        )
        .unwrap();
    let index = builder.index;
    let order: Vec<_> = index.qualifications().map(|q| q.ordinal).collect();
    // expected: on equal ranges the candidates come first, even the one
    // created last and the one whose owner is later; between them owner 1
    // precedes owner 2; within owner 1 `Conditional` (3) precedes
    // `GrammarBoundary` (2); the reference, created first, comes last.
    assert_eq!(order, [3, 2, 1, 0]);
    let owner_order = |owner: usize| -> Vec<usize> {
        let handle = index.facts().owners().nth(owner).unwrap();
        index
            .owner_associations(handle)
            .unwrap()
            .qualifications()
            .map(|q| q.ordinal)
            .collect()
    };
    assert_eq!(owner_order(1), [3, 2]);
    assert_eq!(owner_order(2), [1]);
    let document = index.documents().next().unwrap();
    let listed: Vec<_> = index
        .document_qualifications(document)
        .unwrap()
        .map(|q| q.ordinal)
        .collect();
    assert_eq!(listed, [0]);
}

// As above, hand-built records ordered by the collector's own pass. Two
// candidates share a start and differ in end; two references share a range,
// and the ranks given for their documents reverse the documents' creation
// order.
#[cfg(feature = "cpp")]
#[test]
fn qualifications_break_ties_by_end_then_document_rank() {
    let source = "void f(int a);\nvoid f(long a);\n/** @fn f */\n/** @fn f */\n";
    let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
    let mut index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    assert_eq!(index.qualifications().len(), 0);
    assert_eq!(index.facts().owners().len(), 3);
    assert_eq!(index.documents().len(), 2);
    let evidence = |range: std::ops::Range<usize>| {
        let node = parser
            .root_node()
            .preorder()
            .find(|node| node.byte_range() == range)
            .unwrap();
        index.canonical.nodes[index.canonical.lookup(node).unwrap().0].evidence
    };
    // The file at 0..57 and the first declaration at 0..14 start alike.
    let (file, first, second) = (evidence(0..57), evidence(0..14), evidence(15..30));
    let (candidate, reference) = (
        crate::documentation::qualifications::Qualified::Candidate,
        crate::documentation::qualifications::Qualified::Reference,
    );
    let conditional = UnresolvedReason::Conditional;
    for (of, node) in [
        (candidate(OwnerId(1)), file),
        (candidate(OwnerId(2)), first),
        (reference(DocumentId(0)), second),
        (reference(DocumentId(1)), second),
    ] {
        index
            .qualifications
            .push(Qualification::new(of, conditional, 0, node));
    }
    let ranks = vec![1, 0];
    let mut builder = super::Builder::new(index);
    builder
        .order_qualifications(
            &ranks,
            &crate::documentation::budget::CollectionBudget::default(),
        )
        .unwrap();
    let order: Vec<_> = builder.index.qualifications().map(|q| q.ordinal).collect();
    // expected: 0..14 (record 1) ends before 0..57 (record 0), although its
    // owner is later; on 15..30 the reference of document 1, ranked 0
    // (record 3), precedes that of document 0, ranked 1 (record 2), although
    // it was created later and its document id is larger.
    assert_eq!(order, [1, 0, 3, 2]);
}

/// A conditional or recovered `f` whose header the signature grammar cannot
/// key, referenced twice by one supported signature that matches nothing
/// exactly. Each resolution finds the candidate only as the complex set of
/// the name; the second reads the set the first stored, which must still
/// carry the candidate's headline and keep the reference pending.
#[cfg(feature = "cpp")]
#[test]
fn a_second_signature_reference_to_one_complex_candidate_keeps_its_headline() {
    let named = "Exact named matching awaits supported signature grammar";
    for (source, recovered, candidate, headline) in [
        (
            "#if A\nvoid f(int values[2]);\n#endif\n/**@fn void f(int x)*/\n/**@fn void f(int x)*/\n",
            false,
            6..28,
            UnresolvedReason::Conditional,
        ),
        (
            "void f(int x = );\n/**@fn void f(int x)*/\n/**@fn void f(int x)*/\n",
            true,
            0..17,
            UnresolvedReason::GrammarBoundary,
        ),
    ] {
        let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
        assert_eq!(parser.root_node().has_error(), recovered, "{source}");
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        // expected: one candidate, held inline, so no list is stored.
        assert_eq!(
            (
                index.facts.owner_lists.lists(),
                index.facts.owner_lists.elements()
            ),
            (0, 0),
            "{source}"
        );
        let associations: Vec<_> = index.associations().collect();
        assert_eq!(associations.len(), 2, "{source}");
        let owner = index.associated_owner(associations[0], 0).unwrap();
        let Owner::Node(node) = owner.get() else {
            panic!("{source}: a node owner")
        };
        assert_eq!(node.node().byte_range(), candidate, "{source}");
        for association in &associations {
            // expected: the same one candidate, and the candidate's headline
            // as the resolution, for the first and for the second reference.
            assert_eq!(association.get().owner_count(), 1, "{source}");
            assert_eq!(
                index.associated_owner(*association, 0).unwrap(),
                owner,
                "{source}"
            );
            assert_eq!(
                association.get().resolution,
                Resolution::Unresolved(headline),
                "{source}"
            );
            // expected: each reference stays pending, with its own assessment.
            let document = index.associated_document(*association).unwrap();
            let pending: Vec<_> = index
                .assessments()
                .filter(|assessment| {
                    index.assessed_document(*assessment).unwrap() == Some(document)
                })
                .map(|assessment| assessment.get().reason)
                .collect();
            assert_eq!(pending, [named], "{source}");
        }
        // expected: exactly one candidate qualification, the headline's, on
        // the candidate, whatever the number of references.
        let records: Vec<_> = index
            .qualifications()
            .map(|q| (q.get().subject, q.get().reason))
            .collect();
        assert_eq!(
            records,
            [(QualificationSubject::Candidate, headline)],
            "{source}"
        );
        let record = index.qualifications().next().unwrap();
        assert_eq!(index.qualified_owner(record).unwrap(), Some(owner));
    }
}

/// Two conditional overloads of `f` whose signatures the grammar supports;
/// only one is referenced, by its exact signature, three times. The other
/// overload is a candidate no resolution returns.
#[cfg(feature = "cpp")]
#[test]
fn an_unreferenced_overload_of_a_referenced_name_has_no_qualification() {
    let source = "#if A\nvoid f(int x);\nvoid f(long x);\n#endif\n\
                  /**@fn void f(int x)*/\n/**@fn void f(int x)*/\n/**@fn void f(int x)*/\n";
    let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    let declaration = |spelling: &[u8]| {
        parser
            .root_node()
            .preorder()
            .find(|node| {
                node.kind() == "declaration" && &index.source()[node.byte_range()] == spelling
            })
            .unwrap()
    };
    let (referenced, other) = (
        declaration(b"void f(int x);"),
        declaration(b"void f(long x);"),
    );
    let owner_of = |node| {
        let owners: Vec<_> = index.node_owners(node).unwrap().collect();
        let [owner] = owners[..] else {
            panic!("one owner, found {owners:?}")
        };
        owner
    };
    let (referenced_owner, other_owner) = (owner_of(referenced), owner_of(other));
    // expected: each of the three references resolves to `f(int x)` alone,
    // conditionally.
    assert_eq!(index.associations().len(), 3);
    for association in index.associations() {
        assert_eq!(
            association.get().resolution,
            Resolution::Unresolved(UnresolvedReason::Conditional)
        );
        assert_eq!(association.get().owner_count(), 1);
        assert_eq!(
            index.associated_owner(association, 0).unwrap(),
            referenced_owner
        );
    }
    // expected: one record, on the referenced overload; none on the other
    // overload, its owner, or its node.
    let records: Vec<_> = index.qualifications().collect();
    assert_eq!(records.len(), 1);
    assert_eq!(
        index.qualified_owner(records[0]).unwrap(),
        Some(referenced_owner)
    );
    assert_eq!(
        index
            .owner_associations(other_owner)
            .unwrap()
            .qualifications()
            .len(),
        0
    );
    assert_eq!(
        index
            .node_associations(other)
            .unwrap()
            .qualifications()
            .len(),
        0
    );
    assert_eq!(
        index
            .node_associations(referenced)
            .unwrap()
            .qualifications()
            .len(),
        1
    );
}

#[cfg(feature = "c")]
#[test]
fn plain_and_signature_references_reach_one_conditional_candidate_record() {
    let source =
        "#if A\nint f(int x);\n#endif\n/** @fn f */\n/** @fn f */\n/**@fn int f(int x)*/\n";
    let parser = AnyParser::parse(LANG::C, source.as_bytes().to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error());
    let index = parser
        .documentation(
            &DocumentationContext::default(),
            &DocumentationOptions::default(),
        )
        .unwrap();
    // expected: `f` at 6..19 is the one candidate of the plain name and the
    // one exact match of the signature; it is one subject with one
    // `Conditional` record, which all three references reach.
    let records: Vec<_> = index.qualifications().collect();
    assert_eq!(records.len(), 1);
    let record = records[0];
    assert_eq!(record.get().subject, QualificationSubject::Candidate);
    assert_eq!(record.get().reason, UnresolvedReason::Conditional);
    assert_eq!(record.get().node.node().byte_range(), 6..19);
    let owner = index.qualified_owner(record).unwrap().unwrap();
    assert_eq!(index.associations().len(), 3);
    for association in index.associations() {
        assert_eq!(
            association.get().resolution,
            Resolution::Unresolved(UnresolvedReason::Conditional)
        );
        assert_eq!(association.get().owner_count(), 1);
        let reached = index.associated_owner(association, 0).unwrap();
        assert_eq!(reached, owner);
        let view = index.owner_associations(reached).unwrap();
        assert_eq!(view.qualifications().collect::<Vec<_>>(), [record]);
        let document = index.associated_document(association).unwrap();
        assert_eq!(index.document_qualifications(document).unwrap().len(), 0);
    }
}

#[cfg(feature = "cpp")]
#[test]
fn an_unreferenced_conditional_declaration_has_no_qualification() {
    // expected: `g` sits in `#if A` (and is recovered in the second source)
    // and is a name candidate, but no reference names it, so neither it, nor
    // its node, nor the index has a qualification. The second `g` keeps an
    // owner whose node stays pending: that pending node has none either.
    for (source, recovered) in [
        (
            "#if A\nvoid g(void);\n#endif\nvoid f(void);\n/**@fn f*/\n",
            false,
        ),
        (
            "#if A\nvoid g(int x = );\n#endif\nvoid f(void);\n/**@fn f*/\n",
            true,
        ),
    ] {
        let parser = AnyParser::parse(LANG::Cpp, source.as_bytes().to_vec(), None, None).unwrap();
        assert_eq!(parser.root_node().has_error(), recovered, "{source}");
        let index = parser
            .documentation(
                &DocumentationContext::default(),
                &DocumentationOptions::default(),
            )
            .unwrap();
        let resolutions: Vec<_> = index
            .associations()
            .map(|association| association.get().resolution)
            .collect();
        assert_eq!(resolutions, [Resolution::Resolved], "{source}");
        assert_eq!(index.qualifications().len(), 0, "{source}");
        let g = parser
            .root_node()
            .preorder()
            .find(|node| {
                node.kind() == "declaration"
                    && &index.source()[node.start_byte()..][..6] == b"void g"
            })
            .unwrap();
        let query = index.node_associations(g).unwrap();
        assert_eq!(query.projection_pending(), recovered, "{source}");
        assert_eq!(query.qualifications().len(), 0, "{source}");
        for owner in index.facts().owners() {
            let view = index.owner_associations(owner).unwrap();
            assert_eq!(view.qualifications().len(), 0, "{source}");
        }
    }
}
