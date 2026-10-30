//! Mid-level IR.
//!
//! Pipeline: AST + type-information table → HIR → MIR → Cranelift IR.
//! MIR is a typed SSA with block arguments. Every Ruby-specific decision
//! (dispatch strategy, boxing, overflow handling) is made explicit here so that
//! code generation stays a near one-to-one translation to Cranelift.
//!
//! Ruby-level optimizations live here because neither Cranelift nor a C compiler
//! knows that something is a Ruby block or that a value is always an Integer.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Value(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FuncId(pub u32);

#[derive(Debug, Clone, PartialEq)]
pub enum Inst {
    ConstInt {
        dst: Value,
        val: i64,
    },
    ConstFloat {
        dst: Value,
        val: f64,
    },
    /// Integer add; branches to `on_ovf` on signed overflow.
    IAddOvf {
        dst: Value,
        a: Value,
        b: Value,
        on_ovf: BlockId,
    },
    ISubOvf {
        dst: Value,
        a: Value,
        b: Value,
        on_ovf: BlockId,
    },
    IMulOvf {
        dst: Value,
        a: Value,
        b: Value,
        on_ovf: BlockId,
    },
    FAdd {
        dst: Value,
        a: Value,
        b: Value,
    },
    /// Direct call (receiver class has no subclasses, or devirtualized).
    CallStatic {
        dst: Option<Value>,
        func: FuncId,
        args: Vec<Value>,
    },
    /// Call through the vtable slot of the receiver's class.
    CallVtable {
        dst: Option<Value>,
        slot: u32,
        args: Vec<Value>,
    },
    /// Call into the runtime (`array_len`, allocation, ...).
    CallRuntime {
        dst: Option<Value>,
        name: &'static str,
        args: Vec<Value>,
    },
    Jump {
        target: BlockId,
        args: Vec<Value>,
    },
    Branch {
        cond: Value,
        then_: (BlockId, Vec<Value>),
        else_: (BlockId, Vec<Value>),
    },
    Return {
        value: Option<Value>,
    },
}

#[derive(Debug, Default)]
pub struct Block {
    pub params: Vec<Value>,
    pub insts: Vec<Inst>,
}

#[derive(Debug, Default)]
pub struct Function {
    pub name: String,
    pub blocks: Vec<Block>,
}

/// Optimization passes, in the priority order of the design document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    BlockInlining,
    Devirtualization,
    UnboxingAndMonomorphization,
    MethodInlining,
    EscapeAnalysis,
    CheckElimination,
    GeneralCleanup,
}
