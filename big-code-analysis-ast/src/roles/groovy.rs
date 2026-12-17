//! Groovy's role rows. The Halstead keyword roles (#1693), the
//! paying-construct roles — `Comparison`, `ShortCircuit`, `EagerLogical`,
//! `Ternary`, `CaseArm`, `Guard`, `NullSafe` (#1694, #1695) — the space
//! tree (#1696) and the control flow — `Branch`, `Switch`, `Loop`,
//! `Catch`, `ElseIf`, `Exit` (#1697) — and
//! the documentation rows (#1699) are declared.

use std::cell::LazyCell;

use crate::getter::node_text;
use crate::lang_helpers::doc_comment::{java_doc, node_bytes, token_spelling};
use crate::role_table;
use crate::roles::control_flow::else_if_prev_sibling_gate;
use crate::{Ancestors, Groovy, GroovyCode, Node};

/// Whether an `object_creation_expression` carries a class body, which
/// makes it an anonymous class rather than a plain `new Foo()`: Java's
/// rule (#463), reachable in Groovy since dekobon-tree-sitter-groovy
/// 0.5.0 gave the expression its `body` field (tree-sitter-groovy#68).
/// Read by field, as `opens_record_header` reads `components`; Java's
/// grammar names no field there and its gate scans for the kind. A
/// trailing closure (`new Foo().bar { }`) is a `closure` under a
/// `method_invocation`, a different node, and never reaches this.
///
/// The gate admits what the grammar calls a body, and the grammar calls
/// every `{` after `new T(…)` one. Groovy itself reads a `{` that
/// starts the next line as a closure passed to the new object, so
/// `new T()` followed by `{ int n = 1 }` on the next line opens an
/// `<anonymous>` class here with no error node to say so, and
/// `{ x -> x }` opens one around an `ERROR`
/// (`groovy_closure_on_the_line_after_new_reads_as_an_anonymous_class`).
fn has_class_body(node: &Node<'_>) -> bool {
    node.child_by_field_name("body").is_some()
}

/// Whether an `instanceof_expression` holds no keyword token.
/// The negated form `o !instanceof T` emits no operator token at all —
/// the node holds its two operands and nothing between them — so the
/// owner pays for itself there and the positive form's keyword pays
/// otherwise. `a !in b` had the same shape until
/// dekobon-tree-sitter-groovy 0.6.0 gave it a `!in` token of its own.
fn has_no_keyword_token<'a>(node: &Node<'a>, _ancestors: Ancestors<'a, '_>) -> bool {
    comparison::project(node).is_none()
}

/// Whether a contextual keyword leaf (`trait`, `record`, `sealed`,
/// `permits`, `var`) sits directly under the construct it introduces.
///
/// Valid Groovy may use any of the five as a name. Since
/// dekobon-tree-sitter-groovy 0.5.0 (`record`) and 0.7.0 (`trait`,
/// `sealed`, `var`) the keywords come from the external scanner only
/// before a header or declaration, so a name is an `identifier`
/// everywhere, and `permits` is emitted only after a type header. Each
/// leaf still strands under an `ERROR` when the scanner takes a line
/// for a header or declaration and the grammar then rejects it
/// (`record a<b`, `trait a<b`, `sealed class {`, `class S permits {`,
/// `var @A <`, `def m(var @A <`), where billing the leaf would count an
/// uncompleted header or a broken statement (#1552, #1565, #1704);
/// `groovy_declaration_keywords_are_operators_1552` pins the header
/// look-alikes.
///
/// `var` introduces a field, a local, a multi-assignment declaration,
/// and every parameter-like declaration (a method's or constructor's
/// `formal_parameter`, a `closure_parameter`, a try-with-resources
/// `resource` and a `catch` parameter). Only a `record_component`
/// (`record R(var x)`) still reads `var` as its `type_identifier`,
/// which [`spells_var`] claims. A parameter or variable *named* `var`
/// is an `identifier` everywhere.
fn contextual_keyword_owns<'a>(node: &Node<'a>, ancestors: Ancestors<'a, '_>) -> bool {
    use Groovy::*;

    ancestors.parent(node).is_some_and(|parent| {
        matches!(
            (node.kind_id().into(), parent.kind_id().into()),
            (Trait, TraitDeclaration | TraitDeclaration2)
                | (Record, RecordDeclaration | RecordDeclaration2)
                | (Permits, PermitsClause)
                | (
                    Sealed,
                    ClassDeclaration
                        | ClassDeclaration2
                        | InterfaceDeclaration
                        | InterfaceDeclaration2
                        | TraitDeclaration
                        | TraitDeclaration2
                )
                | (
                    Var | Var2,
                    FieldDeclaration
                        | LocalVariableDeclaration
                        | MultiAssignmentDeclaration
                        | MultiAssignmentDeclaration2
                        | FormalParameter
                        | ClosureParameter
                        | Resource
                        | CatchFormalParameter
                )
        )
    })
}

/// The type a `record_component` or a constructor's `formal_parameter`
/// declares — the `type` field's tokens, comments and whitespace
/// removed — or `None` for an untyped one (a bare name in a
/// `record_component` is a `type_identifier` to the pinned grammar,
/// which requires the type there and recovers an untyped list as one
/// component — `groovy_untyped_record_components_recover_as_one`) and
/// for a child that is no parameter. `def` and `var` declare no type:
/// since dekobon-tree-sitter-groovy 0.6.0 a `formal_parameter` holds
/// either as a keyword outside its `type` field, where a
/// `record_component` still reads it as its `type_identifier`, so that
/// spelling is `None` too and `record R(def a)` matches its `R(def a)`
/// as it did when both were the `type_identifier`.
fn groovy_parameter_type(param: &Node<'_>, code: &[u8]) -> Option<Vec<u8>> {
    param
        .child_by_field_name("type")
        .map(|ty| token_spelling::<GroovyCode>(&ty, code))
        .filter(|spelling| !matches!(spelling.as_slice(), b"def" | b"var"))
}

/// Whether `ctor`, a `constructor_declaration` in `record`'s body,
/// declares the record's canonical constructor: named after the record,
/// with as many formal parameters as the record's header has
/// `components` — their types, read once per header by
/// [`opens_record_header`] — each spelling the same type as its
/// component (Java's rule, JLS 8.10.4.1 and 8.8, which Groovy records
/// follow). Parameter names and annotations do not take part. The same
/// spelling, not the same type — the tokens, so a comment inside the
/// type is nothing —
/// so `java.util.List<T>` and `List<T>` are two spellings here, as in
/// `roles/java.rs`. The name test is for the grammar, not the language:
/// the grammar does not check a constructor's name, so `record R(int a)
/// { Q(int a) { } }` holds a `constructor_declaration` named `Q` in
/// `R`'s body, where arity and types alone would read it as `R`'s
/// canonical constructor.
///
/// One grammar limitation shapes what reaches this: the pinned grammar
/// parses a variable-arity component (`String... xs`) with the `...` in
/// an `ERROR` outside the `type` field while the constructor's
/// parameter has a `varargs_type`, so the two never agree and such a
/// record's header opens a space beside its canonical constructor. A
/// compact constructor (`R { … }`) is a `compact_constructor_declaration`
/// since dekobon-tree-sitter-groovy 0.7.0 (tree-sitter-groovy#72) and
/// closes the header in [`opens_record_header`].
fn is_record_canonical_constructor(
    ctor: &Node<'_>,
    record: &Node<'_>,
    components: &[Option<Vec<u8>>],
    code: &[u8],
) -> bool {
    let (Some(ctor_name), Some(record_name), Some(params)) = (
        ctor.child_by_field_name("name"),
        record.child_by_field_name("name"),
        ctor.child_by_field_name("parameters"),
    ) else {
        return false;
    };
    if node_bytes(&ctor_name, code) != node_bytes(&record_name, code) {
        return false;
    }
    let mut declared = params
        .children()
        .filter(|p| p.kind_id() == Groovy::FormalParameter as u16)
        .map(|p| groovy_parameter_type(&p, code));
    components
        .iter()
        .all(|component| declared.next().as_ref() == Some(component))
        && declared.next().is_none()
}

/// A record's header: the component list in the `components` field of
/// a `record_declaration`, a sibling of its `class_body` — the node the
/// `FuncOpener` row opens the implicit canonical constructor's space on
/// (#1842), and Java's twin (`roles/java.rs`, the rationale there).
/// `None` for any other node. Held once for the row's gate and for the
/// consumers that step between a record and its header (#1863); pinned
/// by `groovy_record_header_is_the_records_own_list`.
#[inline]
#[must_use]
pub fn record_header<'a>(record: &Node<'a>) -> Option<Node<'a>> {
    matches!(
        record.kind_id().into(),
        crate::macros::groovy_record_decl_kinds!()
    )
    .then(|| record.child_by_field_name("components"))
    .flatten()
}

/// Whether `list` is `record`'s [`record_header`]: the same node, not
/// one of its kind.
#[inline]
#[must_use]
pub fn is_record_header(list: &Node<'_>, record: &Node<'_>) -> bool {
    record_header(record).is_some_and(|header| header.id() == list.id())
}

/// Whether a `record_components` list is a record's header in a record
/// that declares no canonical constructor, so the header stands for
/// the implicitly declared one (#1842): the record's [`record_header`],
/// checked by field as Java's is so a grammar bump that reuses the kind
/// elsewhere under the record opens nothing there. A written canonical
/// constructor ([`is_record_canonical_constructor`]) owns the
/// components instead; a non-canonical one is a callable of its own
/// and leaves the header open. The gate reads the record's body, so it
/// is a `fn` rather than `under [RecordDeclaration]`, and the body's
/// constructor types as bytes, so the row marks it `text_gated_by`:
/// handed no bytes, every same-arity constructor reads as canonical.
fn opens_record_header<'a>(node: &Node<'a>, code: &[u8], ancestors: Ancestors<'a, '_>) -> bool {
    let Some(record) = ancestors.parent(node) else {
        return false;
    };
    if !is_record_header(node, &record) {
        return false;
    }
    let Some(body) = record.child_by_field_name("body") else {
        return true;
    };
    let components = LazyCell::new(|| {
        record_header_types_read::record();
        node.children()
            .filter(|p| p.kind_id() == Groovy::RecordComponent as u16)
            .map(|p| groovy_parameter_type(&p, code))
            .collect::<Vec<_>>()
    });
    !body.children().any(|member| match member.kind_id().into() {
        Groovy::CompactConstructorDeclaration => true,
        crate::macros::groovy_ctor_decl_kinds!() => {
            is_record_canonical_constructor(&member, &record, &components, code)
        }
        _ => false,
    })
}

// Times `opens_record_header` spelled a header's component types: once
// per evaluation that meets a constructor, as Java's twin counts
// (`roles/java.rs`, #1863).
crate::observation::counter!(record_header_types_read);

/// Java's eight primitive type keywords and `void`, which Groovy
/// reserves as Java does.
const PRIMITIVE_TYPES: &[&str] = &[
    "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
];

/// Whether `node` spells a primitive type, which bills as a text-keyed
/// operator as Java's primitive keywords do (#1568).
///
/// The pinned grammar has no primitive node: a declared type is a
/// `type_identifier` (`int x = 1`, `void m()`), and a class literal's
/// receiver (`int.class`) or an uninitialised local (`int t`, which
/// parses as two expression statements) is a plain `identifier`. Groovy
/// reserves these keywords, so a name can spell one only as a member
/// selector after a `.`-family operator (`x.int`, `x?.int`, `x::int`) or
/// as a map or named-argument label (`[int: 1]`, `f(int: 1)`); those
/// stay operands.
fn spells_primitive_type<'a>(node: &Node<'a>, code: &[u8], ancestors: Ancestors<'a, '_>) -> bool {
    use Groovy::*;

    if !node_text(code, node).is_some_and(|text| PRIMITIVE_TYPES.contains(&text)) {
        return false;
    }
    ancestors.parent(node).is_none_or(|parent| {
        let is_first_child = parent.child(0).is_some_and(|first| first.id() == node.id());
        match parent.kind_id().into() {
            FieldAccess
            | FieldAccess2
            | FieldAccess3
            | SafeNavigationExpression
            | SafeNavigationExpression2
            | SafeNavigationExpression3
            | SafeChainDotExpression
            | SafeChainDotExpression2
            | SafeChainDotExpression3
            | SpreadDotExpression
            | SpreadDotExpression2
            | SpreadDotExpression3
            | DirectFieldAccessExpression
            | DirectFieldAccessExpression2
            | DirectFieldAccessExpression3
            | SafeDirectFieldAccessExpression
            | SafeDirectFieldAccessExpression2
            | SafeDirectFieldAccessExpression3
            | SafeChainDirectFieldAccessExpression
            | SafeChainDirectFieldAccessExpression2
            | SafeChainDirectFieldAccessExpression3
            | SpreadDirectFieldAccessExpression
            | SpreadDirectFieldAccessExpression2
            | SpreadDirectFieldAccessExpression3
            | MethodPointerExpression
            | MethodPointerExpression2
            | MethodPointerExpression3
            | MethodReferenceExpression => is_first_child,
            MapEntry | NamedArgument | NamedArgument2 | NamedArgument3 => !is_first_child,
            _ => true,
        }
    })
}

/// Whether a `type_identifier` spells `var` as the declaration
/// placeholder (#1706).
///
/// Since dekobon-tree-sitter-groovy 0.7.0 and 0.8.0, `var` is emitted
/// as its keyword leaf under every field, local, multi-assignment and
/// parameter-like declaration (see [`contextual_keyword_owns`]). Only a
/// `record_component` (`record R(var x)`) still reads `var` as its
/// `type_identifier`, directly under `RecordComponent` — the one parent
/// admitted here. Groovy cannot declare a type named `var` (`class var
/// {}` is a compile error), but the word is a legal *segment* of a
/// qualified type (`a.var.B`, with `package a.var`) and a legal import
/// alias (`import java.lang.String as var`), and both spell a
/// `type_identifier` that names a real type wherever a type is written
/// out — a `qualified_type`, a cast, an `instanceof`, a type argument,
/// an array or generic type — so a `var` under any of those stays the
/// operand it was.
fn spells_var<'a>(node: &Node<'a>, code: &[u8], ancestors: Ancestors<'a, '_>) -> bool {
    node_bytes(node, code) == b"var"
        && ancestors
            .parent(node)
            .is_some_and(|parent| parent.kind_id() == Groovy::RecordComponent as u16)
}

// `else if` is an `if_statement` whose previous sibling is the bare `else`
// token — no clause wrapper — so a nested `if` under `else { … }` follows
// `{` instead (#1697).
else_if_prev_sibling_gate!(Groovy, Else);

/// The container a `switch` nests its arms in, the `Switch` owner's
/// child: where cognitive opens its level (see Java's twin, #1697).
/// A consumer's structural projection of an owner's child, not a row:
/// the `Switch` row records the kind under `excludes`, and
/// `is_else_if_is_the_row_and_the_switch_body_is_the_owners_child`
/// pins the parent/child relation (#1701). Java's twin is instead
/// claimed by its `DocBodyResidual` row, because javadoc reads a doc
/// comment inside a `switch_block` in a field initializer; whether
/// Groovydoc does the same was not measured in #1699, so this
/// language's `DocBodyResidual` row does not list the kind and the
/// exclusion here is a coverage-accounting fact, not a Groovydoc
/// one. Deciding it is the row-membership question #1797 holds.
#[inline]
#[must_use]
pub fn is_switch_body_kind(kind: u16) -> bool {
    kind == Groovy::SwitchBlock as u16
}

// Whether a `groovydoc_comment` opens with the marker Groovy's own
// `GroovydocManager` reads: the grammar marks `/** … */` as its own
// kind but also gives the empty `/**/` that kind, which documents
// nothing; a `/***` one is read, exactly as javac reads Javadoc.
crate::roles::byte_gate!(opens_with_groovydoc_marker, java_doc);

role_table! {
    lang: Groovy;
    // `command_chain` is the dekobon grammar's distinct node for Groovy's
    // command-style juxtaposed calls (`foo bar baz`), which the prior
    // amaanq grammar mis-modelled as `juxt_function_call`; it is a
    // genuine method-call form. `ObjectCreationExpression` (`new Foo()`)
    // is deliberately absent: the row follows the Java-family convention
    // (Java's `MethodInvocation`, C#'s `InvocationExpression`) of
    // counting method / function call sites only — constructor
    // invocations are an ABC concern, where Groovy's `branches` counts
    // `New` on its own (`groovy_count_token_branch`).
    Call {
        owns [
            MethodInvocation, MethodInvocation2,
            CommandChain, CommandChain2, CommandChain3, CommandChain4,
        ]
    }
    // One `string_literal` kind for every quoting. A GString `wraps` an
    // interpolation in either form — the long `${expr}` and the short
    // `$name` / `$obj.field` — whose inner expression is billed on its
    // own; a plain literal has neither child and is one operand. The
    // `string_fragment*` aliases are the body text the dump keeps
    // verbatim, not literals of their own.
    StringLit {
        owns [StringLiteral]
        wraps [GstringBraceInterpolation, GstringDollarInterpolation]
    }
    // The worked example of a node / token pairing (#1695). A
    // `binary_expression` owns a comparison through its `operator`
    // field, where `<` / `>` are gated to that parent (the grammar
    // also spells them as generic brackets). The dekobon grammar gives
    // Groovy's own comparisons nodes of their own, each wrapping its
    // token: `spaceship_expression` / `<=>`, `identity_expression` /
    // `===` and `!==`, `regex_find_expression` / `=~`,
    // `regex_match_expression` / `==~`, `membership_expression` /
    // `in` or `!in` (gated: the same `in` opens a `for (x in xs)`
    // header, and both are gated alike) and `instanceof_expression` /
    // `instanceof` (gated: a keyword error recovery strands under
    // `ERROR` is under no test). The negated `!instanceof` emits no
    // token at all, so that owner pays for itself exactly when it holds
    // no keyword, and once per test either way; `!in` is a token since
    // dekobon-tree-sitter-groovy 0.6.0 and pays as `in` does.
    Comparison {
        owns [
            BinaryExpression(holds_payer),
            SpaceshipExpression, IdentityExpression, RegexFindExpression, RegexMatchExpression,
            MembershipExpression,
            InstanceofExpression(pays_itself_when has_no_keyword_token),
        ]
        pays [
            EQEQ, BANGEQ, LTEQ, GTEQ,
            LT under BinaryExpression, GT under BinaryExpression,
            LTEQGT, EQEQEQ, BANGEQEQ, EQTILDE, EQEQTILDE,
            In under MembershipExpression, BANGin under MembershipExpression,
            Instanceof under InstanceofExpression,
        ]
        project "operator"
    }
    // `&&` / `||`, which the grammar emits only under a
    // `binary_expression`. The elvis `?:` is `NullSafe`'s.
    ShortCircuit {
        owns [BinaryExpression(holds_payer)]
        pays [AMPAMP, PIPEPIPE]
        project "operator"
    }
    // `&` / `|` / `^` on boolean operands evaluate both sides, but the
    // grammar emits them as the same `binary_expression` as the integral
    // forms, so the syntax alone cannot tell them apart; no consumer
    // treats them as a decision, and the three tokens bill as the
    // operators they are. A recognition boundary, recorded as the
    // kinds considered rather than as an absence.
    EagerLogical {
        owns []
        excludes [
            AMP "a boolean `&` is the integral `&`'s kind, which the grammar does not tell apart",
            PIPE "a boolean `|` is the integral `|`'s kind, which the grammar does not tell apart",
            CARET "a boolean `^` is the integral `^`'s kind, which the grammar does not tell apart",
        ]
    }
    // The `ternary_expression` owns it and its `?` pays, gated to that
    // owner: the grammar also spells `?` as a `wildcard` bound, which is
    // type syntax (#1274). The elvis `?:` is its own token under its own
    // `elvis_expression`, and is `NullSafe`'s.
    Ternary {
        owns [TernaryExpression]
        pays [QMARK under TernaryExpression]
        project "operator"
    }
    // Six structural forms, each one decision per token (#452): the
    // elvis `a ?: b` (`elvis_expression` / `?:`), the safe navigation
    // `a?.b` (`safe_navigation_expression` / `?.`), the safe direct
    // field access `a?.@b` (`safe_direct_field_access_expression` /
    // `?.@`), the safe chain `a??.b` (`safe_chain_dot_expression` /
    // `??.`), the safe chain direct field access `a??.@b`
    // (`safe_chain_direct_field_access_expression` / `??.@`) and the
    // safe subscript `a?[0]` (`safe_subscript_expression` / `?[`).
    // Which of the six each consumer scores is the consumer's to say
    // (`src/metrics/{abc,cyclomatic}/groovy.rs`).
    NullSafe {
        owns [
            ElvisExpression(holds_payer),
            SafeNavigationExpression(holds_payer),
            SafeNavigationExpression2(holds_payer),
            SafeNavigationExpression3(holds_payer),
            SafeDirectFieldAccessExpression(holds_payer),
            SafeDirectFieldAccessExpression2(holds_payer),
            SafeDirectFieldAccessExpression3(holds_payer),
            SafeChainDotExpression(holds_payer),
            SafeChainDotExpression2(holds_payer),
            SafeChainDotExpression3(holds_payer),
            SafeChainDirectFieldAccessExpression(holds_payer),
            SafeChainDirectFieldAccessExpression2(holds_payer),
            SafeChainDirectFieldAccessExpression3(holds_payer),
            SafeSubscriptExpression(holds_payer),
        ]
        pays [QMARKCOLON, QMARKDOT, QMARKDOTAT, QMARKQMARKDOT, QMARKQMARKDOTAT, QMARKLBRACK]
        project "operator"
    }
    // A `switch_case` (`case X:`) or `switch_arrow_case` (`case X ->`)
    // owns a decision and its `case` keyword pays; the
    // `switch_default` and its `default` keyword are the fallback and
    // pay nothing (lesson 11, #469).
    CaseArm {
        owns [SwitchCase(holds_payer), SwitchArrowCase(holds_payer)]
        pays [Case]
        excludes [
            SwitchDefault "the fallback arm, no decision (lesson 11, #469)",
            Default "the fallback label's keyword",
        ]
    }
    Guard { absent "Groovy has no guard clause on a case or a function head" }
    // The `if_statement` owns the branch; its `if` keyword pays, once per
    // `if` and inside an `else if` chain too (#284, #1697).
    Branch { owns [IfStatement] pays [If] }
    // The `switch_expression` is the grammar's one node for the statement
    // and expression forms; its `switch` keyword pays once per switch,
    // which keeps the modified count aligned with the `case` arms (#300).
    // The `switch_block` — the arms' container, where cognitive opens its
    // level so a ternary or closure in the *subject* does not inherit
    // one — is the owner's child, not a construct of its own: no row
    // claims it, and it is excluded here rather than left as coverage
    // debt. The consumer's projection onto it is the named
    // `is_switch_body_kind` beside this table (#1701).
    Switch {
        owns [SwitchExpression]
        pays [Switch]
        excludes [SwitchBlock "the owner's child; cognitive's projection is the named `is_switch_body_kind` beside the table"]
    }
    // Every loop statement, its keyword paying: `for` once in the classic
    // and the `for (x in xs)` form, `while` once in a `while` and once in
    // a `do … while` (#284).
    Loop {
        owns [ForStatement, ForInStatement, WhileStatement, DoWhileStatement]
        pays [For, While]
    }
    Catch { owns [CatchClause] pays [Catch] }
    // Groovy spells `else if` as Java does: an `if_statement` whose
    // previous sibling is the bare `else` token. Recognition only; the
    // `Else` token pays cognitive's +1 and the `if` keyword `Branch`'s.
    ElseIf { owns [IfStatement(gated_by follows_else_keyword)] pays [] }
    // `return`, `throw`, the Java 14+ switch-expression `yield`, and
    // Groovy 6's generator `yield return`. Implicit-return-from-closure
    // is not an exit (consistent with Java).
    Exit { owns [ReturnStatement, ThrowStatement, YieldStatement, YieldReturnStatement] }
    // Every modifier (#1565). The grammar has no `modifiers` wrapper —
    // each modifier leaf sits directly under its declaration — so each
    // bills once. `sealed` and `permits` are contextual and bill only
    // under the construct they introduce; `non-sealed` cannot be spelled
    // as a name (`non-sealed` as a subtraction parses as `non`, `-` and
    // an identifier `sealed`). `default` is not here: it is one kind for
    // a `switch` label and an interface method's modifier, and bills
    // with the control keywords. The `static` of `import static` sits
    // under the `import_declaration`, a directive that qualifies no
    // declaration; Java's row reads the same parent, and the reasoning
    // (#1600) is in the comment above it.
    Modifier {
        owns [
            Public, Private, Protected, Static(not_under [ImportDeclaration]), Abstract, Final,
            Native, Strictfp, Synchronized, Transient, Volatile, NonDASHsealed,
            Sealed(gated_by contextual_keyword_owns), Permits(gated_by contextual_keyword_owns),
        ]
    }
    // The type-declaration keywords (#1552): no `*Declaration` wrapper
    // is classified, so the keyword leaf is the only node that can bill
    // one. Unlike Java's, `class` needs no class-literal gate:
    // `String.class` parses as a `field_access` whose `class` is a plain
    // `identifier`. `trait` and `record` are contextual, as `sealed` is.
    // `def` declares a method, a field or a local, as Kotlin's `fun` /
    // `val` and Perl's `my` do; it is one kind in every position. `var`
    // is the same kind of leaf under a field, a local, a
    // multi-assignment or a parameter-like declaration, as Kotlin's
    // `var` is, and bills with it (#1704) — gated, as `trait` and
    // `record` are, so a leaf stranded under an `ERROR` bills nothing.
    // Only that leaf: a `var` used as a name elsewhere (`def var = 3`,
    // `var = 4`, `[var: 1]`, `m(var)`) is an `identifier`. A record
    // component's `record R(var x)` parses the word as a
    // `type_identifier`, which the `spells_var` gate claims as the
    // same keyword where it is the placeholder (#1706);
    // `Checker::keys_operator_by_text` then keys both spellings by
    // their bytes so Halstead counts one `var`, where the operand
    // reading had been Java's before #1560 gated its own.
    DeclKeyword {
        owns [
            Class, Interface, Enum, Def,
            Var(gated_by contextual_keyword_owns), Var2(gated_by contextual_keyword_owns),
            TypeIdentifier(text_gated_by spells_var),
            Trait(gated_by contextual_keyword_owns), Record(gated_by contextual_keyword_owns),
        ]
    }
    // The pinned grammar has no primitive node (#1568): a primitive is
    // an `identifier` or `type_identifier` spelling one of Java's eight
    // keywords or `void`, told from a name by the bytes and by position
    // — hence `text_gated_by`. `Checker::is_primitive` keys both kinds
    // by text for the same reason.
    Primitive {
        owns [
            Identifier(text_gated_by spells_primitive_type),
            TypeIdentifier(text_gated_by spells_primitive_type),
        ]
    }
    // A method, a constructor and a record's compact constructor are
    // the callables, and so is a
    // record's header — its `record_components`, the `components`
    // field of the `record_declaration` and a sibling of the
    // `class_body` — where the body writes no canonical constructor
    // and the header stands for the implicit one (#1842, Java's shape
    // in `roles/java.rs`; see `opens_record_header`). `static { … }`
    // opens a space without being one (#1184). A closure opens no
    // space: the walk never promoted one (`is_func_space` left it out),
    // though the byte-less `get_space_kind` labelled it `Function` if
    // asked — the "pair that fails quietly" of grammar-dispatch §7; the
    // row records the walk's answer, as Java's does for its lambda.
    // An annotation type's element is a bodiless `method_declaration`
    // here (the grammar has no element kind), so it opens a function
    // space that `nom` and the interface's `wmc` count, where Java's
    // `annotation_type_element_declaration` opens none; the difference
    // is the grammar's, kept and documented in the book's NOM section
    // (#1865).
    FuncOpener {
        owns [
            MethodDeclaration(callable opens Function),
            MethodDeclaration2(callable opens Function),
            MethodDeclaration3(callable opens Function),
            MethodDeclaration4(callable opens Function),
            MethodDeclaration5(callable opens Function),
            MethodDeclaration6(callable opens Function),
            MethodDeclaration7(callable opens Function),
            ConstructorDeclaration(callable opens Function),
            ConstructorDeclaration2(callable opens Function),
            CompactConstructorDeclaration(callable opens Function),
            RecordComponents(callable opens Function text_gated_by opens_record_header),
            StaticInitializer(opens Function),
        ]
    }
    Closure { owns [Closure, LambdaExpression, LambdaExpression2] }
    // A trait is an interface with default method bodies (#247), so
    // it opens `Interface` as an annotation type does (#280). Gated
    // mapping, as Java's: `new Runnable() { … }` opens a `Class` space
    // only when it carries a body (#463).
    Container {
        owns [
            SourceFile(opens Unit),
            ClassDeclaration(opens Class),
            ClassDeclaration2(opens Class),
            EnumDeclaration(opens Class),
            EnumDeclaration2(opens Class),
            RecordDeclaration(opens Class),
            RecordDeclaration2(opens Class),
            InterfaceDeclaration(opens Interface),
            InterfaceDeclaration2(opens Interface),
            TraitDeclaration(opens Interface),
            TraitDeclaration2(opens Interface),
            AnnotationTypeDeclaration(opens Interface),
            AnnotationTypeDeclaration2(opens Interface),
            ObjectCreationExpression(opens Class gated_by has_class_body no_chain),
        ]
    }
    // A field declaration — `def field` included, whose `Def` modifier
    // the consumer reads for visibility — in a class or enum body.
    Member { owns [FieldDeclaration] }
    // The grammar tells Groovydoc apart by kind: `groovydoc_comment` is
    // the `/** … */` form, a distinct node (`GroovydocComment`) from the `//`
    // and `/* */` comments, so it sits on `DocComment` alone — under a
    // byte gate, since the kind also takes the empty `/**/` — and
    // `Comment` holds the other two. `is_comment` is the two kind tables
    // as one, which is what keeps the empty `/**/` a comment (#697,
    // #1699).
    Comment { owns [LineComment, BlockComment] }
    DocComment { owns [GroovydocComment(text_gated_by opens_with_groovydoc_marker no_chain)] }
    Docstring { absent "Groovy documents with comments, not string literals" }
    // The nodes `AstBuilder` hands to `GroovydocManager::handle`: a
    // type, a method or constructor, a field or property, an enum
    // constant. The enum constant is the one target outside the
    // space-tree rows — the parity exception `roles/doc_tests/parity.rs`
    // records.
    DocTarget {
        owns [
            ClassDeclaration,
            ClassDeclaration2,
            TraitDeclaration,
            TraitDeclaration2,
            InterfaceDeclaration,
            InterfaceDeclaration2,
            EnumDeclaration,
            EnumDeclaration2,
            RecordDeclaration,
            RecordDeclaration2,
            AnnotationTypeDeclaration,
            AnnotationTypeDeclaration2,
            MethodDeclaration, MethodDeclaration2,
            MethodDeclaration3,
            MethodDeclaration4, MethodDeclaration5, MethodDeclaration6, MethodDeclaration7,
            ConstructorDeclaration2,
            CompactConstructorDeclaration,
            ConstructorDeclaration,
            FieldDeclaration,
            EnumConstant,
        ]
    }
    DocRunOpener { absent "Groovydoc attaches every doc comment to a declaration; none documents by its own content" }
    DocRunDirective { absent "Groovydoc reads no directive comment" }
    // Beyond the callables and the closure: a `static { … }` initializer
    // opens a function space without being a callee, and an instance
    // initializer is a bare `block` of a class body (in the tree since
    // dekobon-tree-sitter-groovy 0.5.0); Groovydoc reads a doc comment
    // in either no more than one in a method body, as javadoc does in
    // Java's two. `block` is every braced body, as in Java's row. Most
    // are inside a callable or a closure, which answer first; the ones
    // that are not, besides the initializer, are the bodies of a
    // script-level `if`, `for` or `while`, which hold statements and no
    // documented declaration either.
    DocBodyResidual { owns [StaticInitializer, Block] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::for_each_node_with_chain;
    use crate::{GroovyCode, SpaceKind};

    // One `opens_space` for the whole table, read from two rows, as
    // Java's test of the same name: the anonymous class opens a `Class`
    // only with a body; `new Object()` opens nothing; the closure is a
    // closure that opens nothing, and so is the trailing closure of
    // `new Object().with { }`, which is no class body.
    #[cfg(feature = "groovy")]
    #[test]
    fn opens_space_folds_func_opener_and_container_without_restating_kinds() {
        let source = b"class A {\n  static { }\n  def c = { x -> x }\n  Object o = new Object() { }\n  Object p = new Object()\n  Object q = new Object().with { }\n}\n";
        let mut spaces = Vec::new();
        for_each_node_with_chain::<GroovyCode>(source, |node, chain| {
            let ancestors = Ancestors::known(chain);
            let kind = opens_space(node, source, ancestors);
            let closure = closure::owns(node, source, ancestors);
            if kind != SpaceKind::Unknown || closure {
                spaces.push((node.kind(), kind, closure));
            }
        });
        assert_eq!(
            spaces,
            [
                ("source_file", SpaceKind::Unit, false),
                ("class_declaration", SpaceKind::Class, false),
                ("static_initializer", SpaceKind::Function, false),
                ("closure", SpaceKind::Unknown, true),
                ("object_creation_expression", SpaceKind::Class, false),
                ("closure", SpaceKind::Unknown, true),
            ]
        );
        assert!(!func_opener::OWNERS.contains(&(Groovy::Closure as u16)));
        assert!(container::OWNERS.contains(&(Groovy::ObjectCreationExpression as u16)));
    }

    // A node / token pairing with a negated spelling that has no token
    // (#1695): `o instanceof T` is owned by its node and paid by its
    // `instanceof`; `o !instanceof T` is owned and paid by the node,
    // since nothing else is there to pay. `a in b` and `a !in b` each
    // pay at their token, `!in` one since dekobon-tree-sitter-groovy
    // 0.6.0, where it was the node until then. One pays per test either
    // way, and the `in` of a `for` header pays nothing.
    #[cfg(feature = "groovy")]
    #[test]
    fn membership_pays_at_its_keyword_or_at_itself_when_negated() {
        let source = b"def f(a, b, o, xs) { def n = a in b; def nn = a !in b; def i = o instanceof String; def ni = o !instanceof String; for (x in xs) { } }\n";
        let mut paid = Vec::new();
        for_each_node_with_chain::<GroovyCode>(source, |node, chain| {
            let ancestors = Ancestors::known(chain);
            if comparison::pays_at_leaf(node, source, ancestors) {
                paid.push(node.utf8_text(source).expect("fixture is UTF-8").to_owned());
            }
        });
        assert_eq!(paid, ["in", "!in", "instanceof", "o !instanceof String"]);
    }
}
