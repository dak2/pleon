// Not independent of the flow code for locals in `check.rs` (`join_exits`,
// `block`, `join`): this scan repeats its definite-assignment rules for ivars
// across calls, so a change to one belongs in the other.

use std::rc::Rc;

use ruby_prism::{Node, Visit};
use rustc_hash::FxHashSet;

use super::{Checker, DefKind, NodeId};
use crate::types::ClassId;

type Names = FxHashSet<Rc<[u8]>>;

#[derive(Debug, Clone, Default)]
pub(super) struct InitSummary {
    pub needs: Names,
    pub assigns: Names,
}

// Not more Kernel methods: one that calls back into `self` (`send`,
// `method`, `inspect` via `p self`) could read an ivar the scan cannot see.
const KERNEL: &[&str] = &[
    "raise",
    "fail",
    "puts",
    "print",
    "p",
    "format",
    "sprintf",
    "loop",
    "rand",
    "Integer",
    "Float",
    "lambda",
    "proc",
    "block_given?",
    "warn",
    "sleep",
];

impl Checker<'_, '_> {
    // Not a summary for a name some class of the family overrides: the call
    // would run either body.
    pub(super) fn init_call(&mut self, c: ClassId, name: &str) -> Option<Rc<InitSummary>> {
        let env = self.env;
        let mut owners = env.family(c).iter().filter_map(|&d| env.lookup(d, name));
        let (owner, _) = owners.next()?;
        if owners.any(|(o, _)| o != owner) {
            return None;
        }
        self.init_def(c, owner, name)
    }

    // Not looked up again: `owner` defines the method that runs, as for `super`.
    pub(super) fn init_def(
        &mut self,
        c: ClassId,
        owner: ClassId,
        name: &str,
    ) -> Option<Rc<InitSummary>> {
        let key = (c, owner, Rc::<str>::from(name));
        if let Some(s) = self.init_summaries.get(&key) {
            return s.clone();
        }
        self.init_summaries.insert(key.clone(), None);
        let summary = self.init_scan(c, owner, name).map(Rc::new);
        self.init_summaries.insert(key, summary.clone());
        summary
    }

    fn init_scan(&mut self, c: ClassId, owner: ClassId, name: &str) -> Option<InitSummary> {
        let (index, _) = self.def_entry(Some(owner), name)?;
        let info = &self.checked.shared.defs[index];
        let ivar = |n: &str| -> Rc<[u8]> { Rc::from(format!("@{n}").into_bytes()) };
        match info.kind {
            DefKind::Reader(_) => {
                let mut s = InitSummary::default();
                s.needs.insert(ivar(name));
                return Some(s);
            }
            DefKind::Writer(_) => {
                let mut s = InitSummary::default();
                s.assigns.insert(ivar(name.trim_end_matches('=')));
                return Some(s);
            }
            DefKind::Fields(_) => return None,
            DefKind::Def => {}
        }
        let id = info.node;
        let unit = self.unit;
        let mut find = FindDef { id, found: None };
        for stmt in &unit.statements() {
            let at = NodeId::of(&stmt);
            if at.start <= id.start && id.end <= at.end {
                find.visit(&stmt);
                break;
            }
        }
        let def = find.found?;
        let mut scan = Scan {
            cx: self,
            c,
            owner,
            name,
            d: Some(Names::default()),
            needs: Names::default(),
            exits: Vec::new(),
            blocks: 0,
            failed: false,
        };
        // Not after the body: Ruby evaluates the defaults at the call, in order.
        if let Some(params) = def.parameters() {
            for p in &params.optionals() {
                if let Some(p) = p.as_optional_parameter_node() {
                    scan.arms([Some(p.value()), None]);
                }
            }
            for p in &params.keywords() {
                if let Some(p) = p.as_optional_keyword_parameter_node() {
                    scan.arms([Some(p.value()), None]);
                }
            }
        }
        if let Some(body) = def.body() {
            scan.visit(&body);
        }
        if scan.failed {
            return None;
        }
        let Scan {
            d, needs, exits, ..
        } = scan;
        let assigns = (exits.into_iter().chain(d))
            .reduce(|a, b| a.intersection(&b).cloned().collect())
            .unwrap_or_default();
        Some(InitSummary { needs, assigns })
    }
}

struct FindDef<'pr> {
    id: NodeId,
    found: Option<ruby_prism::DefNode<'pr>>,
}

impl<'pr> Visit<'pr> for FindDef<'pr> {
    fn visit_def_node(&mut self, node: &ruby_prism::DefNode<'pr>) {
        if self.found.is_some() {
            return;
        }
        let loc = node.location();
        if loc.start() == self.id.start && loc.end() == self.id.end {
            self.found = Some(node.as_node().as_def_node().expect("a def"));
        }
    }
}

// Not the default traversal order where Ruby evaluates otherwise.
struct Scan<'s, 'a, 'u> {
    cx: &'s mut Checker<'a, 'u>,
    c: ClassId,
    owner: ClassId,
    name: &'s str,
    d: Option<Names>,
    needs: Names,
    exits: Vec<Names>,
    blocks: u32,
    failed: bool,
}

impl Scan<'_, '_, '_> {
    fn read(&mut self, name: &[u8]) {
        if !self.d.as_ref().is_some_and(|d| d.contains(name)) && !self.needs.contains(name) {
            self.needs.insert(Rc::from(name));
        }
    }

    fn write(&mut self, name: &[u8]) {
        // Not in a block: it may run after the method returns, or never.
        if self.blocks == 0
            && let Some(d) = &mut self.d
            && !d.contains(name)
        {
            d.insert(Rc::from(name));
        }
    }

    fn call_self(&mut self, name: &str) {
        if self.cx.env.lookup(self.c, name).is_none() {
            self.failed |= !KERNEL.contains(&name);
            return;
        }
        let s = self.cx.init_call(self.c, name);
        self.apply(s);
    }

    fn call_super(&mut self) {
        let env = self.cx.env;
        let found =
            (env.mro(self.owner).skip(1)).find(|&a| env.class(a).methods.contains_key(self.name));
        match found {
            Some(o) => {
                let s = self.cx.init_def(self.c, o, self.name);
                self.apply(s);
            }
            // Not a failure: Object#initialize does nothing.
            None => self.failed |= self.name != "initialize",
        }
    }

    fn apply(&mut self, s: Option<Rc<InitSummary>>) {
        let Some(s) = s else {
            self.failed = true;
            return;
        };
        for n in &s.needs {
            self.read(n);
        }
        for n in &s.assigns {
            self.write(n);
        }
    }

    fn arms<'pr>(&mut self, arms: impl IntoIterator<Item = Option<Node<'pr>>>) {
        let start = self.d.clone();
        let mut joined: Option<Option<Names>> = None;
        for arm in arms {
            self.d = start.clone();
            if let Some(arm) = arm {
                self.visit(&arm);
            }
            let end = self.d.take();
            joined = Some(match (joined, end) {
                (None, end) => end,
                (Some(None), end) | (Some(end), None) => end,
                (Some(Some(a)), Some(b)) => Some(a.intersection(&b).cloned().collect()),
            });
        }
        self.d = joined.unwrap_or(start);
    }

    fn index_target(
        &mut self,
        receiver: Option<Node<'_>>,
        args: Option<ruby_prism::ArgumentsNode<'_>>,
        block: Option<ruby_prism::BlockArgumentNode<'_>>,
    ) {
        if let Some(r) = receiver {
            self.visit(&r);
        }
        if let Some(args) = args {
            self.visit_arguments_node(&args);
        }
        if let Some(b) = block {
            self.visit(&b.as_node());
        }
    }

    fn block(&mut self, body: Option<Node<'_>>) {
        self.blocks += 1;
        if let Some(body) = body {
            self.visit(&body);
        }
        self.blocks -= 1;
    }
}

impl<'pr> Visit<'pr> for Scan<'_, '_, '_> {
    fn visit_instance_variable_read_node(
        &mut self,
        node: &ruby_prism::InstanceVariableReadNode<'pr>,
    ) {
        self.read(node.name().as_slice());
    }

    fn visit_instance_variable_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableWriteNode<'pr>,
    ) {
        self.visit(&node.value());
        self.write(node.name().as_slice());
    }

    fn visit_instance_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableOperatorWriteNode<'pr>,
    ) {
        self.read(node.name().as_slice());
        self.visit(&node.value());
        self.write(node.name().as_slice());
    }

    fn visit_instance_variable_or_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableOrWriteNode<'pr>,
    ) {
        self.read(node.name().as_slice());
        self.arms([Some(node.value()), None]);
        self.write(node.name().as_slice());
    }

    fn visit_instance_variable_and_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableAndWriteNode<'pr>,
    ) {
        self.read(node.name().as_slice());
        self.arms([Some(node.value()), None]);
    }

    // Not always evaluated: the value of `||=` and `&&=` runs only when the
    // target is falsy or truthy.
    fn visit_index_or_write_node(&mut self, node: &ruby_prism::IndexOrWriteNode<'pr>) {
        self.index_target(node.receiver(), node.arguments(), node.block());
        self.arms([Some(node.value()), None]);
    }

    fn visit_index_and_write_node(&mut self, node: &ruby_prism::IndexAndWriteNode<'pr>) {
        self.index_target(node.receiver(), node.arguments(), node.block());
        self.arms([Some(node.value()), None]);
    }

    fn visit_local_variable_or_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOrWriteNode<'pr>,
    ) {
        self.arms([Some(node.value()), None]);
    }

    fn visit_local_variable_and_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableAndWriteNode<'pr>,
    ) {
        self.arms([Some(node.value()), None]);
    }

    fn visit_constant_or_write_node(&mut self, node: &ruby_prism::ConstantOrWriteNode<'pr>) {
        self.arms([Some(node.value()), None]);
    }

    fn visit_constant_and_write_node(&mut self, node: &ruby_prism::ConstantAndWriteNode<'pr>) {
        self.arms([Some(node.value()), None]);
    }

    fn visit_constant_path_or_write_node(
        &mut self,
        node: &ruby_prism::ConstantPathOrWriteNode<'pr>,
    ) {
        self.visit(&node.target().as_node());
        self.arms([Some(node.value()), None]);
    }

    fn visit_constant_path_and_write_node(
        &mut self,
        node: &ruby_prism::ConstantPathAndWriteNode<'pr>,
    ) {
        self.visit(&node.target().as_node());
        self.arms([Some(node.value()), None]);
    }

    fn visit_global_variable_or_write_node(
        &mut self,
        node: &ruby_prism::GlobalVariableOrWriteNode<'pr>,
    ) {
        self.arms([Some(node.value()), None]);
    }

    fn visit_global_variable_and_write_node(
        &mut self,
        node: &ruby_prism::GlobalVariableAndWriteNode<'pr>,
    ) {
        self.arms([Some(node.value()), None]);
    }

    // Not an allowed node kind unless listed: a kind the scan does not model
    // could read an ivar or leave the method unseen.
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        self.failed |= !straight_line(&node);
    }

    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        self.failed |= !straight_line(&node);
    }

    fn visit_instance_variable_target_node(
        &mut self,
        node: &ruby_prism::InstanceVariableTargetNode<'pr>,
    ) {
        self.write(node.name().as_slice());
    }

    // Not targets first, as the default order is: the value runs first.
    fn visit_multi_write_node(&mut self, node: &ruby_prism::MultiWriteNode<'pr>) {
        self.visit(&node.value());
        for t in &node.lefts() {
            self.visit(&t);
        }
        if let Some(r) = node.rest() {
            self.visit(&r);
        }
        for t in &node.rights() {
            self.visit(&t);
        }
    }

    fn visit_self_node(&mut self, _: &ruby_prism::SelfNode<'pr>) {
        self.failed = true;
    }

    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        let on_self = match node.receiver() {
            None => true,
            Some(r) if r.as_self_node().is_some() => true,
            Some(r) => {
                self.visit(&r);
                false
            }
        };
        if let Some(args) = node.arguments() {
            self.visit_arguments_node(&args);
        }
        if let Some(block) = node.block() {
            self.visit(&block);
        }
        if on_self {
            let name = String::from_utf8_lossy(node.name().as_slice());
            self.call_self(&name);
        }
    }

    fn visit_block_node(&mut self, node: &ruby_prism::BlockNode<'pr>) {
        self.block(node.body());
    }

    fn visit_lambda_node(&mut self, node: &ruby_prism::LambdaNode<'pr>) {
        self.block(node.body());
    }

    fn visit_if_node(&mut self, node: &ruby_prism::IfNode<'pr>) {
        self.visit(&node.predicate());
        let then = node.statements().map(|s| s.as_node());
        self.arms([then, node.subsequent()]);
    }

    fn visit_unless_node(&mut self, node: &ruby_prism::UnlessNode<'pr>) {
        self.visit(&node.predicate());
        let then = node.statements().map(|s| s.as_node());
        let other = node.else_clause().map(|e| e.as_node());
        self.arms([then, other]);
    }

    fn visit_case_node(&mut self, node: &ruby_prism::CaseNode<'pr>) {
        if let Some(p) = node.predicate() {
            self.visit(&p);
        }
        let mut bodies = Vec::new();
        for w in &node.conditions() {
            let Some(w) = w.as_when_node() else {
                self.failed = true;
                return;
            };
            for c in &w.conditions() {
                self.visit(&c);
            }
            bodies.push(w.statements().map(|s| s.as_node()));
        }
        bodies.push(node.else_clause().map(|e| e.as_node()));
        self.arms(bodies);
    }

    fn visit_and_node(&mut self, node: &ruby_prism::AndNode<'pr>) {
        self.visit(&node.left());
        self.arms([Some(node.right()), None]);
    }

    fn visit_or_node(&mut self, node: &ruby_prism::OrNode<'pr>) {
        self.visit(&node.left());
        self.arms([Some(node.right()), None]);
    }

    fn visit_while_node(&mut self, node: &ruby_prism::WhileNode<'pr>) {
        self.visit(&node.predicate());
        self.arms([node.statements().map(|s| s.as_node()), None]);
    }

    fn visit_until_node(&mut self, node: &ruby_prism::UntilNode<'pr>) {
        self.visit(&node.predicate());
        self.arms([node.statements().map(|s| s.as_node()), None]);
    }

    fn visit_return_node(&mut self, node: &ruby_prism::ReturnNode<'pr>) {
        if let Some(args) = node.arguments() {
            self.visit_arguments_node(&args);
        }
        if self.blocks > 0 {
            self.failed = true;
            return;
        }
        if let Some(d) = self.d.take() {
            self.exits.push(d);
        }
    }

    // Not followed: each of these leaves or re-enters code on a path the scan
    // does not model.
    fn visit_rescue_node(&mut self, _: &ruby_prism::RescueNode<'pr>) {
        self.failed = true;
    }

    fn visit_rescue_modifier_node(&mut self, _: &ruby_prism::RescueModifierNode<'pr>) {
        self.failed = true;
    }

    fn visit_ensure_node(&mut self, _: &ruby_prism::EnsureNode<'pr>) {
        self.failed = true;
    }

    fn visit_retry_node(&mut self, _: &ruby_prism::RetryNode<'pr>) {
        self.failed = true;
    }

    fn visit_redo_node(&mut self, _: &ruby_prism::RedoNode<'pr>) {
        self.failed = true;
    }

    fn visit_super_node(&mut self, node: &ruby_prism::SuperNode<'pr>) {
        ruby_prism::visit_super_node(self, node);
        self.call_super();
    }

    fn visit_forwarding_super_node(&mut self, node: &ruby_prism::ForwardingSuperNode<'pr>) {
        ruby_prism::visit_forwarding_super_node(self, node);
        self.call_super();
    }

    fn visit_call_operator_write_node(&mut self, _: &ruby_prism::CallOperatorWriteNode<'pr>) {
        self.failed = true;
    }

    fn visit_call_or_write_node(&mut self, _: &ruby_prism::CallOrWriteNode<'pr>) {
        self.failed = true;
    }

    fn visit_call_and_write_node(&mut self, _: &ruby_prism::CallAndWriteNode<'pr>) {
        self.failed = true;
    }

    fn visit_case_match_node(&mut self, _: &ruby_prism::CaseMatchNode<'pr>) {
        self.failed = true;
    }

    fn visit_def_node(&mut self, _: &ruby_prism::DefNode<'pr>) {
        self.failed = true;
    }
}

// Not every node kind: only those whose children run in source order, once,
// with the control flow the overrides above model.
fn straight_line(node: &Node<'_>) -> bool {
    matches!(
        node,
        Node::StatementsNode { .. }
            | Node::ArgumentsNode { .. }
            | Node::ParenthesesNode { .. }
            | Node::BeginNode { .. }
            | Node::ElseNode { .. }
            | Node::IfNode { .. }
            | Node::UnlessNode { .. }
            | Node::CaseNode { .. }
            | Node::WhenNode { .. }
            | Node::WhileNode { .. }
            | Node::UntilNode { .. }
            | Node::AndNode { .. }
            | Node::OrNode { .. }
            | Node::ReturnNode { .. }
            | Node::BreakNode { .. }
            | Node::NextNode { .. }
            | Node::CallNode { .. }
            | Node::SuperNode { .. }
            | Node::ForwardingSuperNode { .. }
            | Node::BlockNode { .. }
            | Node::BlockArgumentNode { .. }
            | Node::BlockParametersNode { .. }
            | Node::LambdaNode { .. }
            | Node::ParametersNode { .. }
            | Node::RequiredParameterNode { .. }
            | Node::OptionalParameterNode { .. }
            | Node::RestParameterNode { .. }
            | Node::KeywordRestParameterNode { .. }
            | Node::NumberedParametersNode { .. }
            | Node::ItParametersNode { .. }
            | Node::ItLocalVariableReadNode { .. }
            | Node::InstanceVariableReadNode { .. }
            | Node::InstanceVariableWriteNode { .. }
            | Node::InstanceVariableOperatorWriteNode { .. }
            | Node::InstanceVariableOrWriteNode { .. }
            | Node::InstanceVariableAndWriteNode { .. }
            | Node::InstanceVariableTargetNode { .. }
            | Node::LocalVariableReadNode { .. }
            | Node::LocalVariableWriteNode { .. }
            | Node::LocalVariableOperatorWriteNode { .. }
            | Node::LocalVariableOrWriteNode { .. }
            | Node::LocalVariableAndWriteNode { .. }
            | Node::LocalVariableTargetNode { .. }
            | Node::ConstantReadNode { .. }
            | Node::ConstantWriteNode { .. }
            | Node::ConstantOperatorWriteNode { .. }
            | Node::ConstantOrWriteNode { .. }
            | Node::ConstantAndWriteNode { .. }
            | Node::ConstantPathNode { .. }
            | Node::ConstantPathWriteNode { .. }
            | Node::ConstantPathOrWriteNode { .. }
            | Node::ConstantPathAndWriteNode { .. }
            | Node::GlobalVariableReadNode { .. }
            | Node::GlobalVariableWriteNode { .. }
            | Node::GlobalVariableOperatorWriteNode { .. }
            | Node::GlobalVariableOrWriteNode { .. }
            | Node::GlobalVariableAndWriteNode { .. }
            | Node::IndexOrWriteNode { .. }
            | Node::IndexAndWriteNode { .. }
            | Node::IndexOperatorWriteNode { .. }
            | Node::IndexTargetNode { .. }
            | Node::MultiWriteNode { .. }
            | Node::MultiTargetNode { .. }
            | Node::SplatNode { .. }
            | Node::ArrayNode { .. }
            | Node::HashNode { .. }
            | Node::KeywordHashNode { .. }
            | Node::AssocNode { .. }
            | Node::AssocSplatNode { .. }
            | Node::RangeNode { .. }
            | Node::InterpolatedStringNode { .. }
            | Node::InterpolatedSymbolNode { .. }
            | Node::EmbeddedStatementsNode { .. }
            | Node::IntegerNode { .. }
            | Node::FloatNode { .. }
            | Node::RationalNode { .. }
            | Node::ImaginaryNode { .. }
            | Node::StringNode { .. }
            | Node::SymbolNode { .. }
            | Node::NilNode { .. }
            | Node::TrueNode { .. }
            | Node::FalseNode { .. }
    )
}
