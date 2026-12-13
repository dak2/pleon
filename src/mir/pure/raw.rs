use rustc_hash::FxHashMap;

use crate::mir::{Args, BitOp, BlockId, CmpOp, FuncId, Function, Inst, Repr, Value};

// Not nil: 0 is a raw result. Outside the fixnum range, so no Integer the
// tagged body could return reads as it.
pub const GIVE_UP: i64 = i64::MIN;

// Not one raw op per tagged op: every form keeps the Integer `x` itself,
// so a tag move between forms is a rename.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    Bot,
    // Not given a form here: a constant takes the one its use needs.
    Const(i64),
    Consts,
    Word,
    Even,
    Int,
    Bool,
    Nil,
    Top,
}

use Form::*;

fn join(a: Form, b: Form) -> Form {
    match (a, b) {
        (Bot, x) | (x, Bot) => x,
        (x, y) if x == y => x,
        (Const(_) | Consts, Const(_) | Consts) => Consts,
        (Const(_) | Consts, f @ (Word | Even | Int))
        | (f @ (Word | Even | Int), Const(_) | Consts) => f,
        _ => Top,
    }
}

fn is_num(f: Form) -> bool {
    matches!(f, Word | Even | Int)
}

fn convert(c: i64, to: Form) -> Option<i64> {
    match to {
        Word if c & 1 == 1 => Some((c - 1) >> 1),
        Even if c & 1 == 0 => Some(c >> 1),
        Int => Some(c),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
}

// Not every combination: only those where the raw op on `x` is the same op,
// so the instruction is kept and only constants change.
fn arith(op: Op, a: Form, b: Form) -> Option<(Form, Form, Form)> {
    let k = |f: Form| matches!(f, Const(_));
    let c = |f: Form| match f {
        Const(c) => c,
        _ => 0,
    };
    Some(match (op, a, b) {
        (Op::Add, Word, Even) | (Op::Sub, Word, Even) => (Word, Word, Even),
        (Op::Add, Even, Word) => (Word, Even, Word),
        (Op::Add | Op::Sub, Even, Even) => (Even, Even, Even),
        (Op::Sub, Word, Word) => (Even, Word, Word),
        (Op::Add | Op::Sub | Op::Mul, Int, Int) => (Int, Int, Int),
        (Op::Add, Word, x) if k(x) && c(x) & 1 == 0 => (Word, Word, Even),
        (Op::Add, x, Word) if k(x) && c(x) & 1 == 0 => (Word, Even, Word),
        (Op::Add, Even, x) if k(x) => match c(x) & 1 {
            0 => (Even, Even, Even),
            _ => (Word, Even, Word),
        },
        (Op::Add, x, Even) if k(x) => match c(x) & 1 {
            0 => (Even, Even, Even),
            _ => (Word, Word, Even),
        },
        (Op::Sub, Word, x) if k(x) => match c(x) & 1 {
            0 => (Word, Word, Even),
            _ => (Even, Word, Word),
        },
        (Op::Sub, Even, x) if k(x) && c(x) & 1 == 0 => (Even, Even, Even),
        // Not `Int` for an even constant: the mul fast path multiplies by `2y`.
        (Op::Mul, Int, x) if k(x) && c(x) & 1 == 0 => (Even, Int, Even),
        (Op::Mul, x, Int) if k(x) && c(x) & 1 == 0 => (Even, Even, Int),
        (Op::Add | Op::Sub | Op::Mul, Int, x) if k(x) => (Int, Int, Int),
        (Op::Add | Op::Sub | Op::Mul, x, Int) if k(x) => (Int, Int, Int),
        (Op::Mul, Int, Even) => (Even, Int, Even),
        (Op::Mul, Even, Int) => (Even, Even, Int),
        (Op::Mul, Even, x) if k(x) => (Even, Even, Int),
        (Op::Mul, x, Even) if k(x) => (Even, Int, Even),
        _ => return None,
    })
}

fn bit(op: BitOp, a: Form, b: Form) -> Form {
    match (op, a, b) {
        (_, Const(x), Const(y)) => Const(match op {
            BitOp::And => x & y,
            BitOp::Or => x | y,
            BitOp::Xor => x ^ y,
            BitOp::Sar => match u32::try_from(y).ok().and_then(|s| x.checked_shr(s)) {
                Some(v) => v,
                None => return Top,
            },
        }),
        (BitOp::Xor, Word, Const(1)) | (BitOp::Xor, Const(1), Word) => Even,
        (BitOp::Xor | BitOp::Or, Even, Const(1)) | (BitOp::Xor | BitOp::Or, Const(1), Even) => Word,
        (BitOp::Or, Word, Const(1)) | (BitOp::Or, Const(1), Word) => Word,
        (BitOp::And, Word, Const(1)) | (BitOp::And, Const(1), Word) => Const(1),
        (BitOp::And, Even, Const(1)) | (BitOp::And, Const(1), Even) => Const(0),
        (BitOp::Sar, Word | Even, Const(1)) => Int,
        _ => Top,
    }
}

struct Cx<'a> {
    calls: &'a dyn Fn(FuncId) -> bool,
    forms: Vec<Form>,
}

impl Cx<'_> {
    fn of(&self, v: Value) -> Form {
        self.forms[v.0 as usize]
    }

    fn form(&self, inst: &Inst) -> Form {
        let of = |v: Value| self.of(v);
        let any_bot = inst.uses().any(|v| of(v) == Bot);
        if any_bot {
            return Bot;
        }
        match inst {
            Inst::ConstInt { val, .. } => Const(*val),
            Inst::ConstBool { .. } | Inst::BNot { .. } => Bool,
            Inst::ConstNil { .. } => Nil,
            Inst::Retag { val, .. } => match of(*val) {
                f @ (Word | Even | Int | Const(_) | Consts) => f,
                _ => Top,
            },
            Inst::IAddOvf { a, b, .. } => arith(Op::Add, of(*a), of(*b)).map_or(Top, |r| r.0),
            Inst::ISubOvf { a, b, .. } => arith(Op::Sub, of(*a), of(*b)).map_or(Top, |r| r.0),
            Inst::IMulOvf { a, b, .. } => arith(Op::Mul, of(*a), of(*b)).map_or(Top, |r| r.0),
            Inst::IBit { op, a, b, .. } => bit(*op, of(*a), of(*b)),
            Inst::ICmp { op, a, b, .. } => match (of(*a), of(*b)) {
                (x, y) if is_num(x) && (x == y || matches!(y, Const(_))) && *op != CmpOp::Ult => {
                    Bool
                }
                (Const(_), y) if is_num(y) && *op != CmpOp::Ult => Bool,
                (Const(_) | Consts, Const(_) | Consts) | (Bool, Bool) => Bool,
                _ => Top,
            },
            Inst::Select { cond, a, b, .. } if of(*cond) == Bool => match join(of(*a), of(*b)) {
                f @ (Word | Even | Int | Bool) => f,
                _ => Top,
            },
            Inst::HasBit { mask, .. } if matches!(of(*mask), Const(_) | Consts) => Bool,
            Inst::CallStatic { func, args, .. } if (self.calls)(*func) => {
                match args.iter().all(|&a| match of(a) {
                    Word => true,
                    Const(c) => c & 1 == 1,
                    _ => false,
                }) {
                    true => Word,
                    false => Top,
                }
            }
            _ => Top,
        }
    }
}

fn reached(f: &Function) -> Vec<bool> {
    let mut seen = vec![false; f.blocks.len()];
    let mut work = vec![0usize];
    while let Some(b) = work.pop() {
        if !std::mem::replace(&mut seen[b], true) {
            for inst in &f.blocks[b].insts {
                work.extend(inst.successors().map(|(t, _)| t.0 as usize));
            }
        }
    }
    seen
}

// Not a body with anything but Integer words and booleans, an op whose raw
// form differs from the tagged one, or `nsw` arithmetic: raw values may pass
// the fixnum range, where facts proven on tagged words no longer hold.
fn forms(f: &Function, live: &[bool], calls: &dyn Fn(FuncId) -> bool) -> Option<Vec<Form>> {
    let mut cx = Cx {
        calls,
        forms: vec![Bot; f.value_reprs.len()],
    };
    for &p in f.params() {
        if f.repr(p) != Repr::Tagged || !f.assume_fixnum.contains(&p) {
            return None;
        }
        cx.forms[p.0 as usize] = Word;
    }
    let mut changed = true;
    let mut rounds = 0;
    while changed {
        changed = false;
        rounds += 1;
        if rounds > 32 {
            return None;
        }
        for (bi, block) in f.blocks.iter().enumerate() {
            if !live[bi] {
                continue;
            }
            for inst in &block.insts {
                if let Some(d) = inst.dst() {
                    let new = join(cx.of(d), cx.form(inst));
                    if new == Top {
                        return None;
                    }
                    if new != cx.of(d) {
                        cx.forms[d.0 as usize] = new;
                        changed = true;
                    }
                }
                for (t, args) in inst.successors() {
                    for (&p, &a) in f.blocks[t.0 as usize].params.iter().zip(args) {
                        let new = join(cx.of(p), cx.of(a));
                        if new == Top {
                            return None;
                        }
                        if new != cx.of(p) {
                            cx.forms[p.0 as usize] = new;
                            changed = true;
                        }
                    }
                }
            }
        }
    }
    for (bi, block) in f.blocks.iter().enumerate() {
        if !live[bi] {
            continue;
        }
        for inst in &block.insts {
            if inst.dst().is_some_and(|d| cx.of(d) == Bot) {
                return None;
            }
            match inst {
                Inst::Branch { cond, .. } if cx.of(*cond) != Bool => return None,
                Inst::Return { value: Some(v) } => match cx.of(*v) {
                    Word | Nil => {}
                    Const(c) if c & 1 == 1 => {}
                    _ => return None,
                },
                Inst::Return { value: None } | Inst::CallStatic { dst: None, .. } => return None,
                // Not kept: forms only show that nil reaches a return.
                _ if inst.uses().any(|v| cx.of(v) == Nil) => return None,
                _ => {}
            }
        }
    }
    Some(cx.forms)
}

struct Rw<'a> {
    f: &'a mut Function,
    forms: Vec<Form>,
    give_up: Option<BlockId>,
    // Not a copy instruction: MIR has none, so tag moves rename their result.
    alias: FxHashMap<Value, Value>,
}

impl Rw<'_> {
    fn of(&self, v: Value) -> Form {
        self.forms.get(v.0 as usize).copied().unwrap_or(Bool)
    }

    fn konst(&mut self, out: &mut Vec<Inst>, val: i64) -> Value {
        let dst = self.f.new_value(Repr::I64);
        self.forms.push(Const(val));
        out.push(Inst::ConstInt { dst, val });
        dst
    }

    fn arg(&mut self, out: &mut Vec<Inst>, v: Value, to: Form) -> Option<Value> {
        match self.of(v) {
            Const(c) if is_num(to) => {
                let c = convert(c, to)?;
                Some(self.konst(out, c))
            }
            // Not converted: it is already the give-up word.
            Nil => Some(v),
            f if f == to || !is_num(to) => Some(v),
            _ => None,
        }
    }

    fn edge(&mut self, out: &mut Vec<Inst>, target: BlockId, args: &mut Args) -> Option<()> {
        for i in 0..args.len() {
            let p = self.f.blocks[target.0 as usize].params[i];
            let to = self.of(p);
            args[i] = self.arg(out, args[i], to)?;
        }
        Some(())
    }

    fn give_up(&mut self) -> BlockId {
        if let Some(b) = self.give_up {
            return b;
        }
        let b = self.f.new_block();
        let mut out = Vec::with_capacity(2);
        let v = self.konst(&mut out, GIVE_UP);
        out.push(Inst::Return { value: Some(v) });
        self.f.blocks[b.0 as usize].insts = out;
        self.f.cold.insert(b);
        self.give_up = Some(b);
        b
    }

    fn block(&mut self, b: usize, calls: &dyn Fn(FuncId) -> bool) -> Option<()> {
        let insts = std::mem::take(&mut self.f.blocks[b].insts);
        let mut cur = b;
        let mut out = Vec::with_capacity(insts.len());
        for mut inst in insts {
            let op = match inst {
                Inst::IAddOvf { .. } => Op::Add,
                Inst::ISubOvf { .. } => Op::Sub,
                _ => Op::Mul,
            };
            match &mut inst {
                Inst::ConstNil { dst } => {
                    inst = Inst::ConstInt {
                        dst: *dst,
                        val: GIVE_UP,
                    };
                }
                Inst::IBit { dst, a, b, .. } => match self.of(*dst) {
                    Const(c) if !matches!((self.of(*a), self.of(*b)), (Const(_), Const(_))) => {
                        inst = Inst::ConstInt { dst: *dst, val: c };
                    }
                    Const(_) | Consts => {}
                    _ => {
                        let src = if is_num(self.of(*a)) { *a } else { *b };
                        self.alias.insert(*dst, src);
                        continue;
                    }
                },
                Inst::Retag { dst, val } => {
                    self.alias.insert(*dst, *val);
                    continue;
                }
                Inst::IAddOvf { a, b, .. }
                | Inst::ISubOvf { a, b, .. }
                | Inst::IMulOvf { a, b, .. } => {
                    let (fa, fb) = (self.of(*a), self.of(*b));
                    let (_, na, nb) = arith(op, fa, fb)?;
                    let (x, y) = (*a, *b);
                    (*a, *b) = (self.arg(&mut out, x, na)?, self.arg(&mut out, y, nb)?);
                }
                Inst::ICmp { a, b, .. } => {
                    let to = match (self.of(*a), self.of(*b)) {
                        (x, _) if is_num(x) => x,
                        (_, y) if is_num(y) => y,
                        _ => Bool,
                    };
                    let (x, y) = (*a, *b);
                    let (x, y) = (self.arg(&mut out, x, to)?, self.arg(&mut out, y, to)?);
                    (*a, *b) = (x, y);
                }
                Inst::Select { dst, a, b, .. } => {
                    let to = self.of(*dst);
                    let (x, y) = (*a, *b);
                    let (x, y) = (self.arg(&mut out, x, to)?, self.arg(&mut out, y, to)?);
                    (*a, *b) = (x, y);
                }
                Inst::Return { value: Some(v) } => {
                    let v0 = *v;
                    *v = self.arg(&mut out, v0, Word)?;
                }
                Inst::Jump { target, args } => {
                    let t = *target;
                    self.edge(&mut out, t, args)?;
                }
                Inst::Branch { then_, else_, .. } => {
                    let (t, e) = (then_.0, else_.0);
                    self.edge(&mut out, t, &mut then_.1)?;
                    self.edge(&mut out, e, &mut else_.1)?;
                }
                Inst::CallStatic {
                    dst: Some(dst),
                    func,
                    args,
                } if calls(*func) => {
                    for i in 0..args.len() {
                        let a = args[i];
                        args[i] = self.arg(&mut out, a, Word)?;
                    }
                    let dst = *dst;
                    out.push(inst);
                    // Not left to the tagged tests after the call: they fold away
                    // on raw values, and a kernel that gave up would read as an Integer.
                    let lost = self.f.new_value(Repr::I8);
                    self.forms.push(Bool);
                    let k = self.konst(&mut out, GIVE_UP);
                    out.push(Inst::ICmp {
                        dst: lost,
                        op: CmpOp::Eq,
                        a: dst,
                        b: k,
                    });
                    let (stop, next) = (self.give_up(), self.f.new_block());
                    out.push(Inst::Branch {
                        cond: lost,
                        then_: Box::new((stop, Args::new())),
                        else_: Box::new((next, Args::new())),
                    });
                    self.f.blocks[cur].insts = std::mem::take(&mut out);
                    cur = next.0 as usize;
                    continue;
                }
                _ => {}
            }
            out.push(inst);
        }
        self.f.blocks[cur].insts = out;
        Some(())
    }
}

// Not the tagged words: on a word every `+ 1` and test of `1` sits on the
// chain from one call's result to the next, and a raw body runs 20% faster
// (ack). `calls` names the kernel copies, which take and return raw values.
pub fn to_raw(k: &Function, calls: &dyn Fn(FuncId) -> bool) -> Option<Function> {
    if !k.nuw.is_empty() || !k.known.is_empty() {
        return None;
    }
    let live = reached(k);
    let forms = forms(k, &live, calls)?;
    let mut f = k.clone();
    let mut rw = Rw {
        f: &mut f,
        forms,
        give_up: None,
        alias: FxHashMap::default(),
    };
    for (b, &reached) in live.iter().enumerate() {
        match reached {
            true => rw.block(b, calls)?,
            false => rw.f.blocks[b].insts = vec![Inst::Unreachable],
        }
    }
    let (forms, alias) = (rw.forms, rw.alias);
    let resolve = |mut v: Value| {
        while let Some(&w) = alias.get(&v) {
            v = w;
        }
        v
    };
    for inst in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
        inst.for_each_use_mut(|v| *v = resolve(*v));
    }
    for (i, r) in f.value_reprs.iter_mut().enumerate() {
        if forms.get(i).is_some_and(|&x| x != Bool) && matches!(r, Repr::Tagged | Repr::I64) {
            *r = Repr::I64;
        }
    }
    f.ret = Some(Repr::I64);
    f.ret_int = false;
    f.fixnums.clear();
    f.assume_fixnum.clear();
    f.untag_adds.clear();
    f.untag_xors.clear();
    debug_assert!(f.validate().is_ok(), "{:?}", f.validate());
    Some(f)
}
