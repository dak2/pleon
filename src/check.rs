//! Interface to the type-checking engine.
//!
//! The engine returns diagnostics plus a *type-information table* keyed by Prism node
//! IDs — the same idea as rustc's `TypeckResults` or Go's `types.Info`. It does
//! not build a new tree; `mir` assembles HIR from the AST and this table.

use std::collections::HashMap;

use crate::types::{FnSig, Ty};

/// A Prism node ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

/// Identifies a resolved method definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MethodId(pub u32);

/// Which rule set the engine applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// For existing Ruby code: unknown parts are tolerated.
    Lint,
    /// For compilation: constraints C1–C6 are errors and soundness rules S1–S6 apply.
    Strict,
}

/// Where a call resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub method: MethodId,
    /// Index of the chosen overload.
    pub overload: u32,
    /// Concrete signature after instantiating type arguments.
    pub sig: FnSig,
}

/// The type of a variable inside one branch after narrowing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Narrowing {
    pub variable: NodeId,
    pub ty: Ty,
}

/// The engine's output besides diagnostics.
#[derive(Debug, Default)]
pub struct TypeTable {
    /// Node → type (expressions, locals, block parameters).
    pub node_types: HashMap<NodeId, Ty>,
    /// Call → resolved method.
    pub calls: HashMap<NodeId, Resolution>,
    /// Branch → narrowed types (`if`, `case/in`, `is_a?`).
    pub narrowings: HashMap<NodeId, Vec<Narrowing>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub path: String,
    pub line: u32,
    pub column: u32,
}

/// Result of checking one compilation unit.
#[derive(Debug, Default)]
pub struct CheckResult {
    pub table: TypeTable,
    pub diagnostics: Vec<Diagnostic>,
    /// RBS declarations this unit referred to; recorded for incremental builds.
    pub referenced_decls: Vec<String>,
}

impl CheckResult {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}
