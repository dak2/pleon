use std::rc::Rc;

use ruby_prism::{CallNode, Node};
use rustc_hash::FxHashMap;

use crate::diag::Diagnostic;
use crate::front::{self, SourceUnit};
use crate::types::{FnSig, Ty};

// Not Prism's `node_id`: ruby-prism 2.1 does not expose it. Spans are unique
// among the nodes M0 keys (literals and calls; parentheses are transparent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId {
    pub start: u32,
    pub end: u32,
}

impl NodeId {
    pub fn of(node: &Node<'_>) -> Self {
        let loc = node.location();
        NodeId {
            start: loc.start(),
            end: loc.end(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MethodId(pub u32);

impl MethodId {
    pub const INTEGER_ADD: MethodId = MethodId(0);
    pub const INTEGER_SUB: MethodId = MethodId(1);
    pub const INTEGER_MUL: MethodId = MethodId(2);
    pub const KERNEL_PUTS: MethodId = MethodId(3);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Lint,
    Strict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub method: MethodId,
    pub overload: u32,
    pub sig: Rc<FnSig>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Narrowing {
    pub variable: NodeId,
    pub ty: Ty,
}

#[derive(Debug, Default)]
pub struct TypeTable {
    pub node_types: FxHashMap<NodeId, Ty>,
    pub calls: FxHashMap<NodeId, Resolution>,
    pub narrowings: FxHashMap<NodeId, Vec<Narrowing>>,
}

#[derive(Debug, Default)]
pub struct Checked {
    pub table: TypeTable,
    pub referenced_decls: Vec<String>,
}

// Not a result struct with diagnostics beside the table: a table from a unit
// that failed to check is incomplete, and nothing should be able to lower it.
pub fn check_unit(unit: &SourceUnit<'_>) -> Result<Checked, Vec<Diagnostic>> {
    let mut cx = Checker {
        unit,
        checked: Checked::default(),
        diagnostics: Vec::new(),
        int_op_sig: Rc::new(FnSig {
            params: vec![Ty::Int],
            ret: Ty::Int,
        }),
        puts_sig: Rc::new(FnSig {
            params: vec![Ty::Int],
            ret: Ty::Nil,
        }),
    };
    cx.diagnostics = front::validate(unit);
    if !cx.diagnostics.is_empty() {
        return Err(cx.diagnostics);
    }
    for stmt in &unit.statements() {
        cx.expr(&stmt);
    }
    if cx.diagnostics.is_empty() {
        Ok(cx.checked)
    } else {
        Err(cx.diagnostics)
    }
}

struct Checker<'a, 'u> {
    unit: &'a SourceUnit<'u>,
    checked: Checked,
    diagnostics: Vec<Diagnostic>,
    int_op_sig: Rc<FnSig>,
    puts_sig: Rc<FnSig>,
}

// Not an overwrite: a colliding key would hand codegen another node's entry.
fn record<V>(map: &mut FxHashMap<NodeId, V>, node: &Node<'_>, value: V) {
    let id = NodeId::of(node);
    let previous = map.insert(id, value);
    assert!(previous.is_none(), "NodeId collision at {id:?}");
}

impl Checker<'_, '_> {
    // Not looked up in RBS: loading lands in C2.
    fn builtin(&self, receiver: Option<&Ty>, name: &str) -> Option<(MethodId, Rc<FnSig>)> {
        let (method, sig) = match (receiver, name) {
            (Some(Ty::Int), "+") => (MethodId::INTEGER_ADD, &self.int_op_sig),
            (Some(Ty::Int), "-") => (MethodId::INTEGER_SUB, &self.int_op_sig),
            (Some(Ty::Int), "*") => (MethodId::INTEGER_MUL, &self.int_op_sig),
            (None, "puts") => (MethodId::KERNEL_PUTS, &self.puts_sig),
            _ => return None,
        };
        Some((method, Rc::clone(sig)))
    }

    // Not a fallback type after an error: that would report one mistake many times.
    fn expr(&mut self, node: &Node<'_>) -> Option<Ty> {
        let ty = if node.as_integer_node().is_some() {
            Ty::Int
        } else if let Some(paren) = node.as_parentheses_node() {
            let inner = front::inner(&paren).expect("validated");
            return self.expr(&inner);
        } else if let Some(call) = node.as_call_node() {
            self.call(node, &call)?
        } else {
            unreachable!("validated")
        };
        record(&mut self.checked.table.node_types, node, ty.clone());
        Some(ty)
    }

    fn call(&mut self, node: &Node<'_>, call: &CallNode<'_>) -> Option<Ty> {
        let name = String::from_utf8_lossy(call.name().as_slice());
        let receiver = match call.receiver() {
            Some(r) => Some(self.expr(&r)?),
            None => None,
        };
        let Some((method, sig)) = self.builtin(receiver.as_ref(), &name) else {
            let on = receiver.map(|t| format!(" for {}", ruby_name(&t)));
            return self.error(
                node,
                format!("undefined method `{name}`{}", on.unwrap_or_default()),
            );
        };
        let arg = call
            .arguments()
            .and_then(|a| a.arguments().first())
            .expect("validated");
        let [want] = sig.params.as_slice() else {
            unreachable!("every built-in takes one argument")
        };
        let got = self.expr(&arg)?;
        if &got != want {
            let msg = format!(
                "type mismatch: `{name}` expects {}, got {}",
                ruby_name(want),
                ruby_name(&got)
            );
            return self.error(&arg, msg);
        }
        let ret = sig.ret.clone();
        let resolution = Resolution {
            method,
            overload: 0,
            sig,
        };
        record(&mut self.checked.table.calls, node, resolution);
        Some(ret)
    }

    fn error<T>(&mut self, node: &Node<'_>, message: impl Into<String>) -> Option<T> {
        self.diagnostics.push(self.unit.error(node, message));
        None
    }
}

fn ruby_name(ty: &Ty) -> &'static str {
    match ty {
        Ty::Int => "Integer",
        Ty::Float => "Float",
        Ty::Bool => "bool",
        Ty::Nil => "nil",
        Ty::Symbol => "Symbol",
        Ty::String => "String",
        _ => "an object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(src: &str) -> (Result<Checked, Vec<Diagnostic>>, usize, usize) {
        let unit = front::parse("a.rb", src.as_bytes()).unwrap();
        let r = check_unit(&unit);
        let (mut exprs, mut calls) = (0, 0);
        count(&unit.statements(), &mut exprs, &mut calls);
        (r, exprs, calls)
    }

    fn checked(src: &str) -> (Checked, usize, usize) {
        let (r, exprs, calls) = check(src);
        (r.unwrap_or_else(|d| panic!("{d:?}")), exprs, calls)
    }

    fn messages(src: &str) -> Vec<String> {
        let (r, _, _) = check(src);
        r.expect_err("expected diagnostics")
            .iter()
            .map(|d| d.to_string())
            .collect()
    }

    fn count(nodes: &ruby_prism::NodeList<'_>, exprs: &mut usize, calls: &mut usize) {
        for n in nodes {
            count_node(&n, exprs, calls);
        }
    }

    fn count_node(n: &Node<'_>, exprs: &mut usize, calls: &mut usize) {
        if n.as_integer_node().is_some() {
            *exprs += 1;
        } else if let Some(p) = n.as_parentheses_node() {
            count_node(&front::inner(&p).unwrap(), exprs, calls);
        } else if let Some(c) = n.as_call_node() {
            *exprs += 1;
            *calls += 1;
            if let Some(r) = c.receiver() {
                count_node(&r, exprs, calls);
            }
            if let Some(a) = c.arguments() {
                count(&a.arguments(), exprs, calls);
            }
        }
    }

    #[test]
    fn every_expression_has_a_type_and_every_call_a_resolution() {
        let (r, exprs, calls) = checked("puts 1 + 2 * 3\n(4 - 5) * -6\nputs((7))\n");
        assert_eq!(r.table.node_types.len(), exprs);
        assert_eq!(r.table.calls.len(), calls);
    }

    #[test]
    fn puts_is_nil_and_arithmetic_is_integer() {
        let (r, _, _) = checked("puts 1 + 2");
        let outer = NodeId { start: 0, end: 10 };
        let sum = NodeId { start: 5, end: 10 };
        assert_eq!(r.table.node_types[&outer], Ty::Nil);
        assert_eq!(r.table.node_types[&sum], Ty::Int);
        assert_eq!(r.table.calls[&outer].method, MethodId::KERNEL_PUTS);
        assert_eq!(r.table.calls[&sum].method, MethodId::INTEGER_ADD);
    }

    #[test]
    fn nil_is_not_an_integer() {
        assert_eq!(
            messages("puts 1\n1 + puts(2)\n"),
            ["a.rb:2:5: error: type mismatch: `+` expects Integer, got nil"]
        );
    }

    #[test]
    fn nil_has_no_arithmetic() {
        assert_eq!(
            messages("puts(1) + 2"),
            ["a.rb:1:1: error: undefined method `+` for nil"]
        );
    }

    #[test]
    fn wrong_argument_count_is_rejected_before_typing() {
        assert_eq!(
            messages("puts 1, 2"),
            ["a.rb:1:1: error: `puts` takes exactly one argument"]
        );
    }

    #[test]
    fn block_is_rejected_before_typing() {
        assert_eq!(
            messages("puts(1) { }"),
            ["a.rb:1:1: error: blocks are not supported"]
        );
    }

    #[test]
    fn unknown_method_is_rejected_before_typing() {
        assert_eq!(
            messages("foo 1"),
            ["a.rb:1:1: error: unsupported method call `foo`"]
        );
    }

    #[test]
    fn parentheses_are_transparent() {
        let (r, _, _) = checked("(1 + 2)");
        assert!(
            !r.table
                .node_types
                .contains_key(&NodeId { start: 0, end: 7 })
        );
        assert_eq!(r.table.node_types[&NodeId { start: 1, end: 6 }], Ty::Int);
    }
}
