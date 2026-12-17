//! `Npa` implementation for Groovy.
#![allow(clippy::wildcard_imports, clippy::enum_glob_use)]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use super::*;
use crate::macros::{groovy_class_body_kinds, groovy_var_declarator_kinds};

// Groovy uses the dekobon grammar, which models class/interface/trait/
// annotation-type/record bodies as a single `class_body` node and
// flattens modifiers as direct children of the declaration (the
// `_modifier` rule is hidden — no `Modifiers` wrapper). That rules out
// the Java macro, so an explicit impl is required.
//
// `def field` at class scope parses as a `FieldDeclaration` with `Def`
// in the modifier slot and no `Public`, so it's correctly excluded from
// `class_npa` unless explicitly annotated `public` — consistent with
// Groovy's access semantics (we conservatively follow Java).
impl Npa for GroovyCode {
    fn compute<'a>(
        node: &Node<'a>,
        code: &'a [u8],
        ancestors: Ancestors<'a, '_>,
        stats: &mut Stats,
    ) {
        use crate::roles::groovy::member;

        match node.kind_id().into() {
            groovy_class_body_kinds!() => {
                let is_interface_like = groovy_body_is_interface_like(node, ancestors);

                // Each member is asked under its own chain, the body's
                // plus the body.
                let under = ancestors.of_children(node);
                let members = under.get();
                for declaration in node.children().filter(|n| member::owns(n, code, members)) {
                    // All declarator ids (`groovy_var_declarator_kinds!`);
                    // the parser reports the `3` id since
                    // dekobon-tree-sitter-groovy 0.8.0.
                    let attributes = declaration
                        .children()
                        .filter(|n| matches!(n.kind_id().into(), groovy_var_declarator_kinds!()))
                        .count();
                    if is_interface_like {
                        stats.interface_na += attributes;
                        if groovy_interface_member_is_public(&declaration) {
                            stats.interface_npa += attributes;
                        }
                    } else {
                        stats.class_na += attributes;
                        if groovy_has_explicit_public(&declaration) {
                            stats.class_npa += attributes;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
