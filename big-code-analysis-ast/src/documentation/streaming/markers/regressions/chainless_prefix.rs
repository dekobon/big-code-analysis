use super::*;

#[cfg(any(feature = "rust", feature = "java"))]
fn prefix<T: Checker + crate::traits::LanguageInfo>(
    source: &[u8],
    kind: &str,
    span: Range<usize>,
    target: &(&str, Range<usize>),
) {
    let parser = restricted(T::lang(), source, &[2..source.len()]);
    for retain in [false, true] {
        for chainless in [false, true] {
            let result = runs_with::<T>(&parser, retain, chainless);
            assert_eq!(result.len(), 1);
            let run = &result[0];
            assert!(run.prefix_gap);
            assert!(!run.suffix_gap);
            assert!(run.code_before.is_none());
            assert_eq!(run.members.len(), 1);
            assert_eq!(run.members[0].selection, MarkerSelection::Selected);
            assert_eq!(run.members[0].node.node().kind(), kind);
            assert_eq!(run.members[0].source.pieces()[0].range(), span);
            let candidate = run.target.unwrap().node().as_tree_sitter();
            assert_eq!(candidate.kind(), target.0);
            assert_eq!(candidate.byte_range(), target.1);
        }
    }
}

#[cfg(feature = "rust")]
#[test]
fn rust_chainless_marker_prefix_uses_full_buffer() {
    prefix::<crate::RustCode>(
        b"XX//! audit\nfn f() {}",
        "line_comment",
        2..11,
        &("function_item", 12..21),
    );
}
#[cfg(feature = "java")]
#[test]
fn java_chainless_marker_prefix_uses_full_buffer() {
    prefix::<crate::JavaCode>(
        b"XX/// audit\nclass C {}",
        "line_comment",
        2..11,
        &("class_declaration", 12..22),
    );
}
