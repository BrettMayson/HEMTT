//! Keeps which code is in an `#if`, `#ifdef` or `#ifndef`, for what uses the output

use std::sync::Arc;

use hemtt_workspace::reporting::{Branch, BranchEdge, BranchId, Conditional, Output, Token};
use peekmore::PeekMoreIterator;

use super::Processor;

#[derive(Clone, Copy, Debug)]
/// A branch that has not reached its `#else` or `#endif`
pub struct OpenBranch {
    id: BranchId,
    /// Where the code starts in the file
    start: usize,
}

impl Processor {
    /// A condition was read, the stream is at the start of its code
    pub(crate) fn open_conditional(
        &mut self,
        directive: Arc<Token>,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
        buffer: &mut Vec<Output>,
    ) {
        let conditional = self.directives.conditionals.len();
        self.directives.conditionals.push(Conditional {
            branches: Vec::with_capacity(1),
        });
        self.open_branch(conditional, directive, stream, buffer);
    }

    /// An `#else` was read, the stream is at the start of its code
    pub(crate) fn flip_conditional(
        &mut self,
        directive: Arc<Token>,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
        buffer: &mut Vec<Output>,
    ) {
        if let Some(conditional) = self.close_conditional(&directive, buffer) {
            self.open_branch(conditional, directive, stream, buffer);
        } else {
            self.open_branches.push(None);
        }
    }

    /// Ends the branch, returns the conditional it is in
    pub(crate) fn close_conditional(
        &mut self,
        directive: &Arc<Token>,
        buffer: &mut Vec<Output>,
    ) -> Option<usize> {
        let OpenBranch { id, start } = self.open_branches.pop()??;
        buffer.push(Output::Branch(BranchEdge::End(id)));
        let branch = &mut self.directives.conditionals[id.conditional].branches[id.branch];
        if branch.directive.position().path() == directive.position().path() {
            // the `#` is not a part of the code
            let end = directive.position().start().offset().saturating_sub(1);
            branch.body = (start <= end).then_some(start..end);
        }
        Some(id.conditional)
    }

    fn open_branch(
        &mut self,
        conditional: usize,
        directive: Arc<Token>,
        stream: &mut PeekMoreIterator<impl Iterator<Item = Arc<Token>>>,
        buffer: &mut Vec<Output>,
    ) {
        let start = stream
            .peek()
            .map_or_else(|| directive.position().end(), |t| t.position().start())
            .offset();
        let branches = &mut self.directives.conditionals[conditional].branches;
        let id = BranchId {
            conditional,
            branch: branches.len(),
        };
        branches.push(Branch {
            directive,
            active: self.ifstates.reading(),
            body: None,
            output: 0..0,
        });
        self.open_branches.push(Some(OpenBranch { id, start }));
        buffer.push(Output::Branch(BranchEdge::Start(id)));
    }
}
