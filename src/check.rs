use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::diag::Diagnostic;
use crate::types::{FnSig, Ty};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MethodId(pub u32);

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
pub struct CheckResult {
    pub table: TypeTable,
    pub diagnostics: Vec<Diagnostic>,
    pub referenced_decls: Vec<String>,
}
