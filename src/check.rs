use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use ruby_prism::{CallNode, Node, StatementsNode, Visit};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::diag::Diagnostic;
use crate::front::{self, SourceUnit};
use crate::mir::RuntimeFn;
use crate::types::{Env, FnSig, MethodDecl, Ty};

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
    pub const INTEGER_DIV: MethodId = MethodId(4);
    pub const INTEGER_MOD: MethodId = MethodId(5);
    pub const INTEGER_LT: MethodId = MethodId(6);
    pub const INTEGER_LE: MethodId = MethodId(7);
    pub const INTEGER_GT: MethodId = MethodId(8);
    pub const INTEGER_GE: MethodId = MethodId(9);
    pub const INTEGER_EQ: MethodId = MethodId(10);
    pub const INTEGER_NE: MethodId = MethodId(11);
    pub const INTEGER_NEG: MethodId = MethodId(12);
    pub const BOOL_NOT: MethodId = MethodId(13);
    pub const STRING_CONCAT: MethodId = MethodId(14);
    pub const STRING_EQ: MethodId = MethodId(15);
    pub const STRING_NE: MethodId = MethodId(16);
    pub const STRING_LENGTH: MethodId = MethodId(17);
    pub const INTEGER_TO_S: MethodId = MethodId(18);

    const FIRST_DEF: u32 = 1 << 16;

    pub fn def(index: usize) -> Self {
        MethodId(Self::FIRST_DEF + index as u32)
    }

    pub fn def_index(self) -> Option<usize> {
        self.0.checked_sub(Self::FIRST_DEF).map(|i| i as usize)
    }
}

pub const PUTS_INT: u32 = 0;
pub const PUTS_BOOL: u32 = 1;
pub const PUTS_STRING: u32 = 2;

// Not looked up in RBS: loading lands in C2.
// Not an `FnSig`: built-ins take at most one argument, and `Sigs` shares one
// allocation per shape.
pub struct Builtin {
    pub receiver: Option<Ty>,
    pub name: &'static str,
    pub param: Option<Ty>,
    pub ret: Ty,
    pub method: MethodId,
    pub overload: u32,
    pub runtime: Option<RuntimeFn>,
}

const fn builtin_row(
    receiver: Option<Ty>,
    name: &'static str,
    param: Option<Ty>,
    ret: Ty,
    method: MethodId,
    runtime: Option<RuntimeFn>,
) -> Builtin {
    Builtin {
        receiver,
        name,
        param,
        ret,
        method,
        overload: 0,
        runtime,
    }
}

const fn int_op(name: &'static str, method: MethodId, ret: Ty) -> Builtin {
    builtin_row(Some(Ty::Int), name, Some(Ty::Int), ret, method, None)
}

const fn unary(
    receiver: Ty,
    name: &'static str,
    method: MethodId,
    ret: Ty,
    runtime: Option<RuntimeFn>,
) -> Builtin {
    builtin_row(Some(receiver), name, None, ret, method, runtime)
}

const fn string_op(name: &'static str, method: MethodId, ret: Ty, runtime: RuntimeFn) -> Builtin {
    builtin_row(
        Some(Ty::String),
        name,
        Some(Ty::String),
        ret,
        method,
        Some(runtime),
    )
}

const fn puts(param: Ty, overload: u32, runtime: RuntimeFn) -> Builtin {
    Builtin {
        receiver: None,
        name: "puts",
        param: Some(param),
        ret: Ty::Nil,
        method: MethodId::KERNEL_PUTS,
        overload,
        runtime: Some(runtime),
    }
}

const BUILTINS: &[Builtin] = &[
    int_op("+", MethodId::INTEGER_ADD, Ty::Int),
    int_op("-", MethodId::INTEGER_SUB, Ty::Int),
    int_op("*", MethodId::INTEGER_MUL, Ty::Int),
    int_op("/", MethodId::INTEGER_DIV, Ty::Int),
    int_op("%", MethodId::INTEGER_MOD, Ty::Int),
    int_op("<", MethodId::INTEGER_LT, Ty::Bool),
    int_op("<=", MethodId::INTEGER_LE, Ty::Bool),
    int_op(">", MethodId::INTEGER_GT, Ty::Bool),
    int_op(">=", MethodId::INTEGER_GE, Ty::Bool),
    int_op("==", MethodId::INTEGER_EQ, Ty::Bool),
    int_op("!=", MethodId::INTEGER_NE, Ty::Bool),
    unary(Ty::Int, "-@", MethodId::INTEGER_NEG, Ty::Int, None),
    unary(Ty::Bool, "!", MethodId::BOOL_NOT, Ty::Bool, None),
    unary(
        Ty::Int,
        "to_s",
        MethodId::INTEGER_TO_S,
        Ty::String,
        Some(RuntimeFn::IntToS),
    ),
    string_op(
        "+",
        MethodId::STRING_CONCAT,
        Ty::String,
        RuntimeFn::StrConcat,
    ),
    string_op("==", MethodId::STRING_EQ, Ty::Bool, RuntimeFn::StrEq),
    string_op("!=", MethodId::STRING_NE, Ty::Bool, RuntimeFn::StrEq),
    unary(
        Ty::String,
        "length",
        MethodId::STRING_LENGTH,
        Ty::Int,
        Some(RuntimeFn::StrLength),
    ),
    unary(
        Ty::String,
        "size",
        MethodId::STRING_LENGTH,
        Ty::Int,
        Some(RuntimeFn::StrLength),
    ),
    puts(Ty::Int, PUTS_INT, RuntimeFn::PutsI64),
    puts(Ty::Bool, PUTS_BOOL, RuntimeFn::PutsBool),
    puts(Ty::String, PUTS_STRING, RuntimeFn::PutsStr),
];

pub fn arity(name: &str) -> Option<(bool, usize)> {
    static ARITIES: LazyLock<HashMap<&'static str, (bool, usize)>> = LazyLock::new(|| {
        let mut m = HashMap::new();
        for b in BUILTINS {
            m.entry(b.name)
                .or_insert((b.receiver.is_some(), usize::from(b.param.is_some())));
        }
        m
    });
    ARITIES.get(name).copied()
}

pub fn builtin_for(method: MethodId, overload: u32) -> Option<&'static Builtin> {
    BUILTINS
        .iter()
        .find(|b| b.method == method && b.overload == overload)
}

fn builtin(receiver: Option<&Ty>, name: &str, arg: Option<&Ty>) -> Option<&'static Builtin> {
    let mut rows = BUILTINS
        .iter()
        .filter(|b| b.name == name && b.receiver.as_ref() == receiver);
    if receiver.is_none() && name == "puts" {
        return rows
            .clone()
            .find(|b| b.param.as_ref() == arg)
            .or_else(|| rows.next());
    }
    rows.next()
}

#[derive(Default)]
struct Sigs(Vec<Rc<FnSig>>);

impl Sigs {
    fn get(&mut self, param: Option<Ty>, ret: Ty) -> Rc<FnSig> {
        let found = self
            .0
            .iter()
            .find(|s| s.params == param.as_slice() && s.ret == ret);
        if let Some(s) = found {
            return Rc::clone(s);
        }
        let sig = Rc::new(FnSig {
            params: param.into_iter().collect(),
            ret,
        });
        self.0.push(Rc::clone(&sig));
        sig
    }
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

#[derive(Debug, Clone)]
pub struct DefInfo {
    pub name: String,
    pub decl: MethodDecl,
    pub node: NodeId,
}

#[derive(Debug, Default)]
pub struct TypeTable {
    pub defs: Vec<DefInfo>,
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
pub fn check_unit(unit: &SourceUnit<'_>, env: &Env) -> Result<Checked, Vec<Diagnostic>> {
    let mut cx = Checker {
        unit,
        env,
        checked: Checked::default(),
        diagnostics: Vec::new(),
        locals: Locals::default(),
        scratch: Vec::new(),
        sigs: Sigs::default(),
        reachable: true,
        method: None,
        defs: FxHashMap::default(),
        latest: Vec::new(),
    };
    cx.diagnostics = front::validate(unit);
    if !cx.diagnostics.is_empty() {
        return Err(cx.diagnostics);
    }
    cx.collect_defs();
    for stmt in &unit.statements() {
        match stmt.as_def_node() {
            Some(def) => cx.def(&stmt, &def),
            None => {
                cx.expr(&stmt, false);
            }
        }
    }
    if cx.diagnostics.is_empty() {
        Ok(cx.checked)
    } else {
        Err(cx.diagnostics)
    }
}

// Not flow-sensitive types yet: joining differing types needs unions.
#[derive(Default)]
struct Locals {
    index: FxHashMap<Box<[u8]>, usize>,
    types: Vec<Option<Ty>>,
    defined: Vec<bool>,
}

struct Checker<'a, 'u> {
    unit: &'a SourceUnit<'u>,
    env: &'a Env,
    checked: Checked,
    diagnostics: Vec<Diagnostic>,
    locals: Locals,
    scratch: Vec<Vec<bool>>,
    sigs: Sigs,
    reachable: bool,
    method: Option<MethodDecl>,
    defs: FxHashMap<String, (usize, u32)>,
    latest: Vec<usize>,
}

#[derive(Default)]
struct Callees<'pr>(Vec<&'pr [u8]>);

impl<'pr> Visit<'pr> for Callees<'pr> {
    fn visit_call_node(&mut self, node: &CallNode<'pr>) {
        if node.receiver().is_none() {
            self.0.push(node.name().as_slice());
        }
        ruby_prism::visit_call_node(self, node);
    }
}

// Not an overwrite: a colliding key would hand codegen another node's entry.
fn record<V>(map: &mut FxHashMap<NodeId, V>, node: &Node<'_>, value: V) {
    let id = NodeId::of(node);
    let previous = map.insert(id, value);
    assert!(previous.is_none(), "NodeId collision at {id:?}");
}

impl Checker<'_, '_> {
    fn collect_defs(&mut self) {
        let mut called = Vec::new();
        for stmt in &self.unit.statements() {
            let Some(def) = stmt.as_def_node() else {
                continue;
            };
            let name = String::from_utf8_lossy(def.name().as_slice()).into_owned();
            if self.defs.contains_key(&name) {
                self.error::<()>(&stmt, format!("`{name}` is defined twice"));
                continue;
            }
            let Some(decl) = self.env.object_methods.get(&name) else {
                let msg = format!(
                    "`{name}` has no RBS declaration; declare it in `class Object` under sig/"
                );
                self.error::<()>(&stmt, msg);
                continue;
            };
            let params = def.parameters().map_or(0, |p| p.requireds().len());
            if params != decl.sig.params.len() {
                let msg = format!(
                    "`{name}` takes {} parameters as declared at {}, but defines {params}",
                    decl.sig.params.len(),
                    decl.site
                );
                self.error::<()>(&stmt, msg);
                continue;
            }
            let node = NodeId::of(&stmt);
            self.defs
                .insert(name.clone(), (self.checked.table.defs.len(), node.start));
            self.checked.table.defs.push(DefInfo {
                name,
                decl: decl.clone(),
                node,
            });
            let mut callees = Callees::default();
            if let Some(body) = def.body() {
                callees.visit(&body);
            }
            called.push(callees.0);
        }
        let callees: Vec<SmallVec<[usize; 4]>> = called
            .iter()
            .map(|names| {
                let mut ids: SmallVec<[usize; 4]> = names
                    .iter()
                    .filter_map(|n| self.defs.get(&*String::from_utf8_lossy(n)))
                    .map(|&(i, _)| i)
                    .collect();
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .collect();
        let defs = &self.checked.table.defs;
        let mut seen = vec![false; defs.len()];
        let mut stack = Vec::new();
        self.latest = (0..defs.len())
            .map(|root| {
                seen.fill(false);
                seen[root] = true;
                stack.push(root);
                let mut late = root;
                while let Some(i) = stack.pop() {
                    if defs[i].node.start > defs[late].node.start {
                        late = i;
                    }
                    for &j in &callees[i] {
                        if !std::mem::replace(&mut seen[j], true) {
                            stack.push(j);
                        }
                    }
                }
                late
            })
            .collect();
    }

    fn def(&mut self, node: &Node<'_>, def: &ruby_prism::DefNode<'_>) {
        let name = String::from_utf8_lossy(def.name().as_slice());
        let Some(&(index, start)) = self.defs.get(&*name) else {
            return;
        };
        if start != NodeId::of(node).start {
            return;
        }
        let decl = self.checked.table.defs[index].decl.clone();
        let outer = (std::mem::take(&mut self.locals), self.reachable);
        let params = def.parameters().map(|p| p.requireds());
        for (p, ty) in params.iter().flat_map(|p| p.iter()).zip(&decl.sig.params) {
            let p = p.as_required_parameter_node().expect("validated parameter");
            self.assign(node, p.name().as_slice(), Some(ty.clone()));
        }
        self.method = Some(decl.clone());
        let body = def.body().and_then(|b| b.as_statements_node());
        let ty = self.statements(body, !decl.void);
        if let Some(ty) = ty.filter(|ty| self.reachable && !decl.void && ty != &decl.sig.ret) {
            let msg = format!(
                "`{name}` must return {} as declared at {}, but returns {}",
                ruby_name(&decl.sig.ret),
                decl.site,
                ruby_name(&ty)
            );
            self.error::<()>(node, msg);
        }
        self.method = None;
        (self.locals, self.reachable) = outer;
    }

    fn return_(&mut self, node: &Node<'_>, ret: &ruby_prism::ReturnNode<'_>) -> Option<Ty> {
        let arg = ret.arguments().and_then(|a| a.arguments().first());
        let ty = match &arg {
            Some(a) => self.expr(a, true),
            None => Some(Ty::Nil),
        };
        let decl = self
            .method
            .clone()
            .expect("validated `return` is inside a method");
        if let Some(ty) = ty.filter(|ty| !decl.void && ty != &decl.sig.ret) {
            let msg = format!(
                "must return {} as declared at {}, got {}",
                ruby_name(&decl.sig.ret),
                decl.site,
                ruby_name(&ty)
            );
            self.error::<()>(node, msg);
        }
        self.reachable = false;
        Some(Ty::Nil)
    }

    // Not a fallback type after an error: that would report one mistake many times.
    fn expr(&mut self, node: &Node<'_>, used: bool) -> Option<Ty> {
        let ty = if node.as_integer_node().is_some() {
            Ty::Int
        } else if node.as_true_node().is_some() || node.as_false_node().is_some() {
            Ty::Bool
        } else if node.as_nil_node().is_some() {
            Ty::Nil
        } else if node.as_string_node().is_some() {
            Ty::String
        } else if let Some(string) = node.as_interpolated_string_node() {
            let mut ok = true;
            for part in &string.parts() {
                let embedded = part
                    .as_embedded_statements_node()
                    .and_then(|e| e.statements())
                    .and_then(|s| s.body().first());
                match embedded.map(|e| (self.expr(&e, true), e)) {
                    None => {}
                    Some((Some(Ty::Int | Ty::String), _)) => {}
                    Some((Some(ty), e)) => {
                        let msg = format!("cannot interpolate {} yet", ruby_name(&ty));
                        ok = self.error::<()>(&e, msg).is_some();
                    }
                    Some((None, _)) => ok = false,
                }
            }
            if !ok {
                return None;
            }
            Ty::String
        } else if let Some(paren) = node.as_parentheses_node() {
            let inner = front::inner(&paren).expect("validated");
            return self.expr(&inner, used);
        } else if let Some(r) = node.as_local_variable_read_node() {
            self.read(node, r.name().as_slice())?
        } else if let Some(w) = node.as_local_variable_write_node() {
            let ty = self.expr(&w.value(), true);
            self.assign(node, w.name().as_slice(), ty)?
        } else if let Some(w) = node.as_local_variable_operator_write_node() {
            let name = w.name().as_slice();
            let receiver = self.read(node, name);
            let op = String::from_utf8_lossy(w.binary_operator().as_slice());
            let ty = match receiver {
                Some(r) => self.call(node, &op, Some(r), &[w.value()], true),
                None => None,
            };
            self.assign(node, name, ty)?
        } else if let Some(n) = node.as_and_node() {
            self.logical(&n.left(), &n.right())?
        } else if let Some(n) = node.as_or_node() {
            self.logical(&n.left(), &n.right())?
        } else if let Some(n) = node.as_if_node() {
            let ok = self.condition(&n.predicate());
            let otherwise = n.subsequent();
            self.branches(node, ok, used, n.statements(), |cx| match otherwise {
                Some(s) => match s.as_else_node() {
                    Some(e) => cx.statements(e.statements(), used),
                    None => cx.expr(&s, used),
                },
                None => Some(Ty::Nil),
            })?
        } else if let Some(n) = node.as_unless_node() {
            let ok = self.condition(&n.predicate());
            let then_ = n.else_clause().and_then(|e| e.statements());
            self.branches(node, ok, used, then_, |cx| {
                cx.statements(n.statements(), used)
            })?
        } else if let Some(n) = node.as_while_node() {
            self.loop_(&n.predicate(), n.statements())?
        } else if let Some(n) = node.as_until_node() {
            self.loop_(&n.predicate(), n.statements())?
        } else if let Some(ret) = node.as_return_node() {
            self.return_(node, &ret)?
        } else if let Some(call) = node.as_call_node() {
            let name = String::from_utf8_lossy(call.name().as_slice());
            let receiver = match call.receiver() {
                Some(r) => Some(self.expr(&r, true)?),
                None => None,
            };
            let args: SmallVec<[Node<'_>; 1]> = call
                .arguments()
                .map(|a| a.arguments().iter().collect())
                .unwrap_or_default();
            self.call(node, &name, receiver, &args, used)?
        } else {
            unreachable!("validated")
        };
        record(&mut self.checked.table.node_types, node, ty.clone());
        Some(ty)
    }

    fn call(
        &mut self,
        node: &Node<'_>,
        name: &str,
        receiver: Option<Ty>,
        args: &[Node<'_>],
        used: bool,
    ) -> Option<Ty> {
        let mut arg_tys: SmallVec<[Option<Ty>; 1]> = SmallVec::with_capacity(args.len());
        for arg in args {
            arg_tys.push(self.expr(arg, true));
        }
        let first = arg_tys.first().cloned().flatten();
        let declared = receiver
            .is_none()
            .then(|| self.env.object_methods.get(name))
            .flatten();
        let (method, overload, sig) = if let Some(decl) = declared {
            let Some(&(index, _)) = self.defs.get(name) else {
                let msg = format!("`{name}` is declared at {} but not defined", decl.site);
                return self.error(node, msg);
            };
            // Not only the callee itself: Ruby raises when any method it
            // reaches is still undefined at the call.
            let late = self.latest[index];
            if self.method.is_none()
                && self.checked.table.defs[late].node.start > NodeId::of(node).start
            {
                let msg = if late == index {
                    format!("`{name}` is called before its definition")
                } else {
                    let late = &self.checked.table.defs[late].name;
                    format!("`{name}` calls `{late}` before its definition")
                };
                return self.error(node, msg);
            }
            if decl.void && used {
                return self.error(
                    node,
                    format!("`{name}` returns void; its value cannot be used"),
                );
            }
            (MethodId::def(index), 0, Rc::clone(&decl.sig))
        } else if let Some(b) = builtin(receiver.as_ref(), name, first.as_ref()) {
            (
                b.method,
                b.overload,
                self.sigs.get(b.param.clone(), b.ret.clone()),
            )
        } else {
            let on = receiver.map(|t| format!(" for {}", ruby_name(&t)));
            return self.error(
                node,
                format!("undefined method `{name}`{}", on.unwrap_or_default()),
            );
        };
        if args.len() != sig.params.len() {
            return self.error(node, format!("wrong number of arguments to `{name}`"));
        }
        let mut ok = true;
        for ((arg, got), want) in args.iter().zip(arg_tys).zip(&sig.params) {
            match got {
                Some(got) if &got == want => {}
                Some(got) => {
                    let msg = format!(
                        "type mismatch: `{name}` expects {}, got {}",
                        ruby_name(want),
                        ruby_name(&got)
                    );
                    self.error::<()>(arg, msg);
                    ok = false;
                }
                None => ok = false,
            }
        }
        if !ok {
            return None;
        }
        let ret = sig.ret.clone();
        let resolution = Resolution {
            method,
            overload,
            sig,
        };
        record(&mut self.checked.table.calls, node, resolution);
        Some(ret)
    }

    fn read(&mut self, node: &Node<'_>, name: &[u8]) -> Option<Ty> {
        let i = self.locals.index.get(name).copied();
        let Some(i) = i.filter(|&i| self.locals.defined.get(i).copied().unwrap_or(false)) else {
            let name = String::from_utf8_lossy(name);
            return self.error(
                node,
                format!("`{name}` is not assigned on every path here, so it may be nil"),
            );
        };
        self.locals.types[i].clone()
    }

    fn assign(&mut self, node: &Node<'_>, name: &[u8], ty: Option<Ty>) -> Option<Ty> {
        let i = match self.locals.index.get(name) {
            Some(&i) => i,
            None => {
                let i = self.locals.types.len();
                self.locals.index.insert(name.into(), i);
                self.locals.types.push(ty.clone());
                i
            }
        };
        if self.locals.defined.len() <= i {
            self.locals.defined.resize(i + 1, false);
        }
        self.locals.defined[i] = true;
        let ty = ty?;
        match &self.locals.types[i] {
            Some(old) if old != &ty => {
                let msg = format!(
                    "`{}` holds {}; cannot assign {}",
                    String::from_utf8_lossy(name),
                    ruby_name(old),
                    ruby_name(&ty)
                );
                self.error(node, msg)
            }
            _ => Some(ty),
        }
    }

    fn statements(&mut self, stmts: Option<StatementsNode<'_>>, used: bool) -> Option<Ty> {
        let Some(stmts) = stmts else {
            return Some(Ty::Nil);
        };
        let body = stmts.body();
        let last = body.len().saturating_sub(1);
        let mut ty = Some(Ty::Nil);
        for (i, stmt) in body.iter().enumerate() {
            ty = self.expr(&stmt, used && i == last);
        }
        ty
    }

    fn condition(&mut self, node: &Node<'_>) -> bool {
        match self.expr(node, true) {
            Some(Ty::Bool) => true,
            Some(ty) => {
                let msg = format!("condition must be bool, got {}", ruby_name(&ty));
                self.error::<()>(node, msg);
                false
            }
            None => false,
        }
    }

    // Not truthiness on any value: only `bool` is accepted, so `&&` and `||`
    // always produce `bool`.
    fn logical(&mut self, left: &Node<'_>, right: &Node<'_>) -> Option<Ty> {
        let l = self.condition(left);
        let (before, reachable) = (self.snapshot(), self.reachable);
        let r = self.condition(right);
        self.restore(before);
        self.reachable = reachable;
        (l && r).then_some(Ty::Bool)
    }

    fn branches<'pr>(
        &mut self,
        node: &Node<'_>,
        cond_ok: bool,
        used: bool,
        then_: Option<StatementsNode<'pr>>,
        else_: impl FnOnce(&mut Self) -> Option<Ty>,
    ) -> Option<Ty> {
        let (before, reachable) = (self.snapshot(), self.reachable);
        let t = self.statements(then_, used);
        let after_then = std::mem::replace(&mut self.locals.defined, before);
        let then_reached = std::mem::replace(&mut self.reachable, reachable);
        let e = else_(self);
        let else_reached = self.reachable;
        match (then_reached, else_reached) {
            (true, true) => {
                join(&mut self.locals.defined, &after_then);
                self.scratch.push(after_then);
            }
            (true, false) => self.restore(after_then),
            _ => self.scratch.push(after_then),
        }
        self.reachable = then_reached || else_reached;
        if !used {
            return cond_ok.then_some(Ty::Nil);
        }
        // Not joined with a branch that returned: its value never arrives.
        let ty = match (then_reached, else_reached) {
            (true, true) => {
                let (t, e) = (t?, e?);
                if t != e {
                    let msg = format!(
                        "branches have different types: {} and {}",
                        ruby_name(&t),
                        ruby_name(&e)
                    );
                    return self.error(node, msg);
                }
                t
            }
            (true, false) => t?,
            (false, true) => e?,
            (false, false) => Ty::Nil,
        };
        cond_ok.then_some(ty)
    }

    fn loop_(&mut self, predicate: &Node<'_>, body: Option<StatementsNode<'_>>) -> Option<Ty> {
        let ok = self.condition(predicate);
        // Not a fixed point: types never change and the body only adds
        // assignments, so the loop head sees what it saw on entry.
        let (entry, reachable) = (self.snapshot(), self.reachable);
        self.statements(body, false);
        self.restore(entry);
        self.reachable = reachable;
        ok.then_some(Ty::Nil)
    }

    fn snapshot(&mut self) -> Vec<bool> {
        let mut saved = self.scratch.pop().unwrap_or_default();
        saved.clone_from(&self.locals.defined);
        saved
    }

    fn restore(&mut self, saved: Vec<bool>) {
        let current = std::mem::replace(&mut self.locals.defined, saved);
        self.scratch.push(current);
    }

    fn error<T>(&mut self, node: &Node<'_>, message: impl Into<String>) -> Option<T> {
        self.diagnostics.push(self.unit.error(node, message));
        None
    }
}

fn join(defined: &mut Vec<bool>, other: &[bool]) {
    defined.truncate(other.len());
    for (d, &o) in defined.iter_mut().zip(other) {
        *d &= o;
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
        let r = check_unit(&unit, &Env::default());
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
            messages("1.foo"),
            ["a.rb:1:3: error: unsupported method call `foo`"]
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
