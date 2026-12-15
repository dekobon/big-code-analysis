//! Semantic wrapper and declarator projections, finalized once on exit.

use super::*;
use crate::documentation::names::NamedOwner;

impl Builder<'_> {
    #[allow(clippy::too_many_lines)] // Doxygen name indexing, then one wrapper rule per profile.
    pub(super) fn finalize_projection(
        &mut self,
        id: NodeId,
        profile: Profile,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        budget.step()?;
        let node = self.index.canonical.node(id);
        if self.index.profile == Some(Profile::Doxygen)
            && node.has_error()
            && matches!(
                node.kind(),
                "function_definition" | "declaration" | "field_declaration"
            )
        {
            self.index_recovered_name(id, budget)?;
        }
        if node.has_error()
            || node.is_missing()
            || !self
                .index
                .source
                .covers_with_budget(node.byte_range(), budget)?
        {
            return Ok(());
        }
        if self.index.profile == Some(Profile::Doxygen) && node.kind() == "function_definition" {
            self.index_function_definition(id, budget)?;
        }
        if !is_wrapper(profile, node.kind()) {
            return self.declaration_owners(id, budget);
        }
        if !matches!(
            self.index.canonical.nodes[id.0].projection,
            Projection::Pending
        ) {
            return Ok(());
        }
        if self.index.profile == Some(Profile::BcaTypescriptSource)
            && node.kind() == "ambient_declaration"
            && !self.ts_ambient_continues(id, budget)?
        {
            return Ok(());
        }
        let mut owners = None;
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            let record = &self.index.canonical.nodes[child.0];
            if self.index.profile == Some(Profile::Doxygen) {
                let kind = record.evidence.node().kind();
                if node.kind() == "linkage_specification" && kind == "declaration_list" {
                    return Ok(());
                }
                if kind == "comment"
                    || (node.kind() == "template_declaration"
                        && matches!(
                            kind,
                            "template" | "template_parameter_list" | "requires_clause"
                        ))
                    || (node.kind() == "linkage_specification"
                        && matches!(kind, "extern" | "string_literal"))
                {
                    continue;
                }
            }
            if matches!(
                self.index.profile,
                Some(Profile::Jsdoc | Profile::BcaTypescriptSource)
            ) && node.kind() == "export_statement"
                && !matches!(record.field, Some("declaration" | "value"))
            {
                continue;
            }
            if self.index.profile == Some(Profile::BcaTypescriptSource)
                && matches!(record.evidence.node().kind(), "comment" | "html_comment")
            {
                continue;
            }
            if self.index.profile == Some(Profile::BcaTypescriptSource)
                && matches!(node.kind(), "expression_statement" | "await_expression")
                && !matches!(
                    record.evidence.node().kind(),
                    "internal_module" | "assignment_expression" | "await_expression"
                )
            {
                continue;
            }
            if self.index.profile == Some(Profile::Yard)
                && matches!(node.kind(), "if_modifier" | "unless_modifier")
                && record.field != Some("body")
            {
                continue;
            }
            if (self.index.profile == Some(Profile::Ldoc)
                || matches!(node.kind(), "then" | "ambient_declaration"))
                && !record.evidence.node().is_named()
            {
                continue;
            }
            match &record.projection {
                Projection::Ready(set) => owners = Some(*set),
                Projection::Pending => {
                    self.index.canonical.nodes[id.0].projection = Projection::Pending;
                    return Ok(());
                }
                Projection::Unsupported => {
                    if self.index.profile != Some(Profile::Doxygen) {
                        self.index.canonical.nodes[id.0].projection = Projection::Unsupported;
                    }
                    return Ok(());
                }
            }
            break;
        }
        if let Some(set) = owners
            && !self.index.facts.owner_lists.is_empty(set)
        {
            self.index.canonical.nodes[id.0].projection = Projection::Ready(set);
        }
        Ok(())
    }

    pub(super) fn ts_ambient_continues<B: WorkBudget>(
        &self,
        id: NodeId,
        budget: &B,
    ) -> Result<bool, B::Error> {
        let mut keyword_end = None;
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            let node = self.index.canonical.node(child);
            if node.kind() == "declare" {
                keyword_end = Some(node.end_byte());
            } else if !matches!(node.kind(), "comment" | "html_comment") && node.is_named() {
                return match keyword_end {
                    Some(end) => super::ts_line_continues(
                        self.index.source.bytes(),
                        end,
                        node.start_byte(),
                        budget,
                    ),
                    None => Ok(false),
                };
            }
        }
        Ok(false)
    }

    // The owners of a node that is no wrapper: one arm per profile that gives a
    // declaration owners of its own. A profile without such a rule changes nothing,
    // and so does a node whose projection is no longer pending.
    fn declaration_owners(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        // bca: suppress(cognitive, halstead, nexits) -- per-profile declaration owner dispatch.
        if !matches!(
            self.index.canonical.nodes[id.0].projection,
            Projection::Pending
        ) {
            return Ok(());
        }
        let node = self.index.canonical.node(id);
        if self.index.profile == Some(Profile::Doxygen)
            && matches!(node.kind(), "declaration" | "field_declaration")
        {
            return self.c_family_declaration_owners(id, budget);
        }
        if matches!(
            self.index.profile,
            Some(Profile::Javadoc | Profile::Groovydoc)
        ) && matches!(node.kind(), "field_declaration" | "constant_declaration")
        {
            return self.java_field_slots(id, budget);
        }
        if self.index.profile == Some(Profile::CsharpXml)
            && matches!(node.kind(), "field_declaration" | "event_field_declaration")
        {
            let Some(names) = csharp_declarator_names(&self.index.canonical, id, budget)? else {
                return Ok(());
            };
            return self.slots(id, SlotRole::Field, names, budget);
        }
        if self.index.profile == Some(Profile::GoDoc) {
            return self.go_member_owners(id, budget);
        }
        if self.index.profile == Some(Profile::Jsdoc)
            && matches!(
                node.kind(),
                "lexical_declaration" | "variable_declaration" | "using_declaration"
            )
        {
            return self.js_first_declarator_owner(id, budget);
        }
        if self.index.profile == Some(Profile::BcaTypescriptSource)
            && matches!(node.kind(), "lexical_declaration" | "variable_declaration")
        {
            return self.ts_binding_owner(id, budget);
        }
        if self.index.profile == Some(Profile::Kdoc) && node.kind() == "property_declaration" {
            return self.kotlin_property_slot(id, budget);
        }
        if self.index.profile == Some(Profile::Yard) && node.kind() == "call" {
            return self.ruby_call_owners(id, budget);
        }
        if self.index.profile == Some(Profile::BcaPhpSource)
            && matches!(node.kind(), "property_declaration" | "const_declaration")
        {
            return self.php_declaration_slot(id, budget);
        }
        if self.index.profile == Some(Profile::Ldoc)
            && matches!(
                node.kind(),
                "field" | "assignment_statement" | "variable_declaration" | "return_statement"
            )
        {
            return self.lua_declaration_owners(id, budget);
        }
        Ok(())
    }

    fn php_declaration_slot(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let Some((name, role)) = php_single_name(&self.index.canonical, id, budget)? else {
            return Ok(());
        };
        self.slots(id, role, vec![name], budget)
    }

    fn ts_binding_owner(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if let Some(child) = budget::in_phase(budget, budget::WorkPhase::Projection, || {
            ts_binding_declarator(&self.index.canonical, id, budget)
        })? {
            self.declarator_owner(id, child);
        }
        Ok(())
    }

    // The declarator owns as a node, and the declaration answers for it.
    fn declarator_owner(&mut self, declaration: NodeId, declarator: NodeId) {
        let owner = self.add_owner(
            declarator,
            Owner::Node(self.index.canonical.nodes[declarator.0].evidence),
        );
        self.index.canonical.nodes[declaration.0].projection =
            Projection::Ready(OwnerSet::One(owner));
    }

    fn kotlin_property_slot(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let Some(name) = kotlin_property_name(&self.index.canonical, id, budget)? else {
            return Ok(());
        };
        self.slots(id, SlotRole::Property, vec![name], budget)
    }

    fn js_first_declarator_owner(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if let Some(declarator) = budget::in_phase(budget, budget::WorkPhase::Projection, || {
            js_first_declarator_with_budget(&self.index.canonical, id, budget)
        })? {
            self.declarator_owner(id, declarator);
        }
        Ok(())
    }

    pub(super) fn ruby_call_owners<B: WorkBudget<Error = SourceError>>(
        &mut self,
        id: NodeId,
        budget: &B,
    ) -> Result<(), CollectionError> {
        let record = &self.index.canonical.nodes[id.0];
        let call = record.evidence.node().as_tree_sitter();
        let Some(method) = call.child_by_field_name("method") else {
            return Ok(());
        };
        let Some(arguments) = call.child_by_field_name("arguments") else {
            return Ok(());
        };
        let spelling = &self.index.source.bytes()[method.byte_range()];
        budget.bytes(spelling.len())?;
        let visibility = matches!(
            spelling,
            b"private"
                | b"protected"
                | b"public"
                | b"module_function"
                | b"private_class_method"
                | b"public_class_method"
        );
        let attribute = ruby_attribute_names(spelling);
        if !visibility && !attribute {
            return Ok(());
        }
        if visibility && call.child_by_field_name("receiver").is_some() {
            return Ok(());
        }
        let mut names = Vec::new();
        let mut boolean = false;
        let mut arguments_id = None;
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            if self.index.canonical.node(child) == arguments {
                arguments_id = Some(child);
                break;
            }
        }
        let Some(arguments_id) = arguments_id else {
            return Ok(());
        };
        for &child in self.index.canonical.children_of(arguments_id) {
            budget.step()?;
            let argument = self.index.canonical.node(child);
            if !argument.is_named() || argument.kind() == "comment" {
                continue;
            }
            if visibility {
                if matches!(argument.kind(), "method" | "singleton_method")
                    && let Projection::Ready(set) = self.index.canonical.nodes[child.0].projection
                {
                    self.index.canonical.nodes[id.0].projection = Projection::Ready(set);
                }
                return Ok(());
            }
            if spelling == b"attr"
                && names.len() == 1
                && !boolean
                && matches!(argument.kind(), "true" | "false")
            {
                boolean = true;
                continue;
            }
            if boolean
                || !matches!(
                    argument.kind(),
                    "simple_symbol" | "delimited_symbol" | "string"
                )
                || !Self::ruby_plain_attribute_name(argument, budget)?
            {
                return Ok(());
            }
            names.push(child);
        }
        if names.is_empty() {
            return Ok(());
        }
        self.slots(id, SlotRole::Property, names, budget)
    }

    pub(super) fn ruby_plain_attribute_name<B: WorkBudget<Error = SourceError>>(
        name: tree_sitter::Node<'_>,
        budget: &B,
    ) -> Result<bool, CollectionError> {
        if name.kind() == "simple_symbol" {
            return Ok(true);
        }
        let mut content = 0;
        let mut cursor = name.walk();
        for child in name.children(&mut cursor) {
            budget.step()?;
            if child.is_named() {
                if !matches!(child.kind(), "string_content" | "escape_sequence") {
                    return Ok(false);
                }
                content += 1;
            }
        }
        Ok(content > 0)
    }

    fn lua_declaration_owners(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        match self.index.canonical.node(id).kind() {
            "field" => {
                if let Some(name) = lua_field_name(&self.index.canonical, id, budget)? {
                    self.slots(id, SlotRole::Field, vec![name], budget)?;
                }
            }
            "assignment_statement" | "variable_declaration" => {
                if lua_single_name(&self.index.canonical, id, budget)?.is_some() {
                    self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
                }
            }
            "return_statement" => {
                self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
            }
            _ => {}
        }
        Ok(())
    }

    fn declarator_child(
        &self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<NodeId>, CollectionError> {
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            if self.index.canonical.nodes[child.0].field == Some("declarator") {
                return Ok(Some(child));
            }
        }
        Ok(None)
    }

    fn declared_name(
        &self,
        mut current: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<(NodeId, bool)>, CollectionError> {
        let mut function = false;
        loop {
            budget.step()?;
            let node = self.index.canonical.node(current);
            if matches!(node.kind(), "identifier" | "field_identifier") {
                return Ok(Some((current, function)));
            }
            function |= node.kind() == "function_declarator";
            let Some(child) = self.declarator_child(current, budget)? else {
                return Ok(None);
            };
            current = child;
        }
    }

    /// Projects C-family declarations and indexes their function-name candidates.
    fn c_family_declaration_owners(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let mut work = Vec::new();
        let mut named = true;
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            if self.index.canonical.nodes[child.0].field == Some("declarator") {
                let Some(declared) = self.declared_name(child, budget)? else {
                    named = false;
                    continue;
                };
                work.push(declared);
            }
        }
        // The declaration stays pending when a declarator has no name, or
        // when it declares a function beside other names.
        if !named || work.len() > 1 {
            let function = self.unowned_functions(id, work.iter().copied(), budget)?;
            if !named || function {
                return Ok(());
            }
        }
        if work.is_empty() {
            return Ok(());
        }
        let enclosing = self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
        let mut slots = Vec::new();
        for (name, function) in work {
            budget.step()?;
            let node = self.index.canonical.node(name);
            if function {
                slots.push(enclosing);
                let declaration = self.index.canonical.node(id);
                let mut end = declaration.end_byte();
                if self.index.source.bytes().get(end.saturating_sub(1)) == Some(&b';') {
                    end -= 1;
                }
                self.index_name(
                    id,
                    enclosing,
                    node.byte_range(),
                    declaration.start_byte()..end,
                    budget,
                )?;
            } else {
                let source = self
                    .index
                    .source
                    .pieces_with_budget(node.byte_range(), budget)?;
                let slot = self.push_owner(
                    id,
                    Owner::Slot(Slot {
                        enclosing,
                        role: SlotRole::Field,
                        ordinal: slots.len(),
                        source,
                    }),
                );
                slots.push(slot);
            }
        }
        let set = self
            .index
            .facts
            .owner_lists
            .set_with_budget(&slots, budget)?;
        self.index.canonical.nodes[id.0].projection = Projection::Ready(set);
        Ok(())
    }

    fn java_field_slots(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let Some(names) = declarator_names(&self.index.canonical, id, budget)? else {
            return Ok(());
        };
        self.slots(id, SlotRole::Field, names, budget)
    }

    fn go_member_owners(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        if !matches!(
            self.index.canonical.node(id).kind(),
            "field_declaration" | "method_elem" | "type_elem"
        ) {
            return Ok(());
        }
        let Some(names) = go_member_names(&self.index.canonical, id, budget)? else {
            return Ok(());
        };
        if go_ends_member_early(&self.index.canonical, id, budget)? {
            // The node is not the member Go reads: it stays a pending owner.
            Ok(())
        } else if names.is_empty() {
            // An interface element, or a field that embeds a type and has no name.
            self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
            Ok(())
        } else {
            self.slots(id, SlotRole::Field, names, budget)
        }
    }

    // The declaration owns as a node, and each name owns as a slot of `role` in it.
    fn slots<B: WorkBudget<Error = SourceError>>(
        &mut self,
        id: NodeId,
        role: SlotRole,
        names: Vec<NodeId>,
        budget: &B,
    ) -> Result<(), CollectionError> {
        let declaration =
            self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
        let mut fields = Vec::new();
        for name in names {
            budget.step()?;
            let spelling = self.index.canonical.node(name).byte_range();
            let source = self.index.source.pieces_with_budget(spelling, budget)?;
            let field = self.push_owner(
                id,
                Owner::Slot(Slot {
                    enclosing: declaration,
                    role,
                    ordinal: fields.len(),
                    source,
                }),
            );
            fields.push(field);
        }
        let set = self
            .index
            .facts
            .owner_lists
            .set_with_budget(&fields, budget)?;
        self.index.canonical.nodes[id.0].projection = Projection::Ready(set);
        Ok(())
    }

    fn index_function_definition(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let Projection::Ready(set) = &self.index.canonical.nodes[id.0].projection else {
            return Ok(());
        };
        let Some(&owner) = self.index.facts.owner_lists.owners(set).first() else {
            return Ok(());
        };
        let node = self.index.canonical.node(id);
        let Some(declarator) = self.declarator_child(id, budget)? else {
            return Ok(());
        };
        let Some((name, _)) = self.declared_name(declarator, budget)? else {
            return Ok(());
        };
        let end = self.index.canonical.node(declarator).end_byte();
        if self
            .index
            .source
            .covers_with_budget(node.start_byte()..end, budget)?
        {
            let name = self.index.canonical.node(name).byte_range();
            self.index_name(id, owner, name, node.start_byte()..end, budget)?;
        }
        Ok(())
    }

    // Indexes the C function name of `id` for `owner`, with its signature
    // unless the header is complex: then the name is pending as well.
    fn index_name(
        &mut self,
        id: NodeId,
        owner: OwnerId,
        name: std::ops::Range<usize>,
        signature: std::ops::Range<usize>,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        // bca: suppress(nargs) -- the declaration, its owner and two byte ranges of one name entry.
        let complex = self.complex_header(id, budget)?;
        let record = &self.index.canonical.nodes[id.0];
        let bytes = self.index.source.bytes();
        self.names.insert_candidate(
            &bytes[name],
            (!complex).then(|| &bytes[signature]),
            record.name_scope,
            NamedOwner {
                owner,
                qualification: record.qualification,
            },
            budget,
        )?;
        if complex {
            self.pending_name(id);
        }
        Ok(())
    }

    fn pending_name(&mut self, id: NodeId) {
        self.pend(
            id,
            AssessmentAxis::Owner,
            "Complex signature awaits exact named matching",
            self.index.canonical.nodes[id.0].evidence,
        );
    }

    fn complex_header(
        &self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            let record = &self.index.canonical.nodes[child.0];
            if record.field != Some("body") && record.signature_complex {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Only Doxygen's name index reads `signature_complex`.
    pub(super) fn propagate_complex_signature(&mut self, id: NodeId) {
        let record = &self.index.canonical.nodes[id.0];
        let complex = record.signature_complex
            || matches!(
                record.evidence.node().kind(),
                "lambda_expression"
                    | "optional_parameter_declaration"
                    | "function_definition"
                    | "declaration"
            );
        if let Some(parent) = record.parent {
            self.index.canonical.nodes[parent.0].signature_complex |= complex;
        }
    }

    /// Records each function among the `declared` names of `id`, which gives
    /// them no owner, in the name index, so that a reference to one of
    /// them cannot be unique; whether there was one.
    fn unowned_functions(
        &mut self,
        id: NodeId,
        declared: impl IntoIterator<Item = (NodeId, bool)>,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let mut function = false;
        for (name, declares) in declared {
            budget.step()?;
            if !declares {
                continue;
            }
            function = true;
            let spelled = self.index.canonical.node(name);
            if !spelled.is_missing()
                && self
                    .index
                    .source
                    .covers_with_budget(spelled.byte_range(), budget)?
            {
                self.names.insert_unowned(
                    &self.index.source.bytes()[spelled.byte_range()],
                    self.index.canonical.nodes[id.0].name_scope,
                    budget,
                )?;
            }
        }
        Ok(function)
    }

    // The first declarator's function is a candidate of its own; a function
    // a later declarator names has no owner, but is not lost.
    fn index_recovered_name(
        &mut self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<(), CollectionError> {
        let mut declared = Vec::new();
        for &child in self.index.canonical.children_of(id) {
            budget.step()?;
            if self.index.canonical.nodes[child.0].field == Some("declarator") {
                declared.push(self.declared_name(child, budget)?);
            }
        }
        self.unowned_functions(id, declared.iter().skip(1).flatten().copied(), budget)?;
        let Some(&Some((name, true))) = declared.first() else {
            return Ok(());
        };
        let name_node = self.index.canonical.node(name);
        if name_node.is_missing()
            || !self
                .index
                .source
                .covers_with_budget(name_node.byte_range(), budget)?
        {
            return Ok(());
        }
        let owner = self.add_owner(id, Owner::Node(self.index.canonical.nodes[id.0].evidence));
        self.index.canonical.nodes[id.0].projection = Projection::Pending;
        let record = &self.index.canonical.nodes[id.0];
        let mut qualification = record.qualification;
        qualification.insert(UnresolvedReason::GrammarBoundary);
        self.names.insert_candidate(
            &self.index.source.bytes()[name_node.byte_range()],
            None,
            record.name_scope,
            NamedOwner {
                owner,
                qualification,
            },
            budget,
        )?;
        self.pending_name(id);
        Ok(())
    }
}

// C# nests its declarators under one variable_declaration, including event fields.
// Comments and modifiers are not names; every child read costs one budget step.
pub(super) fn csharp_declarator_names<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    declaration: NodeId,
    budget: &B,
) -> Result<Option<Vec<NodeId>>, B::Error> {
    let mut variables = None;
    for &child in canonical.children_of(declaration) {
        budget.step()?;
        if canonical.node(child).kind() == "variable_declaration" {
            variables = Some(child);
            break;
        }
    }
    let Some(variables) = variables else {
        return Ok(None);
    };
    declarator_names(canonical, variables, budget)
}

// Only one element is projected. Comments are not structural children. A
// property names a property slot, a constant a binding slot.
pub(super) fn php_single_name<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    declaration: NodeId,
    budget: &B,
) -> Result<Option<(NodeId, SlotRole)>, B::Error> {
    let (element_kind, name_kind, role) =
        if canonical.node(declaration).kind() == "property_declaration" {
            ("property_element", "variable_name", SlotRole::Property)
        } else {
            ("const_element", "name", SlotRole::Binding)
        };
    let mut element = None;
    for &child in canonical.children_of(declaration) {
        budget.step()?;
        let kind = canonical.node(child).kind();
        if kind == "comment" {
            continue;
        }
        if kind == element_kind && element.replace(child).is_some() {
            return Ok(None);
        }
    }
    let Some(element) = element else {
        return Ok(None);
    };
    let mut name = None;
    for &child in canonical.children_of(element) {
        budget.step()?;
        let kind = canonical.node(child).kind();
        if kind == "comment" {
            continue;
        }
        if kind == "=" {
            break;
        }
        if kind == name_kind && name.replace(child).is_some() {
            return Ok(None);
        }
    }
    Ok(name.map(|name| (name, role)))
}

pub(super) fn js_first_declarator_with_budget<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    id: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    for &child in canonical.children_of(id) {
        budget.step()?;
        let declarator = &canonical.nodes[child.0];
        if declarator.evidence.node().kind() != "variable_declarator" {
            continue;
        }
        for &name in canonical.children_of(child) {
            budget.step()?;
            let node = canonical.node(name);
            if matches!(node.kind(), "comment" | "html_comment") {
                continue;
            }
            return Ok((node.kind() == "identifier").then_some(child));
        }
        return Ok(None);
    }
    Ok(None)
}

fn ruby_attribute_names(spelling: &[u8]) -> bool {
    matches!(
        spelling,
        b"attr" | b"attr_reader" | b"attr_writer" | b"attr_accessor"
    )
}

pub(super) fn ts_binding_declarator<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    declaration: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    for &child in canonical.children_of(declaration) {
        budget.step()?;
        let record = &canonical.nodes[child.0];
        if record.evidence.node().kind() != "variable_declarator" {
            continue;
        }
        budget.step()?;
        return Ok(record
            .evidence
            .node()
            .as_tree_sitter()
            .child(0)
            .filter(|name| name.kind() == "identifier")
            .map(|_| child));
    }
    Ok(None)
}

// A destructuring property has no single declaration name. Comment nodes are trivia,
// including when the grammar places one before the identifier in its declaration.
pub(super) fn kotlin_property_name<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    property: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    // bca: suppress(nexits) -- two-stage child scan with budget propagation.
    let mut declaration = None;
    for &child in canonical.children_of(property) {
        budget.step()?;
        match canonical.node(child).kind() {
            "multi_variable_declaration" => return Ok(None),
            "variable_declaration" if declaration.replace(child).is_some() => return Ok(None),
            _ => {}
        }
    }
    let Some(declaration) = declaration else {
        return Ok(None);
    };
    for &child in canonical.children_of(declaration) {
        budget.step()?;
        match canonical.node(child).kind() {
            "line_comment" | "block_comment" => {}
            "identifier" => return Ok(Some(child)),
            _ => return Ok(None),
        }
    }
    Ok(None)
}

// The names of the `variable_declarator` children of a Java, Groovy or C#
// declaration list. Field names are not requested for these profiles
// (`fields_needed`), so a declarator is told by its kind and its name by
// position.
pub(super) fn declarator_names<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    declaration: NodeId,
    budget: &B,
) -> Result<Option<Vec<NodeId>>, B::Error> {
    let mut names = Vec::new();
    for &child in canonical.children_of(declaration) {
        budget.step()?;
        let declarator = &canonical.nodes[child.0];
        if declarator.evidence.node().kind() != "variable_declarator" {
            continue;
        }
        match canonical.children_of(child).first() {
            Some(&name) if canonical.node(name).kind() == "identifier" => {
                names.push(name);
            }
            // An unnamed variable (`_`) has no name to own documentation. A
            // declarator without a child is not reachable from an error-free parse.
            _ => return Ok(None),
        }
    }
    // The grammar requires one declarator; an empty list is not reachable either.
    Ok((!names.is_empty()).then_some(names))
}

// Go ends a line at a comment that holds a line break, and a line end after a name, a
// type or a closing bracket ends the member. The grammar reads on, so a member with
// such a comment among its children may not be the member Go reads: `None`. Otherwise
// the names of a field declaration, in order; none for a field that embeds a type or
// for an interface element.
pub(super) fn go_member_names<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    member: NodeId,
    budget: &B,
) -> Result<Option<Vec<NodeId>>, B::Error> {
    let field = canonical.node(member).kind() == "field_declaration";
    let mut names = Vec::new();
    for &child in canonical.children_of(member) {
        budget.step()?;
        let node = canonical.node(child);
        match node.kind() {
            "comment" if node.start_position().row != node.end_position().row => {
                return Ok(None);
            }
            "field_identifier" if field => names.push(child),
            _ => {}
        }
    }
    Ok(Some(names))
}

// Counts the nodes `go_ends_member_early` reads. No assertion on an index can tell
// whether a nested body is read once or once for every member around it.
crate::observation::counter!(member_reads, cfg(test));

// Go puts a semicolon at a line end after a name, a literal or a closing bracket, and a
// comment that ends a line is such a line end. The grammar reads some members on past
// it (`X [2]\nint`, `X func() /* a\n b */ int`), and then the node is not the member Go
// reads. A token is a node without children, or a string literal. The members between
// the braces of a nested struct or interface type and the statements of a function
// literal are not tokens of this member, so no node is read for two members.
pub(super) fn go_ends_member_early<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    member: NodeId,
    budget: &B,
) -> Result<bool, B::Error> {
    let mut open = vec![(canonical.nodes[member.0].children.clone(), false)];
    let mut line_end = None;
    while let Some((children, body)) = open.last_mut() {
        let Some(at) = children.next() else {
            open.pop();
            continue;
        };
        budget.step()?;
        member_reads::record();
        let record = &canonical.nodes[canonical.children[at].0];
        let node = record.evidence.node().as_tree_sitter();
        let kind = node.kind();
        if kind == "comment" {
            continue;
        }
        if !record.children.is_empty()
            && !matches!(kind, "raw_string_literal" | "interpreted_string_literal")
        {
            let body = matches!(kind, "field_declaration_list" | "interface_type" | "block");
            open.push((record.children.clone(), body));
            continue;
        }
        if line_end.is_some_and(|row| row < node.start_position().row) {
            return Ok(true);
        }
        line_end = go_line_end(node);
        if *body && kind == "{" {
            children.start = children.start.max(children.end.saturating_sub(1));
        }
    }
    Ok(false)
}

// The row on which a token ends, if Go ends a line after it: an identifier or a literal,
// which are the named tokens of the grammar, or a closing bracket.
fn go_line_end(token: tree_sitter::Node<'_>) -> Option<usize> {
    (token.is_named() || matches!(token.kind(), ")" | "]" | "}")).then(|| token.end_position().row)
}

pub(super) fn lua_field_name<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    field: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    for &child in canonical.children_of(field) {
        budget.step()?;
        let kind = canonical.node(child).kind();
        if kind != "comment" {
            return Ok((kind == "identifier").then_some(child));
        }
    }
    Ok(None)
}

pub(super) fn lua_declared_list<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    declaration: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    let kind = canonical.node(declaration).kind();
    for &child in canonical.children_of(declaration) {
        budget.step()?;
        let child_kind = canonical.node(child).kind();
        if child_kind == "comment" || !canonical.node(child).is_named() {
            continue;
        }
        return match (kind, child_kind) {
            ("variable_declaration", "assignment_statement") => {
                lua_declared_list(canonical, child, budget)
            }
            ("variable_declaration" | "assignment_statement", "variable_list") => Ok(Some(child)),
            _ => Ok(None),
        };
    }
    Ok(None)
}

pub(super) fn lua_list_single_name<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    list: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    let mut name = None;
    for &child in canonical.children_of(list) {
        budget.step()?;
        let node = canonical.node(child);
        if node.kind() == "comment" || !node.is_named() {
            continue;
        }
        if !matches!(node.kind(), "identifier" | "dot_index_expression") || name.is_some() {
            return Ok(None);
        }
        name = Some(child);
    }
    Ok(name)
}

pub(super) fn lua_single_name<B: WorkBudget>(
    canonical: &CanonicalNodes<'_>,
    declaration: NodeId,
    budget: &B,
) -> Result<Option<NodeId>, B::Error> {
    let Some(list) = lua_declared_list(canonical, declaration, budget)? else {
        return Ok(None);
    };
    lua_list_single_name(canonical, list, budget)
}
