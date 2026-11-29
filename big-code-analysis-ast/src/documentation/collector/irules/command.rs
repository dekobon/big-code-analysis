use super::*;

// A command gap is horizontal whitespace or backslash-line-end whitespace.
// An unescaped command separator, including a bare LF before a late body,
// means the grammar's one node is not one Tcl command.
fn word_gap(
    code: &[u8],
    gap: std::ops::Range<usize>,
    budget: &CollectionBudget,
) -> Result<bool, CollectionError> {
    if code[gap.clone()].is_empty() {
        return Ok(false);
    }
    let mut slash = false;
    let mut cr = false;
    for &byte in &code[gap] {
        budget.bytes(1)?;
        if cr && byte == b'\n' {
            cr = false;
            continue;
        }
        cr = byte == b'\r';
        match byte {
            b'\\' => slash = !slash,
            b'\n' | b'\r' if slash => slash = false,
            b' ' | b'\t' | b'\x0b' | b'\x0c' if !slash => {}
            _ => return Ok(false),
        }
    }
    Ok(!slash)
}

impl Builder<'_> {
    pub(super) fn irules_command(
        &self,
        id: NodeId,
        budget: &CollectionBudget,
    ) -> Result<Option<Command>, CollectionError> {
        let children = self.index.canonical.children_of(id);
        let mut listed = Command {
            start: self.index.canonical.node(id).start_byte(),
            ..Command::default()
        };
        if children.len() < 3 {
            return Ok(None);
        }
        if !self.irules_collect_words(children, &mut listed, budget)? {
            return Ok(None);
        }
        if self.index.canonical.node(id).kind_id() == Irules::WhenEvent as u16 {
            // A modifier is two words; without one the handler has three.
            if listed.count < 3 {
                return Ok(None);
            }
        } else if listed.count != 4 {
            return Ok(None);
        }
        Ok(Some(listed))
    }

    fn irules_collect_words(
        &self,
        children: &[NodeId],
        listed: &mut Command,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let mut name_end = None;
        for (position, &child) in children.iter().enumerate() {
            budget.step()?;
            let node = self.index.canonical.node(child);
            if !self.irules_word_boundary(children, position, name_end, budget)? {
                return Ok(false);
            }
            if Self::irules_name_word(node, position, &mut name_end, listed) {
                continue;
            }
            if node.kind_id() == Irules::EventModifier as u16 {
                if !self.irules_modifier(child, listed, budget)? {
                    return Ok(false);
                }
            } else if position < 2
                || matches!(node.kind_id(), kind if kind == Irules::Arguments as u16 || kind == Irules::BracedWord as u16)
            {
                push_word(listed, node.start_byte(), node.end_byte());
            }
        }
        Ok(true)
    }

    fn irules_word_boundary(
        &self,
        children: &[NodeId],
        position: usize,
        name_end: Option<usize>,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        if position == 0 {
            return Ok(true);
        }
        let previous = self.index.canonical.node(children[position - 1]);
        let current = self.index.canonical.node(children[position]);
        let joined_name = name_end == Some(previous.end_byte())
            && matches!(current.kind_id(), kind if kind == Irules::SimpleWord as u16 || kind == Irules::EscapedCharacter as u16);
        Ok(joined_name || self.irules_gap(previous.end_byte()..current.start_byte(), budget)?)
    }

    fn irules_name_word(
        node: tree_sitter::Node<'_>,
        position: usize,
        name_end: &mut Option<usize>,
        listed: &mut Command,
    ) -> bool {
        if position == 0
            || !matches!(node.kind_id(), kind if kind == Irules::SimpleWord as u16 || kind == Irules::EscapedCharacter as u16)
        {
            return false;
        }
        if name_end.is_none() {
            push_word(listed, node.start_byte(), node.end_byte());
        }
        *name_end = Some(node.end_byte());
        listed.words[1].1 = node.end_byte();
        true
    }

    fn irules_gap(
        &self,
        gap: std::ops::Range<usize>,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        Ok(self.index.source.covers_with_budget(gap.clone(), budget)?
            && word_gap(self.index.source.bytes(), gap, budget)?)
    }

    fn irules_modifier(
        &self,
        modifier: NodeId,
        listed: &mut Command,
        budget: &CollectionBudget,
    ) -> Result<bool, CollectionError> {
        let subs = self.index.canonical.children_of(modifier);
        for (offset, &sub) in subs.iter().enumerate() {
            budget.step()?;
            let part = self.index.canonical.node(sub);
            if offset > 0 {
                let prior = self.index.canonical.node(subs[offset - 1]);
                if !self.irules_gap(prior.end_byte()..part.start_byte(), budget)? {
                    return Ok(false);
                }
            }
            push_word(listed, part.start_byte(), part.end_byte());
        }
        Ok(true)
    }
}

fn push_word(command: &mut Command, start: usize, end: usize) {
    if usize::from(command.count) < 4 {
        command.words[usize::from(command.count)] = (start, end);
    }
    command.count = command.count.saturating_add(1).min(5);
}
