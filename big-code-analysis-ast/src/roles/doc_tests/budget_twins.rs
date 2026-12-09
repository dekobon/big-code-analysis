//! The budgeted `DocTarget` twins the source documentation view asks
//! (`roles::<lang>::*_with_budget`) against the row they spell out: on
//! every node of each language's row fixture, with the real chain, the
//! twin answers what `doc_target::owns` answers. A twin that copies the
//! row's gates by hand drifts silently when an owner or a gate is added
//! to the row; this is where that shows.

use super::*;
use crate::documentation::budget::{NoBudget, infallible};

/// Walks `$source` with `$code`'s grammar and asserts, on every node,
/// that `|$node, $bytes, $chain| $twin` answers what `$roles`'s
/// `DocTarget` row owns. A macro so that `$twin` is generic over the
/// walk's lifetimes, as the row's `owns` is.
#[cfg(any(
    feature = "go",
    feature = "javascript",
    feature = "lua",
    feature = "mozjs",
    feature = "php",
    feature = "typescript",
))]
macro_rules! twin_is_the_row {
    ($code:ty, $roles:path, $source:expr, |$node:ident, $bytes:ident, $chain:ident| $twin:expr) => {{
        use $roles as roles;
        let source: &[u8] = $source;
        let (mut targets, mut nodes) = (0_usize, 0_usize);
        for_each_node_with_chain::<$code>(source, |$node, chain| {
            let ($bytes, $chain) = (source, Ancestors::known(chain));
            let owned = roles::doc_target::owns($node, $bytes, $chain);
            assert_eq!(
                infallible($twin),
                owned,
                "{} at {:?}",
                $node.kind(),
                $node.start_byte()..$node.end_byte()
            );
            nodes += 1;
            targets += usize::from(owned);
        });
        // The fixtures hold targets and gated-out owners both, so a twin
        // that answered one constant would fail above; this pins that the
        // walk reached them.
        assert!(targets > 0 && targets < nodes, "{targets} of {nodes}");
    }};
}

#[cfg(feature = "lua")]
#[test]
fn lua_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::LuaCode,
        crate::roles::lua,
        super::lua::SOURCE,
        |node, _code, _chain| roles::target_with_budget(node, &NoBudget)
    );
}

#[cfg(feature = "go")]
#[test]
fn go_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::GoCode,
        crate::roles::go,
        super::go::SOURCE,
        |node, _code, chain| roles::doc_target_with_budget(node, chain, &NoBudget)
    );
}

#[cfg(feature = "php")]
#[test]
fn php_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::PhpCode,
        crate::roles::php,
        super::php::SOURCE,
        |node, code, chain| roles::target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "javascript")]
#[test]
fn javascript_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::JavascriptCode,
        crate::roles::javascript,
        JS_SOURCE,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "mozjs")]
#[test]
fn mozjs_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::MozjsCode,
        crate::roles::mozjs,
        JS_SOURCE,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_budgeted_target_is_the_row() {
    twin_is_the_row!(
        crate::TypescriptCode,
        crate::roles::typescript,
        super::typescript::SOURCE,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}

#[cfg(feature = "typescript")]
#[test]
fn tsx_budgeted_target_is_the_row() {
    let (source, _) = super::tsx::tsx_fixture();
    twin_is_the_row!(
        crate::TsxCode,
        crate::roles::tsx,
        &source,
        |node, code, chain| roles::doc_target_with_budget(node, code, chain, &NoBudget)
    );
}
