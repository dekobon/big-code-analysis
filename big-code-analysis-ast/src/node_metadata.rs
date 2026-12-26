use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use crate::LANG;

// Retaining each language makes its metadata available for the process lifetime.
static LANGUAGES: LazyLock<Vec<tree_sitter::Language>> = LazyLock::new(|| {
    LANG::into_enum_iter()
        .filter_map(|lang| lang.tree_sitter_language().ok())
        .collect()
});

static BUILTIN_NAMES: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let mut names = HashSet::new();
    for language in &*LANGUAGES {
        for id in (0..=u16::MAX).take(language.node_kind_count()) {
            names.extend(language.node_kind_for_id(id));
        }
        for id in (1..=u16::MAX).take(language.field_count()) {
            names.extend(language.field_name_for_id(id));
        }
    }
    names.insert("ERROR");
    names
});

static FOREIGN_NAMES: LazyLock<Mutex<HashSet<&'static str>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub(crate) fn static_name(name: &str) -> &'static str {
    if let Some(&name) = BUILTIN_NAMES.get(name) {
        return name;
    }

    let mut names = FOREIGN_NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&name) = names.get(name) {
        return name;
    }
    // The public API promises a static name even after the foreign tree drops.
    // Intern each distinct unknown name once; the mutex also serializes races.
    let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(name);
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_grammar_metadata_is_static() {
        assert_eq!(
            LANGUAGES.len(),
            LANG::into_enum_iter().filter(LANG::is_enabled).count()
        );
        for (lang, language) in LANG::into_enum_iter()
            .filter(LANG::is_enabled)
            .zip(LANGUAGES.iter())
        {
            for id in 0..language.node_kind_count() {
                let id = u16::try_from(id).unwrap();
                if let Some(name) = language.node_kind_for_id(id) {
                    assert!(
                        BUILTIN_NAMES.contains(name),
                        "{lang:?} missing kind {name:?}"
                    );
                }
            }
            for id in 1..=language.field_count() {
                let id = u16::try_from(id).unwrap();
                if let Some(name) = language.field_name_for_id(id) {
                    assert!(
                        BUILTIN_NAMES.contains(name),
                        "{lang:?} missing field {name:?}"
                    );
                }
            }
        }
        assert!(BUILTIN_NAMES.contains("ERROR"));
    }

    #[test]
    fn foreign_names_are_deduplicated_across_threads() {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    let name = String::from("bca foreign grammar metadata test name");
                    static_name(&name)
                })
            })
            .collect();
        let names: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert!(!BUILTIN_NAMES.contains(names[0]));
        assert!(names.iter().all(|name| std::ptr::eq(*name, names[0])));
    }

    #[cfg(feature = "rust")]
    #[test]
    fn node_and_cursor_names_outlive_their_tree() {
        use crate::Node;

        let (kind, field, cursor_field, error_kind) = {
            let mut parser = tree_sitter::Parser::new();
            parser
                .set_language(&LANG::Rust.tree_sitter_language().unwrap())
                .unwrap();
            let tree = parser.parse("fn f() {}", None).unwrap();
            let root = Node::from_tree_sitter(tree.root_node());
            let function = root.child(0).unwrap();
            let index = (0..function.child_count())
                .find(|&i| function.field_name_for_child(u32::try_from(i).unwrap()) == Some("name"))
                .unwrap();
            let mut cursor = function.cursor();
            assert!(cursor.goto_first_child());
            for _ in 0..index {
                assert!(cursor.goto_next_sibling());
            }
            let error_tree = parser.parse("fn (", None).unwrap();
            let error = Node::from_tree_sitter(error_tree.root_node())
                .children()
                .find(Node::is_error)
                .unwrap();
            (
                function.kind(),
                function.field_name_for_child(u32::try_from(index).unwrap()),
                cursor.field_name(),
                error.kind(),
            )
        };
        assert_eq!(kind, "function_item");
        assert_eq!(field, Some("name"));
        assert!(BUILTIN_NAMES.contains(kind));
        assert!(BUILTIN_NAMES.contains(field.unwrap()));
        assert_eq!(cursor_field, field);
        assert_eq!(error_kind, "ERROR");
    }
}
