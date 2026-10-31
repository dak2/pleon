use std::fmt;

use ruby_prism::Node;
use smallvec::{SmallVec, smallvec};

use crate::check::{Checked, MethodId, NodeId, TypeTable};
use crate::front::{self, SourceUnit};
use crate::types::Repr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Value(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FuncId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuntimeFn {
    Init,
    Shutdown,
    PutsI64,
    IntegerOverflow,
}

impl RuntimeFn {
    pub const COUNT: usize = 4;

    pub fn symbol(self) -> &'static str {
        match self {
            RuntimeFn::Init => "pleon_rt_init",
            RuntimeFn::Shutdown => "pleon_rt_shutdown",
            RuntimeFn::PutsI64 => "pleon_rt_puts_i64",
            RuntimeFn::IntegerOverflow => "pleon_rt_integer_overflow",
        }
    }

    pub fn params(self) -> &'static [Repr] {
        match self {
            RuntimeFn::Init | RuntimeFn::Shutdown | RuntimeFn::IntegerOverflow => &[],
            RuntimeFn::PutsI64 => &[Repr::I64],
        }
    }

    pub fn ret(self) -> Option<Repr> {
        None
    }

    pub fn noreturn(self) -> bool {
        self == RuntimeFn::IntegerOverflow
    }

    fn name(self) -> &'static str {
        self.symbol().trim_start_matches("pleon_rt_")
    }
}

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
    CallStatic {
        dst: Option<Value>,
        func: FuncId,
        args: Args,
    },
    CallVtable {
        dst: Option<Value>,
        slot: u32,
        args: Args,
    },
    CallRuntime {
        dst: Option<Value>,
        func: RuntimeFn,
        args: Args,
    },
    Jump {
        target: BlockId,
        args: Args,
    },
    Branch {
        cond: Value,
        then_: Box<(BlockId, Args)>,
        else_: Box<(BlockId, Args)>,
    },
    Return {
        value: Option<Value>,
    },
    Unreachable,
}

pub type Args = SmallVec<[Value; 4]>;

type Edge<'a> = (BlockId, &'a [Value]);

const _: () = assert!(std::mem::size_of::<Inst>() <= 40);

impl Inst {
    pub fn is_terminator(&self) -> bool {
        matches!(
            self,
            Inst::Jump { .. } | Inst::Branch { .. } | Inst::Return { .. } | Inst::Unreachable
        )
    }

    fn dst(&self) -> Option<Value> {
        match self {
            Inst::ConstInt { dst, .. }
            | Inst::ConstFloat { dst, .. }
            | Inst::IAddOvf { dst, .. }
            | Inst::ISubOvf { dst, .. }
            | Inst::IMulOvf { dst, .. }
            | Inst::FAdd { dst, .. } => Some(*dst),
            Inst::CallStatic { dst, .. }
            | Inst::CallVtable { dst, .. }
            | Inst::CallRuntime { dst, .. } => *dst,
            Inst::Jump { .. } | Inst::Branch { .. } | Inst::Return { .. } | Inst::Unreachable => {
                None
            }
        }
    }

    fn uses(&self) -> impl Iterator<Item = Value> + '_ {
        let (first, second, head, tail): (Option<Value>, Option<Value>, &[Value], &[Value]) =
            match self {
                Inst::ConstInt { .. } | Inst::ConstFloat { .. } | Inst::Unreachable => {
                    (None, None, &[], &[])
                }
                Inst::IAddOvf { a, b, .. }
                | Inst::ISubOvf { a, b, .. }
                | Inst::IMulOvf { a, b, .. }
                | Inst::FAdd { a, b, .. } => (Some(*a), Some(*b), &[], &[]),
                Inst::CallStatic { args, .. }
                | Inst::CallVtable { args, .. }
                | Inst::CallRuntime { args, .. }
                | Inst::Jump { args, .. } => (None, None, args, &[]),
                Inst::Branch { cond, then_, else_ } => (Some(*cond), None, &then_.1, &else_.1),
                Inst::Return { value } => (*value, None, &[], &[]),
            };
        first
            .into_iter()
            .chain(second)
            .chain(head.iter().copied())
            .chain(tail.iter().copied())
    }

    fn overflow_target(&self) -> Option<BlockId> {
        match self {
            Inst::IAddOvf { on_ovf, .. }
            | Inst::ISubOvf { on_ovf, .. }
            | Inst::IMulOvf { on_ovf, .. } => Some(*on_ovf),
            _ => None,
        }
    }

    pub fn successors(&self) -> impl Iterator<Item = (BlockId, &[Value])> {
        let (first, second): (Option<Edge>, Option<Edge>) =
            if let Some(on_ovf) = self.overflow_target() {
                (Some((on_ovf, &[])), None)
            } else {
                match self {
                    Inst::Jump { target, args } => (Some((*target, args)), None),
                    Inst::Branch { then_, else_, .. } => {
                        (Some((then_.0, &then_.1)), Some((else_.0, &else_.1)))
                    }
                    _ => (None, None),
                }
            };
        first.into_iter().chain(second)
    }
}

#[derive(Debug, Default)]
pub struct Block {
    pub params: Args,
    pub insts: Vec<Inst>,
}

#[derive(Debug, Default)]
pub struct Function {
    pub name: String,
    pub blocks: Vec<Block>,
    pub value_reprs: Vec<Repr>,
    pub ret: Option<Repr>,
}

impl Function {
    pub fn new(name: impl Into<String>) -> Self {
        Function {
            name: name.into(),
            blocks: vec![Block::default()],
            ..Function::default()
        }
    }

    pub fn new_value(&mut self, repr: Repr) -> Value {
        self.value_reprs.push(repr);
        Value(self.value_reprs.len() as u32 - 1)
    }

    pub fn new_block(&mut self) -> BlockId {
        self.blocks.push(Block::default());
        BlockId(self.blocks.len() as u32 - 1)
    }

    pub fn block_mut(&mut self, id: BlockId) -> &mut Block {
        &mut self.blocks[id.0 as usize]
    }

    pub fn params(&self) -> &[Value] {
        &self.blocks[0].params
    }

    pub fn repr(&self, v: Value) -> Repr {
        self.value_reprs[v.0 as usize]
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_inner()
            .map_err(|msg| format!("{}: {msg}", self.name))
    }

    fn validate_inner(&self) -> Result<(), String> {
        if self.blocks.is_empty() {
            return Err("no blocks".into());
        }
        self.validate_shape()?;
        self.validate_dominance()
    }

    fn known(&self, v: Value) -> Result<Repr, String> {
        self.value_reprs
            .get(v.0 as usize)
            .copied()
            .ok_or_else(|| format!("{v} has no repr"))
    }

    fn operand(&self, v: Value, want: Repr) -> Result<(), String> {
        match self.known(v)? {
            r if r == want => Ok(()),
            r => Err(format!("{v} is {r:?}, expected {want:?}")),
        }
    }

    fn validate_shape(&self) -> Result<(), String> {
        let mut defined = vec![false; self.value_reprs.len()];
        let define = |defined: &mut [bool], v: Value| {
            self.known(v)?;
            if std::mem::replace(&mut defined[v.0 as usize], true) {
                Err(format!("{v} defined twice"))
            } else {
                Ok(())
            }
        };
        for p in self.blocks.iter().flat_map(|b| &b.params) {
            define(&mut defined, *p)?;
        }
        for (i, block) in self.blocks.iter().enumerate() {
            let b = BlockId(i as u32);
            match block.insts.last() {
                Some(last) if last.is_terminator() => {}
                _ => return Err(format!("{b} does not end in a terminator")),
            }
            for (j, inst) in block.insts.iter().enumerate() {
                if inst.is_terminator() && j + 1 != block.insts.len() {
                    return Err(format!("{b} has a terminator before its end"));
                }
                for u in inst.uses() {
                    if self.known(u)? == Repr::None {
                        return Err(format!("{u} has no run-time representation"));
                    }
                }
                for (target, args) in inst.successors() {
                    let Some(t) = self.blocks.get(target.0 as usize) else {
                        return Err(format!("{b} jumps to missing {target}"));
                    };
                    if target.0 == 0 {
                        return Err(format!("{b} jumps to the entry block"));
                    }
                    // Not every param: like function params, those without a
                    // run-time representation take no argument.
                    let mut runtime_params = 0;
                    for &p in &t.params {
                        runtime_params += usize::from(self.known(p)? != Repr::None);
                    }
                    if runtime_params != args.len() {
                        return Err(format!("{b} passes {} args to {target}", args.len()));
                    }
                    let reprs = t.params.iter().map(|&p| self.repr(p));
                    for (r, &a) in reprs.filter(|&r| r != Repr::None).zip(args) {
                        self.operand(a, r)?;
                    }
                }
                if let Inst::Branch { then_, else_, .. } = inst {
                    if then_.0 == else_.0 && then_.1 != else_.1 {
                        return Err(format!("{b} branches to {} with different args", then_.0));
                    }
                }
                self.validate_types(inst)?;
                if let Inst::CallRuntime { func, .. } = inst {
                    if func.noreturn() && !matches!(block.insts.get(j + 1), Some(Inst::Unreachable))
                    {
                        return Err(format!(
                            "{b}: {} is not followed by unreachable",
                            func.name()
                        ));
                    }
                }
                if let Some(d) = inst.dst() {
                    define(&mut defined, d)?;
                }
            }
        }
        Ok(())
    }

    fn validate_types(&self, inst: &Inst) -> Result<(), String> {
        match inst {
            Inst::ConstInt { dst, .. } => self.operand(*dst, Repr::I64),
            Inst::ConstFloat { dst, .. } => self.operand(*dst, Repr::F64),
            Inst::IAddOvf { dst, a, b, .. }
            | Inst::ISubOvf { dst, a, b, .. }
            | Inst::IMulOvf { dst, a, b, .. } => [dst, a, b]
                .iter()
                .try_for_each(|&&v| self.operand(v, Repr::I64)),
            Inst::FAdd { dst, a, b } => [dst, a, b]
                .iter()
                .try_for_each(|&&v| self.operand(v, Repr::F64)),
            Inst::CallRuntime { dst, func, args } => {
                if args.len() != func.params().len() {
                    return Err(format!(
                        "{} takes {} args",
                        func.name(),
                        func.params().len()
                    ));
                }
                for (&a, &r) in args.iter().zip(func.params()) {
                    self.operand(a, r)?;
                }
                match (dst, func.ret()) {
                    (None, None) => Ok(()),
                    (Some(d), Some(r)) => self.operand(*d, r),
                    _ => Err(format!(
                        "{} result does not match its signature",
                        func.name()
                    )),
                }
            }
            Inst::Branch { cond, .. } => match self.known(*cond)? {
                Repr::I8 | Repr::I64 => Ok(()),
                r => Err(format!("{cond} is {r:?}, expected an integer condition")),
            },
            Inst::Return { value } => {
                let ret = self.ret.filter(|&r| r != Repr::None);
                match (value, ret) {
                    (Some(v), Some(r)) => self.operand(*v, r),
                    (None, None) => Ok(()),
                    _ => Err("return value does not match the function's return type".into()),
                }
            }
            Inst::CallStatic { .. }
            | Inst::CallVtable { .. }
            | Inst::Jump { .. }
            | Inst::Unreachable => Ok(()),
        }
    }

    fn validate_calls(&self, unit: &[Function]) -> Result<(), String> {
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            let Inst::CallStatic { dst, func, args } = inst else {
                continue;
            };
            let callee = unit
                .get(func.0 as usize)
                .ok_or_else(|| format!("call to missing f{}", func.0))?;
            let params =
                || (callee.params().iter().map(|&p| callee.repr(p))).filter(|&r| r != Repr::None);
            if args.len() != params().count() {
                return Err(format!("{} takes {} args", callee.name, params().count()));
            }
            for (&a, r) in args.iter().zip(params()) {
                self.operand(a, r)?;
            }
            match (dst, callee.ret.filter(|&r| r != Repr::None)) {
                (None, _) => {}
                (Some(d), Some(r)) => self.operand(*d, r)?,
                (Some(d), None) => {
                    return Err(format!(
                        "{d} assigned from {}, which returns nothing",
                        callee.name
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn reverse_postorder(&self) -> Vec<u32> {
        let edges = self.blocks.iter().enumerate().flat_map(|(i, b)| {
            b.insts
                .iter()
                .flat_map(|inst| inst.successors())
                .map(move |(t, _)| (i as u32, t.0))
        });
        reverse_postorder(&Graph::from_edges(self.blocks.len(), edges))
    }

    fn segments(&self) -> (Vec<Segment>, Vec<u32>) {
        let mut segments = Vec::with_capacity(self.blocks.len());
        let mut first = Vec::with_capacity(self.blocks.len());
        for (i, block) in self.blocks.iter().enumerate() {
            first.push(segments.len() as u32);
            let mut start = 0;
            for (j, inst) in block.insts.iter().enumerate() {
                if inst.overflow_target().is_some() || j + 1 == block.insts.len() {
                    segments.push(Segment {
                        block: i as u32,
                        start,
                        end: j as u32 + 1,
                    });
                    start = j as u32 + 1;
                }
            }
        }
        (segments, first)
    }

    fn validate_dominance(&self) -> Result<(), String> {
        let (segments, first) = self.segments();
        let edges = segments.iter().enumerate().flat_map(|(idx, seg)| {
            let last = &self.blocks[seg.block as usize].insts[seg.end as usize - 1];
            let targets: SmallVec<[u32; 2]> = match last.overflow_target() {
                Some(t) => smallvec![first[t.0 as usize], idx as u32 + 1],
                None => last
                    .successors()
                    .map(|(t, _)| first[t.0 as usize])
                    .collect(),
            };
            targets.into_iter().map(move |t| (idx as u32, t))
        });
        let dom = Dominators::cooper_harvey_kennedy(&Graph::from_edges(segments.len(), edges));

        let mut def_site: Vec<Option<(u32, i32)>> = vec![None; self.value_reprs.len()];
        for (i, block) in self.blocks.iter().enumerate() {
            for &p in &block.params {
                def_site[p.0 as usize] = Some((first[i], -1));
            }
        }
        for (idx, seg) in segments.iter().enumerate() {
            let idx = idx as u32;
            for j in seg.insts() {
                let inst = &self.blocks[seg.block as usize].insts[j];
                if let Some(d) = inst.dst() {
                    // Not at the instruction: the overflow edge leaves before the result exists.
                    let site = if inst.overflow_target().is_some() {
                        (idx + 1, -1)
                    } else {
                        (idx, j as i32)
                    };
                    def_site[d.0 as usize] = Some(site);
                }
            }
        }
        for (idx, seg) in segments
            .iter()
            .enumerate()
            .filter(|&(n, _)| dom.reachable(n as u32))
        {
            let idx = idx as u32;
            for j in seg.insts() {
                for u in self.blocks[seg.block as usize].insts[j].uses() {
                    let visible = def_site[u.0 as usize].is_some_and(|(site, pos)| {
                        if site == idx {
                            pos < j as i32
                        } else {
                            dom.dominates(site, idx)
                        }
                    });
                    if !visible {
                        return Err(format!(
                            "{u} used before definition in {}",
                            BlockId(seg.block)
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

pub fn validate_unit(funcs: &[Function]) -> Result<(), String> {
    funcs.iter().try_for_each(Function::validate)?;
    funcs.iter().try_for_each(|f| {
        f.validate_calls(funcs)
            .map_err(|msg| format!("{}: {msg}", f.name))
    })
}

// Not a Vec per node: validation runs on every function, and each
// overflow-checked op adds a node.
struct Graph {
    offsets: Vec<u32>,
    targets: Vec<u32>,
}

impl Graph {
    fn from_edges(nodes: usize, edges: impl Iterator<Item = (u32, u32)>) -> Self {
        let edges: Vec<_> = edges.collect();
        let mut offsets = vec![0; nodes + 1];
        for &(from, _) in &edges {
            offsets[from as usize + 1] += 1;
        }
        for i in 0..nodes {
            offsets[i + 1] += offsets[i];
        }
        let mut next = offsets.clone();
        let mut targets = vec![0; edges.len()];
        for &(from, to) in &edges {
            targets[next[from as usize] as usize] = to;
            next[from as usize] += 1;
        }
        Graph { offsets, targets }
    }

    fn len(&self) -> usize {
        self.offsets.len() - 1
    }

    fn edges(&self, node: u32) -> &[u32] {
        let node = node as usize;
        &self.targets[self.offsets[node] as usize..self.offsets[node + 1] as usize]
    }
}

fn reverse_postorder(successors: &Graph) -> Vec<u32> {
    let mut seen = vec![false; successors.len()];
    let mut order = Vec::with_capacity(successors.len());
    let mut stack = vec![(0, 0)];
    seen[0] = true;
    while let Some((node, next)) = stack.last_mut() {
        let node = *node;
        match successors.edges(node).get(*next) {
            Some(&s) => {
                *next += 1;
                if !std::mem::replace(&mut seen[s as usize], true) {
                    stack.push((s, 0));
                }
            }
            None => {
                order.push(node);
                stack.pop();
            }
        }
    }
    order.reverse();
    order
}

// Not per-node dominator sets: those take quadratic memory, and every
// overflow-checked op adds a node.
struct Dominators {
    enter: Vec<u32>,
    exit: Vec<u32>,
}

impl Dominators {
    const UNREACHED: u32 = u32::MAX;

    fn cooper_harvey_kennedy(successors: &Graph) -> Self {
        let n = successors.len();
        let order = reverse_postorder(successors);
        let mut rank = vec![Self::UNREACHED; n];
        for (i, &node) in order.iter().enumerate() {
            rank[node as usize] = i as u32;
        }
        let predecessors = Graph::from_edges(
            n,
            order
                .iter()
                .flat_map(|&p| successors.edges(p).iter().map(move |&s| (s, p))),
        );

        let mut idom = vec![Self::UNREACHED; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &node in &order[1..] {
                // Not ascending rank: in a long chain every intersect would walk back to its head.
                let next = predecessors
                    .edges(node)
                    .iter()
                    .rev()
                    .copied()
                    .filter(|&p| idom[p as usize] != Self::UNREACHED)
                    .reduce(|a, b| Self::intersect(&idom, &rank, a, b))
                    .unwrap_or(Self::UNREACHED);
                if next != idom[node as usize] {
                    idom[node as usize] = next;
                    changed = true;
                }
            }
        }

        let children = Graph::from_edges(
            n,
            order[1..].iter().map(|&node| (idom[node as usize], node)),
        );
        let mut enter = vec![Self::UNREACHED; n];
        let mut exit = vec![Self::UNREACHED; n];
        let mut clock = 0;
        enter[0] = clock;
        let mut stack = vec![(0, 0)];
        while let Some((node, next)) = stack.last_mut() {
            let node = *node;
            match children.edges(node).get(*next) {
                Some(&child) => {
                    *next += 1;
                    clock += 1;
                    enter[child as usize] = clock;
                    stack.push((child, 0));
                }
                None => {
                    exit[node as usize] = clock;
                    stack.pop();
                }
            }
        }
        Dominators { enter, exit }
    }

    fn intersect(idom: &[u32], rank: &[u32], mut a: u32, mut b: u32) -> u32 {
        while a != b {
            while rank[a as usize] > rank[b as usize] {
                a = idom[a as usize];
            }
            while rank[b as usize] > rank[a as usize] {
                b = idom[b as usize];
            }
        }
        a
    }

    fn reachable(&self, node: u32) -> bool {
        self.enter[node as usize] != Self::UNREACHED
    }

    fn dominates(&self, a: u32, b: u32) -> bool {
        self.reachable(a)
            && self.reachable(b)
            && self.enter[a as usize] <= self.enter[b as usize]
            && self.exit[b as usize] <= self.exit[a as usize]
    }
}

struct Segment {
    block: u32,
    start: u32,
    end: u32,
}

impl Segment {
    fn insts(&self) -> std::ops::Range<usize> {
        self.start as usize..self.end as usize
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "b{}", self.0)
    }
}

fn list(f: &mut fmt::Formatter<'_>, vs: &[Value]) -> fmt::Result {
    for (i, v) in vs.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{v}")?;
    }
    Ok(())
}

fn target(f: &mut fmt::Formatter<'_>, b: BlockId, args: &[Value]) -> fmt::Result {
    if args.is_empty() {
        write!(f, "{b}")
    } else {
        write!(f, "{b}(")?;
        list(f, args)?;
        f.write_str(")")
    }
}

impl fmt::Display for Inst {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(d) = self.dst() {
            write!(f, "{d} = ")?;
        }
        match self {
            Inst::ConstInt { val, .. } => write!(f, "const {val}"),
            Inst::ConstFloat { val, .. } => write!(f, "const {val:?}"),
            Inst::IAddOvf { a, b, on_ovf, .. } => write!(f, "iadd.ovf {a}, {b} else {on_ovf}"),
            Inst::ISubOvf { a, b, on_ovf, .. } => write!(f, "isub.ovf {a}, {b} else {on_ovf}"),
            Inst::IMulOvf { a, b, on_ovf, .. } => write!(f, "imul.ovf {a}, {b} else {on_ovf}"),
            Inst::FAdd { a, b, .. } => write!(f, "fadd {a}, {b}"),
            Inst::CallStatic { func, args, .. } => {
                write!(f, "call f{}(", func.0)?;
                list(f, args)?;
                f.write_str(")")
            }
            Inst::CallVtable { slot, args, .. } => {
                write!(f, "call.vtable [{slot}](")?;
                list(f, args)?;
                f.write_str(")")
            }
            Inst::CallRuntime { func, args, .. } => {
                write!(f, "call.runtime {}(", func.name())?;
                list(f, args)?;
                f.write_str(")")
            }
            Inst::Jump { target: t, args } => {
                write!(f, "jump ")?;
                target(f, *t, args)
            }
            Inst::Branch { cond, then_, else_ } => {
                write!(f, "br {cond}, ")?;
                target(f, then_.0, &then_.1)?;
                write!(f, ", ")?;
                target(f, else_.0, &else_.1)
            }
            Inst::Return { value: Some(v) } => write!(f, "ret {v}"),
            Inst::Return { value: None } => write!(f, "ret"),
            Inst::Unreachable => write!(f, "unreachable"),
        }
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "fn {} {{", self.name)?;
        for (i, block) in self.blocks.iter().enumerate() {
            write!(f, "{}", BlockId(i as u32))?;
            if !block.params.is_empty() {
                f.write_str("(")?;
                for (j, &p) in block.params.iter().enumerate() {
                    if j > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{p}: {:?}", self.repr(p))?;
                }
                f.write_str(")")?;
            }
            writeln!(f, ":")?;
            for inst in &block.insts {
                writeln!(f, "  {inst}")?;
            }
        }
        writeln!(f, "}}")
    }
}

// Not through HIR: with no locals or control flow it would only copy the AST.
// Not an error on untyped nodes: reaching one means an earlier stage let
// invalid code through, so panic.
pub fn lower_unit(unit: &SourceUnit<'_>, checked: &Checked, name: &str) -> Function {
    let f = Function::new(name);
    let mut cx = Lower {
        table: &checked.table,
        cur: BlockId(0),
        f,
        ovf: None,
    };
    for stmt in &unit.statements() {
        cx.expr(&stmt);
    }
    cx.push(Inst::Return { value: None });
    cx.f
}

struct Lower<'a> {
    table: &'a TypeTable,
    cur: BlockId,
    f: Function,
    ovf: Option<BlockId>,
}

impl Lower<'_> {
    fn push(&mut self, inst: Inst) {
        self.f.block_mut(self.cur).insts.push(inst);
    }

    fn value_of(&mut self, node: &Node<'_>) -> Value {
        let repr = self.table.node_types[&NodeId::of(node)].repr();
        self.f.new_value(repr)
    }

    fn ovf_block(&mut self) -> BlockId {
        if let Some(b) = self.ovf {
            return b;
        }
        let b = self.f.new_block();
        self.f.block_mut(b).insts = vec![
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::IntegerOverflow,
                args: smallvec![],
            },
            Inst::Unreachable,
        ];
        self.ovf = Some(b);
        b
    }

    fn expr(&mut self, node: &Node<'_>) -> Option<Value> {
        if let Some(int) = node.as_integer_node() {
            let val = front::integer_value(&int).expect("validated literal");
            let dst = self.value_of(node);
            self.push(Inst::ConstInt { dst, val });
            return Some(dst);
        }
        if let Some(paren) = node.as_parentheses_node() {
            return self.expr(&front::inner(&paren).expect("validated parentheses"));
        }
        let call = node.as_call_node().expect("validated expression");
        let method = self.table.calls[&NodeId::of(node)].method;
        let args = call.arguments().expect("validated call").arguments();
        let mut operands = Args::new();
        for n in call.receiver().into_iter().chain(args.iter()) {
            operands.push(self.expr(&n).expect("checked Integer operand"));
        }
        if method == MethodId::KERNEL_PUTS {
            self.push(Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: operands,
            });
            return None;
        }
        let (a, b) = (operands[0], operands[1]);
        let dst = self.value_of(node);
        let on_ovf = self.ovf_block();
        self.push(match method {
            MethodId::INTEGER_ADD => Inst::IAddOvf { dst, a, b, on_ovf },
            MethodId::INTEGER_SUB => Inst::ISubOvf { dst, a, b, on_ovf },
            MethodId::INTEGER_MUL => Inst::IMulOvf { dst, a, b, on_ovf },
            m => unreachable!("no lowering for {m:?}"),
        });
        Some(dst)
    }
}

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

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn puts_sum(name: &str, a: i64, b: i64) -> Function {
        let mut f = Function::new(name);
        let ovf = f.new_block();
        let (va, vb, sum) = (
            f.new_value(Repr::I64),
            f.new_value(Repr::I64),
            f.new_value(Repr::I64),
        );
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: va, val: a },
            Inst::ConstInt { dst: vb, val: b },
            Inst::IAddOvf {
                dst: sum,
                a: va,
                b: vb,
                on_ovf: ovf,
            },
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: smallvec![sum],
            },
            Inst::Return { value: None },
        ];
        f.block_mut(ovf).insts = vec![
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::IntegerOverflow,
                args: smallvec![],
            },
            Inst::Unreachable,
        ];
        f
    }

    #[test]
    fn lowering_matches_snapshots() {
        use crate::{check, expect};
        expect::assert_no_orphans("tests/programs", "mir");
        let failures: Vec<_> = expect::files("tests/programs", "rb")
            .iter()
            .filter_map(|rb| {
                let src = std::fs::read(rb).unwrap();
                let path = expect::rel(rb);
                let unit = front::parse(&path, &src).unwrap();
                let checked = check::check_unit(&unit).unwrap_or_else(|d| panic!("{path}: {d:?}"));
                let f = lower_unit(&unit, &checked, "main");
                f.validate().unwrap();
                expect::assert_expect(&rb.with_extension("mir"), &f.to_string()).err()
            })
            .collect();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn prints_text() {
        let f = puts_sum("main", 1, 2);
        assert_eq!(
            f.to_string(),
            "fn main {\n\
             b0:\n  v0 = const 1\n  v1 = const 2\n  v2 = iadd.ovf v0, v1 else b1\n  \
             call.runtime puts_i64(v2)\n  ret\n\
             b1:\n  call.runtime integer_overflow()\n  unreachable\n}\n"
        );
    }

    #[test]
    fn validates_well_formed() {
        assert_eq!(puts_sum("main", 1, 2).validate(), Ok(()));
    }

    #[test]
    fn rejects_overflow_result_in_overflow_block() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[1].insts.insert(
            0,
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: smallvec![Value(2)],
            },
        );
        assert!(f.validate().unwrap_err().contains("before definition"));
    }

    #[test]
    fn rejects_noreturn_call_without_unreachable() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[1].insts[1] = Inst::Return { value: None };
        assert!(f.validate().unwrap_err().contains("unreachable"));
    }

    #[test]
    fn accepts_straight_line_chain_of_overflow_ops() {
        let mut f = Function::new("chain");
        let ovf = f.new_block();
        let one = f.new_value(Repr::I64);
        let mut insts = vec![Inst::ConstInt { dst: one, val: 1 }];
        let mut acc = one;
        for _ in 0..2000 {
            let next = f.new_value(Repr::I64);
            insts.push(Inst::IAddOvf {
                dst: next,
                a: acc,
                b: one,
                on_ovf: ovf,
            });
            acc = next;
        }
        insts.push(Inst::Return { value: None });
        f.blocks[0].insts = insts;
        f.block_mut(ovf).insts = vec![Inst::Unreachable];
        assert_eq!(f.validate(), Ok(()));
    }

    #[test]
    fn rejects_use_before_definition() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[0].insts.swap(0, 2);
        assert!(f.validate().unwrap_err().contains("before definition"));
    }

    #[test]
    fn rejects_use_of_never_defined_value() {
        let mut f = Function::new("main");
        let v = f.new_value(Repr::I64);
        f.blocks[0].insts = vec![
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: smallvec![v],
            },
            Inst::Return { value: None },
        ];
        assert!(f.validate().unwrap_err().contains("before definition"));
    }

    #[test]
    fn rejects_branch_to_one_block_with_different_args() {
        let mut f = Function::new("main");
        let target = f.new_block();
        let (c, x, y, p) = (
            f.new_value(Repr::I64),
            f.new_value(Repr::I64),
            f.new_value(Repr::I64),
            f.new_value(Repr::I64),
        );
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: c, val: 1 },
            Inst::ConstInt { dst: x, val: 2 },
            Inst::ConstInt { dst: y, val: 3 },
            Inst::Branch {
                cond: c,
                then_: Box::new((target, smallvec![x])),
                else_: Box::new((target, smallvec![y])),
            },
        ];
        f.block_mut(target).params = smallvec![p];
        f.block_mut(target).insts = vec![Inst::Return { value: None }];
        assert!(f.validate().unwrap_err().contains("different args"));
    }

    pub fn defined_in_later_block_used_in_earlier_block() -> Function {
        let mut f = Function::new("later");
        let (b1, b2) = (f.new_block(), f.new_block());
        let v = f.new_value(Repr::I64);
        f.blocks[0].insts = vec![Inst::Jump {
            target: b2,
            args: smallvec![],
        }];
        f.block_mut(b2).insts = vec![
            Inst::ConstInt { dst: v, val: 1 },
            Inst::Jump {
                target: b1,
                args: smallvec![],
            },
        ];
        f.block_mut(b1).insts = vec![
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: smallvec![v],
            },
            Inst::Return { value: None },
        ];
        f
    }

    #[test]
    fn reverse_postorder_puts_dominators_first() {
        let f = defined_in_later_block_used_in_earlier_block();
        assert_eq!(f.validate(), Ok(()));
        assert_eq!(f.reverse_postorder(), vec![0, 2, 1]);
    }

    #[test]
    fn rejects_missing_terminator() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[1].insts.pop();
        assert!(f.validate().unwrap_err().contains("terminator"));
    }

    #[test]
    fn rejects_double_definition() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[0].insts[1] = Inst::ConstInt {
            dst: Value(0),
            val: 2,
        };
        assert!(f.validate().unwrap_err().contains("twice"));
    }

    #[test]
    fn rejects_use_of_value_defined_in_non_dominating_block() {
        let mut f = Function::new("main");
        let (then_, else_, join) = (f.new_block(), f.new_block(), f.new_block());
        let (c, x) = (f.new_value(Repr::I64), f.new_value(Repr::I64));
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: c, val: 1 },
            Inst::Branch {
                cond: c,
                then_: Box::new((then_, smallvec![])),
                else_: Box::new((else_, smallvec![])),
            },
        ];
        f.block_mut(then_).insts = vec![
            Inst::ConstInt { dst: x, val: 2 },
            Inst::Jump {
                target: join,
                args: smallvec![],
            },
        ];
        f.block_mut(else_).insts = vec![Inst::Jump {
            target: join,
            args: smallvec![],
        }];
        f.block_mut(join).insts = vec![
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: smallvec![x],
            },
            Inst::Return { value: None },
        ];
        assert!(f.validate().unwrap_err().contains("before definition"));
    }

    #[test]
    fn rejects_use_of_another_blocks_param() {
        let mut f = puts_sum("main", 1, 2);
        let p = f.new_value(Repr::I64);
        f.block_mut(BlockId(1)).params.push(p);
        f.blocks[0].insts[3] = Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::PutsI64,
            args: smallvec![p],
        };
        assert!(f.validate().is_err());
    }

    #[test]
    fn rejects_value_defined_after_overflow_check_in_overflow_block() {
        let mut f = puts_sum("main", 1, 2);
        let late = f.new_value(Repr::I64);
        f.blocks[0]
            .insts
            .insert(3, Inst::ConstInt { dst: late, val: 9 });
        f.block_mut(BlockId(1)).insts.insert(
            0,
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: smallvec![late],
            },
        );
        assert!(f.validate().unwrap_err().contains("before definition"));
    }

    #[test]
    fn rejects_non_integer_branch_condition() {
        let mut f = Function::new("main");
        let (t, c) = (f.new_block(), f.new_value(Repr::F64));
        f.blocks[0].insts = vec![
            Inst::ConstFloat { dst: c, val: 1.0 },
            Inst::Branch {
                cond: c,
                then_: Box::new((t, smallvec![])),
                else_: Box::new((t, smallvec![])),
            },
        ];
        f.block_mut(t).insts = vec![Inst::Return { value: None }];
        assert!(f.validate().unwrap_err().contains("condition"));
    }

    #[test]
    fn rejects_float_add_on_integers() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[0].insts[2] = Inst::FAdd {
            dst: Value(2),
            a: Value(0),
            b: Value(1),
        };
        assert!(f.validate().unwrap_err().contains("expected F64"));
    }

    #[test]
    fn rejects_jump_argument_with_wrong_repr() {
        let mut f = Function::new("main");
        let t = f.new_block();
        let (p, x) = (f.new_value(Repr::I64), f.new_value(Repr::F64));
        f.block_mut(t).params.push(p);
        f.blocks[0].insts = vec![
            Inst::ConstFloat { dst: x, val: 1.0 },
            Inst::Jump {
                target: t,
                args: smallvec![x],
            },
        ];
        f.block_mut(t).insts = vec![Inst::Return { value: None }];
        assert!(f.validate().unwrap_err().contains("expected I64"));
    }

    fn takes_i64_returns_i64() -> Function {
        let mut f = Function::new("callee");
        f.ret = Some(Repr::I64);
        let x = f.new_value(Repr::I64);
        f.blocks[0].params = smallvec![x];
        f.blocks[0].insts = vec![Inst::Return { value: Some(x) }];
        f
    }

    fn calling_callee(arg: Repr, dst: Repr) -> Function {
        let mut f = Function::new("caller");
        let (a, d) = (f.new_value(arg), f.new_value(dst));
        f.blocks[0].params = smallvec![a];
        f.blocks[0].insts = vec![
            Inst::CallStatic {
                dst: Some(d),
                func: FuncId(0),
                args: smallvec![a],
            },
            Inst::Return { value: None },
        ];
        f
    }

    #[test]
    fn accepts_static_call_matching_callee_signature() {
        let unit = [
            takes_i64_returns_i64(),
            calling_callee(Repr::I64, Repr::I64),
        ];
        assert_eq!(validate_unit(&unit), Ok(()));
    }

    #[test]
    fn rejects_static_call_argument_with_same_machine_type_but_other_repr() {
        let unit = [
            takes_i64_returns_i64(),
            calling_callee(Repr::Ptr, Repr::I64),
        ];
        assert!(validate_unit(&unit).unwrap_err().contains("expected I64"));
    }

    #[test]
    fn rejects_static_call_result_with_same_machine_type_but_other_repr() {
        let unit = [
            takes_i64_returns_i64(),
            calling_callee(Repr::I64, Repr::Tagged),
        ];
        assert!(validate_unit(&unit).unwrap_err().contains("expected I64"));
    }

    #[test]
    fn rejects_static_call_with_wrong_arg_count() {
        let mut caller = calling_callee(Repr::I64, Repr::I64);
        caller.blocks[0].insts[0] = Inst::CallStatic {
            dst: None,
            func: FuncId(0),
            args: smallvec![],
        };
        let unit = [takes_i64_returns_i64(), caller];
        assert!(validate_unit(&unit).unwrap_err().contains("takes 1 args"));
    }

    #[test]
    fn rejects_static_call_to_missing_function() {
        let mut caller = calling_callee(Repr::I64, Repr::I64);
        caller.blocks[0].insts[0] = Inst::CallStatic {
            dst: None,
            func: FuncId(1),
            args: smallvec![],
        };
        assert!(validate_unit(&[caller]).unwrap_err().contains("missing f1"));
    }

    #[test]
    fn rejects_jump_to_entry_block() {
        let mut f = Function::new("main");
        f.blocks[0].insts = vec![Inst::Jump {
            target: BlockId(0),
            args: smallvec![],
        }];
        assert!(f.validate().unwrap_err().contains("entry block"));
    }

    #[test]
    fn rejects_return_value_for_void_function() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[0].insts[4] = Inst::Return {
            value: Some(Value(2)),
        };
        assert!(f.validate().unwrap_err().contains("return value"));
    }

    #[test]
    fn rejects_missing_return_value() {
        let mut f = puts_sum("main", 1, 2);
        f.ret = Some(Repr::I64);
        assert!(f.validate().unwrap_err().contains("return value"));
    }
}
