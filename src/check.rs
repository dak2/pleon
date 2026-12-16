use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use ruby_prism::{CallNode, KeywordHashNode, Node, StatementsNode, Visit};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use crate::diag::{Diagnostic, Severity};
use crate::front::{self, SourceUnit};
use crate::mir::{CmpOp, RuntimeFn};
use crate::types::{self, ClassId, Env, FnSig, MethodDecl, Ty, TyVarId};

mod defined;
mod init;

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
    pub const ARRAY_FETCH: MethodId = MethodId(19);
    pub const ARRAY_PUSH: MethodId = MethodId(20);
    pub const ARRAY_SIZE: MethodId = MethodId(21);
    pub const ARRAY_EMPTY: MethodId = MethodId(22);
    pub const INTEGER_TIMES: MethodId = MethodId(23);
    pub const INTEGER_UPTO: MethodId = MethodId(24);
    pub const ARRAY_EACH: MethodId = MethodId(25);
    pub const ARRAY_EACH_WITH_INDEX: MethodId = MethodId(26);
    pub const ARRAY_MAP: MethodId = MethodId(27);
    pub const ARRAY_SELECT: MethodId = MethodId(28);
    pub const NIL_P: MethodId = MethodId(29);
    pub const IS_A: MethodId = MethodId(30);
    pub const ARRAY_AT: MethodId = MethodId(31);
    pub const ARRAY_FIRST: MethodId = MethodId(32);
    pub const ARRAY_LAST: MethodId = MethodId(33);
    pub const ARRAY_POP: MethodId = MethodId(34);
    pub const FLOAT_ADD: MethodId = MethodId(35);
    pub const FLOAT_SUB: MethodId = MethodId(36);
    pub const FLOAT_MUL: MethodId = MethodId(37);
    pub const FLOAT_DIV: MethodId = MethodId(38);
    pub const FLOAT_MOD: MethodId = MethodId(39);
    pub const FLOAT_LT: MethodId = MethodId(40);
    pub const FLOAT_LE: MethodId = MethodId(41);
    pub const FLOAT_GT: MethodId = MethodId(42);
    pub const FLOAT_GE: MethodId = MethodId(43);
    pub const FLOAT_EQ: MethodId = MethodId(44);
    pub const FLOAT_NE: MethodId = MethodId(45);
    pub const FLOAT_NEG: MethodId = MethodId(46);
    pub const FLOAT_TO_S: MethodId = MethodId(47);
    pub const FLOAT_TO_I: MethodId = MethodId(48);
    pub const FLOAT_FLOOR: MethodId = MethodId(49);
    pub const FLOAT_CEIL: MethodId = MethodId(50);
    pub const FLOAT_ROUND: MethodId = MethodId(51);
    pub const FLOAT_ABS: MethodId = MethodId(52);
    pub const INTEGER_TO_F: MethodId = MethodId(53);
    pub const MATH: MethodId = MethodId(54);
    pub const SYMBOL_EQ: MethodId = MethodId(55);
    pub const SYMBOL_NE: MethodId = MethodId(56);
    pub const SYMBOL_TO_S: MethodId = MethodId(57);
    pub const HASH_AT: MethodId = MethodId(58);
    pub const HASH_SET: MethodId = MethodId(59);
    pub const HASH_FETCH: MethodId = MethodId(60);
    pub const HASH_KEY_P: MethodId = MethodId(61);
    pub const HASH_SIZE: MethodId = MethodId(62);
    pub const HASH_EMPTY: MethodId = MethodId(63);
    pub const HASH_DELETE: MethodId = MethodId(64);
    pub const HASH_KEYS: MethodId = MethodId(65);
    pub const HASH_VALUES: MethodId = MethodId(66);
    pub const HASH_EACH: MethodId = MethodId(67);
    pub const HASH_EACH_KEY: MethodId = MethodId(68);
    pub const HASH_EACH_VALUE: MethodId = MethodId(69);
    pub const RANGE_INCLUDE: MethodId = MethodId(70);
    pub const RANGE_FIRST: MethodId = MethodId(71);
    pub const RANGE_LAST: MethodId = MethodId(72);
    pub const RANGE_SIZE: MethodId = MethodId(73);
    pub const RANGE_EXCLUDE_END: MethodId = MethodId(74);
    pub const RANGE_TO_A: MethodId = MethodId(75);
    pub const RANGE_SUM: MethodId = MethodId(76);
    pub const RANGE_EACH: MethodId = MethodId(77);
    pub const RANGE_STEP: MethodId = MethodId(78);
    pub const ARRAY_SET: MethodId = MethodId(79);
    pub const PROC_CALL: MethodId = MethodId(80);
    pub const INTEGER_AND: MethodId = MethodId(81);
    pub const INTEGER_OR: MethodId = MethodId(82);
    pub const INTEGER_XOR: MethodId = MethodId(83);
    pub const INTEGER_SHL: MethodId = MethodId(84);
    pub const INTEGER_SHR: MethodId = MethodId(85);
    pub const INTEGER_INVERT: MethodId = MethodId(86);
    pub const INTEGER_ABS: MethodId = MethodId(87);
    pub const INTEGER_EVEN: MethodId = MethodId(88);
    pub const INTEGER_ODD: MethodId = MethodId(89);
    pub const INTEGER_ZERO: MethodId = MethodId(90);
    pub const INTEGER_SUCC: MethodId = MethodId(91);
    pub const INTEGER_PRED: MethodId = MethodId(92);
    pub const ARRAY_NEW: MethodId = MethodId(93);
    pub const EXCEPTION_MESSAGE: MethodId = MethodId(94);
    pub const EXCEPTION_CAUSE: MethodId = MethodId(95);
    pub const OBJECT_CLASS: MethodId = MethodId(96);
    pub const CLASS_NAME: MethodId = MethodId(97);
    pub const CLASS_EQ: MethodId = MethodId(98);
    pub const EXCEPTION_FULL_MESSAGE: MethodId = MethodId(99);
    pub const EXCEPTION_BACKTRACE: MethodId = MethodId(100);
    pub const INSPECT: MethodId = MethodId(101);
    pub const KERNEL_P: MethodId = MethodId(102);
    pub const TUPLE_AT: MethodId = MethodId(103);
    pub const TUPLE_SIZE: MethodId = MethodId(104);
    pub const TUPLE_EQ: MethodId = MethodId(105);
    pub const TUPLE_TO_A: MethodId = MethodId(106);
    pub const INTEGER_DIVMOD: MethodId = MethodId(107);
    pub const KERNEL_INTEGER: MethodId = MethodId(108);
    pub const SYSTEM_EXIT_STATUS: MethodId = MethodId(109);
    pub const SYSTEM_EXIT_SUCCESS: MethodId = MethodId(110);
    pub const INTEGER_POW: MethodId = MethodId(111);
    pub const FLOAT_POW: MethodId = MethodId(112);
    pub const INTEGER_CHR: MethodId = MethodId(113);
    pub const KERNEL_PRINT: MethodId = MethodId(114);
    pub const KERNEL_PUTC: MethodId = MethodId(115);
    pub const ARRAY_DUP: MethodId = MethodId(116);
    pub const ARRAY_SHIFT: MethodId = MethodId(117);
    pub const ARRAY_EQ: MethodId = MethodId(118);
    pub const ARRAY_NE: MethodId = MethodId(119);
    pub const ARRAY_REVERSE_BANG: MethodId = MethodId(120);
    pub const STRING_AT: MethodId = MethodId(121);
    pub const KERNEL_PRINTF: MethodId = MethodId(126);
    pub const STREAM_WRITE: MethodId = MethodId(122);
    pub const PROCESS_CLOCK_GETTIME: MethodId = MethodId(123);
    pub const FLOAT_ROUND_DIGITS: MethodId = MethodId(124);
    pub const ARRAY_SORT_BY: MethodId = MethodId(125);
    pub const INTEGER_TO_I: MethodId = MethodId(127);
    pub const FLOAT_TO_F: MethodId = MethodId(128);
    pub const STRING_APPEND: MethodId = MethodId(129);
    pub const STRING_UPLUS: MethodId = MethodId(130);
    pub const STRING_UMINUS: MethodId = MethodId(131);
    pub const STRING_FREEZE: MethodId = MethodId(132);
    pub const STRING_FROZEN: MethodId = MethodId(133);
    pub const STRING_DUP: MethodId = MethodId(134);
    pub const STRING_SLICE: MethodId = MethodId(135);
    pub const STRING_GETBYTE: MethodId = MethodId(136);
    pub const STRING_GETBYTE_FETCH: MethodId = MethodId(137);
    pub const STRING_SETBYTE: MethodId = MethodId(138);
    pub const STRING_BYTES: MethodId = MethodId(139);
    pub const STRING_BYTESIZE: MethodId = MethodId(140);
    pub const STRING_MUL: MethodId = MethodId(141);
    pub const STRING_CMP: MethodId = MethodId(142);
    pub const STRING_LT: MethodId = MethodId(143);
    pub const STRING_LE: MethodId = MethodId(144);
    pub const STRING_GT: MethodId = MethodId(145);
    pub const STRING_GE: MethodId = MethodId(146);
    pub const STRING_INDEX: MethodId = MethodId(147);
    pub const STRING_SPLIT: MethodId = MethodId(148);
    pub const STRING_STRIP: MethodId = MethodId(149);
    pub const STRING_LSTRIP: MethodId = MethodId(150);
    pub const STRING_RSTRIP: MethodId = MethodId(151);
    pub const STRING_TO_I: MethodId = MethodId(152);
    pub const STRING_START_WITH: MethodId = MethodId(153);
    pub const STRING_END_WITH: MethodId = MethodId(154);
    pub const IO_WRITE: MethodId = MethodId(155);
    pub const IO_GETS: MethodId = MethodId(156);
    pub const IO_CLOSE: MethodId = MethodId(157);
    pub const IO_EACH_LINE: MethodId = MethodId(158);
    pub const FILE_OPEN: MethodId = MethodId(159);
    pub const FILE_OPEN_BLOCK: MethodId = MethodId(160);
    pub const FILE_DELETE: MethodId = MethodId(161);
    pub const STRING_B: MethodId = MethodId(162);
    pub const STRING_INCLUDE: MethodId = MethodId(163);
    pub const STRING_GSUB: MethodId = MethodId(164);
    pub const BOOL_EQ: MethodId = MethodId(165);
    pub const BOOL_NE: MethodId = MethodId(166);
    pub const INTEGER_BIT: MethodId = MethodId(167);
    pub const ARRAY_CLEAR: MethodId = MethodId(168);
    pub const STRING_TO_S: MethodId = MethodId(169);
    pub const ARRAY_SLICE_RAW: MethodId = MethodId(170);
    pub const ARRAY_ROTATE_RAW: MethodId = MethodId(171);
    pub const ARRAY_FILL_RAW: MethodId = MethodId(172);
    pub const ARRAY_SPLICE_RAW: MethodId = MethodId(173);
    pub const ARRAY_TIMES_RAW: MethodId = MethodId(174);
    pub const ARRAY_CAPACITY_RAW: MethodId = MethodId(175);
    pub const FIBER_NEW: MethodId = MethodId(176);
    pub const FIBER_RESUME: MethodId = MethodId(177);
    pub const FIBER_YIELD: MethodId = MethodId(178);
    pub const STRING_SUB: MethodId = MethodId(179);
    pub const STRING_TR: MethodId = MethodId(180);
    pub const STRING_FORMAT: MethodId = MethodId(181);
    pub const FILE_BINREAD: MethodId = MethodId(182);
    pub const FILE_BINWRITE: MethodId = MethodId(183);
    pub const FILE_READABLE: MethodId = MethodId(184);
    pub const FILE_BASENAME: MethodId = MethodId(185);
    pub const INTEGER_STEP: MethodId = MethodId(186);
    pub const HASH_MERGE: MethodId = MethodId(187);
    pub const ARRAY_PACK_BYTES: MethodId = MethodId(188);
    pub const ARRAY_TRANSPOSE_RAW: MethodId = MethodId(189);
    pub const HASH_FREEZE: MethodId = MethodId(190);
    pub const HASH_FROZEN: MethodId = MethodId(191);
    pub const VALUE_TO_S: MethodId = MethodId(192);
    pub const VALUE_NOT: MethodId = MethodId(193);
    pub const VALUE_TO_I: MethodId = MethodId(194);
    pub const BOOL_AND: MethodId = MethodId(195);
    pub const BOOL_OR: MethodId = MethodId(196);
    pub const BOOL_XOR: MethodId = MethodId(197);
    pub const ARRAY_LITERAL_MIN: MethodId = MethodId(198);
    pub const ARRAY_LITERAL_MAX: MethodId = MethodId(199);
    pub const INTEGER_BIT_RANGE: MethodId = MethodId(200);
    pub const INTEGER_TO_S_RADIX: MethodId = MethodId(201);
    pub const INTEGER_CMP: MethodId = MethodId(202);
    pub const PROCESS_CLOCK_GETTIME_UNIT: MethodId = MethodId(203);
    pub const FILE_EXPAND_PATH: MethodId = MethodId(204);
    pub const STRING_TO_SYM: MethodId = MethodId(205);
    pub const TUPLE_SET: MethodId = MethodId(206);
    pub const OBJECT_ID: MethodId = MethodId(207);
    pub const RECORD_GET: MethodId = MethodId(208);
    pub const RECORD_SET: MethodId = MethodId(209);

    const FIRST_DEF: u32 = 1 << 16;
    const FIRST_EXTERN: u32 = 1 << 28;

    pub fn def(index: usize) -> Self {
        MethodId(Self::FIRST_DEF + index as u32)
    }

    pub fn external(index: usize) -> Self {
        MethodId(Self::FIRST_EXTERN + index as u32)
    }

    pub fn is_builtin(self) -> bool {
        self.0 < Self::FIRST_DEF
    }

    pub fn def_index(self) -> Option<usize> {
        (self.0 < Self::FIRST_EXTERN)
            .then(|| self.0.checked_sub(Self::FIRST_DEF))
            .flatten()
            .map(|i| i as usize)
    }

    // Not quiet for a Bignum argument: NUM2LONG raises RangeError on it.
    pub fn quiet_on_fixnum(self) -> bool {
        use MethodId as M;
        matches!(
            self,
            M::KERNEL_PUTC | M::STRING_AT | M::ARRAY_AT | M::FLOAT_ROUND_DIGITS
        )
    }

    // Not raising anything CRuby would, nor running code that could: what a
    // `rescue` clause may call without making `$!` observable. Not `each`,
    // `map` and the like: a hole in the receiver raises TypeError.
    pub fn quiet(self) -> bool {
        use MethodId as M;
        matches!(
            self,
            M::INTEGER_ADD
                | M::INTEGER_SUB
                | M::INTEGER_MUL
                | M::KERNEL_PUTS
                | M::KERNEL_PRINT
                | M::KERNEL_PRINTF
                | M::INTEGER_LT
                | M::INTEGER_LE
                | M::INTEGER_GT
                | M::INTEGER_GE
                | M::INTEGER_EQ
                | M::INTEGER_NE
                | M::INTEGER_CMP
                | M::INTEGER_NEG
                | M::BOOL_NOT
                | M::STRING_CONCAT
                | M::STRING_EQ
                | M::STRING_NE
                | M::STRING_LENGTH
                | M::STRING_UPLUS
                | M::STRING_UMINUS
                | M::STRING_FREEZE
                | M::STRING_TO_S
                | M::STRING_FROZEN
                | M::STRING_DUP
                | M::STRING_B
                | M::INTEGER_TO_S
                | M::ARRAY_PUSH
                | M::ARRAY_SIZE
                | M::ARRAY_EMPTY
                | M::INTEGER_TIMES
                | M::INTEGER_UPTO
                | M::NIL_P
                | M::IS_A
                | M::ARRAY_FIRST
                | M::ARRAY_LAST
                | M::ARRAY_POP
                | M::ARRAY_SHIFT
                | M::ARRAY_DUP
                | M::ARRAY_EQ
                | M::ARRAY_NE
                | M::ARRAY_REVERSE_BANG
                | M::ARRAY_CLEAR
                | M::FLOAT_ADD
                | M::FLOAT_SUB
                | M::FLOAT_MUL
                | M::FLOAT_DIV
                | M::FLOAT_LT
                | M::FLOAT_LE
                | M::FLOAT_GT
                | M::FLOAT_GE
                | M::FLOAT_EQ
                | M::FLOAT_NE
                | M::FLOAT_NEG
                | M::FLOAT_TO_S
                | M::FLOAT_ABS
                | M::STREAM_WRITE
                | M::INTEGER_TO_F
                | M::INTEGER_TO_I
                | M::FLOAT_TO_F
                | M::SYMBOL_EQ
                | M::SYMBOL_NE
                | M::BOOL_EQ
                | M::BOOL_NE
                | M::BOOL_AND
                | M::BOOL_OR
                | M::BOOL_XOR
                | M::SYMBOL_TO_S
                | M::HASH_AT
                | M::HASH_KEY_P
                | M::HASH_SIZE
                | M::HASH_EMPTY
                | M::HASH_KEYS
                | M::HASH_VALUES
                | M::HASH_EACH
                | M::HASH_EACH_KEY
                | M::HASH_EACH_VALUE
                | M::RANGE_INCLUDE
                | M::RANGE_FIRST
                | M::RANGE_LAST
                | M::RANGE_SIZE
                | M::RANGE_EXCLUDE_END
                | M::RANGE_EACH
                | M::INTEGER_AND
                | M::INTEGER_OR
                | M::INTEGER_XOR
                | M::INTEGER_INVERT
                | M::INTEGER_ABS
                | M::INTEGER_EVEN
                | M::INTEGER_ODD
                | M::INTEGER_ZERO
                | M::INTEGER_SUCC
                | M::INTEGER_PRED
                | M::EXCEPTION_MESSAGE
                | M::EXCEPTION_CAUSE
                | M::SYSTEM_EXIT_STATUS
                | M::SYSTEM_EXIT_SUCCESS
        )
    }

    pub fn extern_index(self) -> Option<usize> {
        self.0.checked_sub(Self::FIRST_EXTERN).map(|i| i as usize)
    }
}

pub const PUTS_INT: u32 = 0;
pub const PRINT_INT: u32 = 0;
pub const PUTS_BOOL: u32 = 1;
pub const PUTS_STRING: u32 = 2;
pub const PUTS_ARRAY: u32 = 3;
pub const PUTS_UNION: u32 = 4;
pub const PUTS_FLOAT: u32 = 5;
pub const PUTS_SYMBOL: u32 = 6;
pub const PUTS_CLASS: u32 = 7;
pub const PUTS_TUPLE: u32 = 8;

pub const PUTC_INT: u32 = 0;
pub const PUTC_STRING: u32 = 1;

pub const APPEND_CODEPOINT: u32 = 1;

pub const INTEGER_OF_INT: u32 = 0;
pub const INTEGER_OF_STRING: u32 = 1;
pub const INTEGER_OF_UNION: u32 = 2;

// Not a unit enum: the overload of `PROCESS_CLOCK_GETTIME_UNIT` indexes this table.
pub const CLOCK_DIVISORS: [i64; 4] = [1, 1_000, 1_000_000, 1_000_000_000];

pub const WITH_SAME: u32 = 0;
pub const WITH_OTHER: u32 = 1;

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

const fn numeric(
    receiver: Ty,
    name: &'static str,
    param: Ty,
    method: MethodId,
    overload: u32,
    ret: Ty,
) -> Builtin {
    Builtin {
        receiver: Some(receiver),
        name,
        param: Some(param),
        ret,
        method,
        overload,
        runtime: None,
    }
}

// Not one row per pair: each Float operator takes Float or Integer, and an
// Integer operator taking a Float returns a Float, like Ruby's coercion.
macro_rules! float_ops {
    ($($name:literal => $int:ident, $float:ident, $ret:expr;)*) => {
        [$(
            numeric(Ty::Float, $name, Ty::Float, MethodId::$float, WITH_SAME, $ret),
            numeric(Ty::Float, $name, Ty::Int, MethodId::$float, WITH_OTHER, $ret),
            numeric(Ty::Int, $name, Ty::Float, MethodId::$int, WITH_OTHER, $ret),
        )*]
    };
}

static FLOAT_OPS: [Builtin; 36] = float_ops! {
    "+" => INTEGER_ADD, FLOAT_ADD, Ty::Float;
    "**" => INTEGER_POW, FLOAT_POW, Ty::Float;
    "-" => INTEGER_SUB, FLOAT_SUB, Ty::Float;
    "*" => INTEGER_MUL, FLOAT_MUL, Ty::Float;
    "/" => INTEGER_DIV, FLOAT_DIV, Ty::Float;
    "%" => INTEGER_MOD, FLOAT_MOD, Ty::Float;
    "<" => INTEGER_LT, FLOAT_LT, Ty::Bool;
    "<=" => INTEGER_LE, FLOAT_LE, Ty::Bool;
    ">" => INTEGER_GT, FLOAT_GT, Ty::Bool;
    ">=" => INTEGER_GE, FLOAT_GE, Ty::Bool;
    "==" => INTEGER_EQ, FLOAT_EQ, Ty::Bool;
    "!=" => INTEGER_NE, FLOAT_NE, Ty::Bool;
};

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

const fn print(param: Ty, overload: u32, runtime: RuntimeFn) -> Builtin {
    Builtin {
        receiver: None,
        name: "print",
        param: Some(param),
        ret: Ty::Nil,
        method: MethodId::KERNEL_PRINT,
        overload,
        runtime: Some(runtime),
    }
}

// Not `ret: Nil`: `putc` returns its argument.
const fn putc(param: Ty, ret: Ty, overload: u32) -> Builtin {
    Builtin {
        receiver: None,
        name: "putc",
        ret,
        param: Some(param),
        method: MethodId::KERNEL_PUTC,
        overload,
        runtime: None,
    }
}

const fn integer_of(param: Ty, overload: u32) -> Builtin {
    Builtin {
        receiver: None,
        name: "Integer",
        param: Some(param),
        ret: Ty::Int,
        method: MethodId::KERNEL_INTEGER,
        overload,
        runtime: None,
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
    int_op("<=>", MethodId::INTEGER_CMP, Ty::Int),
    unary(Ty::Int, "-@", MethodId::INTEGER_NEG, Ty::Int, None),
    int_op("&", MethodId::INTEGER_AND, Ty::Int),
    int_op("|", MethodId::INTEGER_OR, Ty::Int),
    int_op("^", MethodId::INTEGER_XOR, Ty::Int),
    int_op("**", MethodId::INTEGER_POW, Ty::Int),
    int_op("<<", MethodId::INTEGER_SHL, Ty::Int),
    int_op(">>", MethodId::INTEGER_SHR, Ty::Int),
    int_op("[]", MethodId::INTEGER_BIT, Ty::Int),
    unary(Ty::Int, "~", MethodId::INTEGER_INVERT, Ty::Int, None),
    unary(Ty::Int, "abs", MethodId::INTEGER_ABS, Ty::Int, None),
    unary(Ty::Int, "even?", MethodId::INTEGER_EVEN, Ty::Bool, None),
    unary(Ty::Int, "odd?", MethodId::INTEGER_ODD, Ty::Bool, None),
    unary(Ty::Int, "zero?", MethodId::INTEGER_ZERO, Ty::Bool, None),
    unary(Ty::Int, "succ", MethodId::INTEGER_SUCC, Ty::Int, None),
    unary(Ty::Int, "next", MethodId::INTEGER_SUCC, Ty::Int, None),
    unary(Ty::Int, "pred", MethodId::INTEGER_PRED, Ty::Int, None),
    unary(Ty::Bool, "!", MethodId::BOOL_NOT, Ty::Bool, None),
    unary(
        Ty::Int,
        "to_s",
        MethodId::INTEGER_TO_S,
        Ty::String,
        Some(RuntimeFn::IntToSTagged),
    ),
    builtin_row(
        Some(Ty::Int),
        "to_s",
        Some(Ty::Int),
        Ty::String,
        MethodId::INTEGER_TO_S_RADIX,
        None,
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
    builtin_row(
        Some(Ty::String),
        "<<",
        Some(Ty::String),
        Ty::String,
        MethodId::STRING_APPEND,
        None,
    ),
    Builtin {
        receiver: Some(Ty::String),
        name: "<<",
        param: Some(Ty::Int),
        ret: Ty::String,
        method: MethodId::STRING_APPEND,
        overload: APPEND_CODEPOINT,
        runtime: None,
    },
    unary(
        Ty::String,
        "+@",
        MethodId::STRING_UPLUS,
        Ty::String,
        Some(RuntimeFn::StrUplus),
    ),
    unary(
        Ty::String,
        "-@",
        MethodId::STRING_UMINUS,
        Ty::String,
        Some(RuntimeFn::StrUminus),
    ),
    unary(Ty::String, "to_s", MethodId::STRING_TO_S, Ty::String, None),
    unary(
        Ty::String,
        "freeze",
        MethodId::STRING_FREEZE,
        Ty::String,
        None,
    ),
    unary(
        Ty::String,
        "frozen?",
        MethodId::STRING_FROZEN,
        Ty::Bool,
        Some(RuntimeFn::StrFrozen),
    ),
    unary(
        Ty::String,
        "dup",
        MethodId::STRING_DUP,
        Ty::String,
        Some(RuntimeFn::StrDup),
    ),
    unary(
        Ty::String,
        "b",
        MethodId::STRING_B,
        Ty::String,
        Some(RuntimeFn::StrB),
    ),
    integer_of(Ty::Int, INTEGER_OF_INT),
    integer_of(Ty::String, INTEGER_OF_STRING),
    puts(Ty::Int, PUTS_INT, RuntimeFn::PutsIntTagged),
    puts(Ty::Bool, PUTS_BOOL, RuntimeFn::PutsBool),
    puts(Ty::String, PUTS_STRING, RuntimeFn::PutsStr),
    puts(Ty::Float, PUTS_FLOAT, RuntimeFn::PutsF64),
    print(Ty::Int, PRINT_INT, RuntimeFn::PrintIntTagged),
    print(Ty::String, 1, RuntimeFn::PrintStr),
    print(Ty::Float, 2, RuntimeFn::PrintF64),
    print(Ty::Bool, 3, RuntimeFn::PrintBool),
    putc(Ty::Int, Ty::Int, PUTC_INT),
    putc(Ty::String, Ty::String, PUTC_STRING),
    unary(Ty::Int, "chr", MethodId::INTEGER_CHR, Ty::String, None),
    unary(Ty::Float, "-@", MethodId::FLOAT_NEG, Ty::Float, None),
    unary(
        Ty::Float,
        "to_s",
        MethodId::FLOAT_TO_S,
        Ty::String,
        Some(RuntimeFn::FloatToS),
    ),
    unary(Ty::Float, "to_i", MethodId::FLOAT_TO_I, Ty::Int, None),
    unary(Ty::Float, "floor", MethodId::FLOAT_FLOOR, Ty::Int, None),
    unary(Ty::Float, "ceil", MethodId::FLOAT_CEIL, Ty::Int, None),
    unary(Ty::Float, "round", MethodId::FLOAT_ROUND, Ty::Int, None),
    unary(Ty::Float, "abs", MethodId::FLOAT_ABS, Ty::Float, None),
    unary(Ty::Int, "to_f", MethodId::INTEGER_TO_F, Ty::Float, None),
    unary(Ty::Int, "to_i", MethodId::INTEGER_TO_I, Ty::Int, None),
    unary(Ty::Float, "to_f", MethodId::FLOAT_TO_F, Ty::Float, None),
    builtin_row(
        Some(Ty::Bool),
        "==",
        Some(Ty::Bool),
        Ty::Bool,
        MethodId::BOOL_EQ,
        None,
    ),
    builtin_row(
        Some(Ty::Bool),
        "!=",
        Some(Ty::Bool),
        Ty::Bool,
        MethodId::BOOL_NE,
        None,
    ),
    // Not for any argument: `true & 1` is truthiness, and a Bool operand is
    // what `@flag &= x > 0` needs.
    builtin_row(
        Some(Ty::Bool),
        "&",
        Some(Ty::Bool),
        Ty::Bool,
        MethodId::BOOL_AND,
        None,
    ),
    builtin_row(
        Some(Ty::Bool),
        "|",
        Some(Ty::Bool),
        Ty::Bool,
        MethodId::BOOL_OR,
        None,
    ),
    builtin_row(
        Some(Ty::Bool),
        "^",
        Some(Ty::Bool),
        Ty::Bool,
        MethodId::BOOL_XOR,
        None,
    ),
    builtin_row(
        Some(Ty::Symbol),
        "==",
        Some(Ty::Symbol),
        Ty::Bool,
        MethodId::SYMBOL_EQ,
        None,
    ),
    Builtin {
        receiver: Some(Ty::Symbol),
        name: "==",
        param: Some(Ty::String),
        ret: Ty::Bool,
        method: MethodId::SYMBOL_EQ,
        overload: 1,
        runtime: None,
    },
    builtin_row(
        Some(Ty::Symbol),
        "!=",
        Some(Ty::Symbol),
        Ty::Bool,
        MethodId::SYMBOL_NE,
        None,
    ),
    Builtin {
        receiver: Some(Ty::Symbol),
        name: "!=",
        param: Some(Ty::String),
        ret: Ty::Bool,
        method: MethodId::SYMBOL_NE,
        overload: 1,
        runtime: None,
    },
    unary(
        Ty::Symbol,
        "to_s",
        MethodId::SYMBOL_TO_S,
        Ty::String,
        Some(RuntimeFn::SymToS),
    ),
    unary(
        Ty::String,
        "to_sym",
        MethodId::STRING_TO_SYM,
        Ty::Symbol,
        Some(RuntimeFn::StrToSym),
    ),
    unary(
        Ty::String,
        "intern",
        MethodId::STRING_TO_SYM,
        Ty::Symbol,
        Some(RuntimeFn::StrToSym),
    ),
    // Not a runtime function of its own: a symbol is laid out as a string.
    unary(
        Ty::Symbol,
        "length",
        MethodId::STRING_LENGTH,
        Ty::Int,
        Some(RuntimeFn::StrLength),
    ),
    unary(
        Ty::Symbol,
        "size",
        MethodId::STRING_LENGTH,
        Ty::Int,
        Some(RuntimeFn::StrLength),
    ),
    puts(Ty::Symbol, PUTS_SYMBOL, RuntimeFn::PutsStr),
];

fn builtins() -> impl Iterator<Item = &'static Builtin> + Clone {
    BUILTINS.iter().chain(&FLOAT_OPS)
}

type NamedRows = SmallVec<[&'static Builtin; 4]>;

static BY_NAME: LazyLock<FxHashMap<&'static str, NamedRows>> = LazyLock::new(|| {
    let mut m = FxHashMap::<&'static str, NamedRows>::default();
    for b in builtins() {
        m.entry(b.name).or_default().push(b);
    }
    m
});

pub fn arity(name: &str) -> Option<(bool, usize)> {
    let b = BY_NAME.get(name)?.first()?;
    Some((b.receiver.is_some(), usize::from(b.param.is_some())))
}

static BY_METHOD: LazyLock<FxHashMap<(MethodId, u32), &'static Builtin>> = LazyLock::new(|| {
    let mut m = FxHashMap::default();
    for b in builtins() {
        m.entry((b.method, b.overload)).or_insert(b);
    }
    m
});

pub fn builtin_for(method: MethodId, overload: u32) -> Option<&'static Builtin> {
    BY_METHOD.get(&(method, overload)).copied()
}

fn builtin(receiver: Option<&Ty>, name: &str, arg: Option<&Ty>) -> Option<&'static Builtin> {
    // Not a nil check: `Symbol?` is a pointer with nil as null, so the address compare is exact.
    let symbol = Ty::Symbol;
    let receiver = match receiver {
        Some(r @ Ty::Union(m))
            if matches!(name, "==" | "!=")
                && m.len() == 2
                && m.iter().any(Ty::is_symbol)
                && r.has_nil() =>
        {
            Some(&symbol)
        }
        r => r,
    };
    // Not a row of its own: `:a | :b` takes what any Symbol does.
    let erased = arg.map(Ty::erased);
    let arg = erased.as_deref();
    let mut rows = BY_NAME
        .get(name)?
        .iter()
        .copied()
        .filter(|b| b.receiver.as_ref() == receiver);
    // Not the first row alone: `puts` and numeric operators overload on the argument.
    rows.clone()
        .find(|b| b.param.as_ref() == arg)
        .or_else(|| rows.next())
}

#[derive(Default)]
struct Sigs(Vec<Arc<FnSig>>);

impl Sigs {
    fn get(&mut self, param: Option<&Ty>, ret: &Ty) -> Arc<FnSig> {
        self.get_all(param.map(std::slice::from_ref).unwrap_or_default(), ret)
    }

    fn get_int_and(&mut self, elem: &Ty) -> Arc<FnSig> {
        let found = self
            .0
            .iter()
            .find(|s| matches!(&s.params[..], [Ty::Int, p] if p == elem) && s.ret == *elem);
        if let Some(s) = found {
            return Arc::clone(s);
        }
        self.get_all(&[Ty::Int, elem.clone()], elem)
    }

    fn get_all(&mut self, params: &[Ty], ret: &Ty) -> Arc<FnSig> {
        let found = self.0.iter().find(|s| s.params == params && s.ret == *ret);
        if let Some(s) = found {
            return Arc::clone(s);
        }
        let sig = Arc::new(FnSig {
            params: params.to_vec(),
            ret: ret.clone(),
        });
        self.0.push(Arc::clone(&sig));
        sig
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Lint,
    Strict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgSplit {
    pub int: Resolution,
    pub float: Resolution,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub method: MethodId,
    pub overload: u32,
    pub sig: Arc<FnSig>,
    pub arms: Option<Box<UnionArms>>,
}

impl Resolution {
    pub fn runs_user_method(&self) -> bool {
        use MethodId as M;
        !self.method.is_builtin()
            || matches!(self.method, M::PROC_CALL | M::FIBER_RESUME | M::FIBER_YIELD)
            || self.arms.is_some()
    }
}

// Not a denylist: a builtin given any other type may call back into user code.
fn is_plain_data(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::Nil | Ty::Symbol | Ty::Symbols(_) | Ty::String => true,
        Ty::Array(e) | Ty::Range(e) => is_plain_data(e),
        Ty::Hash(kv) => is_plain_data(&kv.0) && is_plain_data(&kv.1),
        Ty::Tuple(ts) | Ty::Union(ts) => ts.iter().all(is_plain_data),
        _ => false,
    }
}

// Not two lists: the syntactic check before code is typed and the typed check
// after it must not drift apart.
fn may_assign_ivars(node: &Node<'_>) -> bool {
    node.as_call_node().is_some()
        || node.as_yield_node().is_some()
        || node.as_super_node().is_some()
        || node.as_forwarding_super_node().is_some()
        || node.as_local_variable_operator_write_node().is_some()
        || node.as_instance_variable_write_node().is_some()
        || node.as_instance_variable_operator_write_node().is_some()
        || node.as_instance_variable_or_write_node().is_some()
        || node.as_instance_variable_and_write_node().is_some()
        || node.as_instance_variable_target_node().is_some()
        || node.as_index_operator_write_node().is_some()
        || node.as_index_or_write_node().is_some()
        || node.as_index_and_write_node().is_some()
        || node.as_index_target_node().is_some()
        || is_attr_write(node)
        || node.as_call_target_node().is_some()
}

fn is_attr_write(node: &Node<'_>) -> bool {
    node.as_call_operator_write_node().is_some()
        || node.as_call_or_write_node().is_some()
        || node.as_call_and_write_node().is_some()
}

#[derive(Clone)]
pub enum Typing {
    Declared,
    NarrowIvars,
    // Not all stale narrows: only reads outside this set rely on one.
    Recheck(Rc<FxHashSet<NodeId>>),
}

#[derive(Debug)]
pub struct Recheck {
    pub name: Box<str>,
    pub ty: Box<str>,
    pub accepts: Box<[Accept]>,
}

#[derive(Debug, Clone)]
pub enum Accept {
    NotNil,
    Nil,
    Int,
    Float,
    Bool,
    Class(u32, u32),
    Symbol(Box<str>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Narrowing {
    pub variable: NodeId,
    pub ty: Ty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefKind {
    Def,
    Reader(Option<u32>),
    Writer(Option<u32>),
    Fields(u32),
}

#[derive(Debug, Clone)]
pub struct DefInfo {
    pub name: String,
    pub class: Option<(ClassId, Rc<str>)>,
    pub decl: MethodDecl,
    pub node: NodeId,
    pub kind: DefKind,
    pub nesting: Rc<[Rc<str>]>,
}

pub type Cell = (Rc<[u8]>, Ty);

#[derive(Debug, Clone)]
pub struct LambdaInfo {
    pub node: NodeId,
    pub sig: FnSig,
    // The cells it captures from enclosing scopes, in slot order.
    pub captures: Vec<Rc<[u8]>>,
    pub uses_self: bool,
    pub owner: LambdaOwner,
    // Not a lambda body when set: `recv.method(:name)`, whose function calls
    // the method on the receiver kept where a lambda keeps `self`.
    pub target: Option<MethodTarget>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MethodTarget {
    pub method: MethodId,
    pub slot: Option<u32>,
}

// Not lowered when `Generic`: its types still name the method's type
// parameters, and each instance checks the literal again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LambdaOwner {
    Main,
    Generic,
    Instance(u32),
}

pub type RecordNew = (NewInfo, Box<[(u32, Ty)]>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInfo {
    pub class_id: u32,
    pub size: u32,
    pub pointers: std::sync::Arc<[u32]>,
    // Not left zero: false and 0.0 are values, so a late Bool or Float slot
    // starts as its hole word.
    pub holes: std::sync::Arc<[(u32, i64)]>,
    pub class: ClassId,
    pub init: Option<MethodId>,
    pub core_init: Option<CoreInit>,
}

// Not a call: the core `initialize` only stores, so lowering writes the slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreInit {
    pub message: u32,
    pub status: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RaiseSource {
    // `message` is the offset of the core `Exception#initialize`'s only
    // ivar when `new` would run exactly that, so lowering can store to it.
    Built { skip: usize, message: Option<u32> },
    Object,
    Copy,
    Current,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaiseInfo {
    pub source: RaiseSource,
    pub highlight: bool,
    // The run-time class ID when the raised class is known exactly.
    pub exact: Option<u32>,
}

// The classes one `rescue` clause catches, as run-time ID ranges, and which
// of the runtime's own errors (`pleon_abi::EXC_KINDS`) are among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RescueInfo {
    pub ranges: SmallVec<[(u32, u32); 2]>,
    pub kinds: u32,
}

impl RescueInfo {
    pub fn catches(&self, class_id: u32) -> bool {
        (self.ranges.iter()).any(|&(lo, hi)| (lo..hi).contains(&class_id))
    }
}

#[derive(Debug, Clone)]
pub struct ExternInfo {
    pub name: String,
    pub class: Option<(ClassId, Rc<str>)>,
    pub decl: MethodDecl,
}

const FREEZE_POSITION: &str = "`freeze` on an Array is supported only as a declared constant's \
                               value, an element of an Array literal there, or a new Array stored \
                               in an ivar without a reader, yet";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Method(Option<Rc<str>>, Rc<str>),
    Class(Rc<str>),
    // Not imported: a frozen constant's value, which every unit reading it must only read.
    Frozen(Rc<str>),
    // Not per class: a write of this ivar name that is no fresh `freeze`, anywhere in the program.
    Unsealed(Rc<str>),
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::Method(Some(c), m) => write!(f, "{c}#{m}"),
            Key::Method(None, m) | Key::Class(m) | Key::Frozen(m) | Key::Unsealed(m) => {
                f.write_str(m)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Import {
    pub key: Key,
    pub at: Diagnostic,
    pub declared: Rc<str>,
}

// Not the type table: linking needs only names, sites and what each
// definition reaches outside its unit.
#[derive(Debug, Default)]
pub struct Interface {
    pub defines: Vec<(Key, Diagnostic)>,
    pub namespaces: FxHashSet<Key>,
    pub imports: Vec<Import>,
    pub reach: Vec<Box<[u32]>>,
    pub top: Box<[u32]>,
}

// Not in `TypeTable`: an instance's body is checked into a table of its own,
// but functions are numbered by these lists, which every body shares.
#[derive(Debug, Default)]
pub struct UnitTable {
    pub defs: Vec<DefInfo>,
    pub externs: Vec<ExternInfo>,
    // Lambda literals in source order; each lowers to a function of its own.
    pub lambdas: Vec<LambdaInfo>,
    // Generic methods' instantiations this unit calls or defines.
    pub instances: Vec<Instance>,
    pub fields: Vec<Box<[Option<u32>]>>,
    pub fixnum_ivars: FixnumIvars,
    // Not proven assigned by `initialize`: a read tests the slot for its
    // hole word, by the class compiled code sees and the ivar's offset.
    pub late_ivars: FxHashSet<(ClassId, u32)>,
    pub late_marks: FxHashSet<(ClassId, Rc<[u8]>)>,
    pub inits: FxHashSet<ClassId>,
    pub stubs: FxHashSet<NodeId>,
    // Not every tuple: only the types written into have a box.
    pub boxed_tuples: FxHashSet<Ty>,
    // Not an error: a method a class declares and only its subclasses define
    // raises NoMethodError through the vtable on an instance without one.
    pub abstracts: FxHashSet<(ClassId, Rc<str>)>,
}

pub type Lifted = (Rc<[u8]>, Ty);

#[derive(Debug)]
pub struct OrWriteTys {
    pub read: Ty,
    pub slot: Ty,
}

#[derive(Debug, Default)]
pub struct TypeTable {
    pub node_types: FxHashMap<NodeId, Ty>,
    pub calls: FxHashMap<NodeId, Resolution>,
    pub narrowings: FxHashMap<NodeId, Vec<Narrowing>>,
    pub ivars: FxHashMap<NodeId, u32>,
    pub ivar_receivers: FxHashMap<NodeId, Rc<str>>,
    pub news: FxHashMap<NodeId, NewInfo>,
    pub core_supers: FxHashMap<NodeId, CoreInit>,
    pub raises: FxHashMap<NodeId, RaiseInfo>,
    // `rescue` clauses and `rescue` modifiers.
    pub rescues: FxHashMap<NodeId, RescueInfo>,
    // Calls whose block has a `break`: whether its value is the call's.
    pub breaks: FxHashMap<NodeId, bool>,
    // Range iterations whose value is used, so a literal range needs an object.
    pub kept_ranges: FxHashSet<NodeId>,
    // Not a new String per evaluation for these literal ivar writes: no code
    // can read the ivar, so no one sees the static object.
    pub static_ivar_writes: FxHashSet<NodeId>,
    // Not unit-wide: an instance checks the same literals again, into its own index.
    pub lambda_index: FxHashMap<NodeId, usize>,
    // Not nil in these `[nil]` of `[nil] * n`: the Array's element excludes
    // nil, so each slot holds a hole, and a read before a store raises.
    pub hole_fills: FxHashSet<NodeId>,
    // Locals a lambda shares with the scope that owns them, by that scope's
    // node: they live in cells, created where the scope starts.
    pub cells: FxHashMap<NodeId, Vec<Cell>>,
    // Per `begin` or loop: the locals its clauses, or the code after the
    // loop, may read before the body assigned them, with the nilable type each holds.
    pub lifted: FxHashMap<NodeId, Vec<Lifted>>,
    pub gvar_writes: FxHashMap<NodeId, Ty>,
    // Expressions whose value widens to a union, keyed by the innermost node.
    pub coercions: FxHashMap<NodeId, Ty>,
    // Local reads narrowed from their declared union: (declared, narrowed).
    pub narrowed: FxHashMap<NodeId, (Ty, Ty)>,
    pub rechecks: FxHashMap<NodeId, Recheck>,
    // `is_a?` calls whose receiver may hold what they test.
    pub tests: FxHashMap<NodeId, IsA>,
    pub p_inspects: FxHashSet<NodeId>,
    pub prelude_calls: FxHashSet<NodeId>,
    pub symbol_preludes: FxHashSet<NodeId>,
    // The element a `t[i]`, `first` or `last` on a tuple reads.
    pub tuple_slots: FxHashMap<NodeId, u32>,
    // Argument lists that build a tuple: `return a, b` and `p a, b`.
    pub tuples: FxHashMap<NodeId, Ty>,
    // Blocks whose parameters take apart the tuple yielded to them.
    pub splats: FxHashMap<NodeId, Ty>,
    // Operator writes whose result widens to the local's type when stored.
    pub widened: FxHashMap<NodeId, Ty>,
    // Calls to methods with optional or keyword parameters: what fills each
    // parameter, in the callee's parameter order.
    pub bindings: FxHashMap<NodeId, Box<[Fill]>>,
    // `when` values: the `==` that compares the `case` subject with each.
    pub whens: FxHashMap<NodeId, (MethodId, u32)>,
    pub when_exhausts: FxHashSet<NodeId>,
    // Calls that subclasses override: the slot in `Env::vtables`.
    pub virtuals: FxHashMap<NodeId, u32>,
    // Bare `super`s: each parameter passed on, as declared and as wanted.
    pub zsupers: FxHashMap<NodeId, Box<[Passed]>>,
    // Calls to a generic method: the instance each reaches.
    pub instance_calls: FxHashMap<NodeId, u32>,
    // Class names read as values: each class's run-time ID.
    pub class_values: FxHashMap<NodeId, (u32, Rc<str>)>,
    pub pats: FxHashMap<NodeId, (Pat, Ty)>,
    pub pat_binds: FxHashMap<NodeId, Ty>,
    pub detailed: FxHashSet<NodeId>,
    pub nil_uses: FxHashMap<NodeId, (usize, Cow<'static, str>)>,
    pub nil_checks: FxHashMap<NodeId, (Ty, (usize, Cow<'static, str>))>,
    pub fact_writes: FxHashSet<NodeId>,
    pub dead_thens: FxHashSet<NodeId>,
    pub never_tests: FxHashSet<NodeId>,
    pub dead_elses: FxHashSet<NodeId>,
    pub arg_splits: FxHashMap<NodeId, Box<ArgSplit>>,
    pub param_widen: FxHashMap<ParamKey, (Ty, Ty)>,
    pub nil_guards: FxHashMap<NodeId, (Ty, Ty)>,
    pub arg_misses: FxHashMap<NodeId, ArgMiss>,
    // Not any splat union: one Array plus values its elements may hold.
    pub splat_unions: FxHashSet<NodeId>,
    // Not a Range loop: a block call on `Array[Integer] | Range[Integer]` runs on an Array.
    pub union_iters: FxHashSet<NodeId>,
    // Not the tuple itself: a prelude call gets an Array of its elements.
    pub tuple_arrays: FxHashMap<NodeId, Ty>,
    // Not a Hash: a record literal allocates one object with a slot per key.
    pub hash_records: FxHashMap<NodeId, RecordNew>,
    pub record_fields: FxHashMap<NodeId, u32>,
    pub when_guards: FxHashMap<NodeId, (Ty, Ty)>,
    pub literal_consts: FxHashMap<NodeId, Literal>,
    pub global_consts: FxHashSet<NodeId>,
    pub unset_consts: FxHashSet<NodeId>,
    // Not a top-level slot: `C::NAME` for an Array a class body assigns.
    pub class_consts: FxHashMap<NodeId, Rc<str>>,
    pub argv_reads: FxHashSet<NodeId>,
    // Not a directory per call: every `__dir__` in a unit gives the unit's own.
    pub dir_calls: FxHashSet<NodeId>,
    pub dir: Option<Rc<[u8]>>,
    pub defined_consts: FxHashSet<NodeId>,
    pub singletons: FxHashMap<NodeId, (Rc<str>, u32)>,
    pub or_values: FxHashMap<NodeId, (Ty, Ty)>,
    // Not recorded for a bool result: only the joined type of `a && b`.
    pub and_values: FxHashMap<NodeId, Ty>,
    // Not the read type: the declared type of `@a += 1` on an `Integer?` ivar.
    pub op_write_nils: FxHashMap<NodeId, (Ty, (usize, Cow<'static, str>))>,
    pub or_writes: FxHashMap<NodeId, OrWriteTys>,
    pub attr_op_writes: FxHashMap<NodeId, (u32, Ty)>,
    pub method_op_writes: FxHashMap<NodeId, MethodOpWrite>,
    pub sends: FxHashMap<NodeId, Box<[SendArm]>>,
    pub typed_consts: FxHashMap<NodeId, (Rc<str>, Ty)>,
    pub frozen_calls: FxHashSet<NodeId>,
    pub frozen_ivar_nodes: FxHashSet<NodeId>,
    // Not `frozen_ivar_nodes`: reads of an ivar that holds only fresh frozen Arrays, which nothing else can write.
    pub sealed_ivar_reads: FxHashSet<NodeId>,
    pub fetch_targets: FxHashSet<NodeId>,
}

impl TypeTable {
    // Not a type: `defined?` of a constant is settled while checking, so the
    // right of `defined?(X) && X.foo` is known never to run.
    pub fn folded(&self, node: &Node<'_>) -> Option<bool> {
        if let Some(inner) = node.as_parentheses_node().and_then(|p| front::inner(&p)) {
            return self.folded(&inner);
        }
        if node.as_defined_node().is_some() {
            return Some(self.defined_consts.contains(&NodeId::of(node)));
        }
        if let Some(operand) = front::negated(node) {
            return self.folded(&operand).map(|t| !t);
        }
        if let Some(n) = node.as_and_node() {
            return match (self.folded(&n.left()), self.folded(&n.right())) {
                (Some(false), _) => Some(false),
                (Some(true), Some(r)) => Some(r),
                _ => None,
            };
        }
        let n = node.as_or_node()?;
        match (self.folded(&n.left()), self.folded(&n.right())) {
            (Some(true), _) => Some(true),
            (Some(false), Some(r)) => Some(r),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendArm {
    pub name: Box<str>,
    pub method: MethodId,
    pub slot: Option<u32>,
    pub ret: Ty,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Literal {
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl Literal {
    fn ty(self) -> Ty {
        match self {
            Literal::Int(_) => Ty::Int,
            Literal::Float(_) => Ty::Float,
            Literal::Bool(_) => Ty::Bool,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Pat {
    Any,
    Class(IsA),
    Value {
        class: Option<IsA>,
        member: Ty,
        eq: (MethodId, u32),
    },
    Alt,
    Capture,
    Array {
        class: Option<IsA>,
        member: Ty,
        min: u32,
        rest: bool,
    },
    Tuple {
        class: Option<IsA>,
        member: Ty,
    },
    Hash {
        class: Option<IsA>,
        member: Ty,
        exact: bool,
    },
}

#[derive(Debug)]
pub struct Instance {
    pub class: Option<(ClassId, Rc<str>)>,
    pub method: Rc<str>,
    // The method's name with its type arguments, as in `id[Integer]`.
    pub name: String,
    pub args: Box<[Ty]>,
    pub decl: MethodDecl,
    pub site: u32,
    // Where this unit defines it: the def, and the table of its body.
    pub body: Option<(usize, Box<TypeTable>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnionArms(pub Box<[UnionArm]>);

// One member of a union receiver: its run-time IDs, what it runs, and the
// type that gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnionArm {
    pub class: (u32, u32),
    pub method: MethodId,
    pub overload: u32,
    pub slot: Option<u32>,
    pub ret: Ty,
}

pub type ParamKey = (NodeId, Box<[u8]>);

#[derive(Debug, Clone)]
pub struct Passed {
    pub name: Rc<[u8]>,
    // Not one type: the local is read as `held`, is known to be `current`
    // here, and the superclass's method takes `want`.
    pub held: Ty,
    pub current: Ty,
    pub want: Ty,
}

// Not a type error: other members of a wider key or element answer `miss`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgMiss {
    // Not the argument's index among the args: its place among the call's values.
    pub index: usize,
    pub wide: Ty,
    pub test: IsA,
    pub miss: Ty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsA {
    // The tested member, or for a class, the class itself.
    pub ty: Ty,
    pub always: bool,
    // For a class: its run-time IDs, and whether every member the receiver
    // may hold that passes is a subclass of it, so non-nil means it passes.
    pub class: Option<(u32, u32, bool)>,
}

#[derive(Debug, Default)]
struct Cover {
    matched: SmallVec<[Ty; 4]>,
    full: SmallVec<[Ty; 4]>,
}

fn is_underscore(target: &Node<'_>) -> bool {
    target
        .as_local_variable_target_node()
        .is_some_and(|t| t.name().as_slice() == b"_")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    Arg(u32),
    Default,
}

impl UnitTable {
    pub fn decl_of(&self, method: MethodId) -> Option<&MethodDecl> {
        match (method.def_index(), method.extern_index()) {
            (Some(i), _) => Some(&self.defs[i].decl),
            (_, Some(i)) => Some(&self.externs[i].decl),
            _ => None,
        }
    }

    pub fn in_class(&self, method: MethodId) -> bool {
        match (method.def_index(), method.extern_index()) {
            (Some(i), _) => self.defs[i].class.is_some(),
            (_, Some(i)) => self.externs[i].class.is_some(),
            _ => false,
        }
    }
}

#[derive(Debug, Default)]
pub struct Checked {
    pub table: TypeTable,
    pub shared: UnitTable,
    pub referenced_decls: Vec<String>,
    pub interface: Interface,
    // Not lowerable as it is: only with ivar narrowing does MIR know the slot's
    // layout at an operator write that changes it.
    pub ivar_relayout: bool,
}

// Not a result struct with diagnostics beside the table: a table from a unit
// that failed to check is incomplete, and nothing should be able to lower it.
pub fn check_unit(unit: &SourceUnit<'_>, env: &Env) -> Result<Checked, Vec<Diagnostic>> {
    let collected = collect(unit, env, Typing::Declared)?;
    let program = collected.defines().collect();
    collected.check(&program, &FxHashMap::default(), 0)
}

// Not `check_unit_with_core`: what the CLI prints for a unit, where a failed
// check is repeated without the bodies of defs nothing reaches.
#[cfg(test)]
pub fn diagnose_with_core(unit: &SourceUnit<'_>, env: &Env) -> Vec<Diagnostic> {
    let Err(all) = check_unit_with_core(unit, env) else {
        return Vec::new();
    };
    let reach = crate::reach::reach(&[unit], &FxHashSet::default());
    if reach.unreached.is_empty() {
        return all;
    }
    let live = Rc::new(reach.names);
    let remaining = check_with_core(unit, env, Some(live)).err();
    let remaining = remaining.unwrap_or_default();
    crate::reach::demote(&[unit], &reach.unreached, all, remaining)
}

// Not `check_unit`: `raise` names classes the core library defines.
#[cfg(test)]
pub fn check_unit_with_core(unit: &SourceUnit<'_>, env: &Env) -> Result<Checked, Vec<Diagnostic>> {
    check_with_core(unit, env, None)
}

#[cfg(test)]
fn check_with_core(
    unit: &SourceUnit<'_>,
    env: &Env,
    live: Option<Rc<FxHashSet<Vec<u8>>>>,
) -> Result<Checked, Vec<Diagnostic>> {
    let check = |typing| {
        unit.dead_arms.reset();
        let mut program: FxHashSet<_> = core_defines(env).collect();
        let mut collected = collect(unit, env, typing)?;
        if let Some(live) = &live {
            collected = collected.only(Rc::clone(live));
        }
        program.extend(collected.defines());
        let constants = collected.constants().map(|name| (name, 1)).collect();
        collected.check(&program, &constants, 1)
    };
    // Not validating MIR as the CLI does: a layout change is rare in tests.
    match check(Typing::Declared) {
        Ok(checked) if !checked.ivar_relayout => Ok(checked),
        _ => check(Typing::NarrowIvars),
    }
}

// Not defined by any unit: ruby/rbs declares them and the runtime has them.
pub fn core_defines(env: &Env) -> impl Iterator<Item = Key> + '_ {
    let classes = (env.classes.iter())
        .filter(|c| c.core)
        .map(|c| Key::Class(Rc::clone(&c.name)));
    let methods = types::rbs_core::runtime_methods()
        .map(|(class, method)| Key::Method(Some(Rc::from(class)), Rc::from(method)));
    classes.chain(methods)
}

pub struct Collected<'a, 'u>(Checker<'a, 'u>);

// Not checked in one pass: whether a method declared in RBS is defined
// depends on every unit's defs.
pub fn collect<'a, 'u>(
    unit: &'a SourceUnit<'u>,
    env: &'a Env,
    typing: Typing,
) -> Result<Collected<'a, 'u>, Vec<Diagnostic>> {
    let mut cx = Checker {
        unit,
        env,
        program: None,
        constants: None,
        index: 0,
        source_dir: None,
        checked: Checked::default(),
        diagnostics: Vec::new(),
        locals: Locals::default(),
        scopes: Vec::new(),
        scratch: Vec::new(),
        sigs: Sigs::default(),
        reachable: true,
        skipped: FxHashSet::default(),
        fetch_read: None,
        chained_nil: None,
        elem_reads: FxHashSet::default(),
        fetch_locals: FxHashSet::default(),
        fetch_defs: FxHashSet::default(),
        fetch_pending: FxHashSet::default(),
        read_ivars: None,
        method: None,
        method_name: Cow::Borrowed(""),
        class: None,
        nesting: Rc::from([]),
        in_init: false,
        init_summaries: FxHashMap::default(),
        late: FxHashSet::default(),
        in_top_lambda: false,
        in_body: false,
        env_fibers: std::cell::OnceCell::new(),
        defs: FxHashMap::default(),
        classes: FxHashMap::default(),
        class_items: Vec::new(),
        namespaces: FxHashSet::default(),
        latest: Vec::new(),
        current: None,
        block_calls: Vec::new(),
        jumps: Vec::new(),
        imports: FxHashMap::default(),
        extern_methods: FxHashMap::default(),
        extern_keys: Vec::new(),
        define_keys: Vec::new(),
        frozen_keys: Vec::new(),
        freeze_ok: FxHashSet::default(),
        void_defs: FxHashSet::default(),
        frozen_hashes: FxHashMap::default(),
        user_methods: FxHashSet::default(),
        frozen_ivars: FxHashSet::default(),
        frozen_pairs: FxHashSet::default(),
        unsealed: FxHashSet::default(),
        has_freeze: unit.source().windows(6).any(|w| w == b"freeze"),
        refs: Vec::new(),
        params: SmallVec::new(),
        param_locals: SmallVec::new(),
        captures: Captures::default(),
        inferring: false,
        lifting: Vec::new(),
        handling: None,
        handlings: Vec::new(),
        rescue_bound: FxHashSet::default(),
        block_param: None,
        subst: None,
        keyword_tys: FxHashMap::default(),
        preset: FxHashMap::default(),
        inferred: Vec::new(),
        forced: FxHashSet::default(),
        widened: FxHashMap::default(),
        live: None,
        missed: Vec::new(),
        widenings: 0,
        rewidened: false,
        in_dead: SmallVec::new(),
        conflicts: Vec::new(),
        elem_hints: FxHashMap::default(),
        hash_hints: FxHashMap::default(),
        pending: FxHashSet::default(),
        pending_hashes: FxHashSet::default(),
        hinted: false,
        requests: FxHashSet::default(),
        typing,
        ivar_narrowed: false,
        clobbering_loops: FxHashSet::default(),
        found_clobbering: Vec::new(),
        user_code_loops: 0,
        clean_loops: Vec::new(),
        literals: FxHashMap::default(),
        arrays: FxHashMap::default(),
        objects: FxHashMap::default(),
        class_spans: Vec::new(),
        body_consts: FxHashMap::default(),
        sites: defined::Sites::default(),
    };
    cx.diagnostics = front::validate(unit);
    if !cx.diagnostics.is_empty() {
        return Err(cx.diagnostics);
    }
    let own: FxHashSet<&[u8]> = (unit.statements().iter())
        .filter_map(|s| front::Method::of(&s))
        .filter(|m| !m.singleton())
        .map(|m| m.name())
        .collect();
    let closure_names = (cx.env.object_methods.iter())
        .filter(|(n, d)| d.block.is_some() && !own.contains(n.as_bytes()))
        .map(|(n, _)| Box::from(n.as_bytes()))
        .collect();
    cx.captures = Captures::of(unit, closure_names);
    cx.collect_defs();
    cx.collect_unsealed();
    cx.define_keys = cx.define_keys();
    Ok(Collected(cx))
}

impl<'a, 'u> Collected<'a, 'u> {
    pub fn defines(&self) -> impl Iterator<Item = Key> + '_ {
        self.0.define_keys.iter().map(|(k, _)| k.clone())
    }

    pub fn constants(&self) -> impl Iterator<Item = Rc<[u8]>> + '_ {
        self.0.unit.statements().into_iter().filter_map(|s| {
            let w = s.as_constant_write_node()?;
            if front::is_definition(&s) {
                return None;
            }
            Some(Rc::from(w.name().as_slice()))
        })
    }

    pub fn in_dir(mut self, dir: &std::path::Path) -> Self {
        self.0.source_dir = Some(Rc::from(dir.as_os_str().as_encoded_bytes()));
        self
    }

    pub fn only(mut self, live: Rc<FxHashSet<Vec<u8>>>) -> Self {
        self.0.live = Some(live);
        self
    }

    pub fn check(
        self,
        program: &'a FxHashSet<Key>,
        constants: &'a FxHashMap<Rc<[u8]>, usize>,
        index: usize,
    ) -> Result<Checked, Vec<Diagnostic>> {
        let mut checking = [self.check_top(program, constants, index)?];
        instantiate(&mut checking)?;
        let [checking] = checking;
        checking.finish()
    }

    // `constants` maps each name to the first unit that assigns it.
    // Not finished: other units' calls may still ask for instances of this
    // unit's generic methods.
    pub fn check_top(
        self,
        program: &'a FxHashSet<Key>,
        constants: &'a FxHashMap<Rc<[u8]>, usize>,
        index: usize,
    ) -> Result<Checking<'a, 'u>, Vec<Diagnostic>> {
        // Not recursion: each local a widening reaches through another takes
        // a check of its own, and a long chain of them would overflow.
        let mut next = self;
        loop {
            next = match next.check_round(program, constants, index)? {
                ControlFlow::Continue(again) => again,
                ControlFlow::Break(done) => return Ok(done),
            };
        }
    }

    fn check_round(
        self,
        program: &'a FxHashSet<Key>,
        constants: &'a FxHashMap<Rc<[u8]>, usize>,
        index: usize,
    ) -> Result<ControlFlow<Checking<'a, 'u>, Self>, Vec<Diagnostic>> {
        let mut cx = self.0;
        cx.program = Some(program);
        cx.constants = Some(constants);
        cx.index = index;
        let unit = cx.unit;
        cx.scopes.push(NodeId::of(&unit.ast.node()));
        (
            cx.user_methods,
            cx.frozen_ivars,
            cx.frozen_pairs,
            cx.unsealed,
        ) = program_names(program);
        (cx.literals, cx.arrays) = literal_constants(&unit.statements(), &cx.user_methods);
        cx.objects = cx.object_constants(&unit.statements());
        cx.sites = cx.constant_sites();
        for (at, stmt) in unit.statements().iter().enumerate() {
            if front::require_path(&stmt).is_some() {
                continue;
            }
            if let Some(def) = front::Method::of(&stmt) {
                cx.def(&stmt, &def, None);
            } else if front::is_definition(&stmt) {
                for nested in front::definitions([stmt]) {
                    cx.nesting = nested.nesting;
                    cx.definition(&nested.stmt, &nested.def);
                }
                cx.nesting = Rc::from([]);
            } else {
                let kept = cx.lifting.len();
                cx.lift_loop_writes(&stmt, unit.statements().iter().skip(at + 1));
                cx.expr(&stmt, false);
                if cx.lifting.len() > kept {
                    cx.lifted_by_loop(&stmt, kept);
                }
            }
        }
        cx.recursive_blocks();
        // Not carrying anything else over: types found while those narrows
        // were kept do not hold without them.
        if !cx.found_clobbering.is_empty() {
            let mut again = collect(cx.unit, cx.env, cx.typing.clone())?.0;
            again.clobbering_loops = std::mem::take(&mut cx.clobbering_loops);
            again.clobbering_loops.extend(cx.found_clobbering.drain(..));
            again.fetch_defs = std::mem::take(&mut cx.fetch_defs);
            again.live = cx.live;
            again.source_dir = cx.source_dir.take();
            cx.unit.dead_arms.reset();
            return Ok(ControlFlow::Continue(Collected(again)));
        }
        // Not Array[nil] for an empty Array nothing writes or passes on: no
        // element type has a layout for nil, and any fits an Array that
        // never holds an element.
        if cx.requests.is_empty() && cx.widenings == 0 {
            let before = cx.elem_hints.len();
            for key in cx.pending.difference(&cx.pending_hashes) {
                cx.elem_hints.entry(key.clone()).or_insert(Ty::Int);
            }
            let mut filled = false;
            for key in &cx.pending_hashes {
                let (k, v) = cx.hash_hints.entry(key.clone()).or_default();
                for part in [k, v] {
                    if part.is_none() {
                        *part = Some(Ty::Int);
                        filled = true;
                    }
                }
            }
            if filled || cx.elem_hints.len() > before {
                cx.hinted = true;
                cx.widenings += 1;
            }
        }
        // Not a rollback of one method: checking the unit again with those
        // literals as Arrays is simpler, and happens once per such literal.
        if !cx.requests.is_empty() || cx.widenings > 0 {
            let mut again = collect(cx.unit, cx.env, cx.typing.clone())?.0;
            again.source_dir = cx.source_dir.take();
            again.forced = std::mem::take(&mut cx.forced);
            again.forced.extend(cx.requests.drain());
            // Not carried when a hint is new: widenings found while the
            // element type was nil do not hold once it is known.
            if !cx.hinted {
                again.widened = std::mem::take(&mut cx.widened);
            }
            again.conflicts = std::mem::take(&mut cx.conflicts);
            again.elem_hints = std::mem::take(&mut cx.elem_hints);
            again.hash_hints = std::mem::take(&mut cx.hash_hints);
            again.clobbering_loops = std::mem::take(&mut cx.clobbering_loops);
            again.fetch_defs = std::mem::take(&mut cx.fetch_defs);
            again.live = cx.live;
            cx.unit.dead_arms.reset();
            return Ok(ControlFlow::Continue(Collected(again)));
        }
        // Not an error in a def left unchecked: those about its declaration are
        // found before any body is checked, and the check of every body has
        // them too.
        let mut diagnostics = std::mem::take(&mut cx.diagnostics);
        diagnostics.retain(|d| !cx.def_at(d).is_some_and(|i| cx.skips(i)));
        cx.diagnostics = diagnostics;
        // Not before the other rounds settle: an error they fix is no reason
        // to read a local like `fetch`. Not for a def whose errors were all
        // dropped above.
        let offsets: Vec<u32> = cx.diagnostics.iter().filter_map(|d| d.offset).collect();
        cx.fetch_pending
            .retain(|n| offsets.iter().any(|&o| n.start <= o && o < n.end));
        if !cx.fetch_pending.is_empty() {
            let mut again = collect(cx.unit, cx.env, cx.typing.clone())?.0;
            again.source_dir = cx.source_dir.take();
            again.forced = std::mem::take(&mut cx.forced);
            again.widened = std::mem::take(&mut cx.widened);
            again.conflicts = std::mem::take(&mut cx.conflicts);
            again.elem_hints = std::mem::take(&mut cx.elem_hints);
            again.hash_hints = std::mem::take(&mut cx.hash_hints);
            again.clobbering_loops = std::mem::take(&mut cx.clobbering_loops);
            again.fetch_defs = std::mem::take(&mut cx.fetch_defs);
            again.fetch_defs.extend(cx.fetch_pending.drain());
            again.live = cx.live;
            cx.unit.dead_arms.reset();
            return Ok(ControlFlow::Continue(Collected(again)));
        }
        if cx.diagnostics.is_empty() {
            Ok(ControlFlow::Break(Checking(cx)))
        } else {
            cx.fail_conflicts();
            Err(crate::reach::sort_by_offset(cx.diagnostics))
        }
    }
}

pub struct Checking<'a, 'u>(Checker<'a, 'u>);

struct Widened {
    ty: Ty,
    at: u32,
    dead: SmallVec<[NodeId; 1]>,
}

// Not one pass: an instance's body may call other generic methods, in its
// unit or another, with its own type arguments.
pub fn instantiate(checking: &mut [Checking<'_, '_>]) -> Result<(), Vec<Diagnostic>> {
    type Key = (usize, Option<ClassId>, Rc<str>, Box<[Ty]>);
    let mut done: FxHashSet<Key> = FxHashSet::default();
    let mut seen = vec![0; checking.len()];
    loop {
        let mut todo: Vec<Key> = Vec::new();
        for (u, c) in checking.iter().enumerate() {
            let instances = &c.0.checked.shared.instances;
            for i in &instances[seen[u]..] {
                let class = i.class.as_ref().map(|c| c.0);
                // Not the first unit that defines it: every unit that calls
                // a prelude def has its own copy, to inline its instances.
                let owner = (std::iter::once(u).chain(0..checking.len()))
                    .find(|&o| checking[o].0.def_entry(class, &i.method).is_some())
                    .unwrap_or(u);
                let key = (owner, class, Rc::clone(&i.method), i.args.clone());
                if !done.contains(&key) {
                    done.insert(key.clone());
                    todo.push(key);
                }
            }
            seen[u] = instances.len();
        }
        if todo.is_empty() {
            return Ok(());
        }
        for (owner, class, method, args) in todo {
            checking[owner].instantiate(class, &method, &args)?;
        }
    }
}

impl Checking<'_, '_> {
    // Not an error for a method another unit defines: false lets the caller try the next.
    pub fn instantiate(
        &mut self,
        class: Option<ClassId>,
        name: &str,
        args: &[Ty],
    ) -> Result<bool, Vec<Diagnostic>> {
        let cx = &mut self.0;
        let Some((index, _)) = cx.def_entry(class, name) else {
            return Ok(false);
        };
        let i = match cx.find_instance(class, name, args) {
            Some(i) => i,
            None => {
                let decl = cx.checked.shared.defs[index].decl.instantiate(args);
                cx.instance(class, name, args.into(), &decl, 0)
            }
        } as usize;
        if cx.checked.shared.instances[i].body.is_some() {
            return Ok(true);
        }
        let unit = cx.unit;
        let target = cx.checked.shared.defs[index].node;
        let nesting = Rc::clone(&cx.checked.shared.defs[index].nesting);
        // Only the statement holding it is searched.
        let found = unit.statements().iter().find_map(|stmt| {
            let at = NodeId::of(&stmt);
            if at == target {
                return Some(stmt);
            }
            if at.start > target.start || target.end > at.end {
                return None;
            }
            front::definitions([stmt])
                .into_iter()
                .find_map(|nested| nested.def.body().find(|n| NodeId::of(n) == target))
        });
        let node = found.expect("a generic def's node");
        let def = front::Method::of(&node).expect("a def");
        cx.nesting = nesting;
        let outer = std::mem::take(&mut cx.checked.table);
        // Not the template's widened locals: their types name the type
        // parameters.
        let template = std::mem::take(&mut cx.widened);
        let body = loop {
            cx.rewidened = false;
            let dead = unit.dead_arms.mark();
            let errors = cx.diagnostics.len();
            let lambdas = cx.checked.shared.lambdas.len();
            let instances = cx.checked.shared.instances.len();
            cx.subst = Some((i as u32, args.into()));
            cx.def(&node, &def, class);
            cx.subst = None;
            let body = std::mem::take(&mut cx.checked.table);
            if !cx.rewidened {
                break body;
            }
            unit.dead_arms.rewind(dead);
            cx.diagnostics.truncate(errors);
            cx.checked.shared.lambdas.truncate(lambdas);
            cx.checked.shared.instances.truncate(instances);
        };
        cx.widened = template;
        cx.nesting = Rc::from([]);
        cx.checked.table = outer;
        cx.checked.shared.instances[i].body = Some((index, Box::new(body)));
        // Not where the prelude def is written: the program never wrote it.
        if cx.checked.shared.defs[index].node.start >= unit.prelude {
            let at = cx.checked.shared.instances[i].site;
            let label = front::prelude_label(&format!("Object#{name}")).unwrap_or_default();
            for d in &mut cx.diagnostics {
                let msg = format!("in `{label}`: {}", d.message);
                *d = Diagnostic {
                    severity: d.severity,
                    ..unit.error_offset(at, msg)
                };
            }
        }
        if cx.diagnostics.is_empty() {
            Ok(true)
        } else {
            cx.fail_conflicts();
            Err(std::mem::take(&mut cx.diagnostics))
        }
    }

    pub fn missed(&self) -> impl Iterator<Item = Vec<u8>> + '_ {
        self.0.missed.iter().map(|n| n.as_bytes().to_vec())
    }

    pub fn finish(self) -> Result<Checked, Vec<Diagnostic>> {
        let mut cx = self.0;
        let diags = cx.promote_gate();
        if !diags.is_empty() {
            return Err(diags);
        }
        cx.late_ivars();
        cx.interface();
        let frozen = cx.frozen_reads();
        if !frozen.is_empty() {
            return Err(frozen);
        }
        Ok(cx.checked)
    }
}

// Not flow-sensitive types yet: a local keeps the type it first gets.
// Not a separate map for ivars: `initialize` needs the same
// definite-assignment checks as locals, keyed by their `@` names.
#[derive(Default)]
struct Locals {
    index: FxHashMap<Rc<[u8]>, usize>,
    types: Vec<Option<Ty>>,
    // The scope that owns each local.
    owners: Vec<NodeId>,
    // Whether a lambda assigns each local.
    shared: Vec<bool>,
    // Not widened by any write: a type declared by RBS for an ivar, or by
    // `#:` where a local is first written.
    fixed: Vec<bool>,
    param: Vec<bool>,
    ivar: Vec<bool>,
    defined: Vec<bool>,
    writes: Vec<Write>,
    // The type a local holds here when narrower than declared.
    narrow: Narrow,
    ivar_clobbers: u32,
    narrowed_ivar_reads: Vec<usize>,
}

type Narrow = SmallVec<[Held; 4]>;

struct Write {
    local: usize,
    node: NodeId,
    // The value's type when narrower than declared.
    stored: Option<Ty>,
}

#[derive(Clone, PartialEq)]
struct Held {
    local: usize,
    ty: Ty,
    // Not dropped when rechecking: a read may still rely on it after testing
    // the value again at run time.
    stale: bool,
}

impl Held {
    fn live(local: usize, ty: Ty) -> Self {
        Held {
            local,
            ty,
            stale: false,
        }
    }
}

fn entry(narrow: &[Held], i: usize) -> Option<&Held> {
    narrow.iter().find(|h| h.local == i)
}

fn live(narrow: &[Held], i: usize) -> Option<&Ty> {
    entry(narrow, i).filter(|h| !h.stale).map(|h| &h.ty)
}

// What a condition tells about locals when it holds, and when it does not.
type Facts = SmallVec<[Held; 2]>;
type Split = (Facts, Facts);
type PartialHash = (Option<Ty>, Option<Ty>);

type DefEntry = (Option<ClassId>, usize, u32);

#[derive(Debug, Clone, Copy)]
enum Ref {
    Def(usize),
    Class(usize),
    Import(u32),
}

struct Checker<'a, 'u> {
    unit: &'a SourceUnit<'u>,
    env: &'a Env,
    program: Option<&'a FxHashSet<Key>>,
    constants: Option<&'a FxHashMap<Rc<[u8]>, usize>>,
    index: usize,
    // Not from `unit.path`: that is the display path, and may go through a symlink.
    source_dir: Option<Rc<[u8]>>,
    checked: Checked,
    diagnostics: Vec<Diagnostic>,
    locals: Locals,
    scopes: Vec<NodeId>,
    scratch: Vec<Vec<bool>>,
    sigs: Sigs,
    reachable: bool,
    skipped: FxHashSet<NodeId>,
    fetch_read: Option<NodeId>,
    chained_nil: Option<NodeId>,
    // Not `T?`: an `Array[T?]` built from these would fit no `Array[T]`.
    elem_reads: FxHashSet<NodeId>,
    fetch_locals: FxHashSet<Box<[u8]>>,
    // Not every def with such locals: only those that failed to check with
    // `T?`, so a program that checked before keeps its nil.
    fetch_defs: FxHashSet<NodeId>,
    fetch_pending: FxHashSet<NodeId>,
    read_ivars: Option<FxHashSet<Box<[u8]>>>,
    method: Option<MethodDecl>,
    method_name: Cow<'a, str>,
    class: Option<ClassId>,
    nesting: Rc<[Rc<str>]>,
    in_init: bool,
    init_summaries: FxHashMap<(ClassId, ClassId, Rc<str>), Option<Rc<init::InitSummary>>>,
    late: FxHashSet<(ClassId, Rc<[u8]>)>,
    in_top_lambda: bool,
    in_body: bool,
    // Not recomputed per call site: the Env is fixed while checking, and the
    // walk covers every declaration in it.
    env_fibers: std::cell::OnceCell<Vec<Ty>>,
    defs: FxHashMap<Box<str>, SmallVec<[DefEntry; 1]>>,
    classes: FxHashMap<ClassId, (usize, u32)>,
    class_items: Vec<(ClassId, u32)>,
    namespaces: FxHashSet<ClassId>,
    latest: Vec<usize>,
    current: Option<usize>,
    imports: FxHashMap<Key, u32>,
    extern_methods: FxHashMap<Option<ClassId>, FxHashMap<Rc<str>, usize>>,
    extern_keys: Vec<Key>,
    define_keys: Vec<(Key, u32)>,
    frozen_keys: Vec<(Key, u32)>,
    freeze_ok: FxHashSet<NodeId>,
    void_defs: FxHashSet<NodeId>,
    frozen_hashes: FxHashMap<Rc<str>, Named<Literal>>,
    user_methods: FxHashSet<&'a str>,
    // Not the keys: a read asks by name first, so a program with no frozen ivar builds none.
    frozen_ivars: FxHashSet<&'a [u8]>,
    // Not built as keys: a read looks up these borrowed names without allocating.
    frozen_pairs: FxHashSet<(&'a str, &'a [u8])>,
    unsealed: FxHashSet<&'a str>,
    has_freeze: bool,
    refs: Vec<(Option<usize>, Ref)>,
    // (caller def, callee def) for each call that passes a block.
    block_calls: Vec<(usize, usize)>,
    jumps: Vec<Jumps>,
    params: SmallVec<[Rc<[u8]>; 4]>,
    // Not looked up by name: a block parameter may shadow one of `params`.
    param_locals: SmallVec<[usize; 4]>,
    captures: Captures,
    // Inside a lambda whose return type comes from its body.
    inferring: bool,
    lifting: Vec<Lift>,
    handling: Option<Ty>,
    handlings: Vec<Option<Ty>>,
    rescue_bound: FxHashSet<usize>,
    // The current method's `&blk` parameter.
    block_param: Option<&'a [u8]>,
    // The generic method instance being checked, and its type arguments.
    subst: Option<(u32, Box<[Ty]>)>,
    // Not checked twice: a keyword value checked to bind type parameters is
    // reused when the arguments are matched with the parameters.
    keyword_tys: FxHashMap<NodeId, Option<Ty>>,
    // Not a node of its own: a multiple assignment target passes the value it
    // got to `[]=` or a writer as if it were the argument.
    preset: FxHashMap<NodeId, Ty>,
    // Mixed literals typed as tuples, with the method checking them.
    inferred: Vec<(NodeId, Option<usize>, Ty)>,
    // Mixed literals to type as Arrays: their tuple reached an Array-only use.
    forced: FxHashSet<NodeId>,
    // Not replaced: an entry only gains members, since checks that replaced
    // each other's findings would repeat forever.
    widened: FxHashMap<(NodeId, Rc<[u8]>), Widened>,
    live: Option<Rc<FxHashSet<Vec<u8>>>>,
    missed: Vec<Box<str>>,
    widenings: usize,
    // Not `widenings`: an element hint counts there too.
    rewidened: bool,
    in_dead: SmallVec<[NodeId; 1]>,
    // Not failed at once when a never-running body's widening keeps a later
    // write from fitting: a later check may report only what follows from it.
    conflicts: Vec<NodeId>,
    elem_hints: FxHashMap<(NodeId, Rc<[u8]>), Ty>,
    hash_hints: FxHashMap<(NodeId, Rc<[u8]>), PartialHash>,
    pending: FxHashSet<(NodeId, Rc<[u8]>)>,
    pending_hashes: FxHashSet<(NodeId, Rc<[u8]>)>,
    hinted: bool,
    // Literals newly found to need that, for the next check of the unit.
    requests: FxHashSet<NodeId>,
    typing: Typing,
    // Not looking for user code until set: no ivar narrow exists to end.
    ivar_narrowed: bool,
    clobbering_loops: FxHashSet<NodeId>,
    found_clobbering: Vec<NodeId>,
    user_code_loops: u32,
    clean_loops: Vec<NodeId>,
    literals: FxHashMap<Rc<[u8]>, Literal>,
    arrays: FxHashMap<Rc<[u8]>, Ty>,
    objects: FxHashMap<Rc<[u8]>, Ty>,
    // Not `self`'s class: a `def self.x` still reads its body's constants.
    class_spans: Vec<(NodeId, ClassId)>,
    body_consts: FxHashMap<ClassId, FxHashMap<Rc<[u8]>, BodyConst>>,
    sites: defined::Sites,
}

#[derive(Clone)]
enum BodyConst {
    Literal(Literal),
    Array(Ty),
    Typed(Rc<str>, Ty),
}

// A local a `begin`'s clauses read that its body is the first to assign: it
// is nil until then, so it is declared nilable.
struct Lift {
    scope: NodeId,
    name: Rc<[u8]>,
    declared: Option<(usize, Ty)>,
}

// The `next`s and `break`s of the innermost loop or block, by offset.
#[derive(Default)]
struct Jumps {
    block: bool,
    nexts: Vec<JumpOut>,
    breaks: Vec<JumpOut>,
}

struct JumpOut {
    at: u32,
    ty: Ty,
    value: Option<NodeId>,
}

type BlockOutcome = (Option<Ty>, Vec<JumpOut>);

// One way out of a `begin`: what it leaves in the locals, and its value.
struct Exit<'n> {
    defined: Vec<bool>,
    narrow: Narrow,
    reachable: bool,
    ty: Option<Ty>,
    last: Option<Node<'n>>,
}

struct CallSite<'a, 'n> {
    node: &'a Node<'n>,
    name: &'a str,
    receiver: Option<Ty>,
    explicit_self: bool,
    args: &'a [Node<'n>],
    used: bool,
    want: Option<&'a Ty>,
}

enum Use<'a> {
    Exit,
    SelfRef,
    Call(&'a str),
}

enum Callee<'pr> {
    Implicit(&'pr [u8]),
    Inherited(&'pr [u8]),
    Super,
    Explicit(&'pr [u8]),
    New(Node<'pr>),
    NewOf(Option<ClassId>),
}

#[derive(Default)]
struct Callees<'pr>(Vec<Callee<'pr>>);

impl<'pr> Visit<'pr> for Callees<'pr> {
    fn visit_call_node(&mut self, node: &CallNode<'pr>) {
        let name = node.name().as_slice();
        self.0.push(match node.receiver() {
            None => Callee::Implicit(name),
            Some(r) if front::class_call(node) => Callee::New(r),
            Some(_) => Callee::Explicit(name),
        });
        ruby_prism::visit_call_node(self, node);
    }

    fn visit_call_target_node(&mut self, node: &ruby_prism::CallTargetNode<'pr>) {
        self.0.push(Callee::Explicit(node.name().as_slice()));
        ruby_prism::visit_call_target_node(self, node);
    }

    fn visit_super_node(&mut self, node: &ruby_prism::SuperNode<'pr>) {
        self.0.push(Callee::Super);
        ruby_prism::visit_super_node(self, node);
    }

    fn visit_forwarding_super_node(&mut self, node: &ruby_prism::ForwardingSuperNode<'pr>) {
        self.0.push(Callee::Super);
        ruby_prism::visit_forwarding_super_node(self, node);
    }
}

// Not an overwrite: a colliding key would hand codegen another node's entry.
fn record<V>(map: &mut FxHashMap<NodeId, V>, node: &Node<'_>, value: V) {
    let id = NodeId::of(node);
    let previous = map.insert(id, value);
    assert!(previous.is_none(), "NodeId collision at {id:?}");
}

// Not the result's type: `stored` is the writer's parameter type, set only
// when the result must be widened to it.
#[derive(Debug)]
pub struct MethodOpWrite {
    pub methods: [MethodId; 2],
    pub slots: [Option<u32>; 2],
    pub stored: Option<Ty>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Promote {
    Arith(RuntimeFn),
    Step(RuntimeFn),
    Unary(RuntimeFn),
    Cmp(CmpOp),
    Spaceship,
    Zero,
    ToI,
    ToS,
    ToF,
    Div,
    Mod,
    Pow,
    Shl,
    Shr,
    Bit,
    And,
    Or,
    Xor,
    Invert,
    Even,
    Odd,
    Pass,
}

// Not every builtin: these lower an Integer
// operand or result as a tagged word, or read it only as an index CRuby
// converts with NUM2LONG; the rest still assume a raw i64.
pub fn promote_kind(method: MethodId, overload: u32) -> Option<Promote> {
    use MethodId as M;
    let int_op = builtin_for(method, overload).is_some_and(|b| b.receiver == Some(Ty::Int));
    if int_op && overload != WITH_SAME {
        return match method {
            M::INTEGER_ADD
            | M::INTEGER_SUB
            | M::INTEGER_MUL
            | M::INTEGER_DIV
            | M::INTEGER_MOD
            | M::INTEGER_POW
            | M::INTEGER_LT
            | M::INTEGER_LE
            | M::INTEGER_GT
            | M::INTEGER_GE
            | M::INTEGER_EQ
            | M::INTEGER_NE => Some(Promote::Pass),
            _ => None,
        };
    }
    if !method.is_builtin() {
        return Some(Promote::Pass);
    }
    Some(match method {
        M::INTEGER_ADD => Promote::Arith(RuntimeFn::IntAdd),
        M::INTEGER_SUB => Promote::Arith(RuntimeFn::IntSub),
        M::INTEGER_MUL => Promote::Arith(RuntimeFn::IntMul),
        M::INTEGER_SUCC => Promote::Step(RuntimeFn::IntAdd),
        M::INTEGER_PRED => Promote::Step(RuntimeFn::IntSub),
        M::INTEGER_NEG => Promote::Unary(RuntimeFn::IntNeg),
        M::INTEGER_ABS => Promote::Unary(RuntimeFn::IntAbs),
        M::INTEGER_LT => Promote::Cmp(CmpOp::Lt),
        M::INTEGER_LE => Promote::Cmp(CmpOp::Le),
        M::INTEGER_GT => Promote::Cmp(CmpOp::Gt),
        M::INTEGER_GE => Promote::Cmp(CmpOp::Ge),
        M::INTEGER_EQ => Promote::Cmp(CmpOp::Eq),
        M::INTEGER_NE => Promote::Cmp(CmpOp::Ne),
        M::INTEGER_CMP => Promote::Spaceship,
        M::INTEGER_ZERO => Promote::Zero,
        M::INTEGER_TO_I => Promote::ToI,
        M::INTEGER_TO_S => Promote::ToS,
        M::INTEGER_TO_F => Promote::ToF,
        M::INTEGER_DIV => Promote::Div,
        M::INTEGER_MOD => Promote::Mod,
        M::INTEGER_POW => Promote::Pow,
        M::INTEGER_SHL => Promote::Shl,
        M::INTEGER_SHR => Promote::Shr,
        M::INTEGER_BIT => Promote::Bit,
        M::INTEGER_AND => Promote::And,
        M::INTEGER_OR => Promote::Or,
        M::INTEGER_XOR => Promote::Xor,
        M::INTEGER_INVERT => Promote::Invert,
        M::INTEGER_EVEN => Promote::Even,
        M::INTEGER_ODD => Promote::Odd,
        M::INTEGER_DIVMOD
        | M::INTEGER_TIMES
        | M::INTEGER_UPTO
        | M::INTEGER_STEP
        | M::KERNEL_INTEGER
        | M::STRING_TO_I
        | M::FLOAT_ADD
        | M::FLOAT_SUB
        | M::FLOAT_MUL
        | M::FLOAT_DIV
        | M::FLOAT_MOD
        | M::FLOAT_POW
        | M::FLOAT_LT
        | M::FLOAT_LE
        | M::FLOAT_GT
        | M::FLOAT_GE
        | M::FLOAT_EQ
        | M::FLOAT_NE
        | M::FLOAT_TO_I
        | M::FLOAT_FLOOR
        | M::FLOAT_CEIL
        | M::FLOAT_ROUND
        | M::MATH
        | M::INTEGER_CHR
        | M::FLOAT_ROUND_DIGITS
        | M::INTEGER_TO_S_RADIX
        | M::INTEGER_BIT_RANGE
        | M::ARRAY_LITERAL_MIN
        | M::ARRAY_LITERAL_MAX
        | M::RANGE_INCLUDE
        | M::RANGE_FIRST
        | M::RANGE_LAST
        | M::RANGE_SIZE
        | M::RANGE_EXCLUDE_END
        | M::RANGE_TO_A
        | M::RANGE_SUM
        | M::RANGE_EACH
        | M::RANGE_STEP
        | M::ARRAY_EQ
        | M::ARRAY_NE
        | M::ARRAY_EACH_WITH_INDEX
        | M::ARRAY_SORT_BY
        | M::ARRAY_PACK_BYTES
        | M::ARRAY_TRANSPOSE_RAW
        | M::ARRAY_SLICE_RAW
        | M::ARRAY_ROTATE_RAW
        | M::ARRAY_FILL_RAW
        | M::ARRAY_SPLICE_RAW
        | M::ARRAY_TIMES_RAW
        | M::ARRAY_CAPACITY_RAW
        | M::ARRAY_FETCH
        | M::ARRAY_SET
        | M::ARRAY_AT
        | M::ARRAY_FIRST
        | M::ARRAY_LAST
        | M::TUPLE_EQ
        | M::STRING_AT
        | M::STRING_GETBYTE
        | M::STRING_GETBYTE_FETCH
        | M::STRING_SLICE
        | M::STRING_INDEX
        | M::STRING_SETBYTE
        | M::STRING_MUL
        | M::STRING_APPEND
        | M::STRING_BYTES
        | M::KERNEL_PUTC
        | M::KERNEL_PRINTF
        | M::SYSTEM_EXIT_STATUS
        | M::FILE_DELETE
        | M::FILE_BINWRITE
        | M::STRING_FORMAT
        | M::PROCESS_CLOCK_GETTIME
        | M::PROCESS_CLOCK_GETTIME_UNIT
        | M::KERNEL_PUTS
        | M::KERNEL_PRINT
        | M::KERNEL_P
        | M::INSPECT
        | M::ARRAY_NEW
        | M::ARRAY_PUSH
        | M::ARRAY_SIZE
        | M::ARRAY_EMPTY
        | M::ARRAY_POP
        | M::ARRAY_SHIFT
        | M::ARRAY_DUP
        | M::ARRAY_EACH
        | M::ARRAY_MAP
        | M::ARRAY_SELECT
        | M::ARRAY_REVERSE_BANG
        | M::ARRAY_CLEAR
        | M::STRING_LENGTH
        | M::STRING_BYTESIZE
        | M::STRING_CMP
        | M::HASH_AT
        | M::HASH_SET
        | M::HASH_FETCH
        | M::HASH_KEY_P
        | M::HASH_SIZE
        | M::HASH_EMPTY
        | M::HASH_DELETE
        | M::HASH_KEYS
        | M::HASH_VALUES
        | M::HASH_MERGE
        | M::HASH_FREEZE
        | M::HASH_FROZEN
        | M::OBJECT_ID
        | M::VALUE_TO_S
        | M::SYMBOL_EQ
        | M::SYMBOL_NE
        | M::STRING_TO_SYM
        | M::TUPLE_SET
        | M::RECORD_GET
        | M::RECORD_SET
        | M::VALUE_NOT
        | M::VALUE_TO_I
        | M::HASH_EACH
        | M::HASH_EACH_KEY
        | M::HASH_EACH_VALUE
        | M::TUPLE_AT
        | M::TUPLE_SIZE
        | M::TUPLE_TO_A
        | M::NIL_P
        | M::IS_A
        | M::PROC_CALL
        | M::FIBER_NEW
        | M::FIBER_RESUME
        | M::FIBER_YIELD
        | M::OBJECT_CLASS => Promote::Pass,
        _ => return None,
    })
}

impl<'a, 'u> Checker<'a, 'u> {
    fn promote_gate(&self) -> Vec<Diagnostic> {
        let tables = std::iter::once(&self.checked.table).chain(
            (self.checked.shared.instances.iter()).filter_map(|i| i.body.as_ref().map(|b| &*b.1)),
        );
        let mut call_args = CallArgs::default();
        call_args.visit(&self.unit.ast.node());
        let call_args = call_args.0;
        let int_op = |method, overload| {
            builtin_for(method, overload).is_some_and(|b| b.receiver == Some(Ty::Int))
                || matches!(
                    method,
                    MethodId::INTEGER_TIMES | MethodId::INTEGER_UPTO | MethodId::INTEGER_STEP
                )
        };
        let named = |id: &NodeId, method, overload| match builtin_for(method, overload) {
            Some(b) if int_op(method, overload) => format!("`{}` on an Integer", b.name),
            _ => match call_args.get(id) {
                Some((name, _)) => {
                    format!("`{}` with an Integer", String::from_utf8_lossy(name))
                }
                None => "this method with an Integer".to_string(),
            },
        };
        let mut at: Vec<(u32, String)> = Vec::new();
        for table in tables {
            let splits =
                (table.arg_splits.iter()).flat_map(|(id, s)| [(id, &s.int), (id, &s.float)]);
            for (id, r) in table.calls.iter().chain(splits) {
                let mentions = int_op(r.method, r.overload)
                    || r.sig.params.iter().any(Ty::mentions_int)
                    || r.sig.ret.mentions_int()
                    || call_args.get(id).is_some_and(|(_, ids)| {
                        ids.iter()
                            .any(|a| table.node_types.get(a).is_some_and(Ty::mentions_int))
                    });
                if mentions && promote_kind(r.method, r.overload).is_none() {
                    at.push((id.start, named(id, r.method, r.overload)));
                }
            }
            let tests = (table.whens.iter().map(|(id, &eq)| (id, eq))).chain(
                table.pats.iter().filter_map(|(id, (pat, _))| match pat {
                    Pat::Value { eq, .. } => Some((id, *eq)),
                    _ => None,
                }),
            );
            for (id, (method, overload)) in tests {
                if int_op(method, overload) && promote_kind(method, overload).is_none() {
                    at.push((id.start, named(id, method, overload)));
                }
            }
        }
        at.sort_unstable();
        at.dedup_by_key(|a| a.0);
        (at.into_iter())
            .map(|(start, what)| {
                let msg = format!("{what} is not supported yet: it would need a Bignum path");
                self.unit.error_offset(start, msg)
            })
            .collect()
    }

    fn definition(&mut self, stmt: &Node<'_>, definition: &front::Definition<'a>) {
        self.compact_prefixes(stmt);
        if definition.namespace_only() {
            let Some(c) = self.env.class_named(&definition.name) else {
                return;
            };
            self.class_spans.push((NodeId::of(stmt), c));
            self.class_constants(definition, c);
            self.class_body(stmt, definition, c);
            return;
        }
        let Some(c) = self.defined_class(stmt, &definition.name) else {
            return;
        };
        if let Some(class) = stmt.as_class_node() {
            self.inherits(stmt, &class, c);
        }
        self.includes(stmt, definition, c);
        self.class_spans.push((NodeId::of(stmt), c));
        self.class_constants(definition, c);
        for (d, scope) in definition.members() {
            let Some(def) = front::Method::of(&d) else {
                continue;
            };
            let owner = match def.is_singleton(scope) {
                true => self.env.class(c).meta,
                false => Some(c),
            };
            self.def(&d, &def, owner);
        }
        self.class_body(stmt, definition, c);
    }

    fn defined_class(&self, node: &Node<'_>, name: &str) -> Option<ClassId> {
        let c = self.env.class_named(name)?;
        let &(_, start) = self.classes.get(&c)?;
        (start == NodeId::of(node).start).then_some(c)
    }

    // The `initialize` that `new` runs, when this unit defines it.
    fn init_entry(&self, c: ClassId) -> Option<(usize, u32)> {
        let (owner, _) = self.env.lookup(c, "initialize")?;
        self.def_entry(Some(owner), "initialize")
    }

    fn def_entry(&self, class: Option<ClassId>, name: &str) -> Option<(usize, u32)> {
        let entries = self.defs.get(name)?;
        let &(_, index, start) = entries.iter().find(|e| e.0 == class)?;
        Some((index, start))
    }

    fn collect_defs(&mut self) {
        let mut called = Vec::new();
        for stmt in &self.unit.statements() {
            if let Some(def) = front::Method::of(&stmt) {
                self.collect_def(&stmt, &def, None, false, &mut called);
            } else if front::is_definition(&stmt) {
                for nested in front::definitions([stmt]) {
                    self.nesting = nested.nesting;
                    self.collect_definition(&nested.stmt, &nested.def, &mut called);
                }
                self.nesting = Rc::from([]);
            }
        }
        let defs = self.checked.shared.defs.len();
        for (k, &(c, start)) in self.class_items.iter().enumerate() {
            self.classes.insert(c, (defs + k, start));
        }
        let mut edges: Vec<SmallVec<[usize; 4]>> = called
            .iter()
            .enumerate()
            .map(|(i, names)| {
                let def = &self.checked.shared.defs[i];
                let owner = def.class.as_ref().map(|c| c.0);
                let mut ids = SmallVec::new();
                for callee in names {
                    self.callee_items(owner, callee, &mut ids);
                }
                // Not into the program by name: a core class calls only core methods.
                if owner.is_some() && def.node.start >= self.unit.prelude {
                    ids.retain(|&mut j| self.item_start(j) == 0);
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .collect();
        for &(c, _) in &self.class_items {
            let init = self.init_entry(c);
            edges.push(init.map(|(i, _)| i).into_iter().collect());
        }
        let items = self.checked.shared.defs.len() + self.class_items.len();
        let starts: Vec<u32> = (0..items).map(|i| self.item_start(i)).collect();
        let mut seen = vec![false; starts.len()];
        let mut stack = Vec::new();
        self.latest = (0..starts.len())
            .map(|root| {
                seen.fill(false);
                seen[root] = true;
                stack.push(root);
                let mut late = root;
                while let Some(i) = stack.pop() {
                    if starts[i] > starts[late] {
                        late = i;
                    }
                    for &j in &edges[i] {
                        if !std::mem::replace(&mut seen[j], true) {
                            stack.push(j);
                        }
                    }
                }
                late
            })
            .collect();
    }

    // Not resolved by type: bodies are not checked yet, so an explicit call
    // may reach any class's method of that name.
    fn callee_items(
        &self,
        owner: Option<ClassId>,
        callee: &Callee<'_>,
        out: &mut SmallVec<[usize; 4]>,
    ) {
        let def = |class: Option<ClassId>, name: &[u8]| {
            let name = String::from_utf8_lossy(name);
            self.def_entry(class, &name).map(|(i, _)| i)
        };
        match *callee {
            // Not the owner's alone: a subclass may override it, and an
            // inherited one belongs to a superclass. Not other classes: no
            // receiver of the owner's can reach them.
            Callee::Implicit(name) if owner.is_some() => {
                let owner = owner.expect("guarded");
                out.extend(def(None, name));
                let name = String::from_utf8_lossy(name);
                let env = self.env;
                let up = env.mro(owner).scan(false, |done, a| {
                    let stop = std::mem::replace(done, env.class(a).methods.contains_key(&*name));
                    (!stop).then_some(a)
                });
                let reach: SmallVec<[ClassId; 8]> =
                    up.chain(env.family(owner).iter().copied()).collect();
                self.reachable(&name, &reach, out);
            }
            Callee::Implicit(name) => out.extend(def(None, name)),
            Callee::Inherited(name) => {
                let Some(owner) = owner else { return };
                let name = String::from_utf8_lossy(name);
                let up = self.env.mro(owner).skip(1);
                let up = up.scan(false, |done, a| {
                    let stop =
                        std::mem::replace(done, self.env.class(a).methods.contains_key(&*name));
                    (!stop).then_some(a)
                });
                let reach: SmallVec<[ClassId; 8]> = up.collect();
                self.reachable(&name, &reach, out);
            }
            Callee::Super => unreachable!("replaced by the method's name"),
            Callee::Explicit(name) => {
                let entries = self.defs.get(&*String::from_utf8_lossy(name));
                for entry in entries.into_iter().flatten().filter(|e| e.0.is_some()) {
                    out.push(entry.1);
                }
            }
            Callee::New(_) => unreachable!("replaced by its class"),
            Callee::NewOf(class) => {
                let item = class.and_then(|c| self.classes.get(&c));
                out.extend(item.map(|&(i, _)| i));
            }
        }
    }

    fn reachable(&self, name: &str, classes: &[ClassId], out: &mut SmallVec<[usize; 4]>) {
        let entries = self.defs.get(name).into_iter().flatten();
        for &(class, item, _) in entries {
            if class.is_some_and(|c| classes.contains(&c)) {
                out.push(item);
            }
        }
    }

    // Not every check of a def: arity and attribute types differ by kind.
    fn declared(
        &mut self,
        node: &Node<'_>,
        class: Option<ClassId>,
        name: &str,
        private: bool,
    ) -> Option<MethodDecl> {
        if self.def_entry(class, name).is_some() {
            return self.error(node, format!("`{name}` is defined twice"));
        }
        let (methods, owner) = match class {
            None => (&self.env.object_methods, "Object"),
            Some(c) => (&self.env.class(c).methods, &*self.env.class(c).name),
        };
        let Some(decl) = methods.get(name) else {
            let msg = match class.and_then(|c| self.env.class(c).singleton_of) {
                Some(o) => format!(
                    "`self.{name}` has no RBS declaration; declare `def self.{name}` in `{}` in an RBS file",
                    self.env.class(o).name
                ),
                None => format!(
                    "`{name}` has no RBS declaration; declare it in `class {owner}` in an RBS file"
                ),
            };
            return self.error(node, msg);
        };
        // Not for `initialize`: Ruby makes it private wherever it is defined.
        if class.is_some() && name != "initialize" && private != decl.private {
            let (rb, rbs) = if private {
                ("private", "public")
            } else {
                ("public", "private")
            };
            let msg = format!(
                "`{name}` is {rb} here but {rbs} as declared at {}",
                decl.site
            );
            self.error::<()>(node, msg);
        }
        Some(decl.clone())
    }

    fn push_def(
        &mut self,
        node: &Node<'_>,
        class: Option<ClassId>,
        name: String,
        decl: MethodDecl,
        kind: DefKind,
    ) {
        let id = NodeId::of(node);
        let entry = (class, self.checked.shared.defs.len(), id.start);
        self.defs
            .entry(name.as_str().into())
            .or_default()
            .push(entry);
        self.checked.shared.defs.push(DefInfo {
            name,
            class: class.map(|c| (c, Rc::clone(&self.env.class(c).name))),
            decl,
            node: id,
            kind,
            nesting: Rc::clone(&self.nesting),
        });
    }

    fn compact_prefixes(&mut self, stmt: &Node<'_>) {
        let path = match (stmt.as_class_node(), stmt.as_module_node()) {
            (Some(c), _) => c.constant_path(),
            (_, Some(m)) => m.constant_path(),
            _ => return,
        };
        let Some((absolute, written)) = front::constant_path(&path) else {
            return;
        };
        let outer = (self.nesting.len().checked_sub(2)).map(|i| Rc::clone(&self.nesting[i]));
        let mut prefix = String::new();
        let mut segments: Vec<&str> = written.split("::").collect();
        segments.pop();
        for segment in segments {
            if !prefix.is_empty() {
                prefix.push_str("::");
            }
            prefix.push_str(segment);
            let full = front::qualify(outer.as_ref(), absolute, &prefix);
            match self.env.class_named(&full) {
                Some(c) => self.used_at_definition(&path, c),
                None => {
                    let msg = format!("uninitialized constant `{prefix}`");
                    self.error::<()>(&path, msg);
                    return;
                }
            }
        }
    }

    fn collect_definition<'pr>(
        &mut self,
        stmt: &Node<'pr>,
        definition: &front::Definition<'pr>,
        called: &mut Vec<Vec<Callee<'pr>>>,
    ) {
        let name = &*definition.name;
        let (kind, kinds) = match definition.module {
            true => ("module", "modules"),
            false => ("class", "classes"),
        };
        let found = self.env.class_named(name);
        if let Some(c) = found {
            for w in definition.body() {
                if let Some(d) = w.as_def_node() {
                    if self.has_freeze {
                        self.collect_frozen_ivars(c, &d);
                    }
                    continue;
                }
                let Some(cw) = w.as_constant_write_node() else {
                    continue;
                };
                // Not a Hash or a String: a Hash's header keeps a frozen bit, and a String's writes are not tracked.
                if front::frozen_value(&cw.value()).is_none() {
                    continue;
                }
                let full = self.class_const_name(c, cw.name().as_slice());
                if matches!(
                    self.env.constants.get(&full),
                    Some(Ty::Array(_) | Ty::Tuple(_))
                ) {
                    let start = NodeId::of(&w).start;
                    self.frozen_keys.push((Key::Frozen(full), start));
                }
            }
        }
        let Some(c) = found.filter(|&c| self.env.class(c).module == definition.module) else {
            let declare = match &definition.record {
                Some((front::Record::Struct, _)) => format!("class {name} < Struct[...]"),
                Some((front::Record::Data, _)) => format!("class {name} < Data"),
                None => format!("{kind} {name}"),
            };
            let msg =
                format!("`{name}` has no RBS declaration; declare `{declare}` in an RBS file");
            self.error::<()>(stmt, msg);
            return;
        };
        // The one reopening rule: a later opening may only hold nested
        // definitions and constants, since no method can run before it.
        if self.class_items.iter().any(|&(d, _)| d == c) {
            if !definition.namespace_only() {
                let msg = format!("`{name}` is defined twice; reopening {kinds} is not supported");
                self.error::<()>(stmt, msg);
            }
            return;
        }
        self.class_items.push((c, NodeId::of(stmt).start));
        if definition.namespace_only() {
            self.namespaces.insert(c);
        }
        if let Some((record, _)) = &definition.record {
            self.collect_record(stmt, *record, &definition.fields(), c, called);
            return;
        }
        for (d, scope) in definition.members() {
            let private = scope == front::Scope::Private;
            if let Some(def) = front::Method::of(&d) {
                if !def.is_singleton(scope) {
                    self.collect_def(&d, &def, Some(c), private, called);
                } else if let Some(meta) = self.meta_of(&d, c, def.name()) {
                    self.collect_def(&d, &def, Some(meta), false, called);
                }
            } else if let Some(attr) = front::attribute(&d) {
                self.collect_attribute(&d, attr, c, private, called);
            }
        }
    }

    // Not for the prelude's own defs: only what the program wrote.
    fn reserved(&mut self, node: &Node<'_>, name: &str) -> bool {
        let reserved = front::is_reserved(name) && NodeId::of(node).start < self.unit.prelude;
        if reserved {
            let msg = format!("`{name}` is reserved for the core library");
            self.error::<()>(node, msg);
        }
        reserved
    }

    fn collect_def<'pr>(
        &mut self,
        node: &Node<'pr>,
        def: &front::Method<'pr>,
        class: Option<ClassId>,
        private: bool,
        called: &mut Vec<Vec<Callee<'pr>>>,
    ) {
        let name = String::from_utf8_lossy(def.name()).into_owned();
        if self.reserved(node, &name) {
            return;
        }
        let Some(decl) = self.declared(node, class, &name, private) else {
            return;
        };
        if let Some(msg) = shape_mismatch(&name, &decl, def) {
            self.error::<()>(node, msg);
        }
        self.push_def(node, class, name, decl, DefKind::Def);
        let mut callees = Callees::default();
        if let Some(p) = def.parameters() {
            callees.visit(&p);
        }
        if let Some(body) = def.body() {
            callees.visit(&body);
        }
        for c in &mut callees.0 {
            match c {
                Callee::Super => *c = Callee::Inherited(def.name()),
                Callee::New(r) => *c = Callee::NewOf(self.class_ref(r)),
                _ => {}
            }
        }
        called.push(callees.0);
    }

    // Not a class body: `Struct.new` defines an accessor per field, and an
    // `initialize` that assigns them in order.
    fn collect_record<'pr>(
        &mut self,
        stmt: &Node<'pr>,
        record: front::Record,
        fields: &[Node<'pr>],
        c: ClassId,
        called: &mut Vec<Vec<Callee<'pr>>>,
    ) {
        let env = self.env;
        let class = env.class(c);
        let (attr, writer) = match record {
            front::Record::Struct => ("attr_accessor", true),
            front::Record::Data => ("attr_reader", false),
        };
        if class.record != Some(record) {
            let sup = match record {
                front::Record::Struct => "Struct[...]",
                front::Record::Data => "Data",
            };
            let msg = format!(
                "`{}` must be declared as `class {0} < {sup}` at {}",
                class.name, class.site
            );
            self.error::<()>(stmt, msg);
            return;
        }
        let symbols: SmallVec<[ruby_prism::SymbolNode<'pr>; 4]> = (fields.iter())
            .map(|f| f.as_symbol_node().expect("validated"))
            .collect();
        let names: SmallVec<[&[u8]; 4]> = symbols.iter().map(|s| s.unescaped()).collect();
        let declared: SmallVec<[&[u8]; 4]> = class.ivars.iter().map(|i| &i.name[1..]).collect();
        if names != declared {
            let list = |ns: &[&[u8]]| {
                (ns.iter())
                    .map(|n| format!(":{}", String::from_utf8_lossy(n)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let msg = format!(
                "`{}` declares the fields {} at {}, but `{}` makes {}",
                class.name,
                list(&declared),
                class.site,
                record.call(),
                list(&names)
            );
            self.error::<()>(stmt, msg);
            return;
        }
        let accessors = front::Accessors {
            reader: true,
            writer,
        };
        self.collect_fields((attr, accessors), fields, c, false, called);
        let Some(decl) = self.declared(stmt, Some(c), "initialize", true) else {
            return;
        };
        let types: SmallVec<[&Ty; 4]> = class.ivars.iter().map(|i| &i.ty).collect();
        if !decl.void
            || !decl.params.is_positional()
            || decl.block.is_some()
            || !decl.sig.params.iter().eq(types.iter().copied())
        {
            let want = (types.iter())
                .zip(&names)
                .map(|(t, n)| format!("{} {}", env.ruby_name(t), String::from_utf8_lossy(n)))
                .collect::<Vec<_>>()
                .join(", ");
            let msg = format!(
                "`{}#initialize` takes each field in order, so it must be declared as `({want}) -> void` at {}",
                class.name, decl.site
            );
            self.error::<()>(stmt, msg);
            return;
        }
        let offsets = class.ivars.iter().map(|i| i.offset).collect();
        let index = self.checked.shared.fields.len() as u32;
        self.checked.shared.fields.push(offsets);
        self.push_def(
            stmt,
            Some(c),
            "initialize".into(),
            decl,
            DefKind::Fields(index),
        );
        called.push(Vec::new());
    }

    fn collect_attribute<'pr>(
        &mut self,
        stmt: &Node<'pr>,
        (attr, accessors): (&'static str, front::Accessors),
        class: ClassId,
        private: bool,
        called: &mut Vec<Vec<Callee<'pr>>>,
    ) {
        let names = front::attribute_names(stmt).expect("validated attribute");
        self.collect_fields((attr, accessors), &names, class, private, called);
    }

    fn collect_fields<'pr>(
        &mut self,
        (attr, accessors): (&'static str, front::Accessors),
        names: &[Node<'pr>],
        class: ClassId,
        private: bool,
        called: &mut Vec<Vec<Callee<'pr>>>,
    ) {
        for symbol in names {
            let field =
                String::from_utf8_lossy(symbol.as_symbol_node().expect("validated").unescaped())
                    .into_owned();
            let ivar_name = format!("@{field}");
            let class_decl = self.env.class(class);
            let Some((ivar_ty, ivar_offset)) = class_decl
                .ivar(ivar_name.as_bytes())
                .map(|i| (i.ty.clone(), i.offset))
            else {
                let msg = format!(
                    "`{attr}` uses `{ivar_name}`, which is not declared in `class {}`",
                    class_decl.name
                );
                self.error::<()>(symbol, msg);
                continue;
            };
            let mut methods = SmallVec::<[(String, &[Ty], DefKind); 2]>::new();
            let one = std::slice::from_ref(&ivar_ty);
            if accessors.reader {
                methods.push((field.clone(), &[], DefKind::Reader(ivar_offset)));
            }
            if accessors.writer {
                methods.push((format!("{field}="), one, DefKind::Writer(ivar_offset)));
            }
            for (name, params, kind) in methods {
                let Some(decl) = self.declared(symbol, Some(class), &name, private) else {
                    continue;
                };
                if decl.void
                    || decl.block.is_some()
                    || decl.sig.params != params
                    || decl.sig.ret != ivar_ty
                {
                    let ty = self.env.ruby_name(&ivar_ty);
                    let (verb, want) = if params.is_empty() {
                        ("reads", format!("() -> {ty}"))
                    } else {
                        ("assigns", format!("({ty}) -> {ty}"))
                    };
                    let msg = format!(
                        "`{name}` {verb} `{ivar_name}`, so it must be declared as `{want}` at {}",
                        decl.site
                    );
                    self.error::<()>(symbol, msg);
                    continue;
                }
                self.push_def(symbol, Some(class), name, decl, kind);
                called.push(Vec::new());
            }
        }
    }

    fn def(&mut self, node: &Node<'_>, def: &front::Method<'a>, class: Option<ClassId>) {
        let name = String::from_utf8_lossy(def.name());
        let Some((index, start)) = self.def_entry(class, &name) else {
            return;
        };
        if start != NodeId::of(node).start {
            return;
        }
        if self.skips(index) {
            self.checked.shared.stubs.insert(NodeId::of(node));
            return;
        }
        let decl = match &self.subst {
            Some((i, _)) => self.checked.shared.instances[*i as usize].decl.clone(),
            None => self.checked.shared.defs[index].decl.clone(),
        };
        // Not checked with its type parameters left open: a prelude def is a
        // template, like `x == v` on any element, and each instance is checked.
        let template = self.subst.is_none() && !decl.type_params.is_empty();
        if template && start >= self.unit.prelude {
            return;
        }
        self.current = Some(index);
        let outer = (std::mem::take(&mut self.locals), self.reachable);
        self.scopes.push(NodeId::of(node));
        self.class = class;
        self.in_init = class.is_some() && name == "initialize";
        if let Some(c) = class {
            for ivar in &self.env.class(c).ivars {
                // Not unassigned when it holds nil: Ruby starts every ivar
                // as nil, and a zeroed slot reads as nil.
                let assigned = !self.in_init || ivar.ty.has_nil();
                self.declare(&ivar.name, ivar.ty.clone(), assigned);
            }
        }
        if decl.void {
            self.void_defs.insert(NodeId::of(node));
        }
        self.method = Some(decl.clone());
        self.method_name = name.clone();
        let fetching = self.fetch_defs.contains(&NodeId::of(node));
        if fetching {
            self.fetch_locals = def.body().map(|b| fetch_locals(&b)).unwrap_or_default();
        }
        let errors = self.diagnostics.len();
        self.block_param = def.block_param();
        let unblocked = self.block_param.filter(|_| decl.block.is_none());
        if let Some(b) = unblocked {
            let msg = format!(
                "`&{}` needs a block in the method's declaration at {}",
                String::from_utf8_lossy(b).trim_start_matches('&'),
                decl.site
            );
            self.error::<()>(node, msg);
        }
        let def_params = def.params();
        self.params.clear();
        self.params
            .extend(def_params.iter().map(|p| Rc::from(p.name)));
        self.param_locals.clear();
        let mut positional = 0;
        for p in def_params {
            let i = match p.kind {
                front::ParamKind::Keyword => decl.params.keyword(p.name),
                _ => {
                    positional += 1;
                    Some(positional - 1)
                }
            };
            let ty = i.and_then(|i| decl.sig.params.get(i)).cloned();
            if let (Some(value), Some(want)) = (&p.default, &ty) {
                self.default(value, p.name, want, &decl.site);
            }
            let (ty, given) = match ty {
                Some(t) => {
                    let (t, given) = self.param_local(node, p.name, t);
                    (Some(t), given)
                }
                None => (None, None),
            };
            self.assign(node, p.name, ty);
            let i = self.locals.index[p.name];
            self.param_locals.push(i);
            self.locals.param[i] = true;
            if given.is_some() {
                self.narrow(i, given);
            }
        }
        let want = (!decl.void).then_some(&decl.sig.ret);
        let body = || def.body().filter(|_| unblocked.is_none());
        let mut ty = self.body(body(), !decl.void, want);
        let last = last_value(body()).or_else(|| {
            let stmts = body()?.as_statements_node()?;
            stmts.body().iter().last().filter(is_branching)
        });
        if let (Some(t), Some(last), false) = (ty.clone(), last, decl.void) {
            ty = Some(self.nil_return(&last, t, &decl));
        }
        if let Some(ty) = ty
            .filter(|ty| unblocked.is_none() && self.reachable && !decl.void && ty != &decl.sig.ret)
        {
            let msg = format!(
                "`{name}` must return {} as declared at {}, but returns {}",
                self.env.ruby_name(&decl.sig.ret),
                decl.site,
                self.env.ruby_name(&ty)
            );
            self.error::<()>(node, msg);
        }
        if self.reachable {
            self.initialized(node, Use::Exit);
        }
        // Not reset only at the next def: a top-level `x = a[5]` would read
        // like `fetch` when this def has a local of that name.
        self.fetch_locals.clear();
        if !fetching
            && self.diagnostics.len() > errors
            && self.subst.is_none()
            && let Some(b) = def.body()
            && !fetch_locals(&b).is_empty()
        {
            self.fetch_pending.insert(NodeId::of(node));
        }
        self.method = None;
        self.block_param = None;
        self.current = None;
        self.class = None;
        self.in_init = false;
        self.scopes.pop();
        (self.locals, self.reachable) = outer;
    }

    // Not only a match with RBS: Ruby looks the superclass up when the class
    // is defined, so it must be defined first.
    fn inherits(&mut self, node: &Node<'_>, class: &ruby_prism::ClassNode<'_>, c: ClassId) {
        let env = self.env;
        let decl = env.class(c);
        // Not inside the class itself: Ruby reads the superclass before it opens.
        let outer = &self.nesting[..self.nesting.len().saturating_sub(1)];
        let written = front::superclass_name(class)
            .map(|(absolute, path)| env.full_name(outer, absolute, &path))
            .filter(|n| n != "Object");
        let declared = decl.superclass.map(|p| &*env.class(p).name);
        if written.as_deref() != declared {
            let msg = match declared {
                Some(p) => format!(
                    "`{0}` must be defined as `class {0} < {p}`, as declared at {1}",
                    decl.name, decl.site
                ),
                None => format!(
                    "`{}` has no superclass in its declaration at {}",
                    decl.name, decl.site
                ),
            };
            return self.error::<()>(node, msg).unwrap_or(());
        }
        if let Some(p) = decl.superclass {
            self.used_at_definition(node, p);
        }
    }

    // Not only RBS: `include` runs in the class body, so the Ruby code must
    // include the same modules in the same order, already defined.
    fn includes(&mut self, node: &Node<'_>, definition: &front::Definition<'_>, c: ClassId) {
        let env = self.env;
        let decl = env.class(c);
        let written: SmallVec<[(String, Node<'_>); 2]> = (definition.body())
            .filter_map(|d| {
                let name = front::include_name(&d)?;
                let (absolute, path) = front::constant_path(&name)?;
                Some((env.full_name(&self.nesting, absolute, &path), d))
            })
            .collect();
        let declared = decl.includes.iter().map(|&m| &*env.class(m).name);
        if !written.iter().map(|(n, _)| n.as_str()).eq(declared) {
            let names: Vec<_> = decl.includes.iter().map(|&m| &*env.class(m).name).collect();
            let msg = match names.is_empty() {
                true => format!(
                    "`{}` includes no modules in its declaration at {}",
                    decl.name, decl.site
                ),
                false => format!(
                    "`{}` must include {} in this order, as declared at {}",
                    decl.name,
                    names
                        .iter()
                        .map(|n| format!("`{n}`"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    decl.site
                ),
            };
            return self.error::<()>(node, msg).unwrap_or(());
        }
        for ((_, at), &m) in written.iter().zip(&decl.includes) {
            self.used_at_definition(at, m);
        }
    }

    fn meta_of(&mut self, node: &Node<'_>, c: ClassId, name: &[u8]) -> Option<ClassId> {
        let meta = self.env.class(c).meta;
        if meta.is_none() {
            let msg = format!(
                "`self.{}` has no RBS declaration; declare `def self.{0}` in `{}` in an RBS file",
                String::from_utf8_lossy(name),
                self.env.class(c).name
            );
            self.error::<()>(node, msg);
        }
        meta
    }

    // Not a flag on the object: a frozen Array is only read, as `frozen_reads` proves, and a Hash keeps its bit.
    fn freeze(
        &mut self,
        node: &Node<'_>,
        recv: &Node<'_>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let want = want.filter(|w| matches!(w, Ty::Array(_) | Ty::Tuple(_)));
        let ty = self.expr_as(recv, true, want)?;
        if !matches!(ty, Ty::Array(_) | Ty::Tuple(_)) {
            return self.call(node, "freeze", Some(ty), (false, used, None), &[]);
        }
        if !self.freeze_ok.contains(&NodeId::of(node)) {
            return self.error(node, FREEZE_POSITION);
        }
        self.checked.table.frozen_calls.insert(NodeId::of(node));
        Some(ty)
    }

    // Not every `@x = v.freeze`: an ivar with a reader escapes the class, so its writes cannot be traced.
    fn collect_frozen_ivars(&mut self, c: ClassId, def: &ruby_prism::DefNode<'_>) {
        struct Writes<'pr>(Vec<Node<'pr>>);
        impl<'pr> Visit<'pr> for Writes<'pr> {
            fn visit_instance_variable_write_node(
                &mut self,
                node: &ruby_prism::InstanceVariableWriteNode<'pr>,
            ) {
                self.0.push(node.as_node());
                ruby_prism::visit_instance_variable_write_node(self, node);
            }
        }
        let Some(body) = def.body() else {
            return;
        };
        // Not a walk of every def: no `freeze` in its text means no frozen write.
        let loc = def.location();
        let text = &self.unit.source()[loc.start() as usize..loc.end() as usize];
        if !text.windows(6).any(|w| w == b"freeze") {
            return;
        }
        let mut writes = Writes(Vec::new());
        writes.visit(&body);
        for w in writes
            .0
            .iter()
            .filter_map(|n| n.as_instance_variable_write_node())
        {
            let fresh = front::frozen_value(&w.value()).is_some_and(|r| front::fresh_array(&r));
            let name = w.name().as_slice();
            if !fresh
                || !matches!(self.env.class(c).ivar(name), Some(i) if matches!(i.ty, Ty::Array(_)))
            {
                continue;
            }
            let owner = self.ivar_owner(c, name);
            if self.ivar_reader(owner, name) {
                continue;
            }
            // Not one key per write: a second write of the ivar is no second definition.
            let key = self.frozen_ivar_key(owner, name);
            if !self.frozen_keys.iter().any(|(k, _)| *k == key) {
                let start = NodeId::of(&w.as_node()).start;
                self.frozen_keys.push((key, start));
            }
        }
    }

    // Not per class or per def: a subclass, a module or a reopened class in another unit reaches the same slot, so one write by name that is no fresh `freeze` leaves every ivar of that name unsealed.
    fn collect_unsealed(&mut self) {
        struct Writes(Vec<(Rc<str>, u32)>, FxHashSet<Rc<str>>);
        impl Writes {
            fn add(&mut self, name: &[u8], at: u32) {
                let name = String::from_utf8_lossy(name);
                if !self.1.contains(&*name) {
                    let name: Rc<str> = Rc::from(&*name);
                    self.1.insert(Rc::clone(&name));
                    self.0.push((name, at));
                }
            }
        }
        impl<'pr> Visit<'pr> for Writes {
            fn visit_instance_variable_write_node(
                &mut self,
                node: &ruby_prism::InstanceVariableWriteNode<'pr>,
            ) {
                let fresh =
                    front::frozen_value(&node.value()).is_some_and(|r| front::fresh_array(&r));
                if !fresh {
                    self.add(node.name().as_slice(), node.location().start());
                }
                ruby_prism::visit_instance_variable_write_node(self, node);
            }
            fn visit_instance_variable_operator_write_node(
                &mut self,
                node: &ruby_prism::InstanceVariableOperatorWriteNode<'pr>,
            ) {
                self.add(node.name().as_slice(), node.location().start());
                ruby_prism::visit_instance_variable_operator_write_node(self, node);
            }
            fn visit_instance_variable_or_write_node(
                &mut self,
                node: &ruby_prism::InstanceVariableOrWriteNode<'pr>,
            ) {
                self.add(node.name().as_slice(), node.location().start());
                ruby_prism::visit_instance_variable_or_write_node(self, node);
            }
            fn visit_instance_variable_and_write_node(
                &mut self,
                node: &ruby_prism::InstanceVariableAndWriteNode<'pr>,
            ) {
                self.add(node.name().as_slice(), node.location().start());
                ruby_prism::visit_instance_variable_and_write_node(self, node);
            }
            fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
                // Not a write into the Array: a writer only replaces the ivar, which no longer holds a sealed value.
                if node.receiver().is_none()
                    && matches!(node.name().as_slice(), b"attr_writer" | b"attr_accessor")
                {
                    for a in node
                        .arguments()
                        .into_iter()
                        .flat_map(|a| a.arguments().iter())
                    {
                        let name = match (a.as_symbol_node(), a.as_string_node()) {
                            (Some(s), _) => s.unescaped().to_vec(),
                            (_, Some(s)) => s.unescaped().to_vec(),
                            _ => continue,
                        };
                        self.add(&[b"@", &name[..]].concat(), node.location().start());
                    }
                }
                ruby_prism::visit_call_node(self, node);
            }
            fn visit_instance_variable_target_node(
                &mut self,
                node: &ruby_prism::InstanceVariableTargetNode<'pr>,
            ) {
                self.add(node.name().as_slice(), node.location().start());
            }
        }
        // Not a walk of a unit with no ivar: there is nothing to write.
        if !self.unit.source().contains(&b'@') {
            return;
        }
        let mut writes = Writes(Vec::new(), FxHashSet::default());
        writes.visit(&self.unit.ast.node());
        self.frozen_keys
            .extend(writes.0.into_iter().map(|(n, at)| (Key::Unsealed(n), at)));
    }

    // Not `frozen_ivar` alone: that proves no write goes through a read, while a sealed ivar also holds no Array that another reference could write.
    fn unsealed_ivar(&self, name: &[u8]) -> bool {
        self.unsealed.contains(&*String::from_utf8_lossy(name))
    }

    // Not by name alone: `freeze` goes unchecked only on a fresh Array, and a user's `map` may return one it keeps.
    fn frozen_ivar_write(&mut self, node: &Node<'_>, value: &Node<'_>) -> Option<()> {
        let recv = front::frozen_value(value).expect("a frozen write holds a freeze");
        let user = recv.as_call_node().is_some()
            && !(self.checked.table.calls.get(&NodeId::of(&recv)))
                .is_some_and(|r| !r.runs_user_method());
        if user {
            self.checked.table.frozen_calls.remove(&NodeId::of(value));
            return self.error(value, FREEZE_POSITION);
        }
        self.checked
            .table
            .frozen_ivar_nodes
            .insert(NodeId::of(node));
        Some(())
    }

    // Not built unless some ivar of that name is frozen: most programs have none.
    fn frozen_ivar(&self, c: ClassId, name: &[u8]) -> bool {
        self.frozen_ivars.contains(name)
            && (self.frozen_pairs)
                .contains(&(&*self.env.class(self.ivar_owner(c, name)).name, name))
    }

    fn frozen_ivar_key(&self, owner: ClassId, name: &[u8]) -> Key {
        let class = &self.env.class(owner).name;
        Key::Frozen(Rc::from(format!(
            "{class}#{}",
            String::from_utf8_lossy(name)
        )))
    }

    // Not only the owner: a subclass's or module's reader of the same name reads it too.
    fn ivar_reader(&self, owner: ClassId, name: &[u8]) -> bool {
        let reader = String::from_utf8_lossy(&name[1..]);
        (0..self.env.classes.len() as u32).map(ClassId).any(|k| {
            self.env.class(k).methods.contains_key(&*reader) && self.ivar_owner(k, name) == owner
        })
    }

    fn class_const_name(&self, c: ClassId, name: &[u8]) -> Rc<str> {
        let class = &self.env.class(c).name;
        Rc::from(format!("{class}::{}", String::from_utf8_lossy(name)))
    }

    // Not a Hash lookup at run time: the constant is frozen, so a literal key
    // reads the value its literal wrote.
    fn frozen_hash_read(
        &self,
        call: &ruby_prism::CallNode<'_>,
        args: &[Node<'_>],
    ) -> Option<Literal> {
        // Not a cost on every call when the unit has no frozen Hash constant.
        if self.frozen_hashes.is_empty() {
            return None;
        }
        let [key] = args else {
            return None;
        };
        let plain = !call.is_safe_navigation() && call.block().is_none();
        if call.name().as_slice() != b"[]" || !plain {
            return None;
        }
        let key = key.as_symbol_node()?;
        let (_, _, BodyConst::Typed(full, _)) = self.const_ref(&call.receiver()?)? else {
            return None;
        };
        self.frozen_hashes.get(full)?.get(key.unescaped()).copied()
    }

    fn const_ref<'n>(&self, node: &Node<'n>) -> Option<(ClassId, &'n [u8], &BodyConst)> {
        if let Some(r) = node.as_constant_read_node() {
            let name = r.name().as_slice();
            let (c, found) = self.body_const(node, name)?;
            return Some((c, name, found));
        }
        let path = node.as_constant_path_node()?;
        let c = self.class_ref(&path.parent()?)?;
        let name = path.name()?.as_slice();
        Some((c, name, self.body_consts.get(&c)?.get(name)?))
    }

    fn declared_path(&self, node: &Node<'_>) -> Option<(Rc<str>, Ty)> {
        if self.env.constants.is_empty() {
            return None;
        }
        let path = node.as_constant_path_node()?;
        let c = self.class_ref(&path.parent()?)?;
        let full = self.class_const_name(c, path.name()?.as_slice());
        let ty = self.env.constants.get(&full)?.clone();
        Some((full, ty))
    }

    fn body_const(&self, node: &Node<'_>, name: &[u8]) -> Option<(ClassId, &BodyConst)> {
        if self.body_consts.is_empty() {
            return None;
        }
        // Not only the innermost: Ruby also reads the enclosing
        // definitions' constants, innermost first.
        let at = NodeId::of(node);
        (self.class_spans.iter().rev())
            .filter(|(span, _)| span.start <= at.start && at.end <= span.end)
            .find_map(|&(_, c)| Some((c, self.body_consts.get(&c)?.get(name)?)))
    }

    // Not folded after code that may read it: a read before the assignment
    // raises NameError, so a later constant keeps its slot, read at run time.
    fn class_constants(&mut self, definition: &front::Definition<'_>, c: ClassId) {
        let mut lits = FxHashMap::default();
        let mut ran = false;
        let mut code = false;
        for w in definition.body() {
            if let Some(d) = front::Definition::of(&w) {
                code = code || body_runs_code(&d, &self.user_methods);
            }
            if let Some(m) = w.as_multi_write_node() {
                ran = true;
                let rest = m.rest().and_then(|r| r.as_splat_node()?.expression());
                let targets = (m.lefts().iter()).chain(rest).chain(m.rights().iter());
                for t in targets {
                    if let Some(t) = t.as_constant_target_node() {
                        self.typed_const(&t.as_node(), c, t.name().as_slice(), None);
                    }
                }
                continue;
            }
            let Some(cw) = w
                .as_constant_write_node()
                .filter(|_| !front::is_definition(&w))
            else {
                continue;
            };
            let name: Rc<[u8]> = Rc::from(cw.name().as_slice());
            let value = cw.value();
            let lit = literal_value(&value, &lits);
            let array = literal_array(&value, &lits).filter(|_| lit.is_none());
            let own = lit.map(|l| l.ty());
            if self.typed_const(&w, c, &name, own.as_ref()) {
                // Not built once code ran: such a Hash is never folded.
                if !code {
                    match literal_hash(&value, &lits) {
                        Some(map) => {
                            let full = self.class_const_name(c, &name);
                            self.frozen_hashes.insert(full, map);
                        }
                        None => {
                            code = lit.is_none()
                                && array.is_none()
                                && !runs_no_user_code(&value, &lits, &self.user_methods);
                        }
                    }
                }
                ran = true;
                continue;
            }
            if let Some(lit) = lit {
                lits.insert(Rc::clone(&name), lit);
                let found = if code {
                    BodyConst::Typed(self.class_const_name(c, &name), lit.ty())
                } else {
                    BodyConst::Literal(lit)
                };
                self.body_consts.entry(c).or_default().insert(name, found);
            } else if let Some(ty) = array {
                // Not read before its assignment is known: a typed value runs
                // code that may call a method reading it.
                if ran {
                    let msg = "an Array constant must be assigned before a declared constant yet";
                    self.error::<()>(&w, msg);
                }
                self.expr(&value, true);
                let slot = self.class_const_name(c, &name);
                record(&mut self.checked.table.class_consts, &w, slot);
                self.body_consts
                    .entry(c)
                    .or_default()
                    .insert(name, BodyConst::Array(ty));
            } else {
                let msg = format!(
                    "a class body constant must be an Integer, Float or bool literal, or an \
                     Array of them, unless its type is declared, as `{}: T` in `{}` in RBS",
                    String::from_utf8_lossy(&name),
                    self.env.class(c).name
                );
                self.error::<()>(&w, msg);
            }
        }
    }

    // Whether the constant is settled here: declared in RBS, which the body's
    // `def`s then know, or an error when it is assigned twice. Not one that
    // `own`, the type of a literal value, is exactly the declared type: that
    // stays a literal, which a method reads without a slot.
    fn typed_const(&mut self, node: &Node<'_>, c: ClassId, name: &[u8], own: Option<&Ty>) -> bool {
        if (self.body_consts.get(&c)).is_some_and(|m| m.contains_key(name)) {
            let msg = format!(
                "constant `{}` is already assigned",
                String::from_utf8_lossy(name)
            );
            self.error::<()>(node, msg);
            return true;
        }
        if self.env.constants.is_empty() {
            return false;
        }
        let full = self.class_const_name(c, name);
        let Some(ty) = self.env.constants.get(&full).cloned() else {
            return false;
        };
        if own == Some(&ty) {
            return false;
        }
        let held = const_held(&ty);
        if held.untaggable() {
            let msg = format!(
                "`{full}`: {} constants are not supported yet",
                self.env.ruby_name(&ty)
            );
            self.error::<()>(node, msg);
        }
        (self.body_consts.entry(c).or_default()).insert(name.into(), BodyConst::Typed(full, ty));
        true
    }

    // Not a method: the statements run once, where the class is defined, with
    // the singleton object as `self`, like an `initialize` of it.
    fn class_body(&mut self, node: &Node<'_>, definition: &front::Definition<'_>, c: ClassId) {
        let typed = |w: &Node<'_>| {
            (w.as_constant_write_node()).is_some_and(|cw| {
                let found = self
                    .body_consts
                    .get(&c)
                    .and_then(|m| m.get(cw.name().as_slice()));
                matches!(found, Some(BodyConst::Typed(..)))
            })
        };
        let code: SmallVec<[Node<'_>; 2]> = (definition.body())
            .filter(|w| front::body_code(w) || typed(w))
            .collect();
        let meta = self.env.class(c).meta;
        if meta.is_none()
            && let Some(w) = code
                .iter()
                .find_map(|d| d.as_instance_variable_write_node())
        {
            let msg = format!(
                "`{}` is not declared; declare `self.@ivar: T` in `{}` in an RBS file",
                String::from_utf8_lossy(w.name().as_slice()),
                self.env.class(c).name
            );
            self.error::<()>(&w.as_node(), msg);
            return;
        }
        let ivars = meta.is_some_and(|m| !self.env.class(m).ivars.iter().all(|i| i.ty.has_nil()));
        if code.is_empty() && !ivars {
            return;
        }
        if let Some(m) = meta {
            let name = Rc::clone(&self.env.class(c).name);
            let size = self.env.class(m).size;
            record(&mut self.checked.table.singletons, node, (name, size));
        }
        let outer = (std::mem::take(&mut self.locals), self.reachable);
        self.scopes.push(NodeId::of(node));
        self.class = meta;
        self.in_init = meta.is_some();
        self.in_body = true;
        if let Some(m) = meta {
            for ivar in &self.env.class(m).ivars {
                self.declare(&ivar.name, ivar.ty.clone(), ivar.ty.has_nil());
            }
        }
        for w in &code {
            match w.as_constant_write_node() {
                Some(cw) => {
                    self.typed_const_write(w, c, &cw);
                }
                None => {
                    self.expr(w, false);
                }
            }
        }
        if self.reachable && meta.is_some() {
            self.initialized(node, Use::Exit);
        }
        self.class = None;
        self.in_init = false;
        self.in_body = false;
        self.scopes.pop();
        (self.locals, self.reachable) = outer;
    }

    fn typed_const_write(
        &mut self,
        node: &Node<'_>,
        c: ClassId,
        w: &ruby_prism::ConstantWriteNode<'_>,
    ) -> Option<()> {
        let found = self
            .body_consts
            .get(&c)
            .and_then(|m| m.get(w.name().as_slice()));
        let Some(BodyConst::Typed(name, want)) = found.cloned() else {
            unreachable!("a declared constant")
        };
        let value = w.value();
        let mut ok = Vec::new();
        front::frozen_positions(&value, &mut ok);
        self.freeze_ok.extend(ok);
        let got = self.expr_want(&value, &want);
        self.freeze_ok.clear();
        let got = got?;
        if got != want {
            if !self.env.fits(&got, &want) {
                let msg = format!(
                    "type mismatch: `{name}` is declared {}, got {}",
                    self.env.ruby_name(&want),
                    self.env.ruby_name(&got)
                );
                return self.error(&value, msg);
            }
            self.coerce(&value, want.clone());
        }
        record(&mut self.checked.table.typed_consts, node, (name, want));
        Some(())
    }

    fn used_at_definition(&mut self, node: &Node<'_>, c: ClassId) {
        let used = self.env.class(c);
        match self.classes.get(&c) {
            Some(&(_, start)) if start < NodeId::of(node).start => {}
            Some(_) => {
                let msg = format!("`{}` is used before its definition", used.name);
                self.error::<()>(node, msg);
            }
            None => {
                let key = Key::Class(Rc::clone(&used.name));
                if !self.defined(&key) {
                    let msg = format!(
                        "`{}` is declared at {} but not defined",
                        used.name, used.site
                    );
                    self.error::<()>(node, msg);
                    return;
                }
                self.import(node, key, &used.site);
            }
        }
    }

    fn super_(&mut self, node: &Node<'_>, used: bool) -> Option<Ty> {
        let env = self.env;
        let c = self.class.expect("validated `super` is in a class");
        let index = self.current.expect("validated `super` is in a method");
        let name = self.checked.shared.defs[index].name.clone();
        let label = || format!("{}#{name}", env.class(c).name);
        if env.class(c).module {
            return self.error(node, "`super` in a module method is not supported yet");
        }
        let found = env
            .mro(c)
            .skip(1)
            .find_map(|a| env.class(a).methods.get(&*name).map(|d| (a, d)));
        let Some((owner, decl)) = found else {
            // Not an error: Ruby ends the chain at Object#initialize, which takes nothing.
            let passed = front::super_args(node).map_or(self.params.len(), |a| a.len());
            if name == "initialize" && passed == 0 {
                return Some(Ty::Nil);
            }
            return self.error(node, format!("no superclass method for `{}`", label()));
        };
        if decl.block.is_some() {
            let msg = format!(
                "`super` to `{}#{name}`, which takes a block, is not supported yet",
                env.class(owner).name
            );
            return self.error(node, msg);
        }
        let mut early = None;
        if self.in_init {
            // Not after: the superclass's `initialize` may call an override
            // that reads them.
            let own = &env.class(c).ivars[env.class(c).own_ivars..];
            let missing = own.iter().find(|ivar| {
                let i = self.locals.index[&*ivar.name];
                !self.locals.defined.get(i).copied().unwrap_or(false)
            });
            early = missing.map(|ivar| {
                format!(
                    "assign `{}` before `super`: `{}#initialize` may call methods that read it",
                    String::from_utf8_lossy(&ivar.name),
                    env.class(owner).name
                )
            });
        }
        // Not only on success: a wrong `super` would also report every
        // inherited ivar as unassigned.
        if self.in_init && name == "initialize" {
            for ivar in &env.class(owner).ivars {
                let i = self.locals.index[&*ivar.name];
                self.locals.defined[i] = true;
            }
        }
        if early.is_some()
            && let Some(s) = self.init_def(c, owner, &name)
            && !s.needs.iter().any(|n| {
                (self.locals.index.get(n))
                    .is_some_and(|&i| !self.locals.defined.get(i).copied().unwrap_or(false))
            })
        {
            early = None;
        }
        if let Some(msg) = early {
            return self.error(node, msg);
        }
        let method = self.user_method(node, Some(owner), &name, decl, used)?;
        if name == "initialize"
            && let Some(core) = self.core_init(owner, decl)
        {
            record(&mut self.checked.table.core_supers, node, core);
        }
        match front::super_args(node) {
            Some(args) => {
                let arg_tys = self.arg_types(&args);
                self.not_generic(node, "super", decl)?;
                if !self.user_args(node, "super", &args, arg_tys, decl) {
                    return None;
                }
            }
            None => {
                let passed = self.passed_params(node, &label(), owner, &name, decl)?;
                record(&mut self.checked.table.zsupers, node, passed);
            }
        }
        let resolution = Resolution {
            method,
            overload: 0,
            sig: Arc::clone(&decl.sig),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(if decl.void {
            Ty::Nil
        } else {
            decl.sig.ret.clone()
        })
    }

    // Not always the declared type: when the body assigns other values, the
    // local is wider from entry.
    fn param_local(&mut self, scope: &Node<'_>, name: &[u8], given: Ty) -> (Ty, Option<Ty>) {
        let key = (self.scope(), Rc::<[u8]>::from(name));
        match self.widened.get(&key) {
            Some(Widened { ty: wide, .. }) if &given != wide && self.env.fits(&given, wide) => {
                let wide = wide.clone();
                let key = (NodeId::of(scope), Box::<[u8]>::from(name));
                let types = (given.clone(), wide.clone());
                self.checked.table.param_widen.insert(key, types);
                (wide, Some(given))
            }
            _ => (given, None),
        }
    }

    fn declare_param(&mut self, scope: &Node<'_>, name: &Rc<[u8]>, ty: Ty) {
        let (ty, given) = self.param_local(scope, name, ty);
        self.declare(name, ty, true);
        self.locals.param[self.locals.types.len() - 1] = true;
        if given.is_some() {
            self.narrow(self.locals.types.len() - 1, given);
        }
    }

    // Not the declared parameter types alone: a bare `super` passes what the
    // parameters hold here, which the body may have assigned.
    fn passed_params(
        &mut self,
        node: &Node<'_>,
        label: &str,
        owner: ClassId,
        name: &str,
        decl: &MethodDecl,
    ) -> Option<Box<[Passed]>> {
        let env = self.env;
        let own = Arc::clone(&self.method.as_ref().expect("in a method").sig);
        let positional = self
            .method
            .as_ref()
            .is_some_and(|m| m.params.is_positional())
            && decl.params.is_positional()
            && own.params.len() == decl.sig.params.len()
            && self.params.len() == decl.sig.params.len();
        let mismatch = || {
            format!(
                "bare `super` passes `{label}`'s parameters, which `{}#{name}` does not take; pass them as `super(...)`",
                env.class(owner).name
            )
        };
        if !positional {
            return self.error(node, mismatch());
        }
        let mut passed = Vec::with_capacity(self.params.len());
        for (k, (declared, want)) in own.params.iter().zip(&decl.sig.params).enumerate() {
            let param = Rc::clone(&self.params[k]);
            let i = self.locals.index[&param];
            // Not the local of that name here: Ruby passes the method's own.
            if i != self.param_locals[k] {
                let msg = format!(
                    "bare `super` where a block parameter shadows `{}` is not supported yet; pass the arguments as `super(...)`",
                    String::from_utf8_lossy(&param)
                );
                return self.error(node, msg);
            }
            let held = (self.locals.types[i].clone()).expect("a parameter has a type");
            let current = live(&self.locals.narrow, i).unwrap_or(&held).clone();
            if !env.fits(&current, want) {
                let msg = if env.fits(declared, want) {
                    format!(
                        "type mismatch: `super` expects {}, got {}",
                        env.ruby_name(want),
                        env.ruby_name(&current)
                    )
                } else {
                    mismatch()
                };
                return self.error(node, msg);
            }
            passed.push(Passed {
                name: param,
                held,
                current,
                want: want.clone(),
            });
        }
        Some(passed.into())
    }

    fn default(&mut self, value: &Node<'_>, param: &[u8], want: &Ty, site: &str) {
        match self.expr_want(value, want) {
            Some(got) if &got != want => {
                let msg = format!(
                    "the default of `{}` must be {} as declared at {site}, got {}",
                    String::from_utf8_lossy(param),
                    self.env.ruby_name(want),
                    self.env.ruby_name(&got)
                );
                self.error::<()>(value, msg);
            }
            _ => {}
        }
    }

    fn push_flags(&mut self, name: &Rc<[u8]>) {
        let owner = self.scope();
        let shared = self.captures.written.contains(&(Rc::clone(name), owner));
        self.locals.shared.push(shared);
        self.locals.fixed.push(name.starts_with(b"@"));
        self.locals.param.push(false);
        self.locals.ivar.push(name.starts_with(b"@"));
    }

    fn declare(&mut self, name: &Rc<[u8]>, ty: Ty, assigned: bool) {
        let i = self.locals.types.len();
        self.locals.index.insert(Rc::clone(name), i);
        self.locals.types.push(Some(ty));
        self.locals.owners.push(self.scope());
        self.push_flags(name);
        self.locals.defined.resize(i + 1, false);
        self.locals.defined[i] = assigned;
    }

    // Not checked outside `initialize`: once it returns, every ivar is set.
    fn initialized(&mut self, node: &Node<'_>, used: Use<'_>) -> Option<()> {
        let Some(c) = self.class.filter(|_| self.in_init) else {
            return Some(());
        };
        let unset = |cx: &Self, name: &[u8]| {
            let i = cx.locals.index[name];
            !cx.locals.defined.get(i).copied().unwrap_or(false)
        };
        let ivars = &self.env.class(c).ivars;
        if !ivars.iter().any(|ivar| unset(self, &ivar.name)) {
            return Some(());
        }
        // Not an error for a method that reads only what is assigned: what it
        // assigns on every path is assigned after the call.
        if let Use::Call(name) = used
            && !self.in_body
            && name != "initialize"
            && let Some(s) = self.init_call(c, name)
            && !s
                .needs
                .iter()
                .any(|n| self.locals.index.contains_key(n) && unset(self, n))
        {
            for n in &s.assigns {
                if let Some(&i) = self.locals.index.get(n) {
                    self.locals.defined[i] = true;
                }
            }
            return Some(());
        }
        // Not an error in `initialize`: Ruby lets a later call assign them,
        // so each one still unset starts as a hole its reads test.
        if !self.in_body {
            let unset: Vec<Rc<[u8]>> = (ivars.iter())
                .filter(|ivar| unset(self, &ivar.name))
                .map(|ivar| Rc::clone(&ivar.name))
                .collect();
            for name in unset {
                let i = self.locals.index[&name];
                self.locals.defined[i] = true;
                let owner = self.ivar_owner(c, &name);
                self.late.insert((owner, name));
            }
            return Some(());
        }
        let missing = ivars.iter().find(|ivar| unset(self, &ivar.name));
        let missing = missing.expect("found above");
        let ivar = String::from_utf8_lossy(&missing.name);
        let msg = match used {
            Use::Exit if self.in_body => {
                let owner = self.env.class(c).singleton_of.unwrap_or(c);
                format!(
                    "the body of `{}` must assign `{ivar}`",
                    self.env.class(owner).name
                )
            }
            Use::Exit => format!("`initialize` must assign `{ivar}` on every path"),
            Use::SelfRef => format!("`self` is used before `{ivar}` is assigned on every path"),
            Use::Call(name) => {
                format!("`{name}` is called before `{ivar}` is assigned on every path")
            }
        };
        self.error(node, msg)
    }

    fn return_(&mut self, node: &Node<'_>, ret: &ruby_prism::ReturnNode<'_>) -> Option<Ty> {
        if let Some(args) = ret.arguments().filter(|a| a.arguments().len() > 1) {
            return self.return_values(node, &args);
        }
        let arg = ret.arguments().and_then(|a| a.arguments().first());
        if self.inferring {
            let msg = "annotate the lambda's type to use `return` in it, as in `f = -> { return 1 } #: ^() -> Integer`";
            return self.error(node, msg);
        }
        let decl = self
            .method
            .clone()
            .expect("validated `return` is inside a method");
        let ty = match &arg {
            Some(a) if decl.void && is_empty_array(a) => {
                let msg = format!(
                    "must return void as declared at {}, got an Array",
                    decl.site
                );
                self.error(node, msg)
            }
            // Not used: a void method drops the value, as Ruby's caller would.
            Some(a) if decl.void => self.expr(a, false),
            Some(a) => {
                let ty = self.expr_want(a, &decl.sig.ret);
                ty.map(|t| self.nil_return(a, t, &decl))
            }
            None if decl.sig.ret.has_nil() => Some(decl.sig.ret.clone()),
            None => Some(Ty::Nil),
        };
        if let Some(ty) = ty.filter(|ty| !decl.void && ty != &decl.sig.ret) {
            let msg = format!(
                "must return {} as declared at {}, got {}",
                self.env.ruby_name(&decl.sig.ret),
                decl.site,
                self.env.ruby_name(&ty)
            );
            self.error::<()>(node, msg);
        }
        self.initialized(node, Use::Exit);
        self.reachable = false;
        Some(Ty::Nil)
    }

    // `return a, b`: one tuple, as the RBS declares the return type.
    fn return_values(
        &mut self,
        node: &Node<'_>,
        args: &ruby_prism::ArgumentsNode<'_>,
    ) -> Option<Ty> {
        if self.inferring {
            let msg = "annotate the lambda's type to use `return` in it, as in `f = -> { return 1 } #: ^() -> Integer`";
            return self.error(node, msg);
        }
        let decl = (self.method.clone()).expect("validated `return` is inside a method");
        let elements: SmallVec<[Node<'_>; 4]> = args.arguments().iter().collect();
        let want = (!decl.void).then_some(&decl.sig.ret);
        let ty = self.tuple_of(node, &elements, want);
        if let Some(ty) = &ty {
            if !decl.void && ty != &decl.sig.ret {
                let msg = format!(
                    "must return {} as declared at {}, got {}",
                    self.env.ruby_name(&decl.sig.ret),
                    decl.site,
                    self.env.ruby_name(ty)
                );
                self.error::<()>(node, msg);
            }
            self.checked
                .table
                .tuples
                .insert(NodeId::of(&args.as_node()), ty.clone());
        }
        self.initialized(node, Use::Exit);
        self.reachable = false;
        Some(Ty::Nil)
    }

    fn raise_(&mut self, node: &Node<'_>, args: &[Node<'_>]) -> Option<Ty> {
        let class = (args.first())
            .and_then(front::written_constant)
            .filter(|name| !self.locals.index.contains_key(name.as_bytes()));
        let (c, source) = match args {
            [] => (
                (self.handled_class()).unwrap_or_else(|| self.exception()),
                RaiseSource::Current,
            ),
            [_, rest @ ..] if class.is_some() && rest.len() <= 1 => {
                let name = class.as_ref().expect("matched");
                (
                    self.exception_class(node, name.as_bytes(), rest)?,
                    RaiseSource::Built {
                        skip: 1,
                        message: None,
                    },
                )
            }
            [first] => match self.raised_types(args).into_iter().next().flatten()? {
                Ty::String => {
                    let tys = SmallVec::from_iter([Some(Ty::String)]);
                    let Ty::Instance(c, _) = self.new_typed(node, b"::RuntimeError", args, tys)?
                    else {
                        unreachable!("`new` gives an instance")
                    };
                    (
                        c,
                        RaiseSource::Built {
                            skip: 0,
                            message: None,
                        },
                    )
                }
                Ty::Instance(c, _) if self.is_exception(c) => (c, RaiseSource::Object),
                ty => {
                    let msg = format!(
                        "`raise` takes an exception class, an exception object or a String, got {}",
                        self.env.ruby_name(&ty)
                    );
                    return self.error(first, msg);
                }
            },
            [first, second] => match self.raised_types(args)[..] {
                [Some(Ty::Instance(c, _)), Some(Ty::String)] if self.is_exception(c) => {
                    (c, RaiseSource::Copy)
                }
                [Some(ref ty), Some(Ty::String)] => {
                    let msg = format!(
                        "`raise` with a message takes an exception class or object, got {}",
                        self.env.ruby_name(ty)
                    );
                    return self.error(first, msg);
                }
                [Some(_), Some(ref ty)] => {
                    let msg = format!(
                        "the message must be a String, got {}",
                        self.env.ruby_name(ty)
                    );
                    return self.error(second, msg);
                }
                _ => return None,
            },
            _ => {
                let msg = "`raise` takes an exception class and a message, or a message";
                return self.error(node, msg);
            }
        };
        let env = self.env;
        let source = match source {
            RaiseSource::Built { skip, .. } => RaiseSource::Built {
                skip,
                message: self.core_message_slot(node, c),
            },
            object => object,
        };
        let highlight = ["ArgumentError", "TypeError"]
            .iter()
            .filter_map(|n| env.class_named(n))
            .any(|base| env.is_subclass(c, base));
        let exact = matches!(source, RaiseSource::Built { .. }).then(|| env.class(c).runtime_id);
        record(
            &mut self.checked.table.raises,
            node,
            RaiseInfo {
                source,
                highlight,
                exact,
            },
        );
        self.reachable = false;
        Some(Ty::Nil)
    }

    fn exit_(&mut self, node: &Node<'_>, exit: front::Exit, args: &[Node<'_>]) -> Option<Ty> {
        let name = match exit {
            front::Exit::Raise => "exit",
            front::Exit::Now => "exit!",
            front::Exit::Abort => "abort",
        };
        let ty = match args {
            [] => None,
            [a] => Some((self.expr(a, true)?, a)),
            _ => return self.error(node, format!("`{name}` takes at most one argument")),
        };
        match (exit, ty) {
            (_, None)
            | (front::Exit::Raise | front::Exit::Now, Some((Ty::Int | Ty::Bool, _)))
            | (front::Exit::Abort, Some((Ty::String, _))) => {}
            (_, Some((ty, a))) => {
                let want = if exit == front::Exit::Abort {
                    "a String"
                } else {
                    "an Integer or a bool"
                };
                let msg = format!("`{name}` takes {want}, got {}", self.env.ruby_name(&ty));
                return self.error(a, msg);
            }
        }
        self.reachable = false;
        Some(Ty::Nil)
    }

    fn core_init(&self, owner: ClassId, decl: &MethodDecl) -> Option<CoreInit> {
        if !decl.site.starts_with(types::rbs_core::DIR) {
            return None;
        }
        let ivar = |class: &str, name: &[u8]| {
            let c = self.env.class_named(class)?;
            self.env.class(c).ivar(name)?.offset
        };
        let status = match &*self.env.class(owner).name {
            "Exception" => None,
            "SystemExit" => Some(ivar("SystemExit", b"@status")?),
            _ => return None,
        };
        Some(CoreInit {
            message: ivar("Exception", b"@message")?,
            status,
        })
    }

    // Not a call when no class the receiver may be overrides it: the core
    // `status` and `success?` read one slot.
    fn core_exit(&self, site: &CallSite<'_, '_>) -> Option<(MethodId, Ty)> {
        let (Some(Ty::Instance(c, _)), []) = (&site.receiver, site.args) else {
            return None;
        };
        let (method, ret) = match site.name {
            "status" => (MethodId::SYSTEM_EXIT_STATUS, Ty::Int),
            "success?" => (MethodId::SYSTEM_EXIT_SUCCESS, Ty::Bool),
            _ => return None,
        };
        let (owner, decl) = self.env.lookup(*c, site.name)?;
        let core = self.env.class(owner).name.as_ref() == "SystemExit"
            && decl.site.starts_with(types::rbs_core::DIR)
            && self.env.dispatch(*c, site.name).is_none();
        core.then_some((method, ret))
    }

    // Not for an `initialize` a program defines: only the core one is known to
    // do nothing but store the message.
    fn core_message_slot(&self, node: &Node<'_>, c: ClassId) -> Option<u32> {
        let exception = self.env.class_named("Exception")?;
        let (owner, decl) = self.env.lookup(c, "initialize")?;
        let init = self.checked.table.news.get(&NodeId::of(node))?.init?;
        let core = owner == exception && decl.site.starts_with(types::rbs_core::DIR);
        if !core || init.extern_index().is_none() {
            return None;
        }
        self.env.class(exception).ivar(b"@message")?.offset
    }

    fn handled_class(&self) -> Option<ClassId> {
        match self.handling {
            Some(Ty::Instance(c, _)) => Some(c),
            _ => None,
        }
    }

    // Not `Array[nil]`: `[nil] * n` that fills an Array the caller wants is
    // that Array, with nil for an element that holds it and holes otherwise.
    fn filled(&mut self, r: &Node<'_>, elem: &Ty) -> Option<Ty> {
        let want = Ty::Array(Box::new(elem.clone()));
        let array = r.as_array_node().expect("matched `[nil]`");
        let e = array.elements().iter().next().expect("matched `[nil]`");
        let holed = matches!(
            elem.array_elem_kind(),
            Some(
                pleon_abi::ELEM_TAGGED
                    | pleon_abi::ELEM_STRING
                    | pleon_abi::ELEM_ARRAY
                    | pleon_abi::ELEM_OBJECT
            )
        );
        if !elem.has_nil() {
            if !holed {
                let msg = format!("`[nil] * n` cannot fill {} yet", self.env.ruby_name(&want));
                return self.error(r, msg);
            }
            self.checked.table.hole_fills.insert(NodeId::of(r));
        }
        record(&mut self.checked.table.node_types, &e, Ty::Nil);
        if elem.has_nil() {
            self.coerce(&e, elem.clone());
        }
        record(&mut self.checked.table.node_types, r, want.clone());
        Some(want)
    }

    fn singleton_receiver(&mut self, r: &Node<'_>, name: &str) -> Option<ClassId> {
        let c = self.class_ref(r)?;
        let meta = self.env.class(c).meta?;
        self.env.class(meta).methods.get(name)?;
        let ty = Ty::Instance(meta, Box::new([]));
        record(&mut self.checked.table.node_types, r, ty);
        let singleton = (
            Rc::clone(&self.env.class(c).name),
            self.env.class(meta).size,
        );
        record(&mut self.checked.table.singletons, r, singleton);
        Some(meta)
    }

    // Not any value: only `C.new(...)` has a type before the unit is checked.
    fn object_constants(&self, stmts: &ruby_prism::NodeList<'_>) -> Named<Ty> {
        let mut out = FxHashMap::default();
        for stmt in stmts.iter() {
            let Some(w) = stmt.as_constant_write_node() else {
                continue;
            };
            let name = w.name().as_slice();
            if self.literals.contains_key(name) || self.arrays.contains_key(name) {
                continue;
            }
            let value = w.value();
            let Some(call) = value
                .as_call_node()
                .filter(|c| c.name().as_slice() == b"new")
            else {
                continue;
            };
            let class = call.receiver().and_then(|r| {
                let (_, name) = front::constant_path(&r)?;
                // Not instances: these `new`s make classes.
                if matches!(&*name, "Struct" | "Data" | "Class" | "Module") {
                    return None;
                }
                self.class_ref(&r)
            });
            let Some(c) = class.filter(|&c| {
                let decl = self.env.class(c);
                !decl.module && !decl.interface
            }) else {
                continue;
            };
            out.insert(Rc::from(name), Ty::Instance(c, Box::new([])));
        }
        out
    }

    fn class_value(&self, node: &Node<'_>) -> Option<ClassId> {
        let c = self.class_ref(node)?;
        (!self.env.class(c).module).then_some(c)
    }

    // Ruby's lexical lookup: the enclosing namespaces, innermost first, then
    // the top level. Not the ancestors' constants: a class is found through
    // its namespace.
    fn class_ref(&self, node: &Node<'_>) -> Option<ClassId> {
        let (absolute, path) = front::constant_path(node)?;
        if !absolute && !path.contains("::") && self.locals.index.contains_key(path.as_bytes()) {
            return None;
        }
        self.env.class_path(&self.nesting, absolute, &path)
    }

    fn full_name(&self, written: &str) -> String {
        match written.strip_prefix("::") {
            Some(path) => path.to_string(),
            None => self.env.full_name(&self.nesting, false, written),
        }
    }

    // Not a call when no class the receiver may be overrides `message` or
    // `to_s`: the core ones read the message slot, or name the class.
    fn core_message(&self, site: &CallSite<'_, '_>) -> bool {
        let (Some(Ty::Instance(c, _)), "message" | "to_s", []) =
            (&site.receiver, site.name, site.args)
        else {
            return false;
        };
        self.is_exception(*c) && !self.env.overrides_message(*c, self.exception())
    }

    fn exception(&self) -> ClassId {
        (self.env.class_named("Exception")).expect("the core library declares it")
    }

    fn is_exception(&self, c: ClassId) -> bool {
        self.env.is_subclass(c, self.exception())
    }

    fn is_io(&self, c: ClassId) -> bool {
        let io = self
            .env
            .class_named("IO")
            .expect("the core library declares it");
        self.env.is_subclass(c, io)
    }

    // `$!` where no clause narrows it: whatever is being handled, if anything.
    fn errinfo(&self) -> Ty {
        Ty::union([Ty::Instance(self.exception(), Box::new([])), Ty::Nil])
    }

    fn exception_class(
        &mut self,
        node: &Node<'_>,
        name: &[u8],
        args: &[Node<'_>],
    ) -> Option<ClassId> {
        let text = self.full_name(&String::from_utf8_lossy(name));
        let other = match self.env.class_named(&text) {
            Some(c) => !self.is_exception(c),
            None => types::BUILTIN_CLASSES.contains(&&*text) || text == "Object",
        };
        if other {
            return self.error(node, format!("`{text}` is not an exception class"));
        }
        let Ty::Instance(c, _) = self.new_(node, name, args)? else {
            unreachable!("`new` gives an instance")
        };
        Some(c)
    }

    fn ivar_owner(&self, c: ClassId, name: &[u8]) -> ClassId {
        ivar_owner(self.env, c, name)
    }

    fn late_ivars(&mut self) {
        let inits = (0..self.env.classes.len() as u32)
            .map(ClassId)
            .filter(|&c| self.def_entry(Some(c), "initialize").is_some())
            .collect();
        let shared = &mut self.checked.shared;
        shared.late_marks = std::mem::take(&mut self.late);
        shared.inits = inits;
    }

    fn ivar(&mut self, node: &Node<'_>, name: &[u8]) -> Option<()> {
        let c = self.class.expect("validated ivar is in a class");
        let class = self.env.class(c);
        match class.ivar(name) {
            Some(ivar) => {
                if let Some(offset) = ivar.offset {
                    record(&mut self.checked.table.ivars, node, offset);
                }
                Some(())
            }
            None => {
                let msg = format!(
                    "`{}` is not declared in `{} {}`",
                    String::from_utf8_lossy(name),
                    if class.module { "module" } else { "class" },
                    class.name
                );
                self.error(node, msg)
            }
        }
    }

    // Not unread when anything outside this unit could reach it: a
    // subclass, a module or an RBS reader. Not per class for reads: a name
    // read anywhere in the unit counts, and no other unit holds the class's methods.
    fn unread_ivar(&mut self, c: ClassId, name: &[u8]) -> bool {
        let class = self.env.class(c);
        let private = !class.module
            && class.record.is_none()
            && class.includes.is_empty()
            && class.runtime_id + 1 == class.subtree_end
            && class.ivars[class.own_ivars..]
                .iter()
                .any(|i| &*i.name == name);
        if !private {
            return false;
        }
        let reader = String::from_utf8_lossy(&name[1..]);
        let mut at = Some(c);
        while let Some(k) = at {
            if self.env.class(k).methods.contains_key(&*reader) {
                return false;
            }
            at = self.env.class(k).superclass;
        }
        let unit = self.unit;
        let reads = self.read_ivars.get_or_insert_with(|| ivar_reads(unit));
        !reads.contains(name)
    }

    // Not a fallback type after an error: that would report one mistake many times.
    fn expr(&mut self, node: &Node<'_>, used: bool) -> Option<Ty> {
        self.expr_as(node, used, None)
    }

    fn expr_as(&mut self, node: &Node<'_>, used: bool, want: Option<&Ty>) -> Option<Ty> {
        let ty = if let Some(ty) = (!self.preset.is_empty())
            .then(|| self.preset.get(&NodeId::of(node)))
            .flatten()
        {
            ty.clone()
        } else if node.as_integer_node().is_some() {
            Ty::Int
        } else if node.as_float_node().is_some() {
            Ty::Float
        } else if node.as_true_node().is_some() || node.as_false_node().is_some() {
            Ty::Bool
        } else if node.as_nil_node().is_some() {
            Ty::Nil
        } else if node.as_string_node().is_some() {
            Ty::String
        } else if let Some(sym) = node.as_symbol_node() {
            symbol_literal(&sym, want)
        } else if let Some(string) = node.as_interpolated_string_node() {
            let mut ok = true;
            for part in &string.parts() {
                let embedded = part
                    .as_embedded_statements_node()
                    .and_then(|e| e.statements())
                    .and_then(|s| s.body().first());
                match embedded.map(|e| (self.expr(&e, true), e)) {
                    None => {}
                    Some((Some(ty), _)) if interpolable(&ty).is_some() => {}
                    Some((Some(ty), e)) => {
                        let msg = format!("cannot interpolate {} yet", self.env.ruby_name(&ty));
                        ok = self.error::<()>(&e, msg).is_some();
                    }
                    Some((None, _)) => ok = false,
                }
            }
            if !ok {
                return None;
            }
            Ty::String
        } else if let Some(array) = node.as_array_node() {
            self.array(node, &array, want.map(|w| literal_want(node, w)))?
        } else if let Some(hash) = node.as_hash_node() {
            self.hash(node, &hash, want.map(|w| literal_want(node, w)))?
        } else if let Some(lambda) = node.as_lambda_node() {
            self.lambda(node, &lambda, want)?
        } else if let Some(range) = node.as_range_node() {
            let ends = [range.left(), range.right()].map(|e| e.expect("validated ends"));
            let mut ok = true;
            for e in &ends {
                match self.expr_want(e, &Ty::Int) {
                    Some(Ty::Int) => {}
                    Some(t) => {
                        let on = self.env.ruby_name(&t);
                        let msg = format!("a range must have Integer ends, got {on}");
                        ok = self.error::<()>(e, msg).is_some();
                    }
                    None => ok = false,
                }
            }
            if !ok {
                return None;
            }
            Ty::Range(Box::new(Ty::Int))
        } else if let Some(paren) = node.as_parentheses_node() {
            return match front::inner(&paren) {
                Some(inner) => self.expr_as(&inner, used, want),
                None => self.statements(
                    paren.body().and_then(|b| b.as_statements_node()),
                    used,
                    want,
                ),
            };
        } else if let Some(r) = node.as_local_variable_read_node() {
            self.read(node, r.name().as_slice())?
        } else if let Some(w) = node.as_local_variable_write_node() {
            self.local_write(node, w.name().as_slice(), w.value())?
        } else if let Some(w) = node.as_multi_write_node() {
            self.multi_write(node, &w, used)?
        } else if front::process_clock(node).is_some() {
            Ty::Int
        } else if front::math_const(node).is_some() {
            Ty::Float
        } else if let Some(w) = node.as_constant_write_node() {
            let name = w.name().as_slice();
            let taken = self.assigned_elsewhere(name);
            if taken || self.locals.index.contains_key(name) {
                let msg = format!(
                    "constant `{}` is already assigned",
                    String::from_utf8_lossy(name)
                );
                return self.error(node, msg);
            }
            let slot = self.arrays.contains_key(name) || self.objects.contains_key(name);
            if slot && self.method.is_none() {
                self.checked.table.global_consts.insert(NodeId::of(node));
            }
            self.local_write(node, name, w.value())?
        } else if let Some(r) = node.as_constant_read_node()
            && r.name().as_slice() == b"ARGV"
            && !self.locals.index.contains_key(&b"ARGV"[..])
        {
            self.checked.table.argv_reads.insert(NodeId::of(node));
            Ty::Array(Box::new(Ty::String))
        } else if let Some(c) = front::is_constant_ref(node)
            .then(|| self.class_value(node))
            .flatten()
        {
            let class = self.env.class(c);
            let value = (class.runtime_id, Rc::clone(&class.name));
            record(&mut self.checked.table.class_values, node, value);
            Ty::Class(c)
        } else if let Some((c, name, found)) = self.const_ref(node) {
            match found {
                BodyConst::Literal(lit) => {
                    let lit = *lit;
                    record(&mut self.checked.table.literal_consts, node, lit);
                    lit.ty()
                }
                BodyConst::Array(ty) => {
                    let ty = ty.clone();
                    let name = self.class_const_name(c, name);
                    record(&mut self.checked.table.class_consts, node, name);
                    ty
                }
                BodyConst::Typed(full, ty) => {
                    let ty = ty.clone();
                    let entry = (Rc::clone(full), ty.clone());
                    record(&mut self.checked.table.typed_consts, node, entry);
                    ty
                }
            }
        } else if let Some((full, ty)) = self.declared_path(node) {
            record(
                &mut self.checked.table.typed_consts,
                node,
                (full, ty.clone()),
            );
            ty
        } else if let Some(r) = node.as_constant_read_node() {
            let name = r.name().as_slice();
            let from_method = self.method.is_some() && !self.locals.index.contains_key(name);
            let inlined = from_method
                .then(|| self.literals.get(name).copied())
                .flatten();
            if let Some(lit) = inlined {
                record(&mut self.checked.table.literal_consts, node, lit);
                lit.ty()
            } else if let Some(ty) = from_method
                .then(|| self.objects.get(name).cloned())
                .flatten()
            {
                self.checked.table.global_consts.insert(NodeId::of(node));
                self.checked.table.unset_consts.insert(NodeId::of(node));
                ty
            } else if let Some(ty) = from_method
                .then(|| self.arrays.get(name).cloned())
                .flatten()
            {
                self.checked.table.global_consts.insert(NodeId::of(node));
                ty
            } else {
                if !self.locals.index.contains_key(name) {
                    let name = String::from_utf8_lossy(name);
                    let msg = match self.env.class_named(&name) {
                            Some(_) => {
                                format!("`{name}` is a module; only calls on it are supported yet")
                            }
                            None if &*name == "Array" => {
                                "only `Array.new` is supported on `Array` yet".to_string()
                            }
                            None if &*name == "Math" => {
                                "this `Math` function is not supported yet".to_string()
                            }
                            None if self.assigned_elsewhere(name.as_bytes()) => format!(
                                "constant `{name}` is assigned in another file; \
                             constants are not shared between files yet"
                            ),
                            None if self.method.is_some()
                                && self
                                    .constants
                                    .is_none_or(|c| c.contains_key(name.as_bytes())) =>
                            {
                                "constants can only be read in top-level code yet, unless assigned \
                                 `C.new(...)`, or an Integer literal that fits in 64 bits, a Float or bool literal \
                                 or an Array of them before any top-level code that calls a method"
                                    .to_string()
                            }
                            None => format!(
                                "uninitialized constant `{name}`; assign it in top-level code above"
                            ),
                        };
                    return self.error(node, msg);
                }
                self.read(node, name)?
            }
        } else if let Some(w) = node.as_local_variable_operator_write_node() {
            self.operator_write(
                node,
                w.name().as_slice(),
                w.binary_operator().as_slice(),
                w.value(),
            )?
        } else if let Some(w) = node.as_index_operator_write_node() {
            self.index_operator_write(node, &w)?
        } else if let Some(r) = node.as_instance_variable_read_node() {
            let name = r.name().as_slice();
            self.ivar(node, name)?;
            let c = self.class.expect("validated ivar is in a class");
            if self.frozen_ivar(c, name) {
                self.checked
                    .table
                    .frozen_ivar_nodes
                    .insert(NodeId::of(node));
                if !self.unsealed_ivar(name) {
                    self.checked
                        .table
                        .sealed_ivar_reads
                        .insert(NodeId::of(node));
                }
            }
            self.read(node, name)?
        } else if let Some(w) = node.as_instance_variable_write_node() {
            let name = w.name().as_slice();
            let c = self.class.expect("validated ivar is in a class");
            // Not the ivar's `T?` for the inner write of `@a = @b = nil`: the
            // value passed on is nil, which `@a` of another type may hold too.
            let chained = self.chained_nil == Some(NodeId::of(node));
            if is_nil_chain(&w.value()) {
                self.chained_nil = Some(NodeId::of(&w.value()));
            }
            let value = w.value();
            let frozen = self.frozen_ivar(c, name)
                && front::frozen_value(&value).is_some_and(|r| front::fresh_array(&r));
            if frozen {
                self.freeze_ok.insert(NodeId::of(&value));
            }
            let ty = match self.env.class(c).ivar(name).map(|i| i.ty.clone()) {
                Some(want) => (self.expr_want(&value, &want))
                    .map(|ty| self.nil_value(&value, ty, &want, &None)),
                None => self.expr(&value, true),
            };
            if frozen {
                self.freeze_ok.remove(&NodeId::of(&value));
                if ty.is_some() {
                    self.frozen_ivar_write(node, &value)?;
                }
            }
            self.ivar(node, name)?;
            if w.value().as_string_node().is_some() && self.unread_ivar(c, name) {
                self.checked
                    .table
                    .static_ivar_writes
                    .insert(NodeId::of(node));
            }
            let ty = self.assign(node, name, ty)?;
            match chained && is_nil_chain(&w.value()) {
                true if ty.has_nil() => Ty::Nil,
                _ => ty,
            }
        } else if let Some(w) = node.as_instance_variable_operator_write_node() {
            let name = w.name().as_slice();
            self.ivar(node, name)?;
            self.operator_write(node, name, w.binary_operator().as_slice(), w.value())?
        } else if let Some(w) = node.as_call_operator_write_node() {
            self.attr_operator_write(node, &w)?
        } else if let Some(w) = node.as_instance_variable_or_write_node() {
            let name = w.name().as_slice();
            self.read(node, name)?;
            self.ivar(node, name)?;
            let c = self.class.expect("validated ivar is in a class");
            let declared = self
                .env
                .class(c)
                .ivar(name)
                .expect("checked ivar")
                .ty
                .clone();
            let ty = self.or_write(node, &declared, &declared, &w.value())?;
            self.assign(node, name, Some(declared))?;
            ty
        } else if let Some(w) = node.as_index_or_write_node() {
            self.index_or_write(node, &w)?
        } else if node.as_self_node().is_some() {
            self.initialized(node, Use::SelfRef)?;
            let c = self.class.expect("validated `self` is in a class");
            Ty::Instance(c, Box::new([]))
        } else if let Some(n) = node.as_or_node() {
            self.or_value(node, &n, used, want)?
        } else if let Some(n) = node.as_and_node() {
            self.and_value(node, &n, used, want)?
        } else if node.as_and_node().is_some() || node.as_or_node().is_some() {
            self.logical(node, true)?;
            Ty::Bool
        } else if let Some(n) = node.as_if_node() {
            self.conditional(
                node,
                &n.predicate(),
                &|| n.statements(),
                &|| n.subsequent(),
                used,
                want,
            )?
        } else if let Some(n) = node.as_case_match_node() {
            self.case_in(node, &n, used, want)?
        } else if let Some(n) = node.as_match_required_node() {
            self.match_one(node, &n.value(), &n.pattern(), true)?
        } else if let Some(n) = node.as_match_predicate_node() {
            self.match_one(node, &n.value(), &n.pattern(), false)?
        } else if let Some(n) = node.as_case_node() {
            let subject = match n.predicate() {
                Some(p) => {
                    let ty = self.expr(&p, true)?;
                    let local = (p.as_local_variable_read_node())
                        .and_then(|r| self.locals.index.get(r.name().as_slice()).copied());
                    Some(Subject {
                        left: ty.members().iter().cloned().collect(),
                        ty,
                        local,
                        tested_writes: SmallVec::new(),
                    })
                }
                None => None,
            };
            let whens: SmallVec<[ruby_prism::WhenNode<'_>; 4]> = (n.conditions().iter())
                .map(|w| w.as_when_node().expect("validated `when`"))
                .collect();
            let else_ = n.else_clause();
            self.when_arms(node, subject, &whens, else_.as_ref(), used, want)?
        } else if let Some(n) = node.as_unless_node() {
            self.conditional(
                node,
                &n.predicate(),
                &|| n.else_clause().and_then(|e| e.statements()),
                &|| n.statements().map(|s| s.as_node()),
                used,
                want,
            )?
        } else if let Some(n) = node.as_while_node() {
            self.loop_(&n.predicate(), n.statements(), false, n.is_begin_modifier())?
        } else if let Some(n) = node.as_until_node() {
            self.loop_(&n.predicate(), n.statements(), true, n.is_begin_modifier())?
        } else if let Some(begin) = node.as_begin_node() {
            self.begin_(node, &begin, used, want)?
        } else if let Some(n) = node.as_rescue_modifier_node() {
            self.rescue_modifier(node, &n, used, want)?
        } else if let Some(g) = node
            .as_global_variable_read_node()
            .filter(|g| g.name().as_slice() != b"$!")
        {
            let (_, held) = self.global(node, g.name().as_slice())?;
            held
        } else if node.as_global_variable_read_node().is_some() {
            match &self.handling {
                Some(t) => t.clone(),
                None => self.errinfo(),
            }
        } else if let Some(w) = node.as_global_variable_write_node() {
            let (declared, held) = self.global(node, w.name().as_slice())?;
            let value = w.value();
            let got = self.expr_want(&value, &declared)?;
            if !self.env.fits(&got, &declared) {
                let msg = format!(
                    "`{}` is declared as {}, got {}",
                    String::from_utf8_lossy(w.name().as_slice()),
                    self.env.ruby_name(&declared),
                    self.env.ruby_name(&got)
                );
                return self.error(node, msg);
            }
            record(&mut self.checked.table.gvar_writes, node, held);
            got
        } else if node.as_retry_node().is_some() {
            self.reachable = false;
            Ty::Nil
        } else if let Some(ret) = node.as_return_node() {
            self.return_(node, &ret)?
        } else if let Some(y) = node.as_yield_node() {
            let args: SmallVec<[Node<'_>; 2]> = y
                .arguments()
                .map(|a| a.arguments().iter().collect())
                .unwrap_or_default();
            self.yield_(node, &args, used, want)?
        } else if node.as_next_node().is_some() || node.as_break_node().is_some() {
            self.jump(node)?
        } else if node.as_super_node().is_some() || node.as_forwarding_super_node().is_some() {
            self.super_(node, used)?
        } else if let Some(call) = node.as_call_node() {
            let name = String::from_utf8_lossy(call.name().as_slice());
            if self.reserved(node, &name) {
                return None;
            }
            let args: SmallVec<[Node<'_>; 1]> = call
                .arguments()
                .map(|a| a.arguments().iter().collect())
                .unwrap_or_default();
            let receiver = call.receiver();
            if let Some(recv) = receiver
                .as_ref()
                .filter(|_| name == "freeze" && args.is_empty() && call.block().is_none())
                .filter(|r| r.as_hash_node().is_none())
            {
                self.freeze(node, recv, used, want)?
            } else if let Some(lit) = self.frozen_hash_read(&call, &args) {
                self.expr(&receiver.expect("a Hash constant"), true)?;
                record(&mut self.checked.table.literal_consts, node, lit);
                lit.ty()
            } else if receiver.is_none()
                && name == "printf"
                && call.block().is_none()
                && self.user_decl(None, "printf").is_none()
            {
                self.printf(node, &args)?
            } else if let Some((fd, line)) = front::stream_write(&call) {
                self.stream_write(node, fd, line, &args)?
            } else if front::is_clock_gettime(&call) {
                self.clock_gettime(node, &args)?
            } else if let Some(f) = front::math_fn(&call) {
                if call.block().is_some() {
                    let msg = format!("`Math.{}` does not take a block", front::MATH_FNS[f]);
                    return self.error(node, msg);
                }
                self.math(node, f, &args)?
            } else if front::is_raise(&call) {
                self.raise_(node, &args)?
            } else if let Some(exit) = front::exit_call(&call) {
                self.exit_(node, exit, &args)?
            } else if let Some(fiber_method) = front::fiber_call(&call) {
                self.fiber_call(node, fiber_method, &call, &args, want)?
            } else if receiver.is_none()
                && name == "__dir__"
                && args.is_empty()
                && call.block().is_none()
                && self.source_dir.is_some()
                && self.user_decl(None, "__dir__").is_none()
            {
                self.checked.table.dir.clone_from(&self.source_dir);
                self.checked.table.dir_calls.insert(NodeId::of(node));
                Ty::String
            } else if let Some(max) = front::literal_extreme(&call) {
                self.extreme(node, &call, max)?
            } else if let Some(file_method) = front::file_call(&call) {
                let block = front::block_pass(&call, self.block_param);
                self.file_call(node, file_method, &args, block.as_ref(), used)?
            } else if front::class_call(&call)
                && receiver
                    .as_ref()
                    .and_then(|r| r.as_constant_read_node())
                    .is_some_and(|c| c.name().as_slice() == b"Array")
            {
                let block = front::block_pass(&call, self.block_param);
                let want = want.map(|w| literal_want(node, w));
                self.class_builtin(node, ("Array", &name), &args, block.as_ref(), used, want)?
            } else if let Some(class) = receiver
                .as_ref()
                .filter(|_| front::class_call(&call))
                .and_then(front::written_constant)
            {
                if call.block().is_some() {
                    return self.error(node, format!("`{name}` for {class} does not take a block"));
                }
                self.new_(node, class.as_bytes(), &args)?
            } else if self
                .block_param
                .is_some_and(|b| front::block_call(&call, b))
            {
                self.yield_(node, &args, used, want)?
            } else {
                let explicit_self = receiver
                    .as_ref()
                    .is_some_and(|r| r.as_self_node().is_some());
                let target = match (&*name, &args[..]) {
                    ("method", [a]) => a
                        .as_symbol_node()
                        .map(|s| String::from_utf8_lossy(s.unescaped()).into_owned()),
                    _ => None,
                };
                let own = receiver
                    .as_ref()
                    .and_then(|r| self.singleton_receiver(r, &name));
                let meta = match (own, &receiver, target.as_deref()) {
                    (Some(m), ..) => Some(m),
                    (None, Some(r), Some(t)) => self.singleton_receiver(r, t),
                    _ => None,
                };
                let receiver = match receiver {
                    Some(_) if let Some(meta) = meta => Some(Ty::Instance(meta, Box::new([]))),
                    Some(r)
                        if name == "*"
                            && let Some(Ty::Array(elem)) = want
                            && is_nil_array(&r) =>
                    {
                        Some(self.filled(&r, elem)?)
                    }
                    // Not the literal's own type: `[a[0]] * n` fills the Array wanted of the call.
                    Some(r)
                        if name == "*"
                            && let Some(w @ Ty::Array(_)) = want
                            && r.as_array_node().is_some() =>
                    {
                        Some(self.expr_want(&r, w)?)
                    }
                    // Not the receiver's own type: `{..}.freeze` fills the type wanted of the call.
                    Some(r)
                        if is_frozen_hash(node)
                            && let Some(w @ Ty::Hash(_)) = want.map(|w| literal_want(&r, w)) =>
                    {
                        Some(self.expr_want(&r, w)?)
                    }
                    // Not nil's own answer for `a[i].dup` where a `T` is
                    // needed: the nil it passes through could not be stored.
                    Some(r)
                        if matches!(&*name, "dup" | "clone" | "itself" | "freeze")
                            && want.is_some_and(|w| !w.has_nil()) =>
                    {
                        let ty = self.expr(&r, true)?;
                        Some(self.element_as_t(&r, || None).unwrap_or(ty))
                    }
                    Some(r) => {
                        let ty = match self.is_nil_comparison(&r, &name, &args) {
                            true => self.tested(&r)?,
                            false => self.expr(&r, true)?,
                        };
                        Some(self.element_receiver(&r, ty, &name))
                    }
                    None => None,
                };
                let name = if name == "[]"
                    && args.len() == 1
                    && (self.fetch_read == Some(NodeId::of(node))
                        && matches!(receiver, Some(Ty::Array(_) | Ty::Hash(_)))
                        || matches!(&receiver, Some(Ty::Array(e)) if !e.has_nil())
                            && (self.elem_reads.contains(&NodeId::of(node))
                                || index_in_size(&call).is_some_and(|idx| self.pure_int(&idx)))
                        || matches!(&receiver, Some(Ty::Hash(kv)) if !kv.1.has_nil())
                            && self.elem_reads.contains(&NodeId::of(node)))
                {
                    "fetch".into()
                } else {
                    name
                };
                let block = front::block_pass(&call, self.block_param);
                // Not Kernel#loop itself: a prelude def that yields forever.
                let name = if call.receiver().is_none()
                    && name == "loop"
                    && block.is_some()
                    && args.is_empty()
                    && self.user_decl(None, "loop").is_none()
                    && self.def_entry(None, "__kernel_loop").is_some()
                {
                    "__kernel_loop".into()
                } else {
                    name
                };
                let class = match &receiver {
                    Some(Ty::Array(_)) => Some("Array"),
                    Some(Ty::String) => Some("String"),
                    Some(Ty::Range(e)) if **e == Ty::Int => Some("Range"),
                    Some(Ty::Tuple(_)) => Some("Tuple"),
                    _ => None,
                };
                let prelude = class
                    .and_then(|c| front::prelude_method(&name, block.is_some(), args.len(), c))
                    // Not `a[i]`: an Integer index is the builtin.
                    .and_then(|def| match def {
                        "__array_range" => front::range_index_def(&args[0]),
                        def => Some(def),
                    });
                // Not two lookups: a missing def asks for the prelude once.
                let prelude = prelude.filter(|def| {
                    let found = self.def_entry(None, def).is_some();
                    if !found {
                        self.unit.wants_array_ops.set(true);
                    }
                    found
                });
                // Not the tuple itself: the def walks an Array of its
                // elements, built as `to_a` would.
                let receiver = match (&receiver, prelude) {
                    (Some(Ty::Tuple(ts)), Some(_)) => {
                        let elem = self.env.union(ts.iter().cloned());
                        if elem.array_elem_kind().is_none() || elem.untaggable() {
                            let tuple = self.env.ruby_name(receiver.as_ref().expect("matched"));
                            let msg = format!("`{name}` on {tuple} is not supported yet");
                            return self.error(node, msg);
                        }
                        let tuple = receiver.clone().expect("matched");
                        self.checked
                            .table
                            .tuple_arrays
                            .insert(NodeId::of(node), tuple);
                        Some(Ty::Array(Box::new(elem)))
                    }
                    _ => receiver,
                };
                match (prelude, block) {
                    (Some(def), block) => {
                        let recv = call.receiver().expect("an Array or Range receiver");
                        let to = (def, &*name);
                        let guard = self.arg_miss(receiver.as_ref(), &name, &args, true).ok()?;
                        let ty = self.prelude_call(node, to, recv, receiver, args, block, used);
                        self.arg_miss_done(node, guard);
                        ty?
                    }
                    (None, Some(block)) => {
                        let site = CallSite {
                            node,
                            name: &name,
                            receiver,
                            explicit_self,
                            args: &args,
                            used,
                            want,
                        };
                        self.block_call(site, &block)?
                    }
                    (None, None) => {
                        let site = (explicit_self, used, want);
                        self.call(node, &name, receiver, site, &args)?
                    }
                }
            }
        } else if let Some(d) = node.as_defined_node() {
            // Not the operand's type: an absent constant is nil here, not an
            // error, and one Pleon cannot place is an error, not nil.
            let c = d.value();
            match self.defined_const(&c) {
                defined::Defined::Present => {
                    self.checked.table.defined_consts.insert(NodeId::of(node));
                    Ty::String
                }
                defined::Defined::Absent => Ty::Nil,
                defined::Defined::Unsupported(why) => {
                    let written = front::written_constant(&c).unwrap_or_default();
                    return self.error(node, format!("`defined?({written})`: {why}"));
                }
            }
        } else if node.as_constant_path_node().is_some() {
            let written = front::written_constant(node).unwrap_or_default();
            let msg = match self.env.class_named(&self.full_name(&written)) {
                Some(_) => {
                    format!("`{written}` is a module; only calls on it are supported yet")
                }
                None => format!(
                    "uninitialized constant `{written}`; it must be a class, or a literal \
                     assigned in a class or module body above in this file"
                ),
            };
            return self.error(node, msg);
        } else {
            unreachable!("validated")
        };
        record(&mut self.checked.table.node_types, node, ty.clone());
        // Not after an ivar operator write unless narrowing ivars: the narrow it
        // leaves is of what it stores once the operator has run.
        if self.ivar_narrowed
            && (self.narrows_ivars() || node.as_instance_variable_operator_write_node().is_none())
            && self.may_run_user_code(node)
        {
            self.forget_ivar_narrows();
        }
        let end_read = self.elem_reads.contains(&NodeId::of(node)) && self.is_end_read(node);
        let ty = match end_read {
            true => self.element_as_t(node, || None).unwrap_or(ty),
            false => ty,
        };
        match want {
            Some(w) if w != &ty && self.env.fits(&ty, w) => {
                self.coerce(node, w.clone());
                Some(w.clone())
            }
            Some(w) if w.members().iter().any(|m| matches!(m, Ty::Array(_))) => {
                self.used_as_array(&ty);
                Some(ty)
            }
            _ => Some(ty),
        }
    }

    // Not an error on a second widening: a branch value widened to `want`
    // widens again when its sibling makes the `if` a larger union.
    fn coerce(&mut self, node: &Node<'_>, to: Ty) {
        if let Some(paren) = node.as_parentheses_node() {
            return self.coerce(&front::last(&paren).expect("validated"), to);
        }
        self.widen(NodeId::of(node), to);
    }

    fn global(&mut self, node: &Node<'_>, name: &[u8]) -> Option<(Ty, Ty)> {
        let name = String::from_utf8_lossy(name);
        let Some((declared, held)) = self.env.globals.get(&*name).cloned() else {
            let msg =
                format!("`{name}` is not declared; declare it in RBS, as in `{name}: Integer`");
            return self.error(node, msg);
        };
        Some((declared, held))
    }

    fn widen(&mut self, id: NodeId, to: Ty) {
        self.checked.table.coercions.insert(id, to);
    }

    fn operator_write(
        &mut self,
        node: &Node<'_>,
        name: &[u8],
        op: &[u8],
        value: Node<'_>,
    ) -> Option<Ty> {
        let mut receiver = self.read(node, name);
        let op = String::from_utf8_lossy(op);
        if let Some(r) = receiver
            .as_ref()
            .filter(|r| r.has_nil() && !matches!(r, Ty::Nil))
            && node.as_instance_variable_operator_write_node().is_some()
            && !nil_responds(&op)
        {
            let msg = format!("undefined method '{op}' for nil");
            let nil = (pleon_abi::exc::KIND_NO_METHOD, Cow::Owned(msg));
            let t = without_nil(r);
            record(
                &mut self.checked.table.op_write_nils,
                node,
                (r.clone(), nil),
            );
            receiver = Some(t);
        }
        let result = match receiver {
            Some(r) => self.call(node, &op, Some(r), (false, true, None), &[value]),
            None => None,
        };
        if node.as_instance_variable_operator_write_node().is_some() && self.may_run_user_code(node)
        {
            self.forget_ivar_narrows();
        }
        let index = self.locals.index.get(name).copied();
        let declared = index.and_then(|i| self.locals.types[i].clone());
        let held = match (&declared, &result) {
            (Some(d), Some(r)) if self.env.fits(r, d) => Some(d.clone()),
            _ => result.clone(),
        };
        let held = self.assign(node, name, held)?;
        let result = result?;
        if result != held {
            let i = index.expect("an assigned local is indexed");
            let ivar = self.locals.ivar[i];
            self.checked.ivar_relayout |= ivar && result.value_repr() != held.value_repr();
            self.narrow_written(i, result.clone());
            // Not for MIR without ivar narrowing: no call ends this narrow, so
            // reading by it must not pass validation when the layouts differ.
            if self.narrows_ivars() || self.rechecking() || !ivar {
                record(&mut self.checked.table.widened, node, held);
            }
        }
        Some(result)
    }

    fn each_line(
        &mut self,
        node: &Node<'_>,
        io: Ty,
        args: &[Node<'_>],
        block: &front::BlockPass<'_>,
        used: bool,
    ) -> Option<Ty> {
        if !args.is_empty() {
            return self.error(node, "`each_line` takes no arguments yet");
        }
        let (_, breaks) = self.pass_block(node, "each_line", block, &[Ty::String], false, None)?;
        let ty = self.breaks(node, "each_line", breaks, io.clone(), used)?;
        let resolution = Resolution {
            method: MethodId::IO_EACH_LINE,
            overload: 0,
            sig: self.sigs.get(None, &io),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ty)
    }

    fn file_call(
        &mut self,
        node: &Node<'_>,
        name: &str,
        args: &[Node<'_>],
        block: Option<&front::BlockPass<'_>>,
        used: bool,
    ) -> Option<Ty> {
        self.positional_only(node, "File", name, args)?;
        let arg_tys = self.arg_types(args);
        let file = self
            .env
            .class_named("File")
            .expect("the core library declares it");
        let file_ty = Ty::Instance(file, Box::new([]));
        let (method, params, ret) = match (name, block) {
            ("delete", None) => (MethodId::FILE_DELETE, vec![Ty::String], Ty::Int),
            ("binread", None) => (MethodId::FILE_BINREAD, vec![Ty::String], Ty::String),
            ("binwrite", None) => (
                MethodId::FILE_BINWRITE,
                vec![Ty::String, Ty::String],
                Ty::Int,
            ),
            ("readable?", None) => (MethodId::FILE_READABLE, vec![Ty::String], Ty::Bool),
            ("basename", None) => (MethodId::FILE_BASENAME, vec![Ty::String], Ty::String),
            ("expand_path", None) if (1..=2).contains(&args.len()) => (
                MethodId::FILE_EXPAND_PATH,
                vec![Ty::String; args.len()],
                Ty::String,
            ),
            ("expand_path", None) => {
                let msg = format!(
                    "wrong number of arguments to `File.expand_path` (given {}, expected 1..2)",
                    args.len()
                );
                return self.error(node, msg);
            }
            ("open" | "new", _) if !(1..=2).contains(&args.len()) => {
                let msg = format!(
                    "wrong number of arguments to `File.{name}` (given {}, expected 1..2)",
                    args.len()
                );
                return self.error(node, msg);
            }
            ("open" | "new", None) => (MethodId::FILE_OPEN, vec![Ty::String; args.len()], file_ty),
            ("open", Some(_)) => (
                MethodId::FILE_OPEN_BLOCK,
                vec![Ty::String; args.len()],
                Ty::Nil,
            ),
            (_, Some(_)) => {
                return self.error(node, format!("`File.{name}` does not take a block yet"));
            }
            _ => unreachable!("front::file_call names only these"),
        };
        if !self.args(node, name, args, arg_tys, &params) {
            return None;
        }
        let (ret, ty) = match block {
            Some(block) => {
                let file_ty = Ty::Instance(file, Box::new([]));
                let (value, breaks) = self.pass_block(node, name, block, &[file_ty], used, None)?;
                let value = value.unwrap_or(Ty::Nil);
                let ty = self.breaks(node, name, breaks, value.clone(), used)?;
                (value, ty)
            }
            None => (ret.clone(), ret),
        };
        let sig = self.sigs.get_all(&params, &ret);
        let resolution = Resolution {
            method,
            overload: self.env.class(file).runtime_id,
            sig,
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ty)
    }

    // Not a Y per fiber: `Fiber.yield` cannot tell which fiber it runs in,
    // so every fiber in the program yields the one type it checks against.
    fn fiber_call(
        &mut self,
        node: &Node<'_>,
        name: &str,
        call: &ruby_prism::CallNode<'_>,
        args: &[Node<'_>],
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let env = self.env;
        let mut yields = self
            .env_fibers
            .get_or_init(|| {
                let mut v = Vec::new();
                env.each_ty(|t| collect_fibers(t, &mut v));
                v
            })
            .clone();
        let wanted = want.and_then(|w| {
            (w.members().iter()).find_map(|m| match m {
                Ty::Fiber(y) => Some((**y).clone()),
                _ => None,
            })
        });
        // `want` is the context's guess, not a declaration: a `Fiber.yield`
        // that took its type from it could disagree with the fiber's own.
        if let Some(w) = wanted
            .as_ref()
            .filter(|w| name == "new" && !yields.contains(w))
        {
            yields.push(w.clone());
        }
        if let [a, b, ..] = &yields[..] {
            let msg = format!(
                "fibers yield both {} and {}, but `Fiber.yield` needs one type for all of them",
                self.env.ruby_name(a),
                self.env.ruby_name(b)
            );
            return self.error(node, msg);
        }
        match name {
            "new" => {
                if !args.is_empty() {
                    return self.error(node, "`Fiber.new` takes no arguments yet");
                }
                let Some(b) = call.block().and_then(|b| b.as_block_node()) else {
                    return self.error(node, "`Fiber.new` needs a block");
                };
                let Some(y) = wanted else {
                    let msg = "cannot infer what this fiber yields; declare it, as in `@fiber: Fiber[Integer?]`";
                    return self.error(node, msg);
                };
                let params = front::block_params(&b);
                if !params.is_empty() {
                    return self.error(
                        &b.as_node(),
                        "the block of `Fiber.new` takes no parameters yet",
                    );
                }
                let sig = Ty::Proc(Arc::new(FnSig {
                    params: Vec::new(),
                    ret: y.clone(),
                }));
                let at = b.as_node();
                self.closure_literal(&at, &params, b.body(), b.locals(), Some(&sig), true)?;
                let fiber = Ty::Fiber(Box::new(y));
                let resolution = Resolution {
                    method: MethodId::FIBER_NEW,
                    overload: 0,
                    sig: self.sigs.get_all(&[], &fiber),
                    arms: None,
                };
                self.resolve(node, resolution);
                Some(fiber)
            }
            _ => {
                if call.block().is_some() {
                    return self.error(node, "`Fiber.yield` does not take a block");
                }
                let Some(y) = yields.pop() else {
                    let msg = "`Fiber.yield` needs the type fibers yield; declare one, as in `@fiber: Fiber[Integer?]`";
                    return self.error(node, msg);
                };
                if args.len() > 1 {
                    return self.error(node, "`Fiber.yield` takes at most one value yet");
                }
                let arg_tys = self.arg_types(args);
                if args.is_empty() && !self.env.fits(&Ty::Nil, &y) {
                    let msg = format!(
                        "`Fiber.yield` without a value yields nil, but fibers yield {}",
                        self.env.ruby_name(&y)
                    );
                    return self.error(node, msg);
                }
                let params = if args.is_empty() { vec![] } else { vec![y] };
                if !self.args(node, "Fiber.yield", args, arg_tys, &params) {
                    return None;
                }
                let resolution = Resolution {
                    method: MethodId::FIBER_YIELD,
                    overload: 0,
                    sig: self.sigs.get_all(&params, &Ty::Nil),
                    arms: None,
                };
                self.resolve(node, resolution);
                Some(Ty::Nil)
            }
        }
    }

    fn class_builtin(
        &mut self,
        node: &Node<'_>,
        (class, name): (&str, &str),
        args: &[Node<'_>],
        block: Option<&front::BlockPass<'_>>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        match (class, name) {
            ("Array", "new") => {
                self.positional_only(node, class, name, args)?;
                self.array_new(node, args, block, used, want)
            }
            _ => self.error(node, format!("undefined method `{name}` for {class}")),
        }
    }

    fn positional_only(
        &mut self,
        node: &Node<'_>,
        class: &str,
        name: &str,
        args: &[Node<'_>],
    ) -> Option<()> {
        if args
            .iter()
            .any(|a| a.as_keyword_hash_node().is_some() || a.as_splat_node().is_some())
        {
            let msg = format!("`{class}.{name}` takes positional arguments only");
            return self.error(node, msg);
        }
        Some(())
    }

    // Not `Array.new(n)` alone: it fills with nil, which few element types hold.
    fn array_new(
        &mut self,
        node: &Node<'_>,
        args: &[Node<'_>],
        block: Option<&front::BlockPass<'_>>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let elem_want = match want {
            Some(Ty::Array(e)) => Some(&**e),
            _ => None,
        };
        let (overload, elem, breaks) = match (args, block) {
            ([], None) => match elem_want {
                Some(e) => (0, e.clone(), Vec::new()),
                None => {
                    let msg = "cannot infer the element type of `Array.new`; annotate it, as in `a = Array.new #: Array[Integer]`";
                    return self.error(node, msg);
                }
            },
            ([n, v], None) => {
                let n_ty = self.expr_want(n, &Ty::Int)?;
                if n_ty != Ty::Int {
                    let msg = format!(
                        "`Array.new` takes an Integer size, got {}",
                        self.env.ruby_name(&n_ty)
                    );
                    return self.error(n, msg);
                }
                let v_ty = match elem_want {
                    Some(e) => self.expr_want(v, e)?,
                    None => self.expr(v, true)?,
                };
                (1, v_ty, Vec::new())
            }
            ([n], Some(block)) => {
                let n_ty = self.expr_want(n, &Ty::Int)?;
                if n_ty != Ty::Int {
                    let msg = format!(
                        "`Array.new` takes an Integer size, got {}",
                        self.env.ruby_name(&n_ty)
                    );
                    return self.error(n, msg);
                }
                let (value, breaks) =
                    self.pass_block(node, "new", block, &[Ty::Int], true, elem_want)?;
                let Some(value) = value else {
                    return self.error(node, "the block of `Array.new` never gives a value");
                };
                (2, value, breaks)
            }
            ([_], None) => {
                let msg = "`Array.new(n)` fills the array with nil; pass a value or a block, as in `Array.new(n, 0)`";
                return self.error(node, msg);
            }
            _ => {
                let msg = "`Array.new` takes a size and a value, or a size and a block";
                return self.error(node, msg);
            }
        };
        let ty = Ty::Array(Box::new(elem));
        if ty_elem_unsupported(&ty) {
            let msg = format!(
                "`Array.new` would build {}, which is not supported",
                self.env.ruby_name(&ty)
            );
            return self.error(node, msg);
        }
        let sig = self.sigs.get(None, &ty);
        let resolution = Resolution {
            method: MethodId::ARRAY_NEW,
            overload,
            sig,
            arms: None,
        };
        self.resolve(node, resolution);
        self.breaks(node, "new", breaks, ty, used)
    }

    // Not `a[i] = a[i] + x` on `T?`: a missing element raises instead of
    // giving nil, so the operator runs on the element type itself.
    fn index_operator_write(
        &mut self,
        node: &Node<'_>,
        w: &ruby_prism::IndexOperatorWriteNode<'_>,
    ) -> Option<Ty> {
        let recv = w.receiver().expect("validated receiver");
        let index = (w.arguments().and_then(|a| a.arguments().first())).expect("validated index");
        self.fetch_read = Some(NodeId::of(&recv));
        let recv_ty = self.expr(&recv, true);
        self.fetch_read = None;
        let recv_ty = recv_ty?;
        let (index_ty, elem) = match &recv_ty {
            Ty::Array(e) => (Ty::Int, (**e).clone()),
            Ty::Hash(kv) => (kv.0.clone(), kv.1.clone()),
            t => {
                let msg = format!(
                    "`[]` with an operator is not supported on {}",
                    self.env.ruby_name(t)
                );
                return self.error(node, msg);
            }
        };
        let mut got = self.expr_want(&index, &index_ty)?;
        if self.nil_narrows_to(&got, &index_ty) {
            let nil = self.nil_operand_error(Some(&recv_ty), 0, "[]", &index_ty);
            got = self.nil_check(&index, &got, nil);
        }
        if got != index_ty {
            let msg = format!(
                "the index must be {}, got {}",
                self.env.ruby_name(&index_ty),
                self.env.ruby_name(&got)
            );
            return self.error(&index, msg);
        }
        if elem.has_nil() {
            let msg = format!(
                "`[]` with an operator needs elements that cannot be nil, got {}",
                self.env.ruby_name(&elem)
            );
            return self.error(node, msg);
        }
        let op = String::from_utf8_lossy(w.binary_operator().as_slice());
        let result = self.call(
            node,
            &op,
            Some(elem.clone()),
            (false, true, None),
            &[w.value()],
        )?;
        if result != elem {
            let msg = format!(
                "`{op}` gives {}, which the elements of {} cannot hold",
                self.env.ruby_name(&result),
                self.env.ruby_name(&recv_ty)
            );
            return self.error(node, msg);
        }
        Some(result)
    }

    // Not `x || (x = v)` typed as written: the store must hold `slot`
    // whatever `x` was narrowed to, and the value is the truthy read or `v`.
    fn or_write(&mut self, node: &Node<'_>, read: &Ty, slot: &Ty, value: &Node<'_>) -> Option<Ty> {
        let falsy = read.has_nil() || read.members().contains(&Ty::Bool);
        if !falsy {
            let msg = format!(
                "`||=` needs a target that can be nil or false, got {}",
                self.env.ruby_name(read)
            );
            return self.error(node, msg);
        }
        let truthy = without_nil(read);
        // Not `value`'s effects alone: it runs only when the target is falsy.
        let (skipped, narrow) = (self.snapshot(), self.locals.narrow.clone());
        let literal = value.as_array_node().is_some() || value.as_hash_node().is_some();
        let vt = match needs_want(value) || literal {
            true => self.expr_want(value, &without_nil(slot)),
            false => self.expr(value, true),
        };
        self.join_skipped(&narrow);
        self.restore(skipped);
        let vt = vt?;
        if !self.env.fits(&vt, slot) {
            let msg = format!(
                "`||=` stores {} where {} is held",
                self.env.ruby_name(&vt),
                self.env.ruby_name(slot)
            );
            return self.error(value, msg);
        }
        let ty = self.env.union([truthy, vt]);
        if ty.untaggable() {
            let msg = format!(
                "`||=` would give {}, which is not supported",
                self.env.ruby_name(&ty)
            );
            return self.error(node, msg);
        }
        record(
            &mut self.checked.table.or_writes,
            node,
            OrWriteTys {
                read: read.clone(),
                slot: slot.clone(),
            },
        );
        Some(ty)
    }

    fn index_or_write(
        &mut self,
        node: &Node<'_>,
        w: &ruby_prism::IndexOrWriteNode<'_>,
    ) -> Option<Ty> {
        let recv = w.receiver().expect("validated receiver");
        let index = (w.arguments().and_then(|a| a.arguments().first())).expect("validated index");
        let recv_ty = self.expr(&recv, true)?;
        if let Ty::Tuple(ts) = &recv_ty {
            return self.tuple_or_write(node, &recv_ty, ts, &index, &w.value());
        }
        if let Ty::Hash(kv) = &recv_ty
            && **kv == (Ty::Nil, Ty::Nil)
            && let Some(key) = local_name(&recv).and_then(|n| self.pending_key(n))
            && self.pending_hashes.contains(&key)
        {
            return self.or_write_hint(key, &index, &w.value());
        }
        let (index_ty, slot) = match &recv_ty {
            Ty::Array(e) if e.has_nil() => (Ty::Int, (**e).clone()),
            Ty::Hash(kv) if kv.1 != Ty::Float => (kv.0.clone(), kv.1.clone()),
            t => {
                let msg = format!(
                    "`[]` with `||=` needs an Array with nilable elements or a Hash, got {}",
                    self.env.ruby_name(t)
                );
                return self.error(node, msg);
            }
        };
        let mut got = self.expr_want(&index, &index_ty)?;
        if self.nil_narrows_to(&got, &index_ty) {
            let nil = self.nil_operand_error(Some(&recv_ty), 0, "[]", &index_ty);
            got = self.nil_check(&index, &got, nil);
        }
        if got != index_ty {
            let msg = format!(
                "the index must be {}, got {}",
                self.env.ruby_name(&index_ty),
                self.env.ruby_name(&got)
            );
            return self.error(&index, msg);
        }
        let read = self.env.union([slot.clone(), Ty::Nil]);
        self.or_write(node, &read, &slot, &w.value())
    }

    // Not checked as a store yet: `h[k] ||= v` on a `{}` gives its key and
    // value types, and the unit is checked again with them.
    fn or_write_hint(
        &mut self,
        key: (NodeId, Rc<[u8]>),
        index: &Node<'_>,
        value: &Node<'_>,
    ) -> Option<Ty> {
        let k = self.expr(index, true)?;
        let mut v = self.expr(value, true)?;
        // Not `T?` for an element read in a literal: checked again with
        // the slot's `T` wanted, the read raises IndexError as `fetch` does.
        if let (Ty::Tuple(ts), Some(a)) = (&v, value.as_array_node()) {
            let slots: Vec<Ty> = (ts.iter().zip(a.elements().iter()))
                .map(|(t, e)| match t.has_nil() {
                    true => self.element_as_t(&e, || None).unwrap_or_else(|| t.clone()),
                    false => t.clone(),
                })
                .collect();
            v = Ty::Tuple(slots.into());
        }
        self.give_hash_part(key.clone(), false, k);
        // Not a placeholder or nil value: `Array[nil]` would pin the Hash to
        // an element type nothing fits, and nil has no value layout.
        if !is_unfilled(&v) && v != Ty::Nil {
            self.give_hash_part(key, true, v.clone());
        }
        Some(v)
    }

    // Not a `T?` key: no nil key has a hash layout, and the annotated
    // `Hash[T, V]` already takes a `T?` argument the same way. A part
    // already given, or one that fills nothing new, does not widen again.
    fn give_hash_part(&mut self, key: (NodeId, Rc<[u8]>), value: bool, mut got: Ty) {
        if !value && got.has_nil() {
            let bare = without_nil(&got);
            if bare.hashable() {
                got = bare;
            }
        }
        let parts = self.hash_hints.entry(key).or_default();
        let part = if value { &mut parts.1 } else { &mut parts.0 };
        if part.is_none() {
            *part = Some(got);
            self.hinted = true;
            self.widenings += 1;
        }
    }

    // Not a copy: the tuple is boxed, so the write shows wherever it is held.
    fn tuple_or_write(
        &mut self,
        node: &Node<'_>,
        tuple: &Ty,
        ts: &[Ty],
        index: &Node<'_>,
        value: &Node<'_>,
    ) -> Option<Ty> {
        let n = ts.len() as i64;
        let Some(i) = index
            .as_integer_node()
            .and_then(|i| front::integer_value(&i))
        else {
            return self.error(index, "a tuple index must be an Integer literal");
        };
        self.expr(index, true)?;
        let at = if i < 0 { i + n } else { i };
        if !(0..n).contains(&at) {
            let msg = format!(
                "index {i} is out of range for {}",
                self.env.ruby_name(tuple)
            );
            return self.error(index, msg);
        }
        let slot = ts[at as usize].clone();
        let ty = self.or_write(node, &slot, &slot, value)?;
        self.checked
            .table
            .tuple_slots
            .insert(NodeId::of(node), at as u32);
        self.checked.shared.boxed_tuples.insert(tuple.clone());
        Some(ty)
    }

    // Not three method calls for an `attr_accessor` no other class redefines:
    // the read and the store are the ivar's own.
    fn attr_operator_write(
        &mut self,
        node: &Node<'_>,
        w: &ruby_prism::CallOperatorWriteNode<'_>,
    ) -> Option<Ty> {
        let recv = w.receiver().expect("validated receiver");
        let reader = String::from_utf8_lossy(w.read_name().as_slice()).into_owned();
        let op = String::from_utf8_lossy(w.binary_operator().as_slice());
        let recv_ty = self.expr(&recv, true)?;
        let recv_ty = self.element_receiver(&recv, recv_ty, &reader);
        let Ty::Instance(c, _) = &recv_ty else {
            let msg = format!(
                "`.{reader} op=` needs an `attr_accessor` of a class, got {}",
                self.env.ruby_name(&recv_ty)
            );
            return self.error(node, msg);
        };
        let explicit_self = recv.as_self_node().is_some();
        let found = match self.accessor(*c, &reader, explicit_self) {
            Ok(found) => found,
            Err(msg) => return self.error(node, msg),
        };
        let Some((offset, ty)) = self.attr_slot(*c, &reader, &found) else {
            return self.method_op_write(node, w, (*c, &reader, &op), found);
        };
        let result = self.call(
            node,
            &op,
            Some(ty.clone()),
            (false, true, None),
            &[w.value()],
        )?;
        self.op_lowers(node, &reader, &op)?;
        if result != ty {
            let msg = format!(
                "`{op}` gives {}, which `{reader}` cannot hold",
                self.env.ruby_name(&result)
            );
            return self.error(node, msg);
        }
        record(&mut self.checked.table.attr_op_writes, node, (offset, ty));
        Some(result)
    }

    // Not every operator: `Array#<<` and `String#%` read their receiver from
    // a call node, which `recv.x op= v` is not.
    fn op_lowers(&mut self, node: &Node<'_>, reader: &str, op: &str) -> Option<()> {
        let resolved = &self.checked.table.calls[&NodeId::of(node)];
        if matches!(
            resolved.method,
            MethodId::ARRAY_PUSH | MethodId::STRING_FORMAT
        ) {
            let msg = format!("`.{reader} {op}= v` is not supported yet");
            return self.error(node, msg);
        }
        Some(())
    }

    // Not a vtable call for an `attr_accessor` of one class: its reader and
    // writer are the same ivar, with nothing redefining them.
    fn attr_slot(
        &self,
        c: ClassId,
        name: &str,
        [(ro, _), (wo, _)]: &[(ClassId, &MethodDecl); 2],
    ) -> Option<(u32, Ty)> {
        let writer = format!("{name}=");
        let kind = |n: &str, owner: ClassId| {
            let entries = self.defs.get(n)?;
            let e = entries.iter().find(|e| e.0 == Some(owner))?;
            Some(self.checked.shared.defs[e.1].kind)
        };
        let (DefKind::Reader(Some(offset)), DefKind::Writer(Some(w))) =
            (kind(name, *ro)?, kind(&writer, *wo)?)
        else {
            return None;
        };
        if ro != wo || w != offset {
            return None;
        }
        if self.env.dispatch(c, name).is_some() || self.env.dispatch(c, &writer).is_some() {
            return None;
        }
        let ivar = (self.env.class(*ro).ivars.iter()).find(|i| i.offset == Some(offset))?;
        Some((offset, ivar.ty.clone()))
    }

    // Not a `.name op=` of any pair: the reader takes nothing, the writer one
    // value, and no block, since the expansion passes none.
    fn accessor(
        &self,
        c: ClassId,
        name: &str,
        explicit_self: bool,
    ) -> Result<[(ClassId, &'a MethodDecl); 2], String> {
        let env: &'a Env = self.env;
        let class = &env.class(c).name;
        let find = |n: &str| {
            env.lookup(c, n).ok_or_else(|| {
                (env.unbound(c, n)).unwrap_or_else(|| format!("undefined method `{n}` for {class}"))
            })
        };
        let writer = format!("{name}=");
        let (read, write) = (find(name)?, find(&writer)?);
        if (read.1.private || write.1.private) && !explicit_self {
            return Err(format!("private accessor `{name}` called for {class}"));
        }
        for ((_, d), n, takes) in [
            (read, name, "no arguments"),
            (write, writer.as_str(), "exactly one argument"),
        ] {
            let count = usize::from(takes != "no arguments");
            if d.block.is_some() {
                return Err(format!("`{n}` needs a block"));
            }
            if !d.type_params.is_empty() {
                return Err(format!("`{n}` is generic, which `.{name} op=` cannot call"));
            }
            if !d.params.is_positional() || d.params.required != count {
                return Err(format!("`{n}` must take {takes} for `.{name} op=`"));
            }
        }
        Ok([read, write])
    }

    // Not `recv.name = recv.name op v` evaluated twice: Ruby reads the
    // receiver once and passes it to both calls.
    fn method_op_write(
        &mut self,
        node: &Node<'_>,
        w: &ruby_prism::CallOperatorWriteNode<'_>,
        (c, reader, op): (ClassId, &str, &str),
        [(ro, rd), (wo, wd)]: [(ClassId, &'a MethodDecl); 2],
    ) -> Option<Ty> {
        let writer = format!("{reader}=");
        let get = self.user_method(node, Some(ro), reader, rd, true)?;
        let get_slot = self.virtual_slot(node, c, reader)?;
        let ty = rd.sig.ret.clone();
        let result = self.call(node, op, Some(ty), (false, true, None), &[w.value()])?;
        self.op_lowers(node, reader, op)?;
        let param = &wd.sig.params[0];
        if !self.env.fits(&result, param) {
            let msg = format!(
                "`{op}` gives {}, which `{writer}` does not take",
                self.env.ruby_name(&result)
            );
            return self.error(node, msg);
        }
        let set = self.user_method(node, Some(wo), &writer, wd, false)?;
        let set_slot = self.virtual_slot(node, c, &writer)?;
        let op_write = MethodOpWrite {
            methods: [get, set],
            slots: [get_slot, set_slot],
            stored: (&result != param).then(|| param.clone()),
        };
        record(&mut self.checked.table.method_op_writes, node, op_write);
        Some(result)
    }

    fn new_(&mut self, node: &Node<'_>, class: &[u8], args: &[Node<'_>]) -> Option<Ty> {
        let arg_tys = self.arg_types(args);
        self.new_typed(node, class, args, arg_tys)
    }

    fn new_typed(
        &mut self,
        node: &Node<'_>,
        class: &[u8],
        args: &[Node<'_>],
        arg_tys: SmallVec<[Option<Ty>; 1]>,
    ) -> Option<Ty> {
        let name = self.full_name(&String::from_utf8_lossy(class));
        let Some(c) = self.env.class_named(&name) else {
            let msg =
                format!("`{name}` has no RBS declaration; declare `class {name}` in an RBS file");
            return self.error(node, msg);
        };
        let env = self.env;
        let decl = env.class(c);
        if decl.module {
            return self.error(node, format!("undefined method `new` for module `{name}`"));
        }
        if self.in_body && env.lookup(c, "initialize").is_some() {
            self.initialized(node, Use::Call("initialize"))?;
        }
        match self.classes.get(&c) {
            Some(&(item, _)) => {
                self.ordered(node, item)?;
                let k = item - self.checked.shared.defs.len();
                self.refs.push((self.current, Ref::Class(k)));
            }
            None => {
                let key = Key::Class(Rc::clone(&decl.name));
                if !self.defined(&key) {
                    let msg = format!("`{name}` is declared at {} but not defined", decl.site);
                    return self.error(node, msg);
                }
                self.import(node, key, &decl.site);
            }
        }
        if let (_, Some(kw)) = front::split_args(args) {
            if decl.record.is_some() {
                let msg = format!(
                    "`{name}.new` takes its fields positionally; keyword arguments are not supported yet"
                );
                return self.error(&kw.as_node(), msg);
            }
        }
        let core_init = env
            .lookup(c, "initialize")
            .and_then(|(owner, m)| self.core_init(owner, m));
        let init = match env.lookup(c, "initialize") {
            Some((owner, m)) => {
                let init = match self.def_entry(Some(owner), "initialize") {
                    Some((i, _)) => MethodId::def(i),
                    None => self.extern_method(node, Some(owner), "initialize", m)?,
                };
                self.not_generic(node, "initialize", m)?;
                if !self.user_args(node, "new", args, arg_tys, m) {
                    return None;
                }
                Some(init)
            }
            None => {
                if !self.args(node, "new", args, arg_tys, &[]) {
                    return None;
                }
                None
            }
        };
        let holes = (decl.ivars.iter())
            .filter(|i| !i.ty.has_nil())
            .filter_map(|i| {
                let word = match i.ty {
                    Ty::Bool => 2,
                    Ty::Float => pleon_abi::HOLE_FLOAT as i64,
                    _ => return None,
                };
                Some((i.offset?, word))
            })
            .collect();
        let info = NewInfo {
            class_id: decl.runtime_id,
            size: decl.size,
            pointers: decl.pointers.clone(),
            holes,
            class: c,
            init,
            core_init,
        };
        record(&mut self.checked.table.news, node, info);
        Some(Ty::Instance(c, Box::new([])))
    }

    fn printf(&mut self, node: &Node<'_>, args: &[Node<'_>]) -> Option<Ty> {
        let Some(format) = args.first().and_then(|a| a.as_string_node()) else {
            return self.error(node, "`printf` takes a String literal format yet");
        };
        let pieces = match front::printf_pieces(format.unescaped()) {
            Ok(p) => p,
            Err(msg) => return self.error(node, msg),
        };
        let wanted = || {
            pieces
                .iter()
                .filter(|p| !matches!(p, front::Piece::Text(_)))
        };
        if wanted().count() != args.len() - 1 {
            let msg = format!(
                "`printf` format takes {} arguments, got {}",
                wanted().count(),
                args.len() - 1
            );
            return self.error(node, msg);
        }
        let mut params = vec![Ty::String];
        for (piece, arg) in wanted().zip(&args[1..]) {
            let ty = self.expr(arg, true)?;
            let ok = match piece {
                front::Piece::Int => ty == Ty::Int,
                _ => matches!(ty, Ty::Int | Ty::Float | Ty::String),
            };
            if !ok {
                let msg = format!(
                    "`printf` cannot format {} here yet",
                    self.env.ruby_name(&ty)
                );
                return self.error(arg, msg);
            }
            params.push(ty);
        }
        self.expr(&args[0], true)?;
        let resolution = Resolution {
            method: MethodId::KERNEL_PRINTF,
            overload: 0,
            sig: self.sigs.get_all(&params, &Ty::Nil),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(Ty::Nil)
    }

    // Not any `IO`: `$stdout` and `$stderr` take a String, the rest of IO waits for its design.
    fn stream_write(
        &mut self,
        node: &Node<'_>,
        fd: i64,
        line: bool,
        args: &[Node<'_>],
    ) -> Option<Ty> {
        let name = if line { "puts" } else { "print" };
        let [arg] = args else {
            return self.error(node, format!("`{name}` on a stream takes one String yet"));
        };
        let ty = self.expr(arg, true)?;
        if ty != Ty::String {
            let msg = format!(
                "`{name}` on a stream takes a String yet, got {}",
                self.env.ruby_name(&ty)
            );
            return self.error(arg, msg);
        }
        let resolution = Resolution {
            method: MethodId::STREAM_WRITE,
            overload: (fd as u32) << 1 | u32::from(line),
            sig: self.sigs.get(Some(&Ty::String), &Ty::Nil),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(Ty::Nil)
    }

    fn clock_gettime(&mut self, node: &Node<'_>, args: &[Node<'_>]) -> Option<Ty> {
        let (arg, unit) = match args {
            [arg] => (arg, None),
            [arg, unit] => (arg, Some(unit)),
            _ => return self.error(node, "`Process.clock_gettime` takes a clock ID and a unit"),
        };
        // Not every unit: the Float ones other than seconds round differently.
        let sym = unit.map(|u| u.as_symbol_node());
        let unit_index = match sym.as_ref().map(|s| s.as_ref().map(|s| s.unescaped())) {
            None => None,
            Some(Some(b"float_second")) => None,
            Some(Some(b"nanosecond")) => Some(0),
            Some(Some(b"microsecond")) => Some(1),
            Some(Some(b"millisecond")) => Some(2),
            Some(Some(b"second")) => Some(3),
            Some(_) => {
                let msg = "`Process.clock_gettime` takes a unit of :float_second, :second, \
                           :millisecond, :microsecond or :nanosecond yet";
                return self.error(unit.expect("matched"), msg);
            }
        };
        if let Some(unit) = unit {
            self.expr(unit, true)?;
        }
        let ty = self.expr(arg, true)?;
        if ty != Ty::Int {
            let msg = format!(
                "`Process.clock_gettime` expects Integer, got {}",
                self.env.ruby_name(&ty)
            );
            return self.error(arg, msg);
        }
        let (method, overload, ret) = match unit_index {
            None => (MethodId::PROCESS_CLOCK_GETTIME, 0, Ty::Float),
            Some(i) => (MethodId::PROCESS_CLOCK_GETTIME_UNIT, i, Ty::Int),
        };
        let resolution = Resolution {
            method,
            overload,
            sig: self.sigs.get(Some(&Ty::Int), &ret),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    fn math(&mut self, node: &Node<'_>, f: usize, args: &[Node<'_>]) -> Option<Ty> {
        let name = front::MATH_FNS[f];
        if let (_, Some(kw)) = front::split_args(args) {
            let msg = format!("`Math.{name}` does not take keyword arguments");
            return self.error(&kw.as_node(), msg);
        }
        let arity = if f < front::MATH_UNARY { 1 } else { 2 };
        if args.len() != arity {
            let msg = format!(
                "`Math.{name}` takes {arity} argument{}",
                if arity == 1 { "" } else { "s" }
            );
            return self.error(node, msg);
        }
        let mut overload = (f as u32) << 2;
        for (i, arg) in args.iter().enumerate() {
            match self.expr(arg, true)? {
                Ty::Float => {}
                Ty::Int => overload |= 1 << i,
                t => {
                    let msg = format!(
                        "`Math.{name}` expects Float or Integer, got {}",
                        self.env.ruby_name(&t)
                    );
                    return self.error(arg, msg);
                }
            }
        }
        let sig = self.sigs.get(Some(&Ty::Float), &Ty::Float);
        let resolution = Resolution {
            method: MethodId::MATH,
            overload,
            sig,
            arms: None,
        };
        self.resolve(node, resolution);
        Some(Ty::Float)
    }

    // Not only the callee itself: Ruby raises when any method it reaches is
    // still undefined at the call.
    fn ordered(&mut self, node: &Node<'_>, item: usize) -> Option<()> {
        if self.method.is_some() && !self.in_top_lambda {
            return Some(());
        }
        let late = self.latest[item];
        let defs = self.checked.shared.defs.len();
        if self.item_start(late) <= NodeId::of(node).start {
            return Some(());
        }
        let msg = if late == item {
            let what = if item >= defs { "used" } else { "called" };
            format!(
                "`{}` is {what} before its definition",
                self.item_label(item)
            )
        } else {
            let verb = if item >= defs { "needs" } else { "calls" };
            format!(
                "`{}` {verb} `{}` before its definition",
                self.item_label(item),
                self.item_label(late)
            )
        };
        self.error(node, msg)
    }

    // Not where a prelude item is written: it is defined before the program runs.
    fn item_start(&self, item: usize) -> u32 {
        let start = match self.checked.shared.defs.get(item) {
            Some(d) => d.node.start,
            None => self.class_items[item - self.checked.shared.defs.len()].1,
        };
        if start >= self.unit.prelude { 0 } else { start }
    }

    fn item_label(&self, item: usize) -> String {
        match self.checked.shared.defs.get(item) {
            Some(DefInfo {
                name,
                class: Some((_, c)),
                ..
            }) => format!("{c}#{name}"),
            Some(d) => d.name.clone(),
            None => {
                let (c, _) = self.class_items[item - self.checked.shared.defs.len()];
                self.env.class(c).name.to_string()
            }
        }
    }

    fn user_method(
        &mut self,
        node: &Node<'_>,
        class: Option<ClassId>,
        name: &str,
        decl: &MethodDecl,
        used: bool,
    ) -> Option<MethodId> {
        if (self.live.as_ref()).is_some_and(|l| !l.contains(name.as_bytes())) {
            self.missed.push(name.into());
        }
        if decl.void && used {
            return self.error(
                node,
                format!("`{name}` returns void; its value cannot be used"),
            );
        }
        // Not before the body assigns every ivar of the class: a method it
        // reaches could read one.
        if self.in_body {
            self.initialized(node, Use::Call(name))?;
        }
        let Some((index, _)) = self.def_entry(class, name) else {
            return self.extern_method(node, class, name, decl);
        };
        self.ordered(node, index)?;
        self.refs.push((self.current, Ref::Def(index)));
        Some(MethodId::def(index))
    }

    // Not an index that is not a literal: a tuple has a fixed shape, so its
    // slots are known statically.
    fn tuple_call(
        &mut self,
        node: &Node<'_>,
        ts: &[Ty],
        name: &str,
        args: &[Node<'_>],
        arg_tys: &[Option<Ty>],
    ) -> Option<Ty> {
        let n = ts.len() as i64;
        let tuple = Ty::Tuple(ts.into());
        let (method, overload, ret) = match (name, args) {
            ("[]", [index]) => {
                let Some(i) = index
                    .as_integer_node()
                    .and_then(|i| front::integer_value(&i))
                else {
                    self.used_as_array(&tuple);
                    return self.error(index, "a tuple index must be an Integer literal");
                };
                let at = if i < 0 { i + n } else { i };
                if !(0..n).contains(&at) {
                    self.used_as_array(&tuple);
                    let msg = format!(
                        "index {i} is out of range for {}",
                        self.env.ruby_name(&tuple)
                    );
                    return self.error(index, msg);
                }
                self.checked
                    .table
                    .tuple_slots
                    .insert(NodeId::of(node), at as u32);
                (MethodId::TUPLE_AT, 0, ts[at as usize].clone())
            }
            ("[]=", [index, value]) => {
                let Some(i) = index
                    .as_integer_node()
                    .and_then(|i| front::integer_value(&i))
                else {
                    self.used_as_array(&tuple);
                    return self.error(index, "a tuple index must be an Integer literal");
                };
                let at = if i < 0 { i + n } else { i };
                if !(0..n).contains(&at) {
                    self.used_as_array(&tuple);
                    let msg = format!(
                        "index {i} is out of range for {}",
                        self.env.ruby_name(&tuple)
                    );
                    return self.error(index, msg);
                }
                let slot = ts[at as usize].clone();
                let got = match arg_tys.get(1).cloned().flatten() {
                    Some(got) => self.refit(value, got, &slot)?,
                    None => self.expr_want(value, &slot)?,
                };
                let got = self.nil_value(value, got, &slot, &None);
                if !self.env.fits(&got, &slot) {
                    let msg = format!(
                        "type mismatch: element {at} of {} holds {}, got {}",
                        self.env.ruby_name(&tuple),
                        self.env.ruby_name(&slot),
                        self.env.ruby_name(&got)
                    );
                    self.used_as_array(&tuple);
                    return self.error(value, msg);
                }
                if got != slot {
                    self.coerce(value, slot.clone());
                }
                self.checked
                    .table
                    .tuple_slots
                    .insert(NodeId::of(node), at as u32);
                self.checked.shared.boxed_tuples.insert(tuple.clone());
                (MethodId::TUPLE_SET, 0, slot)
            }
            ("first" | "last", []) => {
                let at = if name == "first" { 0 } else { n - 1 };
                self.checked
                    .table
                    .tuple_slots
                    .insert(NodeId::of(node), at as u32);
                (MethodId::TUPLE_AT, 0, ts[at as usize].clone())
            }
            ("size" | "length", []) => (MethodId::TUPLE_SIZE, 0, Ty::Int),
            ("==" | "!=", [arg]) => {
                let mut other = arg_tys[0].clone();
                self.own_type(arg, &mut other);
                let other = &self.refit(arg, other?, &tuple)?;
                if other != &tuple {
                    let msg = format!(
                        "`{name}` compares {} only with the same shape, got {}",
                        self.env.ruby_name(&tuple),
                        self.env.ruby_name(other)
                    );
                    return self.error(node, msg);
                }
                if !comparable(&tuple) {
                    let msg = format!(
                        "`{name}` on {} is not supported yet",
                        self.env.ruby_name(&tuple)
                    );
                    return self.error(node, msg);
                }
                (MethodId::TUPLE_EQ, u32::from(name == "!="), Ty::Bool)
            }
            ("to_a", []) => {
                let elem = self.env.union(ts.iter().cloned());
                if elem.array_elem_kind().is_none() || elem.untaggable() {
                    let msg = format!(
                        "`to_a` on {} would give Array[{}], which is not supported",
                        self.env.ruby_name(&tuple),
                        self.env.ruby_name(&elem)
                    );
                    return self.error(node, msg);
                }
                (MethodId::TUPLE_TO_A, 0, Ty::Array(Box::new(elem)))
            }
            ("inspect" | "to_s", []) if self.hides_user_inspect(&tuple, false) => {
                let msg = format!(
                    "`inspect` of {} is not supported yet",
                    self.env.ruby_name(&tuple)
                );
                return self.error(node, msg);
            }
            ("inspect" | "to_s", []) => (MethodId::INSPECT, 0, Ty::String),
            _ => {
                self.used_as_array(&tuple);
                let msg = format!(
                    "undefined method `{name}` for {}",
                    self.env.ruby_name(&tuple)
                );
                return self.error(node, msg);
            }
        };
        let params: Vec<Ty> = match method {
            MethodId::TUPLE_EQ => vec![tuple.clone()],
            MethodId::TUPLE_SET => vec![Ty::Int, ret.clone()],
            _ => Vec::new(),
        };
        let sig = Arc::new(FnSig {
            params,
            ret: ret.clone(),
        });
        let resolution = Resolution {
            method,
            overload,
            sig,
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    // Not several values yet: `p a, b` gives them back as a Tuple.
    fn p_(
        &mut self,
        node: &Node<'_>,
        args: &[Node<'_>],
        mut arg_tys: SmallVec<[Option<Ty>; 1]>,
    ) -> Option<Ty> {
        let resolution = |sig| Resolution {
            method: MethodId::KERNEL_P,
            overload: 0,
            sig,
            arms: None,
        };
        let arg = match args {
            [] => {
                let sig = self.sigs.get(None, &Ty::Nil);
                self.resolve(node, resolution(sig));
                return Some(Ty::Nil);
            }
            [arg] => arg,
            _ => {
                for (arg, got) in args.iter().zip(&mut arg_tys) {
                    self.own_type(arg, got);
                }
                let call = node.as_call_node().expect("`p` is a call");
                let list = call.arguments().expect("several values");
                let ty = self.tuple_ty(node, arg_tys.into_iter().collect::<Option<_>>()?)?;
                if self.hides_user_inspect(&ty, false) {
                    let msg = format!("`p` of {} is not supported yet", self.env.ruby_name(&ty));
                    return self.error(node, msg);
                }
                self.checked
                    .table
                    .tuples
                    .insert(NodeId::of(&list.as_node()), ty.clone());
                let sig = self.sigs.get(Some(&ty), &ty);
                self.resolve(node, resolution(sig));
                return Some(ty);
            }
        };
        let ty = match arg_tys[0].take() {
            Some(ty) => ty,
            None if is_empty_array(arg) => self.expr_want(arg, &Ty::Array(Box::new(Ty::Int)))?,
            None if needs_want(arg) || is_hash_literal(arg) => self.expr(arg, true)?,
            None => return None,
        };
        if !inspectable(&ty) {
            let msg = format!("cannot inspect {} yet", self.env.ruby_name(&ty));
            return self.error(arg, msg);
        }
        if self.hides_user_inspect(&ty, true) {
            let msg = format!("`p` of {} is not supported yet", self.env.ruby_name(&ty));
            return self.error(arg, msg);
        }
        if matches!(ty, Ty::Instance(..)) && self.user_decl(Some(&ty), "inspect").is_some() {
            let got = self.call(node, "inspect", Some(ty.clone()), (false, true, None), &[])?;
            if got != Ty::String {
                let msg = format!(
                    "`p` needs `inspect` to return String, got {}",
                    self.env.ruby_name(&got)
                );
                return self.error(node, msg);
            }
            self.checked.table.p_inspects.insert(NodeId::of(node));
        } else {
            let sig = self.sigs.get(Some(&ty), &ty);
            self.resolve(node, resolution(sig));
        }
        Some(ty)
    }

    // Not inferred from the return type: only arguments, and the value of
    // a block, bind type parameters, so a call's types never depend on
    // where it is used.
    fn generic_call(
        &mut self,
        node: &Node<'_>,
        name: &str,
        class: Option<ClassId>,
        decl: &MethodDecl,
        args: &[Node<'_>],
        arg_tys: &mut [Option<Ty>],
    ) -> Option<MethodDecl> {
        let map = self.bind_args(decl, args, arg_tys);
        self.generic_instance(node, name, class, decl, &map)
    }

    fn bind_args(
        &mut self,
        decl: &MethodDecl,
        args: &[Node<'_>],
        arg_tys: &mut [Option<Ty>],
    ) -> Vec<(TyVarId, Ty)> {
        let mut map: Vec<(TyVarId, Ty)> = Vec::new();
        for ((want, arg), got) in decl.sig.params.iter().zip(args).zip(arg_tys) {
            self.own_type(arg, got);
            if let Some(got) = got {
                unify(want, got, &mut map);
            }
        }
        let pairs = (front::split_args(args).1).map(|kw| front::keyword_args(&kw));
        for (key, value) in pairs.unwrap_or_default() {
            let Some(i) = decl.params.keyword(key) else {
                continue;
            };
            let mut got = (self.arg_types(std::slice::from_ref(&value)).into_iter())
                .next()
                .flatten();
            self.own_type(&value, &mut got);
            if let Some(got) = &got {
                unify(&decl.sig.params[i], got, &mut map);
            }
            self.keyword_tys.insert(NodeId::of(&value), got);
        }
        map
    }

    fn generic_instance(
        &mut self,
        node: &Node<'_>,
        name: &str,
        class: Option<ClassId>,
        decl: &MethodDecl,
        map: &[(TyVarId, Ty)],
    ) -> Option<MethodDecl> {
        let mut args = Vec::with_capacity(decl.type_params.len());
        for &v in decl.type_params.iter() {
            match map.iter().find(|(k, _)| *k == v) {
                Some((_, t)) => args.push(t.clone()),
                None => {
                    let var = &self.env.ty_vars[v.0 as usize];
                    let what = if decl.block.is_some() {
                        "arguments or block"
                    } else {
                        "arguments"
                    };
                    let msg = format!("cannot infer `{var}` of `{name}` from its {what}");
                    return self.error(node, msg);
                }
            }
        }
        // Not a count of instances: only type arguments that grow with each
        // call make them unbounded, and a count is slow to reach.
        const MAX_DEPTH: usize = 16;
        if args.iter().any(|t| t.depth() > MAX_DEPTH) {
            let msg = format!(
                "the type arguments of `{name}` nest more than {MAX_DEPTH} deep; does its body call it with a larger type each time?"
            );
            return self.error(node, msg);
        }
        if let Some(i) = args.iter().position(|t| t == &Ty::Nil) {
            let var = &self.env.ty_vars[decl.type_params[i].0 as usize];
            return self.error(node, format!("`{var}` of `{name}` cannot be nil"));
        }
        // Not `==` for the keys of `uniq`: Ruby compares them with `eql?`.
        if matches!(name, "__array_uniq_by" | "__tuple_uniq_by!")
            && let Some(why) = args.get(1).and_then(|k| self.eq_unlike_eql(k))
        {
            let key = self.env.ruby_name(&args[1]);
            let msg = format!("`{name}` with the key {key} is not supported yet: {why}");
            return self.error(node, msg);
        }
        let inst = decl.instantiate(&args);
        if !args.iter().any(Ty::has_var) {
            let i = self.instance(class, name, args.into(), &inst, NodeId::of(node).start);
            record(&mut self.checked.table.instance_calls, node, i);
        }
        Some(inst)
    }

    fn eq_unlike_eql(&self, key: &Ty) -> Option<&'static str> {
        let members = key.members();
        if members.contains(&Ty::Int) && members.contains(&Ty::Float) {
            return Some("`1 == 1.0` but `1.eql?(1.0)` is false");
        }
        members.iter().find_map(|m| match m {
            Ty::Array(e) => self.eq_unlike_eql(e),
            Ty::Tuple(es) => es.iter().find_map(|e| self.eq_unlike_eql(e)),
            Ty::Instance(c, _)
                if (self.env.family(*c).iter()).any(|&d| {
                    self.env
                        .lookup(d, "==")
                        .is_some_and(|(o, _)| !self.env.class(o).core)
                }) =>
            {
                Some("the class defines `==`, which `eql?` does not use")
            }
            _ => None,
        })
    }

    fn not_generic(&mut self, node: &Node<'_>, name: &str, decl: &MethodDecl) -> Option<()> {
        if decl.type_params.is_empty() {
            return Some(());
        }
        self.error(
            node,
            format!("this call to generic `{name}` is not supported yet"),
        )
    }

    fn find_instance(&self, class: Option<ClassId>, method: &str, args: &[Ty]) -> Option<u32> {
        let same = |i: &Instance| {
            i.class.as_ref().map(|c| c.0) == class && *i.method == *method && *i.args == *args
        };
        let i = self.checked.shared.instances.iter().position(same)?;
        Some(i as u32)
    }

    fn instance(
        &mut self,
        class: Option<ClassId>,
        method: &str,
        args: Box<[Ty]>,
        decl: &MethodDecl,
        site: u32,
    ) -> u32 {
        if let Some(i) = self.find_instance(class, method, &args) {
            return i;
        }
        let env = self.env;
        let instances = &mut self.checked.shared.instances;
        let names: Vec<String> = args.iter().map(|t| env.ruby_name(t)).collect();
        let name = format!("{method}[{}]", names.join(", "));
        instances.push(Instance {
            class: class.map(|c| (c, Rc::clone(&env.class(c).name))),
            method: Rc::from(method),
            name,
            args,
            decl: decl.clone(),
            site,
            body: None,
        });
        instances.len() as u32 - 1
    }

    // Not the classes no unit defines: nothing can make one, so the vtable
    // leaves their entries empty.
    fn virtual_call(&mut self, node: &Node<'_>, recv: ClassId, name: &str) -> Option<()> {
        if let Some(slot) = self.virtual_slot(node, recv, name)? {
            record(&mut self.checked.table.virtuals, node, slot);
        }
        Some(())
    }

    fn virtual_slot(&mut self, node: &Node<'_>, recv: ClassId, name: &str) -> Option<Option<u32>> {
        let env = self.env;
        let Some(slot) = env.dispatch(recv, name) else {
            return Some(None);
        };
        let mut owners: SmallVec<[ClassId; 4]> = SmallVec::new();
        for &d in env.family(recv) {
            let defined = self.classes.contains_key(&d)
                || self.defined(&Key::Class(Rc::clone(&env.class(d).name)));
            let owner = env.lookup(d, name).map(|(o, _)| o);
            if let Some(o) = owner.filter(|o| defined && !owners.contains(o)) {
                owners.push(o);
            }
        }
        // Not a reference for load order: an override runs only on an
        // instance of its class, which exists only once that class is defined.
        let mut missing: SmallVec<[ClassId; 2]> = SmallVec::new();
        for &owner in &owners {
            if self.def_entry(Some(owner), name).is_some() {
                continue;
            }
            let class = env.class(owner);
            let key = Key::Method(Some(Rc::clone(&class.name)), Rc::from(name));
            if !self.defined(&key) {
                missing.push(owner);
            }
        }
        // Not an error while a subclass defines it: like Ruby, only a call on
        // an instance of a class that has none raises, as NoMethodError.
        // Not abstract when an ancestor declares it too: Ruby would run the
        // ancestor's method, which this RBS hides.
        let inherited = missing.iter().find(|&&o| {
            (env.class(o).superclass).is_some_and(|sup| env.lookup(sup, name).is_some())
        });
        if let Some(&owner) = inherited.or((missing.len() == owners.len())
            .then(|| missing.first())
            .flatten())
        {
            let class = env.class(owner);
            let key = Key::Method(Some(Rc::clone(&class.name)), Rc::from(name));
            let site = &class.methods[name].site;
            let msg = format!("`{key}` is declared at {site} but not defined");
            return self.error(node, msg);
        }
        for owner in missing {
            self.checked
                .shared
                .abstracts
                .insert((owner, Rc::from(name)));
        }
        Some(Some(slot))
    }

    // Not one vtable: members need not share a superclass, so their IDs are
    // not one range, and each member gets a branch on its own.
    fn union_call(
        &mut self,
        site: &CallSite<'_, '_>,
        members: &[Ty],
        arg_tys: SmallVec<[Option<Ty>; 1]>,
    ) -> Option<Ty> {
        let env = self.env;
        let (node, name) = (site.node, site.name);
        let recv = || env.ruby_name(&Ty::Union(members.into()));
        let mut arms: Vec<UnionArm> = Vec::with_capacity(members.len());
        let mut first: Option<(ClassId, &MethodDecl)> = None;
        for m in members {
            let Ty::Instance(c, _) = m else {
                unreachable!("only unions of classes take calls");
            };
            let class = env.class(*c);
            let Some((owner, decl)) = env.lookup(*c, name) else {
                let msg = (env.unbound(*c, name)).unwrap_or_else(|| {
                    format!("undefined method `{name}` for {} in {}", class.name, recv())
                });
                return self.error(node, msg);
            };
            if decl.private && !site.explicit_self {
                let msg = format!("private method `{name}` called for {}", class.name);
                return self.error(node, msg);
            }
            if decl.block.is_some() {
                let msg = format!(
                    "`{name}` takes a block, which calls on {} cannot pass yet",
                    recv()
                );
                return self.error(node, msg);
            }
            if let Some((a, f)) = first
                && (!f.same_params(decl) || f.params != decl.params || f.void != decl.void)
            {
                let msg = format!(
                    "`{name}` must be declared alike in `{}` and `{}` to be called on {}",
                    env.class(a).name,
                    class.name,
                    recv()
                );
                return self.error(node, msg);
            }
            first.get_or_insert((owner, decl));
            let method = self.user_method(node, Some(owner), name, decl, site.used)?;
            let slot = self.virtual_slot(node, *c, name)?;
            arms.push(UnionArm {
                class: (class.runtime_id, class.subtree_end),
                method,
                overload: 0,
                slot,
                ret: decl.sig.ret.clone(),
            });
        }
        let (_, decl) = first.expect("a union has members");
        self.not_generic(node, name, decl)?;
        if !self.user_args(node, name, site.args, arg_tys, decl) {
            return None;
        }
        let ret = env.union(arms.iter().map(|a| a.ret.clone()));
        if ret.untaggable() {
            let i = (arms.iter().position(|a| a.ret != arms[0].ret)).expect("members differ");
            let msg = format!(
                "`{name}` returns {} in {} but {} in {}, so a call on {} has no one type",
                env.ruby_name(&arms[0].ret),
                env.ruby_name(&members[0]),
                env.ruby_name(&arms[i].ret),
                env.ruby_name(&members[i]),
                recv(),
            );
            return self.error(node, msg);
        }
        let sig = Arc::new(FnSig {
            params: decl.sig.params.clone(),
            ret: ret.clone(),
        });
        let resolution = Resolution {
            method: arms[0].method,
            overload: 0,
            sig,
            arms: Some(Box::new(UnionArms(arms.into()))),
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    // Not a branch per class: an `Integer | Float` or `Integer | String`
    // receiver runs each member's builtin, taking the same argument types.
    fn numeric_call(
        &mut self,
        site: &CallSite<'_, '_>,
        members: &[Ty],
        arg_tys: SmallVec<[Option<Ty>; 1]>,
    ) -> Option<Ty> {
        let env = self.env;
        let (node, name) = (site.node, site.name);
        let recv = env.ruby_name(&Ty::Union(members.into()));
        if let Some(t) = arg_tys.iter().flatten().find(|t| matches!(t, Ty::Union(_))) {
            let msg = format!("`{name}` on {recv} cannot take {} yet", env.ruby_name(t));
            return self.error(node, msg);
        }
        let first = arg_tys.first().cloned().flatten();
        let mut arms: Vec<UnionArm> = Vec::with_capacity(2);
        let mut params = None;
        for m in members {
            let row = builtin(Some(m), name, first.as_ref())
                .filter(|b| b.param == first)
                .map(|b| (b.method, b.overload, b.param.clone(), b.ret.clone()))
                .or_else(|| {
                    let (method, ps, ret) = string_method(name, site.args.len())?;
                    let param = ps.first().cloned();
                    (*m == Ty::String && ps.len() <= 1 && param == first)
                        .then_some((method, 0, param, ret))
                });
            let Some((method, overload, param, ret)) = row else {
                let arg = first
                    .as_ref()
                    .map(|t| format!(" with {}", env.ruby_name(t)));
                let msg = format!(
                    "undefined method `{name}`{} for {} in {recv}",
                    arg.unwrap_or_default(),
                    env.ruby_name(m)
                );
                return self.error(node, msg);
            };
            params.get_or_insert(param);
            let id = match m {
                Ty::Int => pleon_abi::CLASS_INTEGER,
                Ty::String => pleon_abi::CLASS_STRING,
                _ => pleon_abi::CLASS_FLOAT,
            };
            arms.push(UnionArm {
                class: (id, id + 1),
                method,
                overload,
                slot: None,
                ret,
            });
        }
        let sig = self.sigs.get(params.flatten().as_ref(), &Ty::Nil);
        if !self.args(node, name, site.args, arg_tys, &sig.params) {
            return None;
        }
        let ret = env.union(arms.iter().map(|a| a.ret.clone()));
        if ret.untaggable() {
            let msg = format!("`{name}` on {recv} has no one type");
            return self.error(node, msg);
        }
        let sig = Arc::new(FnSig {
            params: sig.params.clone(),
            ret: ret.clone(),
        });
        let resolution = Resolution {
            method: arms[0].method,
            overload: arms[0].overload,
            sig,
            arms: Some(Box::new(UnionArms(arms.into()))),
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    // Not a test per pair: the argument's tag picks an `Integer` or `Float`
    // call, which on a union receiver tests the receiver's tag in turn.
    fn numeric_arg_call(&mut self, site: &CallSite<'_, '_>) -> Option<Ty> {
        let env = self.env;
        let (node, name) = (site.node, site.name);
        let split = ArgSplit {
            int: self.arg_member_call(site, Ty::Int)?,
            float: self.arg_member_call(site, Ty::Float)?,
        };
        let ret = env.union([&split.int, &split.float].map(|r| r.sig.ret.clone()));
        if ret.untaggable() {
            let recv = env.ruby_name(site.receiver.as_ref().expect("a receiver"));
            let msg = format!("`{name}` on {recv} with Integer | Float has no one type");
            return self.error(node, msg);
        }
        let resolution = Resolution {
            method: split.int.method,
            overload: split.int.overload,
            sig: Arc::new(FnSig {
                params: vec![Ty::union([Ty::Int, Ty::Float])],
                ret: ret.clone(),
            }),
            arms: None,
        };
        record(&mut self.checked.table.calls, node, resolution);
        record(&mut self.checked.table.arg_splits, node, Box::new(split));
        Some(ret)
    }

    fn arg_member_call(&mut self, site: &CallSite<'_, '_>, arg: Ty) -> Option<Resolution> {
        let (node, name) = (site.node, site.name);
        if let Some(Ty::Union(m)) = &site.receiver {
            self.numeric_call(site, m, smallvec::smallvec![Some(arg)])?;
            return self.checked.table.calls.remove(&NodeId::of(node));
        }
        let receiver = site.receiver.as_ref();
        let Some(b) =
            builtin(receiver, name, Some(&arg)).filter(|b| b.param.as_ref() == Some(&arg))
        else {
            let msg = format!(
                "undefined method `{name}` with {} for {}",
                self.env.ruby_name(&arg),
                self.env.ruby_name(receiver.expect("a receiver"))
            );
            return self.error(node, msg);
        };
        Some(Resolution {
            method: b.method,
            overload: b.overload,
            sig: self.sigs.get(Some(&arg), &b.ret),
            arms: None,
        })
    }

    // Not `T?` from the Array: like a read whose element excludes nil, an
    // index outside it raises IndexError, so a table of readers and Arrays
    // gives one value either way.
    fn table_call(
        &mut self,
        site: &CallSite<'_, '_>,
        elem: &Ty,
        sig: &Arc<FnSig>,
        arg_tys: SmallVec<[Option<Ty>; 1]>,
    ) -> Option<Ty> {
        let env = self.env;
        let node = site.node;
        if elem.has_nil() {
            let msg = format!(
                "`[]` on {} needs an element type without nil",
                env.ruby_name(site.receiver.as_ref().expect("a union receiver"))
            );
            return self.error(node, msg);
        }
        if !self.args(node, "[]", site.args, arg_tys, &sig.params) {
            return None;
        }
        let ret = env.union([elem.clone(), sig.ret.clone()]);
        if ret.untaggable() {
            let msg = format!(
                "`[]` gives {} from the Array but {} from the Proc, which has no one type",
                env.ruby_name(elem),
                env.ruby_name(&sig.ret)
            );
            return self.error(node, msg);
        }
        let arm = |id: u32, method, ret: &Ty| UnionArm {
            class: (id, id + 1),
            method,
            overload: 0,
            slot: None,
            ret: ret.clone(),
        };
        let arms = [
            arm(pleon_abi::CLASS_ARRAY, MethodId::ARRAY_FETCH, elem),
            arm(pleon_abi::CLASS_PROC, MethodId::PROC_CALL, &sig.ret),
        ];
        let resolution = Resolution {
            method: MethodId::ARRAY_FETCH,
            overload: 0,
            sig: Arc::new(FnSig {
                params: sig.params.clone(),
                ret: ret.clone(),
            }),
            arms: Some(Box::new(UnionArms(arms.into()))),
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    // Not checked here: whether another unit defines it, and loads first,
    // is up to linking, which sees every unit's interface.
    fn extern_method(
        &mut self,
        node: &Node<'_>,
        class: Option<ClassId>,
        name: &str,
        decl: &MethodDecl,
    ) -> Option<MethodId> {
        let interface = class.is_some_and(|c| self.env.class(c).interface);
        if let Some(&index) = self.extern_methods.get(&class).and_then(|m| m.get(name)) {
            if !interface {
                let key = self.extern_keys[index].clone();
                self.import(node, key, &decl.site);
            }
            return Some(MethodId::external(index));
        }
        let class_id = class;
        let class = class.map(|c| (c, Rc::clone(&self.env.class(c).name)));
        let name_rc: Rc<str> = Rc::from(name);
        let key = Key::Method(class.as_ref().map(|c| Rc::clone(&c.1)), Rc::clone(&name_rc));
        // Not an error for a method subclasses override: every call goes
        // through the vtable, and virtual_slot checks that one defines it.
        let defined = self.defined(&key);
        let virtual_only =
            !defined && class_id.is_some_and(|c| self.env.dispatch(c, name).is_some());
        if !interface && !virtual_only && !defined {
            let label = match (&class, name) {
                (Some((_, c)), "initialize") => format!("{c}#initialize"),
                _ => name.to_string(),
            };
            let msg = format!("`{label}` is declared at {} but not defined", decl.site);
            return self.error(node, msg);
        }
        // Not imported: an interface's methods have no body, and every call
        // goes through its vtable.
        if !interface && !virtual_only {
            self.import(node, key.clone(), &decl.site);
        }
        let index = self.checked.shared.externs.len();
        self.extern_methods
            .entry(class_id)
            .or_default()
            .insert(name_rc, index);
        self.extern_keys.push(key);
        self.checked.shared.externs.push(ExternInfo {
            name: name.to_string(),
            class,
            decl: decl.clone(),
        });
        Some(MethodId::external(index))
    }

    fn define_keys(&self) -> Vec<(Key, u32)> {
        let defs = (self.checked.shared.defs.iter()).map(|d| {
            let class = d.class.as_ref().map(|c| Rc::clone(&c.1));
            (Key::Method(class, Rc::from(d.name.as_str())), d.node.start)
        });
        let classes = (self.class_items.iter())
            .map(|&(c, start)| (Key::Class(Rc::clone(&self.env.class(c).name)), start));
        let frozen = self.frozen_keys.iter().cloned();
        defs.chain(classes).chain(frozen).collect()
    }

    fn defined(&self, key: &Key) -> bool {
        self.program
            .expect("bodies are checked with the program")
            .contains(key)
    }

    fn import(&mut self, node: &Node<'_>, key: Key, declared: &Rc<str>) {
        let next = self.checked.interface.imports.len() as u32;
        let index = *self.imports.entry(key.clone()).or_insert(next);
        if index == next {
            self.checked.interface.imports.push(Import {
                key,
                at: self.unit.error(node, String::new()),
                declared: Rc::clone(declared),
            });
        }
        self.refs.push((self.current, Ref::Import(index)));
    }

    // Not the call graph `latest` holds: that one is built by name before
    // bodies are checked; this one is from resolved calls.
    fn interface(&mut self) {
        let defs = self.checked.shared.defs.len();
        let nodes = defs + self.class_items.len() + 1;
        let top = nodes - 1;
        let mut edges: Vec<SmallVec<[Ref; 4]>> = vec![SmallVec::new(); nodes];
        for &(from, to) in &self.refs {
            edges[from.unwrap_or(top)].push(to);
        }
        for (k, &(c, _)) in self.class_items.iter().enumerate() {
            if let Some((i, _)) = self.init_entry(c) {
                edges[defs + k].push(Ref::Def(i));
            }
        }
        let mut seen = vec![false; nodes];
        let mut touched = Vec::new();
        let mut stack = Vec::new();
        let mut reach = |root: usize| -> Box<[u32]> {
            for n in touched.drain(..) {
                seen[n] = false;
            }
            seen[root] = true;
            touched.push(root);
            stack.push(root);
            let mut out = Vec::new();
            while let Some(n) = stack.pop() {
                for &r in &edges[n] {
                    let next = match r {
                        Ref::Def(i) => i,
                        Ref::Class(k) => defs + k,
                        Ref::Import(i) => {
                            out.push(i);
                            continue;
                        }
                    };
                    if !std::mem::replace(&mut seen[next], true) {
                        touched.push(next);
                        stack.push(next);
                    }
                }
            }
            out.sort_unstable();
            out.dedup();
            out.into()
        };
        let mut interface = std::mem::take(&mut self.checked.interface);
        interface.reach = (0..top).map(&mut reach).collect();
        interface.top = reach(top);
        // Not the prelude's defs: every unit that calls one carries its own copy.
        interface.defines = (self.define_keys.iter())
            .filter(|(_, start)| *start < self.unit.prelude)
            .cloned()
            .map(|(key, start)| (key, self.unit.error_offset(start, String::new())))
            .collect();
        interface.namespaces = (self.namespaces.iter())
            .map(|&c| Key::Class(Rc::clone(&self.env.class(c).name)))
            .collect();
        self.checked.interface = interface;
    }

    fn call(
        &mut self,
        node: &Node<'_>,
        name: &str,
        receiver: Option<Ty>,
        (explicit_self, used, want): (bool, bool, Option<&Ty>),
        args: &[Node<'_>],
    ) -> Option<Ty> {
        // Not a class of its own: `:a | :b` answers what any Symbol does.
        if let (Some(Ty::Symbols(set)), "==" | "!=", [arg]) = (&receiver, name, args)
            && let Some(sym) = arg.as_symbol_node()
            && let lit = String::from_utf8_lossy(sym.unescaped())
            && !set.iter().any(|n| **n == *lit)
        {
            let msg = format!(
                "`:{lit}` is never {}",
                self.env.ruby_name(receiver.as_ref().expect("matched"))
            );
            return self.error(arg, msg);
        }
        let receiver = receiver.map(Ty::into_erased);
        if front::is_dynamic_dispatch(name) {
            return self.send(node, name, receiver, args, used);
        }
        if name == "method" && self.user_decl(receiver.as_ref(), name).is_none() {
            return self.method_object(node, receiver, args, want);
        }
        // Not guarded for an Array: the argument may be nil too, so the lowering
        // tests both sides.
        if let (Some(r), "==" | "!=", [arg]) = (&receiver, name, args)
            && r.has_nil()
            && arg.as_nil_node().is_none()
            && let inner @ Ty::Array(_) = without_nil(r)
            && runtime_eq(&inner)
        {
            return self.call_on(node, name, Some(inner), explicit_self, args, used);
        }
        // Not rejected on `T?`: nil equals no `T`, so the comparison runs on `T`
        // once the receiver is not nil.
        if let (Some(r), "==" | "!=", [arg]) = (&receiver, name, args)
            && r.has_nil()
            && arg.as_nil_node().is_none()
            && let inner = without_nil(r)
            && matches!(inner, Ty::Int | Ty::String)
        {
            let wide = r.clone();
            let ty = self.call_on(node, name, Some(inner.clone()), explicit_self, args, used)?;
            record(&mut self.checked.table.nil_guards, node, (wide, inner));
            return Some(ty);
        }
        // Not rejected on `T?`: NilClass answers these too.
        if let (Some(r), Some(nil_ty), []) = (&receiver, nil_conversion(name), args)
            && r.has_nil()
            && !matches!(r, Ty::Nil)
            && let inner = without_nil(r)
            && !matches!(inner, Ty::Union(_))
        {
            let wide = r.clone();
            let seen = self.diagnostics.len();
            let Some(ty) = self.call_on(node, name, Some(inner.clone()), explicit_self, args, used)
            else {
                // Not reported on `T`: the user wrote `T?`.
                self.diagnostics.truncate(seen);
                return self.call_on(node, name, receiver, explicit_self, args, used);
            };
            if ty != nil_ty {
                let msg = format!(
                    "`{name}` gives {} for {} but {} for nil",
                    self.env.ruby_name(&ty),
                    self.env.ruby_name(&inner),
                    self.env.ruby_name(&nil_ty)
                );
                return self.error(node, msg);
            }
            record(&mut self.checked.table.nil_guards, node, (wide, inner));
            return Some(ty);
        }
        // Not an Array literal: `a << [i, j]` on an Array of tuples builds the tuple.
        if let (Some(Ty::Array(e)), "<<" | "push", [arg]) = (&receiver, name, args)
            && matches!(**e, Ty::Tuple(_))
            && arg.as_array_node().is_some()
        {
            let id = NodeId::of(arg);
            let t = self.expr_want(arg, e)?;
            self.checked.table.node_types.remove(&id);
            self.preset.insert(id, t.clone());
            let ty = self.call_on(node, name, receiver, explicit_self, args, used);
            self.preset.remove(&id);
            self.checked.table.node_types.entry(id).or_insert(t);
            return ty;
        }
        let guard = self.arg_miss(receiver.as_ref(), name, args, false).ok()?;
        let ty = self.call_on(node, name, receiver, explicit_self, args, used);
        self.arg_miss_done(node, guard);
        ty
    }

    // Not a type error for a key or element of a wider union: a member of
    // another type equals none of them, so the call answers as for a miss.
    fn arg_miss(
        &mut self,
        recv: Option<&Ty>,
        name: &str,
        args: &[Node<'_>],
        prelude: bool,
    ) -> Result<Option<(NodeId, Ty, Option<ArgMiss>)>, ()> {
        let [arg] = args else { return Ok(None) };
        let (want, miss) = match (recv, name) {
            (Some(Ty::Hash(kv)), "[]") if !prelude => (&kv.0, Ty::Nil),
            (Some(Ty::Hash(kv)), "key?" | "has_key?" | "include?" | "member?") if !prelude => {
                (&kv.0, Ty::Bool)
            }
            (Some(Ty::Array(e)), "include?") if prelude => (&**e, Ty::Bool),
            _ => return Ok(None),
        };
        let read = arg.as_local_variable_read_node().is_some()
            || arg.as_instance_variable_read_node().is_some()
            || arg.as_call_node().is_some();
        if !read || !matches!(want, Ty::Int | Ty::String | Ty::Symbol | Ty::Symbols(_)) {
            return Ok(None);
        }
        // Not `?`: the caller must not check the failed argument again.
        let got = self.expr(arg, true).ok_or(())?;
        let id = NodeId::of(arg);
        let fits = |t: &Ty| self.env.fits(t, want);
        // Not a miss for `Integer` in `include?`: `1.0 == 1` is true.
        let float_eq = prelude
            && matches!(want, Ty::Int)
            && matches!(&got, Ty::Union(m) if m.contains(&Ty::Float));
        let hit = match &got {
            Ty::Union(m) => !float_eq && m.iter().any(fits) && !fits(&got),
            _ => false,
        };
        let miss = hit.then(|| ArgMiss {
            index: usize::from(prelude),
            wide: got.clone(),
            test: IsA {
                ty: want.clone(),
                always: false,
                // Not a nil test: an `S | String` word may be either.
                class: match want {
                    Ty::String => {
                        Some((pleon_abi::CLASS_STRING, pleon_abi::CLASS_STRING + 1, false))
                    }
                    Ty::Int => None,
                    _ => Some((pleon_abi::CLASS_SYMBOL, pleon_abi::CLASS_SYMBOL + 1, false)),
                },
            },
            miss,
        });
        let narrow = match hit {
            true => want.clone(),
            false => got.clone(),
        };
        // Not recorded twice: the call checks it again and finds the preset.
        self.checked.table.node_types.remove(&id);
        self.preset.insert(id, narrow);
        Ok(Some((id, got, miss)))
    }

    fn arg_miss_done(&mut self, node: &Node<'_>, guard: Option<(NodeId, Ty, Option<ArgMiss>)>) {
        let Some((id, got, miss)) = guard else { return };
        self.preset.remove(&id);
        let table = &mut self.checked.table;
        table.node_types.insert(id, got);
        let Some(miss) = miss else { return };
        let table = &mut self.checked.table;
        table.coercions.remove(&id);
        record(&mut table.arg_misses, node, miss);
    }

    fn call_on(
        &mut self,
        node: &Node<'_>,
        name: &str,
        receiver: Option<Ty>,
        explicit_self: bool,
        args: &[Node<'_>],
        used: bool,
    ) -> Option<Ty> {
        if let Some(recv) = receiver.as_ref().filter(|r| iterator(r, name).is_some()) {
            let msg = format!(
                "`{name}` for {} needs a block; enumerators are not supported",
                self.env.ruby_name(recv)
            );
            return self.error(node, msg);
        }
        if let Some(class) = node.as_call_node().as_ref().and_then(front::is_a_class) {
            return self.is_a(node, receiver.as_ref(), &class);
        }
        let mut arg_tys = self.arg_types(args);
        // Not an inferred element type: `puts []` prints one blank line whatever it holds.
        if let ([arg], true) = (args, receiver.is_none() && name == "puts") {
            if is_empty_array(arg) {
                arg_tys[0] = self.expr_want(arg, &Ty::Array(Box::new(Ty::Int)));
            }
        }
        if receiver.as_ref().is_some_and(numeric_ty)
            && let ([arg], [Some(got)]) = (args, &mut arg_tys[..])
        {
            let want = without_nil(got);
            if int_float(&want) && self.element_operand(node, arg, got, &want, name) {
                *got = want;
            }
        }
        let first = arg_tys.first().cloned().flatten();
        let env = self.env;
        let site = CallSite {
            node,
            name,
            receiver,
            explicit_self,
            args,
            used,
            want: None,
        };
        let mut user = None;
        let instance;
        let (method, overload, sig) = if self.core_message(&site) {
            (
                MethodId::EXCEPTION_MESSAGE,
                0,
                self.sigs.get(None, &Ty::String),
            )
        } else if let Some((method, ret)) = self.core_exit(&site) {
            (method, 0, self.sigs.get(None, &ret))
        } else if let (Some(Ty::Instance(c, _)), "[]" | "[]=") = (&site.receiver, name)
            && self.env.class(*c).hash_record
        {
            return self.record_call(node, *c, name, args, &arg_tys);
        } else if let Some((c, decl)) = self.user_site(&site)? {
            let method = self.user_method(node, c, name, decl, used)?;
            let generic = !decl.type_params.is_empty();
            let decl = if !generic {
                decl
            } else {
                instance = self.generic_call(node, name, c, decl, args, &mut arg_tys)?;
                &instance
            };
            if c.is_some() {
                let recv = match &site.receiver {
                    Some(Ty::Instance(r, _)) => *r,
                    _ => self
                        .class
                        .expect("an implicit call to a class's method is in it"),
                };
                self.virtual_call(node, recv, name)?;
                if generic && self.checked.table.virtuals.contains_key(&NodeId::of(node)) {
                    let msg =
                        format!("`{name}` is generic and overridden, which is not supported yet");
                    return self.error(node, msg);
                }
            }
            user = Some(decl);
            (method, 0, Arc::clone(&decl.sig))
        } else if let (None, "p") = (&site.receiver, name) {
            return self.p_(node, args, arg_tys);
        } else if let (Some(r @ Ty::Tuple(_)), "object_id", []) = (&site.receiver, name, args) {
            // Not an identity: a register tuple has no object to take it from.
            let on = self.env.ruby_name(r);
            return self.error(node, format!("`object_id` on {on} is not supported yet"));
        } else if let (Some(r), "object_id", []) = (&site.receiver, name, args)
            && !matches!(r, Ty::Class(_) | Ty::Untyped)
        {
            (MethodId::OBJECT_ID, 0, self.sigs.get(None, &Ty::Int))
        } else if let (Some(r), "to_s", []) = (&site.receiver, name, args)
            && value_to_s(r)
        {
            (MethodId::VALUE_TO_S, 0, self.sigs.get(None, &Ty::String))
        } else if let (Some(r @ Ty::Union(_)), "!", []) = (&site.receiver, name, args)
            && value_to_s(r)
        {
            (MethodId::VALUE_NOT, 0, self.sigs.get(None, &Ty::Bool))
        } else if let (Some(r @ Ty::Union(ms)), "to_i", []) = (&site.receiver, name, args)
            && value_to_s(r)
            && ms
                .iter()
                .any(|m| matches!(m, Ty::Int | Ty::Float | Ty::String))
            && ms
                .iter()
                .any(|m| !matches!(m, Ty::Int | Ty::Float | Ty::String))
        {
            (MethodId::VALUE_TO_I, 0, self.sigs.get(None, &Ty::Int))
        } else if let (Some(r), "inspect", []) = (&site.receiver, name, args)
            && inspectable(r)
        {
            if self.hides_user_inspect(r, false) {
                let msg = format!(
                    "`inspect` of {} is not supported yet",
                    self.env.ruby_name(r)
                );
                return self.error(node, msg);
            }
            (MethodId::INSPECT, 0, self.sigs.get(None, &Ty::String))
        } else if let (Some(_), "nil?", []) = (&site.receiver, name, args) {
            (MethodId::NIL_P, 0, self.sigs.get(None, &Ty::Bool))
        } else if let (Some(r), "class", []) = (&site.receiver, name, args)
            && let Some(c) = env.common_class(r)
        {
            (
                MethodId::OBJECT_CLASS,
                0,
                self.sigs.get(None, &Ty::Class(c)),
            )
        } else if let (Some(Ty::Class(_)), "name" | "to_s" | "inspect", []) =
            (&site.receiver, name, args)
        {
            (MethodId::CLASS_NAME, 0, self.sigs.get(None, &Ty::String))
        } else if let (Some(Ty::Class(_)), "==" | "!=", Some(arg @ Ty::Class(_))) =
            (&site.receiver, name, &first)
        {
            let overload = u32::from(name == "!=");
            (
                MethodId::CLASS_EQ,
                overload,
                self.sigs.get(Some(arg), &Ty::Bool),
            )
        } else if let (
            Some(Ty::Union(m)),
            "==" | "!=",
            Some(sym @ (Ty::Symbol | Ty::Symbols(_) | Ty::Bool)),
        ) = (&site.receiver, name, &first)
            && m.iter()
                .any(|t| t.is_symbol() == sym.is_symbol() && (t.is_symbol() || t == sym))
            && !m
                .iter()
                .any(|t| matches!(t, Ty::Instance(..) | Ty::Interface(..)))
        {
            // Not each member's `==`: a Symbol, true and false are equal only
            // to themselves, and no core class's `==` says otherwise.
            let method = match name {
                "==" => MethodId::SYMBOL_EQ,
                _ => MethodId::SYMBOL_NE,
            };
            (method, 0, self.sigs.get(Some(sym), &Ty::Bool))
        } else if let (Some(r), "==" | "!=", [a]) = (&site.receiver, name, args)
            && a.as_nil_node().is_some()
            && r.has_nil()
        {
            let overload = u32::from(name == "!=");
            let sig = self.sigs.get(Some(&Ty::Nil), &Ty::Bool);
            (MethodId::NIL_P, overload, sig)
        } else if numeric_arg(site.receiver.as_ref(), &arg_tys) {
            return self.numeric_arg_call(&site);
        } else if let Some(Ty::Union(m)) = &site.receiver
            && (m.iter()).all(|t| matches!(t, Ty::Instance(c, _) if !env.class(*c).module))
        {
            return self.union_call(&site, m, arg_tys);
        } else if let Some(Ty::Union(m)) = &site.receiver
            && (**m == [Ty::Int, Ty::Float] || **m == [Ty::Int, Ty::String])
        {
            return self.numeric_call(&site, m, arg_tys);
        } else if let (Some(Ty::Union(m)), "[]") = (&site.receiver, name)
            && let [Ty::Array(elem), Ty::Proc(sig)] = &m[..]
            && sig.params == [Ty::Int]
        {
            return self.table_call(&site, elem, sig, arg_tys);
        } else if let Some(r @ Ty::Union(m)) = &site.receiver
            && let Some(module) = m.iter().find_map(|t| match t {
                Ty::Instance(c, _) if env.class(*c).module => Some(&env.class(*c).name),
                _ => None,
            })
        {
            let msg = format!(
                "a call on {} is not supported yet: {module} is a module",
                env.ruby_name(r)
            );
            return self.error(node, msg);
        } else if let Some(r @ Ty::Union(m)) = &site.receiver
            && r.has_nil()
            && m.iter().any(|t| matches!(t, Ty::Instance(..)))
        {
            let msg = format!(
                "`{name}` called on {}, which may be nil; test with `nil?` or `is_a?` first",
                env.ruby_name(r)
            );
            return self.error(node, msg);
        } else if let (Some(Ty::Instance(c, _)), "cause", []) = (&site.receiver, name, args)
            && self.is_exception(*c)
        {
            let ret = self.errinfo();
            (MethodId::EXCEPTION_CAUSE, 0, self.sigs.get(None, &ret))
        } else if let (Some(Ty::Instance(c, _)), "backtrace", []) = (&site.receiver, name, args)
            && self.is_exception(*c)
        {
            let ret = Ty::union([Ty::Array(Box::new(Ty::String)), Ty::Nil]);
            (MethodId::EXCEPTION_BACKTRACE, 0, self.sigs.get(None, &ret))
        } else if let (Some(Ty::Instance(c, _)), "full_message") = (&site.receiver, name)
            && self.is_exception(*c)
        {
            match args {
                [] => {}
                [a] => match front::highlight_arg(a) {
                    Some(v) => {
                        self.expr_want(&v, &Ty::Bool)?;
                    }
                    None => return self.error(a, "`full_message` takes only `highlight:` yet"),
                },
                _ => return self.error(node, "`full_message` takes only `highlight:` yet"),
            }
            let resolution = Resolution {
                method: MethodId::EXCEPTION_FULL_MESSAGE,
                overload: 0,
                sig: self.sigs.get(None, &Ty::String),
                arms: None,
            };
            self.resolve(node, resolution);
            return Some(Ty::String);
        } else if let Some(Ty::Instance(c, _)) = &site.receiver
            && self.is_io(*c)
            && let Some((method, overload, param, ret)) = io_method(name, args.len())
        {
            (method, overload, self.sigs.get(param.as_ref(), &ret))
        } else if let Some(Ty::Instance(c, _)) = &site.receiver {
            let msg = (env.unbound(*c, name))
                .unwrap_or_else(|| format!("undefined method `{name}` for {}", env.class(*c).name));
            return self.error(node, msg);
        } else if let Some(h @ Ty::Hash(kv)) = &site.receiver
            && name == "merge"
            && let ([], Some(kw)) = front::split_args(args)
        {
            return self.merge_keywords(node, h, (&kv.0, &kv.1), &kw);
        } else if let Some(Ty::Hash(kv)) = &site.receiver {
            let (k, v) = (&kv.0, &kv.1);
            // Not `Float?`: no union holds a Float, so a missing key raises.
            let opt = || match v {
                Ty::Float => Ty::Float,
                _ => Ty::union([v.clone(), Ty::Nil]),
            };
            let (method, overload, params, ret) = match (name, args.len()) {
                ("[]", _) => (MethodId::HASH_AT, 0, vec![k.clone()], opt()),
                ("[]=", _) => (MethodId::HASH_SET, 0, vec![k.clone(), v.clone()], v.clone()),
                ("fetch", 2) => (
                    MethodId::HASH_FETCH,
                    1,
                    vec![k.clone(), v.clone()],
                    v.clone(),
                ),
                ("fetch", _) => (MethodId::HASH_FETCH, 0, vec![k.clone()], v.clone()),
                ("key?" | "has_key?" | "include?" | "member?", _) => {
                    (MethodId::HASH_KEY_P, 0, vec![k.clone()], Ty::Bool)
                }
                ("size" | "length", _) => (MethodId::HASH_SIZE, 0, vec![], Ty::Int),
                ("empty?", _) => (MethodId::HASH_EMPTY, 0, vec![], Ty::Bool),
                ("delete", _) => (MethodId::HASH_DELETE, 0, vec![k.clone()], opt()),
                ("keys", _) => (
                    MethodId::HASH_KEYS,
                    0,
                    vec![],
                    Ty::Array(Box::new(k.clone())),
                ),
                ("values", _) => (
                    MethodId::HASH_VALUES,
                    0,
                    vec![],
                    Ty::Array(Box::new(v.clone())),
                ),
                ("freeze", 0) => (MethodId::HASH_FREEZE, 0, vec![], Ty::Hash(kv.clone())),
                ("frozen?", 0) => (MethodId::HASH_FROZEN, 0, vec![], Ty::Bool),
                ("merge", 1) => {
                    let h = Ty::Hash(kv.clone());
                    (MethodId::HASH_MERGE, 0, vec![h.clone()], h)
                }
                _ => {
                    let on = env.ruby_name(site.receiver.as_ref().expect("matched"));
                    return self.error(node, format!("undefined method `{name}` for {on}"));
                }
            };
            (method, overload, Arc::new(FnSig { params, ret }))
        } else if let Some(Ty::Tuple(ts)) = &site.receiver {
            return self.tuple_call(node, ts, name, args, &arg_tys);
        } else if let (Some(Ty::Int), "divmod", Some(Ty::Int)) = (&site.receiver, name, &first) {
            let pair = Ty::Tuple(Box::new([Ty::Int, Ty::Int]));
            (
                MethodId::INTEGER_DIVMOD,
                0,
                self.sigs.get(Some(&Ty::Int), &pair),
            )
        } else if let Some(Ty::Range(elem)) = &site.receiver {
            let elem = (**elem).clone();
            let (method, params, ret) = match name {
                "include?" | "member?" | "cover?" | "===" => {
                    (MethodId::RANGE_INCLUDE, vec![elem], Ty::Bool)
                }
                "first" | "begin" => (MethodId::RANGE_FIRST, vec![], elem),
                "last" | "end" => (MethodId::RANGE_LAST, vec![], elem),
                "size" | "count" => (MethodId::RANGE_SIZE, vec![], Ty::Int),
                "exclude_end?" => (MethodId::RANGE_EXCLUDE_END, vec![], Ty::Bool),
                "to_a" => (MethodId::RANGE_TO_A, vec![], Ty::Array(Box::new(elem))),
                "sum" => (MethodId::RANGE_SUM, vec![], elem),
                _ => {
                    let on = self.env.ruby_name(site.receiver.as_ref().expect("matched"));
                    let msg = format!("undefined method `{name}` for {on}");
                    return self.error(node, msg);
                }
            };
            (method, 0, Arc::new(FnSig { params, ret }))
        } else if let (Some(Ty::Proc(sig)), "call" | "[]" | "===") = (&site.receiver, name) {
            (MethodId::PROC_CALL, 0, Arc::clone(sig))
        } else if let Some(Ty::Fiber(y)) = &site.receiver {
            if name != "resume" {
                return self.error(node, format!("`Fiber#{name}` is not supported yet"));
            }
            (MethodId::FIBER_RESUME, 0, self.sigs.get_all(&[], y))
        } else if let Some(Ty::Array(elem)) = &site.receiver {
            let opt;
            let mut set_sig = None;
            let (method, params, ret): (_, &[Ty], _) = match name {
                "[]=" => {
                    set_sig = Some(self.sigs.get_int_and(elem));
                    (MethodId::ARRAY_SET, &[][..], &**elem)
                }
                "fetch" => (
                    MethodId::ARRAY_FETCH,
                    std::slice::from_ref(&Ty::Int),
                    &**elem,
                ),
                // Not `T` like RBS core: Ruby gives nil outside the array.
                // Not `Float?` for floats: no union holds a Float, so
                // outside the array they raise IndexError instead.
                "[]" | "first" | "last" | "pop" | "shift" => {
                    opt = match **elem {
                        Ty::Float => Ty::Float,
                        _ => Ty::union([(**elem).clone(), Ty::Nil]),
                    };
                    let method = match name {
                        "[]" => MethodId::ARRAY_AT,
                        "first" => MethodId::ARRAY_FIRST,
                        "last" => MethodId::ARRAY_LAST,
                        "shift" => MethodId::ARRAY_SHIFT,
                        _ => MethodId::ARRAY_POP,
                    };
                    let params = if name == "[]" {
                        std::slice::from_ref(&Ty::Int)
                    } else {
                        &[]
                    };
                    (method, params, &opt)
                }
                "<<" | "push" => (
                    MethodId::ARRAY_PUSH,
                    std::slice::from_ref(&**elem),
                    site.receiver.as_ref().expect("matched"),
                ),
                "size" | "length" | "count" => (MethodId::ARRAY_SIZE, &[][..], &Ty::Int),
                "dup" | "reverse!" | "clear" => (
                    match name {
                        "dup" => MethodId::ARRAY_DUP,
                        "clear" => MethodId::ARRAY_CLEAR,
                        _ => MethodId::ARRAY_REVERSE_BANG,
                    },
                    &[][..],
                    site.receiver.as_ref().expect("matched"),
                ),
                "==" | "!=" => {
                    let recv = site.receiver.as_ref().expect("matched");
                    if !runtime_eq(recv) {
                        let on = env.ruby_name(recv);
                        return self.error(node, format!("`{name}` for {on} is not supported yet"));
                    }
                    let method = match name {
                        "==" => MethodId::ARRAY_EQ,
                        _ => MethodId::ARRAY_NE,
                    };
                    (method, std::slice::from_ref(recv), &Ty::Bool)
                }
                // Not public Ruby: the prelude's `sort_by` reorders by its keys with it.
                "__sort_by" if matches!(&first, Some(Ty::Array(k)) if sortable(k)) => (
                    MethodId::ARRAY_SORT_BY,
                    std::slice::from_ref(first.as_ref().expect("matched")),
                    site.receiver.as_ref().expect("matched"),
                ),
                // Not public Ruby: the prelude's `transpose` is this one call.
                "__transpose" if matches!(**elem, Ty::Array(_)) => (
                    MethodId::ARRAY_TRANSPOSE_RAW,
                    &[][..],
                    site.receiver.as_ref().expect("matched"),
                ),
                // Not public Ruby: the prelude copies a range it has checked to
                // lie inside the array, and `__slice(0, 0)` is an empty one.
                "__slice" => (
                    MethodId::ARRAY_SLICE_RAW,
                    &[Ty::Int, Ty::Int][..],
                    site.receiver.as_ref().expect("matched"),
                ),
                // Not public Ruby: bulk primitives for the prelude, which has
                // checked every index and count it passes.
                "__rotate" => (
                    MethodId::ARRAY_ROTATE_RAW,
                    &[Ty::Int][..],
                    site.receiver.as_ref().expect("matched"),
                ),
                "__fill_first" => (
                    MethodId::ARRAY_FILL_RAW,
                    &[][..],
                    site.receiver.as_ref().expect("matched"),
                ),
                "__splice" => {
                    let recv = site.receiver.as_ref().expect("matched");
                    set_sig = Some(self.sigs.get_all(&[Ty::Int, Ty::Int, recv.clone()], recv));
                    (MethodId::ARRAY_SPLICE_RAW, &[][..], recv)
                }
                "__times" | "__with_capacity" => (
                    if name == "__times" {
                        MethodId::ARRAY_TIMES_RAW
                    } else {
                        MethodId::ARRAY_CAPACITY_RAW
                    },
                    &[Ty::Int][..],
                    site.receiver.as_ref().expect("matched"),
                ),
                "empty?" => (MethodId::ARRAY_EMPTY, &[][..], &Ty::Bool),
                "pack" => {
                    if let (_, Some(kw)) = front::split_args(args) {
                        let msg = format!("`{name}` does not take keyword arguments");
                        return self.error(&kw.as_node(), msg);
                    }
                    if args.len() != 1 {
                        self.args(node, name, args, arg_tys, &[Ty::String]);
                        return None;
                    }
                    if **elem != Ty::Int {
                        let on = env.ruby_name(site.receiver.as_ref().expect("matched"));
                        let msg = format!(
                            "`pack` is supported only on an Array of Integer yet, not {on}"
                        );
                        return self.error(node, msg);
                    }
                    // Not any format: only bytes are packed.
                    let bytes = (args[0].as_string_node())
                        .is_some_and(|s| matches!(s.unescaped(), b"C*" | b"c*"));
                    if !bytes {
                        let msg = "`pack` takes only a literal \"C*\" or \"c*\" yet";
                        return self.error(node, msg);
                    }
                    (
                        MethodId::ARRAY_PACK_BYTES,
                        std::slice::from_ref(&Ty::String),
                        &Ty::String,
                    )
                }
                _ => {
                    let on = env.ruby_name(site.receiver.as_ref().expect("matched"));
                    return self.error(node, format!("undefined method `{name}` for {on}"));
                }
            };
            (
                method,
                0,
                set_sig.unwrap_or_else(|| self.sigs.get_all(params, ret)),
            )
        } else if let Some(class @ Ty::Class(_)) = first
            .as_ref()
            .filter(|_| site.receiver.is_none() && name == "puts")
        {
            let sig = self.sigs.get(Some(class), &Ty::Nil);
            (MethodId::KERNEL_PUTS, PUTS_CLASS, sig)
        } else if let Some(array @ Ty::Array(_)) = first
            .as_ref()
            .filter(|_| site.receiver.is_none() && name == "puts")
        {
            if !printable(array) {
                let msg = format!("cannot `puts` {} yet", env.ruby_name(array));
                return self.error(node, msg);
            }
            let sig = self.sigs.get(Some(array), &Ty::Nil);
            (MethodId::KERNEL_PUTS, PUTS_ARRAY, sig)
        } else if let Some(tuple @ Ty::Tuple(_)) = first
            .as_ref()
            .filter(|_| site.receiver.is_none() && name == "puts")
        {
            if !printable(tuple) {
                let msg = format!("cannot `puts` {} yet", env.ruby_name(tuple));
                return self.error(node, msg);
            }
            let sig = self.sigs.get(Some(tuple), &Ty::Nil);
            (MethodId::KERNEL_PUTS, PUTS_TUPLE, sig)
        } else if let Some(union @ Ty::Union(_)) = first
            .as_ref()
            .filter(|_| site.receiver.is_none() && name == "puts")
        {
            if !printable(union) {
                let msg = format!("cannot `puts` {} yet", env.ruby_name(union));
                return self.error(node, msg);
            }
            let sig = self.sigs.get(Some(union), &Ty::Nil);
            (MethodId::KERNEL_PUTS, PUTS_UNION, sig)
        } else if let Some(union @ Ty::Union(m)) = first
            .as_ref()
            .filter(|u| site.receiver.is_none() && name == "Integer" && !u.has_nil())
        {
            if !m.iter().all(|t| matches!(t, Ty::Int | Ty::String)) {
                let msg = format!("cannot `Integer` {} yet", env.ruby_name(union));
                return self.error(node, msg);
            }
            let sig = self.sigs.get(Some(union), &Ty::Int);
            (MethodId::KERNEL_INTEGER, INTEGER_OF_UNION, sig)
        } else if let (Some(Ty::String), "%", Some(arg), 1) =
            (&site.receiver, name, &first, args.len())
        {
            if !formattable(arg, true) {
                let msg = format!("`String#%` cannot format {} yet", env.ruby_name(arg));
                return self.error(node, msg);
            }
            (
                MethodId::STRING_FORMAT,
                0,
                self.sigs.get(Some(arg), &Ty::String),
            )
        } else if let (Some(Ty::String), Some((method, params, ret))) =
            (&site.receiver, string_method(name, args.len()))
        {
            (method, 0, self.sigs.get_all(params, &ret))
        } else if let (Some(Ty::String), "[]", Some(Ty::Int), 1) =
            (&site.receiver, name, &first, args.len())
        {
            // Not `String`: Ruby gives nil outside the string.
            let ret = Ty::union([Ty::String, Ty::Nil]);
            (MethodId::STRING_AT, 0, self.sigs.get(Some(&Ty::Int), &ret))
        } else if let (Some(Ty::Int), "[]", Some(Ty::Range(_)), [arg]) =
            (&site.receiver, name, &first, args)
        {
            // Not a Range value: the lowering reads the ends off the literal.
            if front::bit_range(arg).is_none() {
                let msg = "`Integer#[]` takes a Range literal with both ends yet";
                return self.error(arg, msg);
            }
            let range = Ty::Range(Box::new(Ty::Int));
            let sig = self.sigs.get(Some(&range), &Ty::Int);
            (MethodId::INTEGER_BIT_RANGE, 0, sig)
        } else if let (Some(Ty::Float), "round", Some(Ty::Int)) = (&site.receiver, name, &first) {
            // Not any Integer: `round` gives an Integer for digits up to 0.
            let digits = args.first().and_then(|a| a.as_integer_node());
            let positive = digits
                .and_then(|i| front::integer_value(&i))
                .is_some_and(|d| d > 0);
            if !positive {
                return self.error(node, "`Float#round` takes a positive Integer literal yet");
            }
            let sig = self.sigs.get(Some(&Ty::Int), &Ty::Float);
            (MethodId::FLOAT_ROUND_DIGITS, 0, sig)
        } else if let Some(b) = builtin(site.receiver.as_ref(), name, first.as_ref()) {
            // Not the first row for `1.5 + a[0]`: the element is read as `Integer`.
            let b = match first.as_ref().filter(|t| t.has_nil()) {
                Some(t) if b.param.as_ref() != Some(t) => {
                    let bare = without_nil(t);
                    builtin(site.receiver.as_ref(), name, Some(&bare))
                        .filter(|b| b.param.as_ref() == Some(&bare))
                        .unwrap_or(b)
                }
                _ => b,
            };
            (
                b.method,
                b.overload,
                self.sigs.get(b.param.as_ref(), &b.ret),
            )
        } else if site.receiver.is_none() && arity(name).is_some_and(|(needs, _)| needs) {
            return self.error(node, format!("`{name}` needs a receiver"));
        } else {
            let on = site.receiver.map(|t| format!(" for {}", env.ruby_name(&t)));
            return self.error(
                node,
                format!("undefined method `{name}`{}", on.unwrap_or_default()),
            );
        };
        if let Some(i) = method.def_index() {
            if self.checked.shared.defs[i].decl.block.is_some() {
                return self.error(node, format!("`{name}` needs a block"));
            }
        }
        let ok = match user {
            Some(decl) => self.user_args(node, name, args, arg_tys, decl),
            None => self.args(node, name, args, arg_tys, &sig.params),
        };
        if !ok {
            return None;
        }
        let ret = sig.ret.clone();
        let resolution = Resolution {
            method,
            overload,
            sig,
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    // Not an Array call: the literal is never built, so its elements compare in order.
    // Not any element type: only these answer `<=>` without user code or a nil.
    fn extreme(&mut self, node: &Node<'_>, call: &CallNode<'_>, max: bool) -> Option<Ty> {
        let name = if max { "max" } else { "min" };
        let array = call.receiver()?.as_array_node()?;
        let (mut int, mut float, mut string) = (false, false, false);
        let elements: Vec<_> = array.elements().iter().collect();
        let values = elements
            .iter()
            .filter(|o| o.as_nil_node().is_none())
            .count();
        for e in &elements {
            // Not a lone `[a[i]].max` or one beside only nil: Ruby compares
            // nothing there, so nil is the result. Beside a value it fails
            // comparing the nil, so the read fails first, as `fetch`.
            let others = values > usize::from(e.as_nil_node().is_none());
            if others
                && e.as_call_node()
                    .is_some_and(|c| c.name().as_slice() == b"[]")
            {
                self.elem_reads.insert(NodeId::of(e));
            }
            let ty = self.expr(e, true)?;
            match &ty {
                Ty::Int => int = true,
                Ty::Float => float = true,
                Ty::String => string = true,
                Ty::Union(m) if m.iter().all(|t| matches!(t, Ty::Int | Ty::Float)) => {
                    (int, float) = (true, true);
                }
                _ => {
                    let on = self.env.ruby_name(&ty);
                    let msg = format!(
                        "`{name}` of an Array literal takes Integer, Float or String \
                         elements yet, not {on}"
                    );
                    return self.error(e, msg);
                }
            }
        }
        if string && (int || float) {
            let msg = format!("`{name}` of an Array literal cannot mix String with numbers");
            return self.error(node, msg);
        }
        let ret = match (int, float, string) {
            (_, _, true) => Ty::String,
            (true, true, _) => Ty::union([Ty::Int, Ty::Float]),
            (true, ..) => Ty::Int,
            _ => Ty::Float,
        };
        let method = match max {
            true => MethodId::ARRAY_LITERAL_MAX,
            false => MethodId::ARRAY_LITERAL_MIN,
        };
        let resolution = Resolution {
            method,
            overload: 0,
            sig: self.sigs.get(None, &ret),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    // Not `TrueClass` or `FalseClass`: a union holds bool, which is either.
    fn is_a(&mut self, node: &Node<'_>, receiver: Option<&Ty>, class: &str) -> Option<Ty> {
        let Some(receiver) = receiver else {
            return self.error(node, "`is_a?` needs a receiver");
        };
        let test = match self.class_test(receiver, class) {
            Ok(test) => test,
            Err(msg) => return self.error(node, msg),
        };
        if let Some(test) = test {
            record(&mut self.checked.table.tests, node, test);
        } else if !receiver.members().iter().any(|m| self.open_ended(m)) {
            self.checked.table.never_tests.insert(NodeId::of(node));
        }
        let resolution = Resolution {
            method: MethodId::IS_A,
            overload: 0,
            sig: self.sigs.get(None, &Ty::Bool),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(Ty::Bool)
    }

    fn open_ended(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Untyped | Ty::Interface(..) => true,
            Ty::Instance(c, _) if self.env.class(*c).module || self.env.class(*c).interface => true,
            _ => ty.has_var(),
        }
    }

    fn class_test(&self, receiver: &Ty, class: &str) -> Result<Option<IsA>, String> {
        let env = self.env;
        let user = env.class_named(&self.full_name(class));
        if user.is_some_and(|c| env.class(c).module) {
            return Err(format!("`is_a?({class})` on a module is not supported yet"));
        }
        let test = if let Some(c) = user {
            let tested = Ty::Instance(c, Box::new([]));
            let mut may = false;
            let mut every = true;
            let mut always = true;
            for m in receiver.members() {
                if let Some(n) = Probe::Is(tested.clone()).narrowed(env, m, true) {
                    may = true;
                    every &= &n == m;
                }
                always &= matches!(m, Ty::Instance(a, _) if env.is_subclass(*a, c));
            }
            let decl = env.class(c);
            may.then_some(IsA {
                ty: tested,
                always,
                class: Some((decl.runtime_id, decl.subtree_end, every)),
            })
        } else {
            let member = |m: &Ty| {
                matches!(
                    (class, m),
                    ("Integer", Ty::Int)
                        | ("Float", Ty::Float)
                        | ("String", Ty::String)
                        | ("Symbol", Ty::Symbol | Ty::Symbols(_))
                        | ("NilClass", Ty::Nil)
                        | ("Array", Ty::Array(_) | Ty::Tuple(_))
                        | ("Hash", Ty::Hash(_))
                )
            };
            if !CORE_CLASSES.contains(&class) {
                return Err(format!("`is_a?({class})` is not supported"));
            }
            // Not `member`: a record is a Hash in Ruby, stored as its own class.
            let record = |m: &&Ty| matches!(m, Ty::Instance(c, _) if env.class(*c).hash_record);
            if class == "Hash" && receiver.members().iter().any(|m| record(&m)) {
                let mut hashes = receiver.members().iter().filter(|m| record(m) || member(m));
                let (Some(m @ Ty::Instance(c, _)), None) = (hashes.next(), hashes.next()) else {
                    return Err(
                        "`is_a?(Hash)` on more than one Hash type is not supported yet".into(),
                    );
                };
                let decl = env.class(*c);
                return Ok(Some(IsA {
                    ty: m.clone(),
                    always: m == receiver,
                    class: Some((decl.runtime_id, decl.subtree_end, true)),
                }));
            }
            (receiver.members().iter().find(|m| member(m))).map(|m| IsA {
                ty: m.clone(),
                always: m == receiver,
                class: None,
            })
        };
        Ok(test)
    }

    // Not a method of Array: the prelude def takes the receiver as its first
    // argument, so a call with a block inlines like any user method's.
    #[allow(clippy::too_many_arguments)]
    fn prelude_call<'n>(
        &mut self,
        node: &Node<'n>,
        (def, name): (&str, &str),
        recv: Node<'n>,
        recv_ty: Option<Ty>,
        args: SmallVec<[Node<'n>; 1]>,
        block: Option<front::BlockPass<'_>>,
        used: bool,
    ) -> Option<Ty> {
        if def == "__array_sum" && recv_ty != Some(Ty::Array(Box::new(Ty::Int))) {
            let on = self
                .env
                .ruby_name(recv_ty.as_ref().expect("an Array receiver"));
            let msg =
                format!("`sum` without a block is supported only on Array[Integer] yet, not {on}");
            return self.error(node, msg);
        }
        if def == "__array_sort"
            && let Some(on @ Ty::Array(e)) = &recv_ty
            && !sortable(e)
        {
            let on = self.env.ruby_name(on);
            let msg = format!(
                "`sort` is supported only on an Array of Integer, Float or String yet, not {on}"
            );
            return self.error(node, msg);
        }
        let id = NodeId::of(&recv);
        // Not checked again as an argument: it was checked as the receiver,
        // and its type is recorded again as the argument's.
        self.preset.insert(id, recv_ty.expect("an Array receiver"));
        self.checked.table.node_types.remove(&id);
        let errors = self.diagnostics.len();
        // Not a typed-args path: `call` takes only nodes and `Node` is not `Clone`, so the
        // second Integer end is the call's block node, preset like the receiver's and
        // restored below; no checker path types an argument without a node.
        let range = def.starts_with("__range_");
        let range_ty = range.then(|| self.preset[&id].clone());
        let mut all: SmallVec<[Node<'n>; 2]> = smallvec::smallvec![recv];
        if range {
            let block = node.as_call_node()?.block()?;
            self.preset.insert(id, Ty::Int);
            self.preset.insert(NodeId::of(&block), Ty::Int);
            all.push(block);
        }
        match def.starts_with("__array_range") {
            true => all.extend(args.into_iter().flat_map(front::range_index_args)),
            false => all.extend(args),
        }
        // Not the call's mismatch: a Range literal's own ends keep their message.
        let ends = if def.starts_with("__array_range") {
            let mut ok = true;
            for e in &all[1..] {
                match self.expr_want(e, &Ty::Int) {
                    Some(Ty::Int) => {}
                    Some(t) => {
                        let on = self.env.ruby_name(&t);
                        let msg = format!("a range must have Integer ends, got {on}");
                        self.error::<()>(e, msg);
                        ok = false;
                    }
                    None => ok = false,
                }
            }
            if !ok {
                self.preset.remove(&id);
                return None;
            }
            // Not checked again as arguments: the ends were checked above.
            let ends: SmallVec<[NodeId; 2]> = all[1..].iter().map(NodeId::of).collect();
            for &e in &ends {
                self.preset.insert(e, Ty::Int);
                self.checked.table.node_types.remove(&e);
            }
            ends
        } else {
            SmallVec::new()
        };
        self.checked.table.prelude_calls.insert(NodeId::of(node));
        let ty = match block {
            Some(block) => {
                let site = CallSite {
                    node,
                    name: def,
                    receiver: None,
                    explicit_self: false,
                    args: &all,
                    used,
                    want: None,
                };
                self.block_call(site, &block)
            }
            None => self.call(node, def, None, (false, used, None), &all),
        };
        self.preset.remove(&id);
        if let Some(t) = range_ty {
            self.checked.table.node_types.insert(id, t);
            let block = NodeId::of(&all[1]);
            self.preset.remove(&block);
            self.checked.table.node_types.remove(&block);
        }
        for e in &ends {
            self.preset.remove(e);
        }
        // Not the prelude def's name: the program called the Array method.
        if self.diagnostics.len() > errors {
            let (from, to) = (format!("`{def}`"), format!("`{name}`"));
            for d in &mut self.diagnostics[errors..] {
                d.message = d.message.replace(&from, &to);
            }
        }
        ty
    }

    // Not a call that may outlive the block: every block is inlined where it
    // is passed, so it never escapes as a Proc.
    fn block_call(&mut self, site: CallSite<'_, '_>, block: &front::BlockPass<'_>) -> Option<Ty> {
        let CallSite {
            node,
            name,
            args,
            used,
            want,
            ..
        } = site;
        if let Some((class, decl)) = self.user_site(&site)? {
            return self.user_block_call(&site, class, decl, block);
        }
        if let (Some(io @ Ty::Instance(c, _)), "each_line") = (&site.receiver, name)
            && self.is_io(*c)
        {
            let io = io.clone();
            return self.each_line(node, io, args, block, used);
        }
        let receiver = site.receiver;
        let arg_tys = self.arg_types(args);
        let (recv, method) = match receiver.map(|r| (iterator(&r, name), r)) {
            Some((Some(m), r)) => (r, m),
            // Not two loops: the Range becomes an Array first, as `to_a`
            // would, and `each`'s value would be that copy, so it is unused.
            Some((None, Ty::Union(m)))
                if m.len() == 2
                    && let ints = Ty::Array(Box::new(Ty::Int))
                    && m.contains(&ints)
                    && m.contains(&Ty::Range(Box::new(Ty::Int)))
                    && let Some(method) = iterator(&ints, name)
                    && (method != MethodId::ARRAY_EACH || !used) =>
            {
                self.checked.table.union_iters.insert(NodeId::of(node));
                (ints, method)
            }
            Some((None, r)) => {
                let on = self.env.ruby_name(&r);
                if matches!(r, Ty::Union(_)) {
                    let msg = format!("a call on {on} cannot pass a block yet");
                    return self.error(node, msg);
                }
                return self.error(node, format!("`{name}` for {on} does not take a block"));
            }
            None => return self.error(node, format!("`{name}` does not take a block")),
        };
        let params: &[Ty] = match method {
            MethodId::INTEGER_UPTO | MethodId::RANGE_STEP => &[Ty::Int],
            MethodId::INTEGER_STEP => &[Ty::Int, Ty::Int],
            _ => &[],
        };
        if !self.args(node, name, args, arg_tys, params) {
            return None;
        }
        let yielded: SmallVec<[Ty; 2]> = match (&recv, method) {
            (Ty::Hash(kv), MethodId::HASH_EACH) => {
                // Not one parameter: Ruby would pass it the `[key, value]` pair.
                let msg = match block {
                    front::BlockPass::Literal(b) if front::block_params(b).len() == 1 => {
                        Some(format!("the block of `{name}` must take `|key, value|`"))
                    }
                    // Not `|key, value|`: a lambda is strict, so Ruby raises on two parameters
                    // and hands one the `[key, value]` pair.
                    front::BlockPass::Proc(_) => Some(format!(
                        "a lambda cannot be passed to `{name}` of a Hash yet"
                    )),
                    front::BlockPass::Symbol(_) => {
                        Some(format!("the block of `{name}` must take `|key, value|`"))
                    }
                    _ => None,
                };
                if let Some(msg) = msg {
                    return self.error(node, msg);
                }
                smallvec::smallvec![kv.0.clone(), kv.1.clone()]
            }
            (Ty::Hash(kv), MethodId::HASH_EACH_KEY) => smallvec::smallvec![kv.0.clone()],
            (Ty::Hash(kv), _) => smallvec::smallvec![kv.1.clone()],
            (Ty::Array(elem), MethodId::ARRAY_EACH_WITH_INDEX) => {
                smallvec::smallvec![(**elem).clone(), Ty::Int]
            }
            (Ty::Array(elem), _) => smallvec::smallvec![(**elem).clone()],
            _ => smallvec::smallvec![Ty::Int],
        };
        let wants_value = matches!(method, MethodId::ARRAY_MAP | MethodId::ARRAY_SELECT);
        // Not `T?` for a block value where `Array[T]` is wanted: `xs.map { |j| a[j] }`.
        let value_want = match (method, want) {
            (MethodId::ARRAY_MAP, Some(Ty::Array(e))) if !e.has_nil() => Some(&**e),
            _ => None,
        };
        let (value, breaks) =
            self.pass_block(node, name, block, &yielded, wants_value, value_want)?;
        let ret = match (method, value) {
            (MethodId::ARRAY_MAP, None) if used => {
                return self.error(node, "the block of `map` never gives a value");
            }
            (MethodId::ARRAY_MAP, Some(value)) if value.array_elem_kind().is_none() => {
                let msg = format!(
                    "`map` would build `Array[{}]`, which is not supported",
                    self.env.ruby_name(&value)
                );
                return self.error(node, msg);
            }
            (MethodId::ARRAY_MAP, Some(value)) => Ty::Array(Box::new(value)),
            (MethodId::ARRAY_SELECT, Some(value)) if value != Ty::Bool => {
                let msg = format!(
                    "the block of `{name}` must return bool, got {}",
                    self.env.ruby_name(&value)
                );
                return self.error(node, msg);
            }
            (MethodId::ARRAY_SELECT, _) if let Ty::Range(e) = &recv => Ty::Array(e.clone()),
            _ => recv,
        };
        let sig = self.sigs.get_all(params, &ret);
        if used && matches!(method, MethodId::RANGE_EACH | MethodId::RANGE_STEP) {
            self.checked.table.kept_ranges.insert(NodeId::of(node));
        }
        let ty = self.breaks(node, name, breaks, ret, used)?;
        let resolution = Resolution {
            method,
            overload: 0,
            sig,
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ty)
    }

    // Not a lookup by receiver type alone: inside a class, an implicit
    // receiver finds the class's methods before `Object`'s.
    // Not dispatched: the runtime prints an object nested in a container or
    // a union with the default form, so a user `inspect` there would be skipped.
    // Not an exception either: CRuby prints its message, the runtime its address.
    fn hides_user_inspect(&self, ty: &Ty, allow_instance: bool) -> bool {
        if allow_instance && let Ty::Instance(c, _) = ty {
            return self.env.class(*c).record.is_some()
                || self.env.class(*c).hash_record
                || (self.is_exception(*c) && self.user_decl(Some(ty), "inspect").is_none());
        }
        ty.members().iter().any(|m| match m {
            Ty::Instance(c, _) => {
                self.env.class(*c).record.is_some()
                    || self.env.class(*c).hash_record
                    || self.is_exception(*c)
                    || self.user_decl(Some(m), "inspect").is_some()
            }
            Ty::Array(e) => self.hides_user_inspect(e, false),
            Ty::Hash(kv) => self.hides_user_inspect(&kv.1, false),
            Ty::Tuple(ts) => ts.iter().any(|t| self.hides_user_inspect(t, false)),
            _ => false,
        })
    }

    fn user_decl(
        &self,
        receiver: Option<&Ty>,
        name: &str,
    ) -> Option<(Option<ClassId>, &'a MethodDecl)> {
        let env: &'a Env = self.env;
        match receiver {
            None => match self.class.and_then(|c| env.lookup(c, name)) {
                Some((c, m)) => Some((Some(c), m)),
                None => env.object_methods.get(name).map(|m| (None, m)),
            },
            Some(Ty::Instance(c, _)) => env.lookup(*c, name).map(|(c, m)| (Some(c), m)),
            Some(_) => None,
        }
    }

    // Not a lookup by name at run time: the Symbol, or each one its type
    // lists, names a method here, and the call branches on which it is.
    fn send(
        &mut self,
        node: &Node<'_>,
        via: &str,
        receiver: Option<Ty>,
        args: &[Node<'_>],
        used: bool,
    ) -> Option<Ty> {
        let Some((selector, args)) = args.split_first() else {
            return self.error(node, format!("`{via}` needs the name of a method"));
        };
        let ty = self.expr(selector, true)?;
        let names: Box<[Box<str>]> = match (&ty, selector.as_symbol_node()) {
            (_, Some(sym)) => Box::new([String::from_utf8_lossy(sym.unescaped()).into()]),
            (Ty::Symbols(names), None) => names.clone(),
            _ => {
                let msg = format!(
                    "C4: `{via}` needs a Symbol literal, or a value of a type such as `:a | :b`, got {}",
                    self.env.ruby_name(&ty)
                );
                return self.error(selector, msg);
            }
        };
        let env = self.env;
        let mut arms: Vec<SendArm> = Vec::with_capacity(names.len());
        let mut first: Option<(&str, Option<ClassId>, &MethodDecl)> = None;
        for name in &names {
            let Some((class, decl)) = self.user_decl(receiver.as_ref(), name) else {
                let msg = format!(
                    "`{via}` can only call a method this program defines yet, and `{name}` is not one"
                );
                return self.error(node, msg);
            };
            if decl.private && via == "public_send" {
                return self.error(node, format!("`public_send` cannot call private `{name}`"));
            }
            if decl.block.is_some() || !decl.type_params.is_empty() {
                let what = match decl.block {
                    Some(_) => "takes a block",
                    None => "is generic",
                };
                let msg = format!("`{name}` {what}, which `{via}` cannot call yet");
                return self.error(node, msg);
            }
            if let Some((a, c, f)) = first
                && (!f.same_params(decl)
                    || f.params != decl.params
                    || c.is_some() != class.is_some())
            {
                let msg = format!(
                    "`{a}` and `{name}` must take the same parameters for `{via}` to call either"
                );
                return self.error(node, msg);
            }
            first.get_or_insert((name, class, decl));
            if receiver.is_none() && class.is_some() {
                self.initialized(node, Use::Call(name))?;
            }
            let method = self.user_method(node, class, name, decl, used)?;
            let slot = match (class, &receiver) {
                (None, _) => None,
                (Some(_), Some(Ty::Instance(r, _))) => self.virtual_slot(node, *r, name)?,
                (Some(_), _) => {
                    let r = self
                        .class
                        .expect("an implicit call to a class's method is in it");
                    self.virtual_slot(node, r, name)?
                }
            };
            arms.push(SendArm {
                name: name.clone(),
                method,
                slot,
                ret: decl.sig.ret.clone(),
            });
        }
        let (name, _, decl) = first.expect("`send` names a method");
        let arg_tys = self.arg_types(args);
        if !self.user_args(node, name, args, arg_tys, decl) {
            return None;
        }
        let ret = env.union(arms.iter().map(|a| a.ret.clone()));
        if ret.untaggable() {
            let msg = format!(
                "`{via}` calls methods that return {}, which has no one type",
                env.ruby_name(&ret)
            );
            return self.error(node, msg);
        }
        let resolution = Resolution {
            method: arms[0].method,
            overload: 0,
            sig: Arc::new(FnSig {
                params: decl.sig.params.clone(),
                ret: ret.clone(),
            }),
            arms: None,
        };
        self.resolve(node, resolution);
        record(&mut self.checked.table.sends, node, arms.into());
        Some(ret)
    }

    // Not a lookup by name at run time: the Symbol names the method here,
    // and the Method is a closure whose function calls it on the receiver.
    fn method_object(
        &mut self,
        node: &Node<'_>,
        receiver: Option<Ty>,
        args: &[Node<'_>],
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let [arg] = args else {
            return self.error(node, "`method` takes the name of a method");
        };
        let Some(sym) = arg.as_symbol_node() else {
            let msg = "C4: `method` needs a Symbol literal";
            return self.error(arg, msg);
        };
        self.expr(arg, true)?;
        let name = String::from_utf8_lossy(sym.unescaped()).into_owned();
        let Some((class, decl)) = self.user_decl(receiver.as_ref(), &name) else {
            if let (Some(Ty::Array(elem)), "[]=") = (&receiver, &*name)
                && (elem.has_var() || elem.slot_repr().is_some())
            {
                let sig = FnSig {
                    params: vec![Ty::Int, (**elem).clone()],
                    ret: (**elem).clone(),
                };
                let target = MethodTarget {
                    method: MethodId::ARRAY_SET,
                    slot: None,
                };
                return Some(self.method_thunk(node, target, true, sig, want));
            }
            let msg = format!(
                "`method` can only take a method this program defines yet, and `{name}` is not one"
            );
            return self.error(node, msg);
        };
        let what = if decl.block.is_some() {
            Some("takes a block")
        } else if !decl.type_params.is_empty() {
            Some("is generic")
        } else if !decl.params.is_positional() {
            Some("takes optional or keyword parameters")
        } else {
            None
        };
        if let Some(what) = what {
            let msg = format!("`{name}` {what}, which a Method cannot call yet");
            return self.error(node, msg);
        }
        // Not `Use::Call`: the Method may run later, but `self` escapes now.
        if receiver.is_none() && class.is_some() {
            self.initialized(node, Use::SelfRef)?;
        }
        let method = self.user_method(node, class, &name, decl, false)?;
        let slot = match (class, &receiver) {
            (None, _) => None,
            (Some(_), Some(Ty::Instance(r, _))) => self.virtual_slot(node, *r, &name)?,
            (Some(_), _) => {
                let r = self
                    .class
                    .expect("an implicit call to a class's method is in it");
                self.virtual_slot(node, r, &name)?
            }
        };
        let sig = FnSig {
            params: decl.sig.params.clone(),
            ret: decl.sig.ret.clone(),
        };
        let target = MethodTarget { method, slot };
        Some(self.method_thunk(node, target, class.is_some(), sig, want))
    }

    // Not a thunk per site: equal ones differ in nothing the body reads.
    fn method_thunk(
        &mut self,
        node: &Node<'_>,
        target: MethodTarget,
        uses_self: bool,
        mut sig: FnSig,
        want: Option<&Ty>,
    ) -> Ty {
        // Not a wrapper around the Method: the thunk drops the result itself,
        // as a Proc returning void must.
        let void = |m: &Ty| matches!(m, Ty::Proc(w) if w.ret == Ty::Nil && w.params == sig.params);
        if sig.ret != Ty::Nil && want.is_some_and(|w| w.members().iter().any(void)) {
            sig.ret = Ty::Nil;
        }
        let owner = match (&self.method, &self.subst) {
            (Some(m), _) if !m.type_params.is_empty() => LambdaOwner::Generic,
            (_, Some((i, _))) => LambdaOwner::Instance(*i),
            _ => LambdaOwner::Main,
        };
        let id = NodeId::of(node);
        let target = Some(target);
        let lambdas = &mut self.checked.shared.lambdas;
        let same = lambdas.iter().position(|l| {
            l.target == target && l.owner == owner && l.uses_self == uses_self && l.sig == sig
        });
        if let Some(i) = same {
            self.checked.table.lambda_index.insert(id, i);
            return Ty::Proc(Arc::new(sig));
        }
        self.checked.table.lambda_index.insert(id, lambdas.len());
        lambdas.push(LambdaInfo {
            node: id,
            sig: sig.clone(),
            captures: Vec::new(),
            uses_self,
            owner,
            target,
        });
        Ty::Proc(Arc::new(sig))
    }

    fn user_site(
        &mut self,
        site: &CallSite<'_, '_>,
    ) -> Option<Option<(Option<ClassId>, &'a MethodDecl)>> {
        let Some((class, decl)) = self.user_decl(site.receiver.as_ref(), site.name) else {
            return Some(None);
        };
        if let (Some(c), true) = (
            class,
            decl.private && site.receiver.is_some() && !site.explicit_self,
        ) {
            let msg = format!(
                "private method `{}` called for {}",
                site.name,
                self.env.class(c).name
            );
            return self.error(site.node, msg);
        }
        if site.receiver.is_none() && class.is_some() {
            self.initialized(site.node, Use::Call(site.name))?;
        }
        Some(Some((class, decl)))
    }

    // Not a call: the callee is inlined with the block at every such call,
    // so the block never escapes and needs no closure.
    fn user_block_call(
        &mut self,
        site: &CallSite<'_, '_>,
        class: Option<ClassId>,
        decl: &MethodDecl,
        block: &front::BlockPass<'_>,
    ) -> Option<Ty> {
        let CallSite {
            node,
            name,
            args,
            used,
            ..
        } = site;
        let used = *used;
        let mut arg_tys = self.arg_types(args);
        if decl.block.is_none() {
            return self.error(node, format!("`{name}` does not take a block"));
        }
        let method = self.user_method(node, class, name, decl, used)?;
        let instance;
        let mut bound = None;
        let decl = if decl.type_params.is_empty() {
            decl
        } else if method.extern_index().is_some() {
            let msg = format!(
                "`{name}` is generic, takes a block and is defined in another file, which is not supported yet"
            );
            return self.error(node, msg);
        } else {
            let map = self.bind_args(decl, args, &mut arg_tys);
            let yields = decl.block.as_ref().expect("checked above");
            let params: Vec<Ty> = yields.sig.params.iter().map(|t| t.subst(&map)).collect();
            if params.iter().any(Ty::has_var) || !yields.sig.ret.subst(&map).has_var() {
                instance = self.generic_instance(node, name, class, decl, &map)?;
            } else {
                // Not checked against a type yet: the block's value binds
                // the parameters only its result names.
                let (value, breaks) = self.pass_block(node, name, block, &params, true, None)?;
                let mut map = map;
                if let Some(value) = &value {
                    unify(&yields.sig.ret, value, &mut map);
                }
                instance = self.generic_instance(node, name, class, decl, &map)?;
                bound = Some((value, breaks));
            }
            &instance
        };
        let yields = decl.block.clone().expect("checked above");
        if !self.user_args(node, name, args, arg_tys, decl) {
            return None;
        }
        if method.extern_index().is_some() {
            self.extern_block(node, name, block, &yields)?;
            let resolution = Resolution {
                method,
                overload: 0,
                sig: Arc::clone(&decl.sig),
                arms: None,
            };
            self.resolve(node, resolution);
            return Some(if used { decl.sig.ret.clone() } else { Ty::Nil });
        }
        let want = (!yields.void).then_some(&yields.sig.ret);
        let (value, breaks) = match bound {
            Some(b) => b,
            None => self.pass_block(node, name, block, &yields.sig.params, !yields.void, want)?,
        };
        // Not nil when the block never ends normally, as in `{ return 1 }`:
        // it gives no value to the method.
        if !yields.void
            && let Some(value) = value
            && !self.env.fits(&value, &yields.sig.ret)
        {
            let msg = format!(
                "the block of `{name}` must return {}, got {}",
                self.env.ruby_name(&yields.sig.ret),
                self.env.ruby_name(&value)
            );
            return self.error(node, msg);
        }
        let ty = self.breaks(node, name, breaks, decl.sig.ret.clone(), used)?;
        if let (Some(caller), Some(callee)) = (self.current, method.def_index()) {
            self.block_calls.push((caller, callee));
        }
        let resolution = Resolution {
            method,
            overload: 0,
            sig: Arc::clone(&decl.sig),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ty)
    }

    // Not inlined: another file's method takes the block as a closure, so
    // `break` and `return`, which leave the caller's method, cannot run in it.
    fn extern_block(
        &mut self,
        node: &Node<'_>,
        name: &str,
        block: &front::BlockPass<'_>,
        yields: &types::BlockSig,
    ) -> Option<()> {
        let sig = FnSig {
            params: yields.sig.params.clone(),
            ret: if yields.void {
                Ty::Nil
            } else {
                yields.sig.ret.clone()
            },
        };
        match block {
            front::BlockPass::Literal(b)
                if self
                    .captures
                    .closure_blocks
                    .contains(&NodeId::of(&b.as_node())) =>
            {
                if let Some(at) = b.body().and_then(|body| front::leaves_block(&body)) {
                    let msg = format!(
                        "`{name}` is defined in another file and runs its block as a \
                         closure, so the block cannot `break` or `return` yet"
                    );
                    return self.error(&at, msg);
                }
                let params = front::block_params(b);
                let want = Ty::Proc(Arc::new(sig));
                let at = b.as_node();
                self.closure_literal(&at, &params, b.body(), b.locals(), Some(&want), true)?;
                Some(())
            }
            front::BlockPass::Proc(e) => {
                let got = self.expr(e, true)?;
                if !matches!(&got, Ty::Proc(p) if **p == sig) {
                    let msg = format!(
                        "`&` needs {}, got {}",
                        self.env.ruby_name(&Ty::Proc(Arc::new(sig))),
                        self.env.ruby_name(&got)
                    );
                    return self.error(e, msg);
                }
                Some(())
            }
            _ => {
                let msg = format!(
                    "`{name}` is defined in another file, so its block must be \
                     `{{ ... }}` outside a class or module, or `&` and a lambda, yet"
                );
                self.error(node, msg)
            }
        }
    }

    fn yield_(
        &mut self,
        node: &Node<'_>,
        args: &[Node<'_>],
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let arg_tys = self.arg_types(args);
        let decl = self
            .method
            .as_ref()
            .expect("validated `yield` is inside a method");
        let Some(block) = decl.block.clone() else {
            let msg = format!(
                "`yield` needs a block in the method's declaration at {}",
                decl.site
            );
            return self.error(node, msg);
        };
        if !self.args(node, "yield", args, arg_tys, &block.sig.params) {
            return None;
        }
        if block.void && used && want != Some(&Ty::Nil) {
            return self.error(
                node,
                "the block returns void; the value of `yield` cannot be used",
            );
        }
        Some(block.sig.ret.clone())
    }

    // Not inlined forever: a method that passes a block to itself, directly
    // or through others, would need the block as a run-time value.
    fn recursive_blocks(&mut self) {
        let defs = self.checked.shared.defs.len();
        let mut edges: Vec<SmallVec<[usize; 2]>> = vec![SmallVec::new(); defs];
        for &(from, to) in &self.block_calls {
            edges[from].push(to);
        }
        for root in cyclic(&edges) {
            let msg = format!(
                "`{}` passes a block to itself; recursive methods with blocks are not supported yet",
                self.item_label(root)
            );
            let at = self.checked.shared.defs[root].node.start;
            self.diagnostics.push(self.unit.error_offset(at, msg));
        }
    }

    // Not a conversion of the value given: a lambda, a method or the outer
    // block runs as compiled, so it must take and give the exact types.
    fn pass_block(
        &mut self,
        node: &Node<'_>,
        name: &str,
        block: &front::BlockPass<'_>,
        yielded: &[Ty],
        used: bool,
        want: Option<&Ty>,
    ) -> Option<BlockOutcome> {
        let (takes, gives, what) = match block {
            front::BlockPass::Literal(b) => return self.block(node, name, b, yielded, used, want),
            front::BlockPass::Outer => {
                let decl = self
                    .method
                    .as_ref()
                    .expect("validated `&blk` is in a method");
                let yields = decl.block.clone().expect("checked `&blk` is declared");
                let gives = (!yields.void).then_some(yields.sig.ret.clone());
                (
                    Cow::Owned(yields.sig.params.clone()),
                    gives,
                    "the method's block",
                )
            }
            front::BlockPass::Proc(e) => match self.expr(e, true)? {
                Ty::Proc(sig) => (
                    Cow::Owned(sig.params.clone()),
                    Some(sig.ret.clone()),
                    "the lambda",
                ),
                t => {
                    let msg = format!("`&` needs a lambda, got {}", self.env.ruby_name(&t));
                    return self.error(e, msg);
                }
            },
            front::BlockPass::Symbol(e) => {
                let sym = e.as_symbol_node().expect("matched a Symbol");
                let method = String::from_utf8_lossy(sym.unescaped());
                let [recv] = yielded else {
                    let msg = format!(
                        "`&:{method}` takes one value, but `{name}` yields {}",
                        yielded.len()
                    );
                    return self.error(node, msg);
                };
                let unsupported = |cx: &mut Self| {
                    let msg = format!(
                        "`&:{method}` on {} is not supported yet",
                        cx.env.ruby_name(recv)
                    );
                    cx.error(e, msg)
                };
                if let Some(def) = (*recv == Ty::String)
                    .then(|| front::prelude_method(&method, false, 0, "String"))
                    .flatten()
                    .filter(|def| self.def_entry(None, def).is_some())
                {
                    let id = NodeId::of(e);
                    self.preset.insert(id, recv.clone());
                    let ty = self.call(e, def, None, (false, true, None), std::slice::from_ref(e));
                    self.preset.remove(&id);
                    let ty = ty?;
                    self.checked.table.symbol_preludes.insert(id);
                    self.checked.table.node_types.remove(&id);
                    record(&mut self.checked.table.node_types, e, ty.clone());
                    return Some((used.then_some(ty), Vec::new()));
                }
                if crate::mir::lowers_from_receiver(recv, None) {
                    return unsupported(self);
                }
                let ty = self.call(e, &method, Some(recv.clone()), (false, true, None), &[])?;
                let resolved = self.checked.table.calls[&NodeId::of(e)].method;
                if crate::mir::lowers_from_receiver(recv, Some(resolved)) {
                    return unsupported(self);
                }
                record(&mut self.checked.table.node_types, e, ty.clone());
                (Cow::Borrowed(yielded), Some(ty), "the method")
            }
        };
        if takes != yielded {
            let tys = |cx: &Self, ts: &[Ty]| {
                let names: Vec<String> = ts.iter().map(|t| cx.env.ruby_name(t)).collect();
                format!("({})", names.join(", "))
            };
            let msg = format!(
                "{what} takes {}, but `{name}` yields {}",
                tys(self, &takes),
                tys(self, yielded)
            );
            return self.error(node, msg);
        }
        let gives = gives.filter(|_| used);
        if used && gives.is_none() {
            let msg = format!("{what} returns void, but `{name}` needs its value");
            return self.error(node, msg);
        }
        if let (Some(w), Some(g)) = (want, &gives)
            && w != g
        {
            let msg = format!(
                "the block of `{name}` must return {}, got {}",
                self.env.ruby_name(w),
                self.env.ruby_name(g)
            );
            return self.error(node, msg);
        }
        Some((gives, Vec::new()))
    }

    // Not definitely assigned after the block: it may run zero times.
    // Not independent of `Scan` in `check/init.rs`, which repeats this for
    // ivars across calls: keep the two in sync.
    fn block(
        &mut self,
        node: &Node<'_>,
        name: &str,
        block: &ruby_prism::BlockNode<'_>,
        yielded: &[Ty],
        used: bool,
        want: Option<&Ty>,
    ) -> Option<BlockOutcome> {
        let params = front::block_params(block);
        // Not one parameter for a yielded tuple: like a proc, a block with
        // several parameters takes it apart.
        let splat;
        let yielded = match yielded {
            [t @ Ty::Tuple(ts)] if params.len() > 1 => {
                self.checked
                    .table
                    .splats
                    .insert(NodeId::of(&block.as_node()), t.clone());
                splat = ts.clone();
                &splat[..]
            }
            // Not an arity error: Ruby takes a yielded Array apart, with nil
            // for each parameter past its end.
            [t @ Ty::Array(e)] if params.len() > 1 => {
                self.checked
                    .table
                    .splats
                    .insert(NodeId::of(&block.as_node()), t.clone());
                splat = vec![elem_or_nil(e); params.len()].into();
                &splat[..]
            }
            _ => yielded,
        };
        if params.len() > yielded.len() {
            let values = if yielded.len() == 1 {
                "value"
            } else {
                "values"
            };
            let name = name.strip_prefix("__kernel_").unwrap_or(name);
            let msg = format!(
                "`{name}` yields {} {values}, but the block takes {} parameters",
                yielded.len(),
                params.len()
            );
            return self.error(node, msg);
        }
        // Not narrowed inside or after: the block may run many times or never.
        if let Some(body) = front::block_body(block) {
            self.forget_local_writes(&body);
        }
        let narrow = self.locals.narrow.clone();
        // Not narrowed inside: the callee may assign an ivar before it yields.
        // Not a clobber: nothing ran yet, so an enclosing block keeps its narrows.
        self.drop_ivar_narrows();
        let clobbers = self.locals.ivar_clobbers;
        let shadowed = self.enter_block(block);
        let (entry, reachable) = (self.snapshot(), self.reachable);
        for (p, ty) in params.iter().zip(yielded) {
            let name = match shadowed.iter().find(|(n, _)| **n == **p) {
                Some((n, _)) => Rc::clone(n),
                None => Rc::from(*p),
            };
            self.declare_param(&block.as_node(), &name, ty.clone());
        }
        self.jumps.push(Jumps {
            block: true,
            ..Jumps::default()
        });
        if matches!(name, "map" | "new") && want.is_some_and(|w| !w.has_nil()) {
            if let Some(body) = front::block_body(block) {
                self.read_as_elem(&body);
            }
        }
        let ty = self.body(front::block_body(block), used, want);
        let jumps = self.jumps.pop().expect("pushed above");
        let reached = std::mem::replace(&mut self.reachable, reachable);
        self.restore(entry);
        self.leave_block(shadowed);
        self.locals.narrow = narrow;
        if self.locals.ivar_clobbers != clobbers {
            self.forget_ivar_narrows();
        }
        let ty = ty?;
        let mut value = reached.then_some(ty);
        for JumpOut {
            at,
            ty: t,
            value: v,
        } in jumps.nexts.iter().filter(|_| used)
        {
            let env = self.env;
            let shortcut =
                want.filter(|w| env.fits(t, w) && value.as_ref().is_none_or(|c| env.fits(c, w)));
            if let Some(w) = shortcut {
                if let Some(v) = v.filter(|_| t != w) {
                    self.widen(v, w.clone());
                }
                value = Some(w.clone());
                continue;
            }
            match &value {
                None => value = Some(t.clone()),
                Some(v) if v == t => {}
                Some(v) => {
                    let msg = format!(
                        "`next` gives {}, but the block gives {}",
                        self.env.ruby_name(t),
                        self.env.ruby_name(v)
                    );
                    self.diagnostics.push(self.unit.error_offset(*at, msg));
                    return None;
                }
            }
        }
        Some((value, jumps.breaks))
    }

    // Not an error on a `break` of another type: the call's value becomes
    // a union, unless that union cannot be tagged (two Arrays, or a Float).
    fn breaks(
        &mut self,
        node: &Node<'_>,
        name: &str,
        breaks: Vec<JumpOut>,
        ret: Ty,
        used: bool,
    ) -> Option<Ty> {
        if breaks.is_empty() {
            return Some(ret);
        }
        record(&mut self.checked.table.breaks, node, used);
        if !used {
            return Some(ret);
        }
        let joined = self
            .env
            .union(breaks.iter().map(|b| b.ty.clone()).chain([ret.clone()]));
        if joined.untaggable() {
            let clashing: Vec<_> = breaks
                .iter()
                .filter(|b| b.ty != ret && self.env.union([b.ty.clone(), ret.clone()]).untaggable())
                .collect();
            for JumpOut { at, ty, .. } in clashing {
                let msg = format!(
                    "`break` gives {}, but `{name}` returns {}",
                    self.env.ruby_name(ty),
                    self.env.ruby_name(&ret)
                );
                self.diagnostics.push(self.unit.error_offset(*at, msg));
            }
            return None;
        }
        for JumpOut { ty, value, .. } in &breaks {
            if let Some(v) = value.filter(|_| ty != &joined) {
                self.widen(v, joined.clone());
            }
        }
        Some(joined)
    }

    fn jump(&mut self, node: &Node<'_>) -> Option<Ty> {
        let is_next = node.as_next_node().is_some();
        let word = if is_next { "next" } else { "break" };
        let in_block = self
            .jumps
            .last()
            .expect("Prism rejects `next` and `break` outside loops and blocks")
            .block;
        let (ty, value) = match front::jump_value(node) {
            Some(_) if !in_block => {
                return self.error(node, format!("`{word}` in a loop takes no value"));
            }
            Some(v) => (self.expr(&v, true)?, Some(NodeId::of(&innermost(v)))),
            None => (Ty::Nil, None),
        };
        let at = node.location().start();
        let jumps = self.jumps.last_mut().expect("checked above");
        let list = if is_next {
            &mut jumps.nexts
        } else {
            &mut jumps.breaks
        };
        list.push(JumpOut { at, ty, value });
        self.reachable = false;
        Some(Ty::Nil)
    }

    // Not a closure over narrowed types: the lambda may run after its
    // captured locals change, so inside it they hold their declared types.
    fn lambda(
        &mut self,
        node: &Node<'_>,
        lambda: &ruby_prism::LambdaNode<'_>,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let params = front::lambda_params(lambda);
        self.closure_literal(node, &params, lambda.body(), lambda.locals(), want, false)
    }

    fn closure_literal(
        &mut self,
        node: &Node<'_>,
        params: &[&[u8]],
        body: Option<Node<'_>>,
        locals: ruby_prism::ConstantList<'_>,
        want: Option<&Ty>,
        block: bool,
    ) -> Option<Ty> {
        let wanted = want.and_then(|w| {
            (w.members().iter()).find_map(|m| match m {
                Ty::Proc(sig) => Some((**sig).clone()),
                _ => None,
            })
        });
        let sig = match wanted {
            Some(sig) if sig.params.len() == params.len() => Some(sig),
            Some(sig) => {
                let msg = format!(
                    "the lambda takes {} parameter{}, but `{}` takes {}",
                    params.len(),
                    if params.len() == 1 { "" } else { "s" },
                    self.env.ruby_name(&Ty::Proc(Arc::new(sig.clone()))),
                    sig.params.len()
                );
                return self.error(node, msg);
            }
            None if params.is_empty() => None,
            None => {
                let msg = "cannot infer the parameter types of a lambda; annotate it, as in `f = ->(x) { x * 2 } #: ^(Integer) -> Integer`";
                return self.error(node, msg);
            }
        };
        let id = NodeId::of(node);
        let uses_self = self.class.is_some() && self.captures.self_users.contains(&id);
        if uses_self {
            self.initialized(node, Use::SelfRef)?;
        }
        // Not ivar narrows too: the body does not run here.
        if let Some(b) = &body {
            self.forget_local_writes(b);
        }
        let narrow = std::mem::take(&mut self.locals.narrow);
        let shadowed = self.enter_scope(node, locals);
        let (entry, reachable) = (self.snapshot(), self.reachable);
        self.reachable = true;
        let param_tys = sig.as_ref().map_or_else(Vec::new, |s| s.params.clone());
        for (p, ty) in params.iter().zip(&param_tys) {
            self.declare_param(node, &Rc::from(*p), ty.clone());
        }
        let ret = sig.as_ref().map(|s| s.ret.clone());
        let void = ret.as_ref().is_some_and(|r| *r == Ty::Nil);
        let decl = MethodDecl::new(
            FnSig {
                params: param_tys.clone(),
                ret: ret.clone().unwrap_or(Ty::Nil),
            },
            types::Params {
                required: params.len(),
                optional: 0,
                keywords: Rc::from([]),
            },
            void,
            None,
            false,
            Rc::from("its type"),
        );
        let top_lambda = !block && self.method.is_none();
        let method = self.method.replace(decl);
        let nested = self.in_top_lambda || top_lambda;
        let in_top_lambda = std::mem::replace(&mut self.in_top_lambda, nested);
        let in_init = std::mem::replace(&mut self.in_init, false);
        let inferring = std::mem::replace(&mut self.inferring, sig.is_none());
        let jumps = std::mem::take(&mut self.jumps);
        let want_ret = ret.as_ref().filter(|_| !void);
        let shadows = params.iter().any(|n| self.block_param == Some(*n));
        let blk = if shadows {
            self.block_param.take()
        } else {
            None
        };
        if block {
            self.jumps.push(Jumps {
                block: true,
                ..Jumps::default()
            });
        }
        let ty = self.body(body, !void, want_ret);
        let nexts = match block {
            true => self.jumps.pop().expect("pushed above").nexts,
            false => Vec::new(),
        };
        if shadows {
            self.block_param = blk;
        }
        self.jumps = jumps;
        self.inferring = inferring;
        self.in_init = in_init;
        self.in_top_lambda = in_top_lambda;
        self.method = method;
        let reached = std::mem::replace(&mut self.reachable, reachable);
        self.restore(entry);
        self.leave_block(shadowed);
        self.locals.narrow = narrow;
        let ty = ty?;
        for JumpOut { at, ty: t, .. } in nexts.iter().filter(|_| !void) {
            let want = &sig.as_ref().expect("a block has its signature").ret;
            if t != want {
                let msg = format!(
                    "`next` gives {}, but the block must give {}",
                    self.env.ruby_name(t),
                    self.env.ruby_name(want)
                );
                self.diagnostics.push(self.unit.error_offset(*at, msg));
                return None;
            }
        }
        let sig = match sig {
            Some(sig) if void || !reached || ty == sig.ret => sig,
            Some(sig) => {
                let msg = format!(
                    "the lambda must return {}, got {}",
                    self.env.ruby_name(&sig.ret),
                    self.env.ruby_name(&ty)
                );
                return self.error(node, msg);
            }
            None => FnSig {
                params: Vec::new(),
                ret: if reached { ty } else { Ty::Nil },
            },
        };
        let owner = match (&self.method, &self.subst) {
            (Some(m), _) if !m.type_params.is_empty() => LambdaOwner::Generic,
            (_, Some((i, _))) => LambdaOwner::Instance(*i),
            _ => LambdaOwner::Main,
        };
        // Not taken: each instance of a generic method checks the literal again.
        let captured = match owner {
            LambdaOwner::Main => self.captures.lambdas.remove(&id),
            _ => self.captures.lambdas.get(&id).cloned(),
        }
        .unwrap_or_default();
        for (name, owner) in &captured {
            let i = self.locals.index[name];
            let ty = self.locals.types[i]
                .clone()
                .expect("a captured local has a type");
            let cells = self.checked.table.cells.entry(*owner).or_default();
            if !cells.iter().any(|(n, _)| n == name) {
                cells.push((Rc::clone(name), ty));
            }
        }
        let lambdas = &mut self.checked.shared.lambdas;
        self.checked.table.lambda_index.insert(id, lambdas.len());
        lambdas.push(LambdaInfo {
            node: id,
            sig: sig.clone(),
            captures: captured.into_iter().map(|(n, _)| n).collect(),
            uses_self,
            owner,
            target: None,
        });
        Some(Ty::Proc(Arc::new(sig)))
    }

    fn enter_block(&mut self, block: &ruby_prism::BlockNode<'_>) -> Shadowed {
        self.enter_scope(&block.as_node(), block.locals())
    }

    fn scope(&self) -> NodeId {
        *self.scopes.last().expect("the program scope is never left")
    }

    // Not the clause's `$!` inside: a block or lambda may run outside it.
    fn enter_scope(&mut self, node: &Node<'_>, locals: ruby_prism::ConstantList<'_>) -> Shadowed {
        self.scopes.push(NodeId::of(node));
        let handling = self.handling.take();
        self.handlings.push(handling);
        locals
            .iter()
            .map(|l| {
                let name: Rc<[u8]> = Rc::from(l.as_slice());
                let prev = self.locals.index.remove(&name);
                (name, prev)
            })
            .collect()
    }

    fn leave_block(&mut self, shadowed: Shadowed) {
        self.scopes.pop();
        self.handling = self.handlings.pop().expect("pushed on entry");
        for (name, prev) in shadowed.into_iter().rev() {
            match prev {
                Some(i) => self.locals.index.insert(name, i),
                None => self.locals.index.remove(&name),
            };
        }
    }

    fn args(
        &mut self,
        node: &Node<'_>,
        name: &str,
        args: &[Node<'_>],
        arg_tys: SmallVec<[Option<Ty>; 1]>,
        params: &[Ty],
    ) -> bool {
        if let (_, Some(kw)) = front::split_args(args) {
            let msg = format!("`{name}` does not take keyword arguments");
            return self.error::<()>(&kw.as_node(), msg).is_some();
        }
        if args.len() != params.len() {
            let msg = format!(
                "wrong number of arguments to `{name}` (given {}, expected {})",
                args.len(),
                params.len()
            );
            return self.error::<()>(node, msg).is_some();
        }
        self.arg_fit(node, name, args, arg_tys, params)
    }

    fn user_args(
        &mut self,
        node: &Node<'_>,
        name: &str,
        args: &[Node<'_>],
        mut arg_tys: SmallVec<[Option<Ty>; 1]>,
        decl: &MethodDecl,
    ) -> bool {
        let (positional, kw) = front::split_args(args);
        let (shape, params) = (&decl.params, &decl.sig.params);
        let most = shape.required + shape.optional;
        let counted = (shape.required..=most).contains(&positional.len());
        if !counted {
            let expected = if shape.optional == 0 {
                most.to_string()
            } else {
                format!("{}..{most}", shape.required)
            };
            let msg = format!(
                "wrong number of arguments to `{name}` (given {}, expected {expected})",
                positional.len()
            );
            self.error::<()>(node, msg);
        }
        arg_tys.truncate(positional.len());
        let n = if counted { positional.len() } else { 0 };
        let mut ok = counted && self.arg_fit(node, name, positional, arg_tys, &params[..n]);
        let mut slots: SmallVec<[Option<u32>; 4]> = (0..n as u32).map(Some).collect();
        slots.resize(shape.len(), None);
        let pairs = kw.map(|kw| front::keyword_args(&kw)).unwrap_or_default();
        for (next, (key, value)) in (n as u32..).zip(&pairs) {
            let label = String::from_utf8_lossy(key);
            let Some(i) = shape.keyword(key) else {
                let msg = format!("`{name}` has no keyword `{label}:`");
                self.error::<()>(value, msg);
                ok = false;
                continue;
            };
            if slots[i].replace(next).is_some() {
                self.error::<()>(value, format!("keyword `{label}:` is given twice"));
                ok = false;
                continue;
            }
            if !counted {
                continue;
            }
            let got = match self.keyword_tys.remove(&NodeId::of(value)) {
                Some(got) => SmallVec::from_buf([got]),
                None => self.arg_types(std::slice::from_ref(value)),
            };
            let arg = std::slice::from_ref(value);
            ok &= self.arg_fit(node, name, arg, got, std::slice::from_ref(&params[i]));
        }
        let base = shape.required + shape.optional;
        for (k, keyword) in shape.keywords.iter().enumerate() {
            if counted && keyword.required && slots[base + k].is_none() {
                let msg = format!("`{name}` needs keyword `{}:`", keyword.name);
                self.error::<()>(node, msg);
                ok = false;
            }
        }
        if ok && !shape.is_positional() {
            record(
                &mut self.checked.table.bindings,
                node,
                slots
                    .into_iter()
                    .map(|s| s.map_or(Fill::Default, Fill::Arg))
                    .collect(),
            );
        }
        ok
    }

    fn arg_fit(
        &mut self,
        node: &Node<'_>,
        name: &str,
        args: &[Node<'_>],
        arg_tys: SmallVec<[Option<Ty>; 1]>,
        params: &[Ty],
    ) -> bool {
        let mut ok = true;
        for (i, ((arg, got), want)) in args.iter().zip(arg_tys).zip(params).enumerate() {
            let got = match got {
                None if needs_want(arg) || is_hash_literal(arg) => self.expr_want(arg, want),
                Some(got) => self.refit(arg, got, want),
                None => None,
            };
            match got {
                Some(got) if &got == want => {}
                Some(got) if self.env.fits(&got, want) => self.coerce(arg, want.clone()),
                Some(got) if self.array_eq_operand(node, &got, want, name) => {}
                Some(got) if self.element_operand(node, arg, &got, want, name) => {}
                Some(got) if self.nil_operand(node, (i, arg), &got, want, name) => {}
                Some(got) if self.elem_hint(node, arg, &got, want) => {}
                Some(got) => {
                    if matches!(literal_want(arg, want), Ty::Array(_)) {
                        self.used_as_array(&got);
                    }
                    let mut msg = format!(
                        "type mismatch: `{name}` expects {}, got {}",
                        self.env.ruby_name(want),
                        self.env.ruby_name(&got)
                    );
                    if let Ty::Proc(g) = &got
                        && g.ret != Ty::Nil
                        && want.members().iter().any(
                            |m| matches!(m, Ty::Proc(w) if w.ret == Ty::Nil && w.params == g.params),
                        )
                    {
                        msg.push_str(
                            "; a Method becomes a void Proc only where it is written, \
                             so pass `method(:name)` directly or wrap it in a lambda",
                        );
                    }
                    self.error::<()>(arg, msg);
                    ok = false;
                }
                None => ok = false,
            }
        }
        ok
    }

    // Not read like `fetch` or checked: `==` and `!=` on an Array answer for a
    // nil argument, as in CRuby.
    fn array_eq_operand(&self, call: &Node<'_>, got: &Ty, want: &Ty, name: &str) -> bool {
        // Not the receiver node itself: parentheses have no type of their own.
        let recv = call
            .as_call_node()
            .and_then(|c| c.receiver())
            .map(last_in_parens)
            .and_then(|r| self.checked.table.node_types.get(&NodeId::of(&r)));
        matches!(name, "==" | "!=")
            && matches!(want, Ty::Array(_))
            && recv.is_some_and(|r| &without_nil(r) == want)
            && got.has_nil()
            && &without_nil(got) == want
    }

    // Not `T?` for `a[i]` or `h[k]` where a `T` is needed: it reads like
    // `fetch`, so a missing element raises instead of giving nil.
    fn element_as_t(
        &mut self,
        node: &Node<'_>,
        nil: impl FnOnce() -> Option<(usize, Cow<'static, str>)>,
    ) -> Option<Ty> {
        let id = NodeId::of(node);
        let r = self.checked.table.calls.get(&id)?;
        let fetch = match r.method {
            MethodId::ARRAY_AT => MethodId::ARRAY_FETCH,
            MethodId::STRING_GETBYTE => MethodId::STRING_GETBYTE_FETCH,
            MethodId::HASH_AT => MethodId::HASH_FETCH,
            // Not a `fetch` call: `first` and `last` take no index.
            MethodId::ARRAY_FIRST | MethodId::ARRAY_LAST => r.method,
            _ => return self.fetch_like(node, nil()),
        };
        if !r.sig.ret.has_nil() {
            return None;
        }
        let recv = node.as_call_node()?.receiver()?;
        let elem_has_nil = match self.checked.table.node_types.get(&NodeId::of(&recv))? {
            Ty::String => false,
            Ty::Array(elem) => elem.has_nil(),
            Ty::Hash(kv) => kv.1.has_nil(),
            _ => return None,
        };
        // Not stripped when the element holds nil itself: that nil is a value.
        if elem_has_nil {
            return None;
        }
        let old = Arc::clone(&r.sig);
        let t = without_nil(&old.ret);
        let sig = self.sigs.get_all(&old.params, &t);
        let table = &mut self.checked.table;
        let r = table.calls.get_mut(&id).expect("read above");
        (r.method, r.overload, r.sig) = (fetch, 0, sig);
        table.node_types.insert(id, t.clone());
        if let Some((kind, msg)) = nil() {
            table.nil_uses.insert(id, (kind, msg));
        }
        Some(t)
    }

    // Not CRuby's nil from `a[i, n]` past the end: where a `T` is needed it
    // raises like `a[i]` does.
    fn fetch_like(
        &mut self,
        node: &Node<'_>,
        nil: Option<(usize, Cow<'static, str>)>,
    ) -> Option<Ty> {
        let ty = self
            .checked
            .table
            .node_types
            .get(&NodeId::of(node))?
            .clone();
        if !ty.has_nil() || !self.is_slice_read(node) {
            return None;
        }
        let msg = Cow::Borrowed("start index outside of array bounds");
        let nil = nil.unwrap_or((pleon_abi::exc::KIND_INDEX, msg));
        Some(self.nil_check(node, &ty, nil))
    }

    fn is_slice_read(&self, node: &Node<'_>) -> bool {
        self.checked.table.prelude_calls.contains(&NodeId::of(node))
            && node.as_call_node().is_some_and(|c| {
                matches!(c.name().as_slice(), b"[]" | b"slice" | b"slice!")
                    && front::arg_values(&c).count() == 2
            })
    }

    fn is_end_read(&self, node: &Node<'_>) -> bool {
        let method = self.checked.table.calls.get(&NodeId::of(node));
        method.is_some_and(|r| matches!(r.method, MethodId::ARRAY_FIRST | MethodId::ARRAY_LAST))
            || self.is_slice_read(node)
    }

    // Only built-in methods run, so none can rebind the array.
    fn pure_int(&self, e: &Node<'_>) -> bool {
        if e.as_integer_node().is_some() {
            return true;
        }
        let leaf = (e.as_local_variable_read_node().map(|r| r.name()))
            .or_else(|| e.as_constant_read_node().map(|r| r.name()))
            .or_else(|| e.as_instance_variable_read_node().map(|r| r.name()));
        if let Some(name) = leaf {
            let name = name.as_slice();
            return match self.locals.index.get(name) {
                Some(&i) => {
                    let ty = self.view(e, i).or(self.locals.types[i].as_ref());
                    ty == Some(&Ty::Int)
                }
                None => (self.literals.get(name)).is_some_and(|l| l.ty() == Ty::Int),
            };
        }
        if let Some(p) = e.as_parentheses_node() {
            return front::inner(&p).is_some_and(|i| self.pure_int(&i));
        }
        let Some(c) = e.as_call_node() else {
            return false;
        };
        let ops = matches!(
            c.name().as_slice(),
            b"+" | b"-" | b"*" | b"/" | b"%" | b"&" | b"|" | b"^" | b"<<" | b">>" | b"-@" | b"~"
        );
        ops && c.block().is_none()
            && c.receiver().is_some_and(|r| self.pure_int(&r))
            && front::arg_values(&c).all(|a| self.pure_int(&a))
    }

    fn read_as_elem(&mut self, node: &Node<'_>) {
        let arms = |cx: &mut Self, s: Option<ruby_prism::StatementsNode<'_>>| {
            if let Some(last) = s.and_then(|s| s.body().iter().last()) {
                cx.read_as_elem(&last);
            }
        };
        if let Some(s) = node.as_statements_node() {
            arms(self, Some(s));
        } else if let Some(p) = node.as_parentheses_node() {
            if let Some(b) = p.body() {
                self.read_as_elem(&b);
            }
        } else if let Some(i) = node.as_if_node() {
            arms(self, i.statements());
            if let Some(next) = i.subsequent() {
                self.read_as_elem(&next);
            }
        } else if let Some(u) = node.as_unless_node() {
            arms(self, u.statements());
            arms(self, u.else_clause().and_then(|e| e.statements()));
        } else if let Some(e) = node.as_else_node() {
            arms(self, e.statements());
        } else if let Some(c) = node.as_call_node()
            && matches!(
                c.name().as_slice(),
                b"[]" | b"slice" | b"slice!" | b"first" | b"last"
            )
        {
            self.elem_reads.insert(NodeId::of(node));
        }
    }

    fn element_receiver(&mut self, recv: &Node<'_>, ty: Ty, name: &str) -> Ty {
        if (recv.as_instance_variable_read_node().is_some()
            || (self.checked.table.rechecks).contains_key(&NodeId::of(recv)))
            && !nil_responds(name)
            && !is_nil_method(name)
        {
            record(&mut self.checked.table.ivar_receivers, recv, Rc::from(name));
        }
        if !ty.has_nil() || matches!(ty, Ty::Nil) || is_nil_method(name) {
            return ty;
        }
        // Not CRuby's error for `& | ^`: NilClass has them, so CRuby gives a bool.
        let nil = || {
            (!matches!(name, "&" | "|" | "^")).then(|| {
                let msg = format!("undefined method '{name}' for nil");
                (pleon_abi::exc::KIND_NO_METHOD, Cow::Owned(msg))
            })
        };
        // Not `first` or `a[i, n]` for a method nil has: CRuby's nil answers it.
        if !(nil_responds(name) && self.is_end_read(recv))
            && let Some(t) = self.element_as_t(recv, nil)
        {
            return t;
        }
        // Not checked for a method nil has: CRuby calls it on nil and goes on.
        if nil_responds(name) {
            return ty;
        }
        let msg = format!("undefined method '{name}' for nil");
        self.nil_check(recv, &ty, (pleon_abi::exc::KIND_NO_METHOD, msg.into()))
    }

    fn nil_narrows_to(&self, ty: &Ty, want: &Ty) -> bool {
        ty.has_nil()
            && !matches!(ty, Ty::Nil)
            && !want.has_nil()
            && self.env.fits(&without_nil(ty), want)
    }

    fn elem_hint(&mut self, call: &Node<'_>, arg: &Node<'_>, got: &Ty, want: &Ty) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        if let (Ty::Hash(g), Ty::Hash(w)) = (got, want) {
            let key = local_name(arg).and_then(|n| self.pending_key(n));
            let Some(key) = key.filter(|k| self.pending_hashes.contains(k)) else {
                return false;
            };
            if **g == (Ty::Nil, Ty::Nil) && !self.hash_hints.contains_key(&key) {
                let (k, v) = (**w).clone();
                self.hash_hints.insert(key, (Some(k), Some(v)));
                self.hinted = true;
                self.widenings += 1;
            }
            return true;
        }
        let (name, elem) = match (got, want) {
            (Ty::Array(g), Ty::Array(w)) if **g == Ty::Nil => (local_name(arg), &**w),
            (_, Ty::Nil) => {
                let recv = call.as_call_node().and_then(|c| c.receiver());
                (recv.and_then(|r| local_name(&r)), got)
            }
            _ => return false,
        };
        let Some(key) = name.and_then(|n| self.pending_key(n)) else {
            return false;
        };
        if holds_placeholder(elem) {
            return true;
        }
        if self.pending_hashes.contains(&key) {
            return self.hash_hint(call, arg, key, elem.clone(), want);
        }
        if self.elem_hints.contains_key(&key) {
            return true;
        }
        // Not `T?` from `a[i]` or `h[k]`: the Array would then never fit an
        // `Array[T]` it is assigned to, so the read raises like `fetch`.
        let mut elem = elem.clone();
        if matches!(want, Ty::Nil) && elem.has_nil() {
            if let Some(t) = self.element_as_t(arg, || None) {
                elem = t;
            }
        }
        self.give_elem_hint(key, elem);
        true
    }

    fn hash_hint(
        &mut self,
        call: &Node<'_>,
        arg: &Node<'_>,
        key: (NodeId, Rc<[u8]>),
        mut got: Ty,
        want: &Ty,
    ) -> bool {
        let Some(call) = call.as_call_node() else {
            return true;
        };
        let at = front::arg_values(&call).position(|a| NodeId::of(&a) == NodeId::of(arg));
        let value = match (call.name().as_slice(), at) {
            (b"[]=" | b"store", Some(0)) => false,
            (b"[]=" | b"store", Some(1)) => true,
            (
                b"[]" | b"fetch" | b"key?" | b"has_key?" | b"include?" | b"member?" | b"delete",
                Some(0),
            ) => false,
            _ => return true,
        };
        if matches!(want, Ty::Nil) && got.has_nil() {
            if let Some(t) = self.element_as_t(arg, || None) {
                got = t;
            }
        }
        self.give_hash_part(key, value, got);
        true
    }

    fn pending_key(&self, name: Rc<[u8]>) -> Option<(NodeId, Rc<[u8]>)> {
        let &i = self.locals.index.get(&name)?;
        let key = (self.locals.owners[i], name);
        self.pending.contains(&key).then_some(key)
    }

    fn give_elem_hint(&mut self, key: (NodeId, Rc<[u8]>), elem: Ty) {
        if let std::collections::hash_map::Entry::Vacant(v) = self.elem_hints.entry(key) {
            v.insert(elem);
            self.hinted = true;
            self.widenings += 1;
        }
    }

    // Not CRuby's behavior: it returns the nil, but the RBS says it never does.
    fn nil_return(&mut self, value: &Node<'_>, ty: Ty, decl: &MethodDecl) -> Ty {
        let want = &decl.sig.ret;
        if !self.nil_narrows_to(&ty, want) {
            return ty;
        }
        let msg = format!(
            "`{}` must return {}, got nil",
            self.method_name,
            self.env.ruby_name(want)
        );
        let nil = (pleon_abi::exc::KIND_TYPE, Cow::Owned(msg));
        self.nil_value(value, ty, want, &Some(nil))
    }

    fn nil_value(
        &mut self,
        value: &Node<'_>,
        ty: Ty,
        want: &Ty,
        nil: &Option<(usize, Cow<'static, str>)>,
    ) -> Ty {
        if !self.nil_narrows_to(&ty, want) {
            return ty;
        }
        if is_branching(value) {
            return match self.nil_arms(value, want, nil) {
                true => want.clone(),
                false => ty,
            };
        }
        // Not a nil check on the read's `T?`: the element goes out as is, so
        // no box is made for a check that only unboxes it again.
        let t = match (self.element_as_t(value, || nil.clone()), nil) {
            (Some(t), _) => t,
            (None, Some(nil)) => self.nil_check(value, &ty, nil.clone()),
            (None, None) => return ty,
        };
        if &t != want {
            self.coerce(value, want.clone());
        }
        want.clone()
    }

    // Not one check on the joined `T?`: each arm's value is checked where it
    // is made, so an arm that is already `T` pays nothing.
    fn nil_arms(
        &mut self,
        node: &Node<'_>,
        want: &Ty,
        nil: &Option<(usize, Cow<'static, str>)>,
    ) -> bool {
        let (arms, levels) = branch_arms(node);
        let covered = node.as_case_node().is_some_and(|c| {
            (c.conditions().iter().last()).is_some_and(|w| self.skipped.contains(&NodeId::of(&w)))
        });
        let count = arms.len();
        // Not an arm when dropped: it was not checked and never runs.
        let table = &self.checked.table;
        let dead_then = table.dead_thens.contains(&NodeId::of(node));
        let dead_else = table.dead_elses.contains(&NodeId::of(node));
        // Not the same order: an `unless` lists the arm for a false condition first.
        let (dead_first, dead_second) = match node.as_unless_node() {
            Some(_) => (dead_else, dead_then),
            None => (dead_then, dead_else),
        };
        for (i, arm) in arms.into_iter().enumerate() {
            if i == 0 && dead_first || i == 1 && dead_second {
                continue;
            }
            let Some(a) = arm else {
                if covered && i + 1 == count {
                    continue;
                }
                return false;
            };
            let id = NodeId::of(&a);
            if is_branching(&a) {
                if !self.nil_arms(&a, want, nil) {
                    return false;
                }
                continue;
            }
            let table = &mut self.checked.table;
            let Some(t) = table.node_types.get(&id) else {
                // Not every arm without a type is unreachable: a parenthesized
                // one has none either.
                if self.skipped.contains(&id) {
                    continue;
                }
                return false;
            };
            let same = t == want;
            let t = (!same).then(|| t.clone());
            table.coercions.remove(&id);
            let Some(t) = t else { continue };
            match t.has_nil() {
                true if self.nil_narrows_to(&t, want) => {
                    if &self.nil_value(&a, t, want, nil) != want {
                        return false;
                    }
                }
                false if self.env.fits(&t, want) => self.coerce(&a, want.clone()),
                _ => return false,
            }
        }
        for id in levels {
            self.checked.table.coercions.remove(&id);
            self.checked.table.node_types.insert(id, want.clone());
        }
        true
    }

    fn nil_check(&mut self, node: &Node<'_>, ty: &Ty, nil: (usize, Cow<'static, str>)) -> Ty {
        let t = without_nil(ty);
        let table = &mut self.checked.table;
        table.nil_checks.insert(NodeId::of(node), (t.clone(), nil));
        t
    }

    fn element_operand(
        &mut self,
        call: &Node<'_>,
        arg: &Node<'_>,
        got: &Ty,
        want: &Ty,
        name: &str,
    ) -> bool {
        if !got.has_nil() || want.has_nil() || !self.env.fits(&without_nil(got), want) {
            return false;
        }
        let recv = call
            .as_call_node()
            .and_then(|c| c.receiver())
            .and_then(|r| self.checked.table.node_types.get(&NodeId::of(&r)));
        // Not CRuby's error for a user-defined operator or any other callee: it
        // passes or stores the nil and fails later, if at all, so the read
        // raises IndexError or KeyError like `fetch`.
        let nil = operand_nil_error(recv, name);
        // Not IndexError from `first` or `a[i, n]` given to a built-in: the
        // caller's check raises what CRuby does on the nil.
        // An operator write such as `x += a.first` is no call node here.
        let builtin = call.as_call_node().is_none_or(|c| match c.receiver() {
            // Not the receiver node itself: parentheses have no type of their own.
            Some(r) => (self.checked.table.node_types)
                .get(&NodeId::of(&last_in_parens(r)))
                .is_some_and(|r| !matches!(without_nil(r), Ty::Instance(..))),
            None => self.user_decl(None, name).is_none(),
        });
        if nil.is_none() && builtin && self.is_end_read(arg) {
            return false;
        }
        let Some(t) = self.element_as_t(arg, || nil.map(|(k, m)| (k, Cow::Borrowed(m)))) else {
            return false;
        };
        if &t != want {
            self.coerce(arg, want.clone());
        }
        true
    }

    fn nil_operand_error(
        &self,
        recv: Option<&Ty>,
        i: usize,
        name: &str,
        want: &Ty,
    ) -> (usize, Cow<'static, str>) {
        let index = i == 0 && matches!(recv, Some(Ty::Array(_))) && matches!(name, "[]" | "[]=");
        if index {
            let msg = Cow::Borrowed("no implicit conversion from nil to integer");
            (pleon_abi::exc::KIND_TYPE, msg)
        } else if let Some((kind, msg)) = operand_nil_error(recv, name) {
            (kind, Cow::Borrowed(msg))
        } else {
            let want = self.env.ruby_name(want);
            let msg = format!("`{name}` expects {want}, got nil");
            (pleon_abi::exc::KIND_TYPE, Cow::Owned(msg))
        }
    }

    // Not CRuby's behavior for a callee other than a core operator: CRuby
    // passes the nil on, but the callee's RBS says it never gets one.
    fn nil_operand(
        &mut self,
        call: &Node<'_>,
        (i, arg): (usize, &Node<'_>),
        got: &Ty,
        want: &Ty,
        name: &str,
    ) -> bool {
        if !self.nil_narrows_to(got, want) {
            return false;
        }
        let recv = call
            .as_call_node()
            .and_then(|c| c.receiver())
            .and_then(|r| self.checked.table.node_types.get(&NodeId::of(&r)));
        let nil = self.nil_operand_error(recv, i, name, want);
        let t = self.nil_check(arg, got, nil);
        if &t != want {
            self.coerce(arg, want.clone());
        }
        true
    }

    // Not a Hash built first: `merge(k: v)` stores each pair into the copy.
    fn merge_keywords(
        &mut self,
        node: &Node<'_>,
        hash: &Ty,
        (k, v): (&Ty, &Ty),
        kw: &KeywordHashNode<'_>,
    ) -> Option<Ty> {
        let mut ok = true;
        let mut params = Vec::new();
        for element in &kw.elements() {
            let assoc = element.as_assoc_node().expect("validated keyword");
            let (name, value) = front::keyword_arg(&element).expect("validated keyword");
            // Not typed as a node: the key of `z:` shares its location with
            // the value, which is the one that gets a type.
            let implicit = assoc.value().as_implicit_node().is_some();
            if implicit && !self.env.fits(&Ty::Symbol, k) {
                let msg = format!(
                    "`merge` with `{}:` needs Symbol keys, got {}",
                    String::from_utf8_lossy(name),
                    self.env.ruby_name(k)
                );
                return self.error(&value, msg);
            }
            let key = (!implicit).then(|| assoc.key());
            for (arg, want) in key.into_iter().map(|a| (a, k)).chain([(value, v)]) {
                let args = std::slice::from_ref(&arg);
                let tys = self.arg_types(args);
                ok &= self.arg_fit(node, "merge", args, tys, std::slice::from_ref(want));
            }
            params.push(v.clone());
        }
        if !ok {
            return None;
        }
        let resolution = Resolution {
            method: MethodId::HASH_MERGE,
            overload: 0,
            sig: Arc::new(FnSig {
                params,
                ret: hash.clone(),
            }),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(hash.clone())
    }

    // Not checked yet for an empty `[]` or a lambda: its type comes from the
    // parameter it fills, which is known only once the call resolves.
    fn arg_types(&mut self, args: &[Node<'_>]) -> SmallVec<[Option<Ty>; 1]> {
        args.iter()
            .map(|a| {
                if needs_want(a) || is_hash_literal(a) || a.as_keyword_hash_node().is_some() {
                    None
                } else {
                    self.expr(a, true)
                }
            })
            .collect()
    }

    fn raised_types(&mut self, args: &[Node<'_>]) -> SmallVec<[Option<Ty>; 1]> {
        let mut tys = self.arg_types(args);
        for (arg, got) in args.iter().zip(&mut tys) {
            self.own_type(arg, got);
        }
        tys
    }

    fn own_type(&mut self, arg: &Node<'_>, got: &mut Option<Ty>) {
        if got.is_none() && is_frozen_hash(arg) {
            *got = self.expr(arg, true);
        }
    }

    // Not an error yet: the unit is checked again with this method's
    // literals of that tuple type as Arrays, as CRuby makes them.
    fn used_as_array(&mut self, ty: &Ty) {
        if !matches!(ty, Ty::Tuple(_)) {
            return;
        }
        for (id, method, t) in &self.inferred {
            if t == ty && *method == self.current && !self.forced.contains(id) {
                self.requests.insert(*id);
            }
        }
    }

    // Not checked again for any argument: only a literal of literals, whose
    // check records nothing but its types, can become the wanted tuple.
    // Not the element error when the literal fits `want` neither: the
    // mismatch names the parameter's type, which the element error does not.
    fn refit(&mut self, arg: &Node<'_>, got: Ty, want: &Ty) -> Option<Ty> {
        // Not `Symbol` for a literal outside the wanted set: the mismatch
        // then names the literal.
        if let (Ty::Symbol, Some(sym)) = (&got, arg.as_symbol_node())
            && want.members().iter().any(|m| matches!(m, Ty::Symbols(_)))
        {
            let name = String::from_utf8_lossy(sym.unescaped());
            let ty = Ty::Symbols(Box::new([name.into()]));
            (self.checked.table.node_types).insert(NodeId::of(arg), ty.clone());
            return Some(ty);
        }
        let target = literal_want(arg, want);
        // Not checked again: the source is read once, so the copy's recorded
        // type and signature are widened in place.
        if let (Ty::Array(e), Ty::Array(_), Some(a)) = (&got, target, arg.as_array_node())
            && a.elements()
                .iter()
                .next()
                .is_some_and(|e| e.as_splat_node().is_some())
        {
            let wide = Ty::Array(Box::new(self.splat_widen((**e).clone(), Some(target))));
            if wide != got {
                let id = NodeId::of(arg);
                self.checked.table.node_types.insert(id, wide.clone());
                if let Some(r) = self.checked.table.calls.get_mut(&id) {
                    let ret = wide.clone();
                    r.sig = Arc::new(FnSig {
                        params: vec![],
                        ret,
                    });
                }
            }
            return Some(wide);
        }
        let fits = match (&got, target) {
            (Ty::Array(_), Ty::Tuple(ts)) => {
                (arg.as_array_node()).is_some_and(|a| a.elements().len() == ts.len())
            }
            (Ty::Array(_) | Ty::Tuple(_), Ty::Array(_)) => arg.as_array_node().is_some(),
            (Ty::Hash(_), Ty::Hash(_)) => arg.as_hash_node().is_some(),
            _ => false,
        };
        if !fits || &got == target || !literal_of_literals(arg) {
            return Some(got);
        }
        unrecord_literal(&mut self.checked.table, arg);
        let errors = self.diagnostics.len();
        let ty = self.expr_want(arg, target);
        if ty.is_none() && !self.env.fits(&got, want) {
            self.diagnostics.truncate(errors);
            return Some(got);
        }
        ty
    }

    fn expr_want(&mut self, node: &Node<'_>, want: &Ty) -> Option<Ty> {
        self.expr_as(node, true, Some(want))
    }

    // Whether `e` has the type its siblings set in `slot`, or the wanted one.
    fn sibling(
        &mut self,
        e: &Node<'_>,
        slot: &mut Option<Ty>,
        want: Option<&Ty>,
        what: &str,
    ) -> bool {
        let ty = match want.or(slot.as_ref()) {
            Some(w) => self.expr_want(e, w),
            None => self.expr(e, true),
        };
        self.join_sibling(e, ty, slot, what)
    }

    fn join_sibling(
        &mut self,
        e: &Node<'_>,
        ty: Option<Ty>,
        slot: &mut Option<Ty>,
        what: &str,
    ) -> bool {
        match (ty, &*slot) {
            (None, _) => false,
            (Some(t), None) => {
                *slot = Some(t);
                true
            }
            (Some(t), Some(first)) if &t == first => true,
            (Some(t), Some(first)) => {
                let msg = format!(
                    "{what} must share one type: {} and {}",
                    self.env.ruby_name(first),
                    self.env.ruby_name(&t)
                );
                self.error::<()>(e, msg).is_some()
            }
        }
    }

    fn mixed_hash_values(&mut self, values: &[(Node<'_>, Ty)]) -> Option<Ty> {
        let first = &values[0].1;
        let (e, t) = (values.iter())
            .find(|(_, t)| t != first)
            .expect("values of two types");
        let msg = format!(
            "hash values must share one type: {} and {}",
            self.env.ruby_name(first),
            self.env.ruby_name(t)
        );
        self.error(e, msg)
    }

    // Not any key order: the slots follow the declared order, which a Hash's
    // insertion order must match.
    fn record_literal(
        &mut self,
        node: &Node<'_>,
        hash: &ruby_prism::HashNode<'_>,
        c: ClassId,
    ) -> Option<Ty> {
        let env = self.env;
        let ivars = &env.class(c).ivars;
        let ty = Ty::Instance(c, Box::new([]));
        let elements: SmallVec<[Node<'_>; 4]> = hash.elements().iter().collect();
        let mut ok = elements.len() == ivars.len();
        for (e, ivar) in elements.iter().zip(ivars) {
            let assoc = e.as_assoc_node().expect("validated hash element");
            let key = assoc.key();
            let named = key
                .as_symbol_node()
                .is_some_and(|s| ivar.name[1..] == *s.unescaped());
            if !named {
                ok = false;
                break;
            }
            let v = front::assoc_value(&assoc);
            match self.expr_want(&v, &ivar.ty) {
                Some(t) if t == ivar.ty => {}
                Some(t) => {
                    let msg = format!(
                        "type mismatch: `{}` must be {}, got {}",
                        String::from_utf8_lossy(&ivar.name[1..]),
                        env.ruby_name(&ivar.ty),
                        env.ruby_name(&t)
                    );
                    self.error::<()>(&v, msg);
                    return None;
                }
                None => return None,
            }
        }
        if !ok {
            let msg = format!(
                "type mismatch: expected {}, got a Hash with other keys; write the keys in the declared order",
                env.ruby_name(&ty)
            );
            return self.error(node, msg);
        }
        self.record_new(node, c);
        Some(ty)
    }

    fn record_new(&mut self, node: &Node<'_>, c: ClassId) {
        let decl = self.env.class(c);
        let info = NewInfo {
            class_id: decl.runtime_id,
            size: decl.size,
            pointers: decl.pointers.clone(),
            holes: std::sync::Arc::from([]),
            class: c,
            init: None,
            core_init: None,
        };
        let offsets = (decl.ivars.iter())
            .map(|i| (i.offset.expect("a record field has a slot"), i.ty.clone()))
            .collect();
        (self.checked.table.hash_records).insert(NodeId::of(node), (info, offsets));
    }

    // Not a Hash lookup: the key is a literal, so it names a field statically.
    fn record_call(
        &mut self,
        node: &Node<'_>,
        c: ClassId,
        name: &str,
        args: &[Node<'_>],
        arg_tys: &[Option<Ty>],
    ) -> Option<Ty> {
        let env = self.env;
        let record = Ty::Instance(c, Box::new([]));
        let Some(key) = args.first() else {
            return self.error(node, format!("`{name}` takes a key"));
        };
        let field = key
            .as_symbol_node()
            .and_then(|s| (env.class(c).ivars.iter()).find(|i| i.name[1..] == *s.unescaped()));
        let Some(field) = field else {
            let msg = format!(
                "a key of {} must be one of its Symbol literals",
                env.ruby_name(&record)
            );
            return self.error(key, msg);
        };
        let offset = field.offset.expect("a record field has a slot");
        let slot = field.ty.clone();
        let (method, ret) = match (name, args) {
            ("[]", [_]) => (MethodId::RECORD_GET, slot.clone()),
            ("[]=", [_, value]) => {
                let got = match arg_tys.get(1).cloned().flatten() {
                    Some(got) => self.refit(value, got, &slot)?,
                    None => self.expr_want(value, &slot)?,
                };
                let got = self.nil_value(value, got, &slot, &None);
                if !env.fits(&got, &slot) {
                    let msg = format!(
                        "type mismatch: `{}` of {} holds {}, got {}",
                        String::from_utf8_lossy(&field.name[1..]),
                        env.ruby_name(&record),
                        env.ruby_name(&slot),
                        env.ruby_name(&got)
                    );
                    return self.error(value, msg);
                }
                if got != slot {
                    self.coerce(value, slot.clone());
                }
                (MethodId::RECORD_SET, slot.clone())
            }
            _ => {
                let msg = format!("undefined method `{name}` for {}", env.ruby_name(&record));
                return self.error(node, msg);
            }
        };
        self.checked
            .table
            .record_fields
            .insert(NodeId::of(node), offset);
        let params = match method {
            MethodId::RECORD_SET => vec![Ty::Symbol, slot],
            _ => vec![Ty::Symbol],
        };
        let sig = Arc::new(FnSig {
            params,
            ret: ret.clone(),
        });
        let resolution = Resolution {
            method,
            overload: 0,
            sig,
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    // Not any union with a record: one that also takes a Hash keeps the
    // literal a Hash.
    fn record_want(&self, want: &Ty) -> Option<ClassId> {
        let is_record = |t: &Ty| match t {
            &Ty::Instance(c, _) if self.env.class(c).hash_record => Some(c),
            _ => None,
        };
        let Ty::Union(members) = want else {
            return is_record(want);
        };
        if members.iter().any(|m| matches!(m, Ty::Hash(_))) {
            return None;
        }
        let mut records = members.iter().filter_map(is_record);
        match (records.next(), records.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }

    fn hash(
        &mut self,
        node: &Node<'_>,
        hash: &ruby_prism::HashNode<'_>,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        if let Some(c) = want.and_then(|w| self.record_want(w)) {
            return self.record_literal(node, hash, c);
        }
        let (want_key, want_value) = match want {
            Some(Ty::Hash(kv)) => (Some(&kv.0), Some(&kv.1)),
            _ => (None, None),
        };
        let (mut key, mut value) = (None, None);
        let mut ok = true;
        // Not an error yet when values differ: with Symbol literal keys they
        // may be a record the signatures declare.
        let mut names: Option<Vec<Rc<str>>> = want_value.is_none().then(Vec::new);
        let mut values: Vec<(Node<'_>, Ty)> = Vec::new();
        let mut mixed = false;
        for e in &hash.elements() {
            let assoc = e.as_assoc_node().expect("validated hash element");
            let (k, v) = (assoc.key(), front::assoc_value(&assoc));
            match (&mut names, k.as_symbol_node()) {
                (Some(n), Some(sym)) => n.push(String::from_utf8_lossy(sym.unescaped()).into()),
                _ => names = None,
            }
            // Not typed as a node: the key of `{x:}` shares its location with
            // the value, which is the one that gets a type.
            if assoc.value().as_implicit_node().is_some() {
                let sym = k.as_symbol_node().expect("a shorthand key");
                let ty = symbol_literal(&sym, want_key.or(key.as_ref()));
                ok &= self.join_sibling(&k, Some(ty), &mut key, "hash keys");
            } else {
                ok &= self.sibling(&k, &mut key, want_key, "hash keys");
            }
            if names.is_none() || !ok {
                if mixed {
                    return self.mixed_hash_values(&values);
                }
                ok &= self.sibling(&v, &mut value, want_value, "hash values");
                continue;
            }
            let ty = match want_value.or(value.as_ref()) {
                Some(w) => self.expr_want(&v, w),
                None => self.expr(&v, true),
            };
            let Some(ty) = ty else {
                ok = false;
                continue;
            };
            match &value {
                None => value = Some(ty.clone()),
                Some(first) if *first == ty => {}
                Some(_) => mixed = true,
            }
            values.push((v, ty));
        }
        if !ok {
            return None;
        }
        if mixed {
            let names = names.expect("mixed values are kept only with Symbol keys");
            let fields: Vec<(Rc<str>, Ty)> = names
                .into_iter()
                .zip(values.iter().map(|(_, t)| t.clone()))
                .collect();
            return match self.env.record_class(&fields) {
                Some(c) => {
                    self.record_new(node, c);
                    Some(Ty::Instance(c, Box::new([])))
                }
                _ => self.mixed_hash_values(&values),
            };
        }
        match (key, value) {
            (Some(k), Some(v)) => match Ty::hash(k, v) {
                Ok(ty) => Some(ty),
                Err(ty) => {
                    let msg = format!("`{}` is not supported", self.env.ruby_name(&ty));
                    self.error(node, msg)
                }
            },
            _ => match want {
                Some(ty @ Ty::Hash(_)) => Some(ty.clone()),
                Some(ty) => {
                    let msg = format!("type mismatch: expected {}, got a Hash", self.env.ruby_name(ty));
                    self.error(node, msg)
                }
                None => self.error(
                    node,
                    "cannot infer the key and value types of `{}`; annotate it, as in `h = {} #: Hash[Symbol, Integer]`",
                ),
            },
        }
    }

    // Not a general splat: `[*a]` alone copies an Array or a Range, which
    // is all the element types allow without a union.
    fn splat_copy(
        &mut self,
        node: &Node<'_>,
        splat: &ruby_prism::SplatNode<'_>,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let source = splat.expression().expect("validated splat operand");
        let ty = self.expr(&source, true)?;
        let lone = match &ty {
            Ty::Union(m) => self.splat_union(m),
            _ => None,
        };
        let method = match &ty {
            Ty::Array(_) => MethodId::ARRAY_DUP,
            Ty::Range(_) => MethodId::RANGE_TO_A,
            Ty::Union(_) if lone.is_some() => MethodId::ARRAY_DUP,
            t => {
                let on = self.env.ruby_name(t);
                return self.error(
                    &source,
                    format!("`*` in an array literal takes an Array or a Range, got {on}"),
                );
            }
        };
        // Not a copy of the same type only: a fresh Array may take the wider
        // union wanted, whose words its elements already are.
        let ret = match (&ty, lone) {
            (_, Some(elem)) => {
                self.checked.table.splat_unions.insert(NodeId::of(node));
                Ty::Array(Box::new(self.splat_widen(elem, want)))
            }
            (Ty::Array(e), _) => Ty::Array(Box::new(self.splat_widen((**e).clone(), want))),
            (Ty::Range(e), _) => Ty::Array(e.clone()),
            (t, _) => t.clone(),
        };
        let resolution = Resolution {
            method,
            overload: 0,
            sig: Arc::new(FnSig {
                params: vec![],
                ret: ret.clone(),
            }),
            arms: None,
        };
        self.resolve(node, resolution);
        Some(ret)
    }

    fn splat_widen(&self, elem: Ty, want: Option<&Ty>) -> Ty {
        match want {
            Some(Ty::Array(w))
                if matches!((&elem, &**w), (Ty::Union(_), Ty::Union(_)))
                    && elem.value_repr() == Some(crate::types::Repr::Tagged)
                    && w.value_repr() == Some(crate::types::Repr::Tagged)
                    && self.env.fits(&elem, w) =>
            {
                (**w).clone()
            }
            _ => elem,
        }
    }

    // Not a plain copy for `Array[E] | S`: any other value becomes the one
    // element, so each other member must fit E.
    fn splat_union(&self, m: &[Ty]) -> Option<Ty> {
        let mut arrays = m.iter().filter_map(|t| match t {
            Ty::Array(e) => Some(&**e),
            _ => None,
        });
        let elem = arrays.next()?;
        let lone = |t: &Ty| {
            matches!(t, Ty::Array(_))
                || !matches!(t, Ty::Range(_) | Ty::Tuple(_) | Ty::Hash(_) | Ty::Nil)
                    && !matches!(t, Ty::Instance(c, _) if self.env.class(*c).hash_record)
                    && self.env.fits(t, elem)
        };
        (arrays.next().is_none() && m.iter().all(lone)).then(|| elem.clone())
    }

    fn array(
        &mut self,
        node: &Node<'_>,
        array: &ruby_prism::ArrayNode<'_>,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let elements: SmallVec<[Node<'_>; 4]> = array.elements().iter().collect();
        if let Some(splat) = elements.first().and_then(|e| e.as_splat_node()) {
            return self.splat_copy(node, &splat, want);
        }
        if let Some(Ty::Tuple(_)) = want {
            return self.tuple_of(node, &elements, want);
        }
        let want_elem = match want {
            Some(Ty::Array(elem)) => Some(&**elem),
            _ => None,
        };
        let mut elem: Option<Ty> = None;
        let mut tys: SmallVec<[Option<Ty>; 4]> = SmallVec::new();
        if want_elem.is_some_and(|w| !w.has_nil()) {
            for e in &elements {
                self.read_as_elem(e);
            }
        }
        for e in &elements {
            // Not only the outer type: `[[1], []]` types the empty one by its
            // sibling. Not every element: `[[1, :a], [2, 3]]` holds two tuples.
            let sibling = elem.as_ref().filter(|_| needs_want(e));
            let ty = match want_elem.or(sibling) {
                Some(w) => self.expr_want(e, w),
                None => self.expr(e, true),
            };
            if elem.is_none() {
                elem.clone_from(&ty);
            }
            tys.push(ty);
        }
        let tys: SmallVec<[Ty; 4]> = tys.into_iter().collect::<Option<_>>()?;
        let first = tys.first().cloned();
        if let Some(i) = tys.iter().position(|t| Some(t) != first.as_ref()) {
            // Not an error without an expected Array: values of several types
            // side by side are a tuple (decided Nov 3).
            // Not a tuple when it cannot hold the values but an Array can (`["a", nil]`).
            if want_elem.is_none() {
                let id = NodeId::of(node);
                let elem = self.env.union(tys.iter().cloned());
                let array = elem.array_elem_kind().is_some() && !elem.untaggable();
                let tuple = tys
                    .iter()
                    .all(|t| t.array_elem_kind().is_some() && !t.untaggable());
                if !self.forced.contains(&id) && (tuple || !array) {
                    let ty = self.tuple_ty(node, tys.into_iter().collect())?;
                    self.inferred.push((id, self.current, ty.clone()));
                    return Some(ty);
                }
                if array {
                    for (e, t) in elements.iter().zip(&tys) {
                        if t != &elem {
                            self.coerce(e, elem.clone());
                        }
                    }
                    return Some(Ty::Array(Box::new(elem)));
                }
            }
            let msg = format!(
                "array elements must share one type: {} and {}",
                self.env.ruby_name(first.as_ref().expect("an element")),
                self.env.ruby_name(&tys[i])
            );
            return self.error(&elements[i], msg);
        }
        match elem {
            Some(t) if t.array_elem_kind().is_none() => {
                let msg = format!("`Array[{}]` is not supported", self.env.ruby_name(&t));
                self.error(node, msg)
            }
            Some(t) => Some(Ty::Array(Box::new(t))),
            None => match want {
                Some(ty @ Ty::Array(_)) => Some(ty.clone()),
                Some(ty) => {
                    let msg = format!(
                        "type mismatch: expected {}, got an Array",
                        self.env.ruby_name(ty)
                    );
                    self.error(node, msg)
                }
                None => self.error(
                    node,
                    "cannot infer the element type of `[]`; annotate it, as in `x = [] #: Array[Integer]`",
                ),
            },
        }
    }

    // A tuple of these values, each checked against its slot of `want`.
    fn tuple_of(
        &mut self,
        node: &Node<'_>,
        elements: &[Node<'_>],
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let slots = match want {
            Some(Ty::Tuple(ts)) if ts.len() == elements.len() => Some(&ts[..]),
            Some(w @ Ty::Tuple(_)) => {
                let msg = format!(
                    "type mismatch: expected {}, got {} values",
                    self.env.ruby_name(w),
                    elements.len()
                );
                return self.error(node, msg);
            }
            _ => None,
        };
        let mut tys = Vec::with_capacity(elements.len());
        let mut ok = true;
        for (i, e) in elements.iter().enumerate() {
            let ty = match slots {
                Some(ts) => {
                    let got =
                        (self.expr_want(e, &ts[i])).map(|t| self.nil_value(e, t, &ts[i], &None));
                    match got {
                        Some(got) if got == ts[i] => Some(got),
                        Some(got) => {
                            let msg = format!(
                                "type mismatch: element {i} must be {}, got {}",
                                self.env.ruby_name(&ts[i]),
                                self.env.ruby_name(&got)
                            );
                            self.error(e, msg)
                        }
                        None => None,
                    }
                }
                None => self.expr(e, true),
            };
            match ty {
                Some(t) => tys.push(t),
                None => ok = false,
            }
        }
        if !ok {
            return None;
        }
        self.tuple_ty(node, tys.into_boxed_slice())
    }

    fn tuple_ty(&mut self, node: &Node<'_>, elems: Box<[Ty]>) -> Option<Ty> {
        let ty = Ty::Tuple(elems);
        let Ty::Tuple(elems) = &ty else {
            unreachable!("built above")
        };
        if elems
            .iter()
            .any(|e| e.array_elem_kind().is_none() || e.untaggable())
        {
            let msg = format!("`{}` is not supported", self.env.ruby_name(&ty));
            return self.error(node, msg);
        }
        Some(ty)
    }

    fn annotation(&self, text: &str) -> Result<Ty, String> {
        let Some(index) = self.current else {
            return types::annotation(self.env, &[], &self.nesting, text);
        };
        let params = &self.checked.shared.defs[index].decl.type_params;
        let vars: Vec<_> = (params.iter())
            .map(|&v| (Rc::clone(&self.env.ty_vars[v.0 as usize]), v))
            .collect();
        let ty = types::annotation(self.env, &vars, &self.nesting, text)?;
        Ok(match &self.subst {
            Some((_, args)) => ty.subst(
                &params
                    .iter()
                    .copied()
                    .zip(args.iter().cloned())
                    .collect::<Vec<_>>(),
            ),
            None => ty,
        })
    }

    fn local_write(&mut self, node: &Node<'_>, name: &[u8], value: Node<'_>) -> Option<Ty> {
        if self.fetch_locals.contains(name)
            && value
                .as_call_node()
                .is_some_and(|c| c.name().as_slice() == b"[]")
        {
            self.elem_reads.insert(NodeId::of(&value));
        }
        let annotated = match self.unit.annotation(node.location().end()) {
            Some((text, at)) => match self.annotation(text) {
                Ok(ty) => Some(ty),
                Err(msg) => {
                    self.diagnostics.push(self.unit.error_offset(at, msg));
                    return None;
                }
            },
            None => None,
        };
        let held = match self.locals.index.get(name) {
            Some(&i) => self.locals.types[i].clone(),
            None if self.widened.is_empty() => None,
            None => self.widened_local(name),
        };
        let empty = held.is_none() && annotated.is_none() && is_empty_list(&value);
        let key = (empty && value.as_hash_node().is_none())
            .then(|| (self.scope(), Rc::<[u8]>::from(name)));
        let held = match key.as_ref().and_then(|k| self.elem_hints.get(k)) {
            Some(e) => Some(Ty::Array(Box::new(e.clone()))),
            None => held,
        };
        let hash_key = (held.is_none() && annotated.is_none() && is_empty_hash(&value))
            .then(|| (self.scope(), Rc::<[u8]>::from(name)));
        let held = match hash_key.as_ref().and_then(|k| self.hash_hints.get(k)) {
            Some((Some(k), Some(v))) => match Ty::hash(k.clone(), v.clone()) {
                Ok(ty) => Some(ty),
                // Not checked again: those parts never make a Hash.
                Err(ty) => {
                    let msg = format!("`{}` is not supported", self.env.ruby_name(&ty));
                    return self.error(node, msg);
                }
            },
            _ => held,
        };
        // Not checked as a `{}` yet: a later write or lookup gives its key and
        // value types, and the unit is checked again with them.
        if let Some(hash_key) = hash_key.filter(|_| held.is_none()) {
            self.pending.insert(hash_key.clone());
            self.pending_hashes.insert(hash_key);
            let ty = Ty::Hash(Box::new((Ty::Nil, Ty::Nil)));
            return self.assign(node, name, Some(ty));
        }
        let declares = !self.locals.index.contains_key(name);
        // Not `held.is_none()`: a widened local first written in a loop is
        // lifted too.
        let lift = (declares && annotated.is_none())
            .then(|| self.lifting_position(name))
            .flatten();
        let mut ty = match annotated.as_ref().or(held.as_ref()) {
            Some(want) => self.expr_want(&value, want),
            None => self.expr(&value, true),
        };
        // Not an error yet: a later write or argument may give the element
        // type, and the unit is checked again with it.
        if let Some(key) = key.filter(|_| held.is_none() && ty.is_none()) {
            self.pending.insert(key);
            ty = Some(Ty::Array(Box::new(Ty::Nil)));
        }
        let mut ty = match (lift, ty) {
            (Some(at), Some(t)) => {
                let nilable = self.env.union([t.clone(), Ty::Nil]);
                if nilable.untaggable() {
                    Some(t)
                } else {
                    if nilable != t {
                        self.coerce(&value, nilable.clone());
                    }
                    self.lifting[at].declared = Some((usize::MAX, nilable.clone()));
                    Some(nilable)
                }
            }
            (_, ty) => ty,
        };
        if let (Some(want), Some(got)) = (&annotated, &ty) {
            if want != got {
                let msg = format!(
                    "`{}` is annotated as {}, got {}",
                    String::from_utf8_lossy(name),
                    self.env.ruby_name(want),
                    self.env.ruby_name(got)
                );
                return self.error(node, msg);
            }
        }
        // Not an error on an undeclared local that holds other values too: the
        // annotation is the type of this value alone.
        if let (Some(got), Some(&i)) = (&annotated, self.locals.index.get(name))
            && !self.locals.fixed[i]
            && let Some(held) = self.locals.types[i].clone()
            && *got != held
            && self.env.fits(got, &held)
        {
            self.coerce(&value, held.clone());
            ty = Some(held);
        }
        let held = self.write_local(node, name, ty, annotated.is_some())?;
        if declares && annotated.is_some() {
            self.locals.fixed[self.locals.index[name]] = true;
        }
        if let Some(Lift {
            declared: Some((i, _)),
            ..
        }) = self.lifting.iter_mut().find(|l| &*l.name == name)
        {
            *i = self.locals.index[name];
        }
        // The value's own type, before it widened to the local's.
        let value = self
            .checked
            .table
            .node_types
            .get(&NodeId::of(&innermost(value)));
        if let Some(v) = value.filter(|v| **v != held) {
            let (i, v) = (self.locals.index[name], v.clone());
            self.narrow_written(i, v);
        }
        Some(held)
    }

    // Not a Tuple yet: targets get the values one by one, so a literal list
    // on the right needs no array.
    fn multi_write(
        &mut self,
        node: &Node<'_>,
        w: &ruby_prism::MultiWriteNode<'_>,
        used: bool,
    ) -> Option<Ty> {
        let targets = front::Targets::of_write(w);
        self.target_receivers(&targets)?;
        let value = w.value();
        let (src, ty) = match front::literal_list(&value) {
            Some(list) => {
                if used {
                    return self.error(
                        node,
                        "the value of a multiple assignment from a list is not supported yet",
                    );
                }
                (self.list_src(&targets, &list)?, Ty::Nil)
            }
            None => {
                // Not `T?` when no target takes nil: the read raises like
                // `fetch`, as the stores could not take nil.
                if value
                    .as_call_node()
                    .is_some_and(|c| c.name().as_slice() == b"[]")
                    && targets.rest.is_none()
                    && (targets.lefts.iter().chain(&targets.rights)).count() > 0
                    && (targets.lefts.iter().chain(&targets.rights))
                        .all(|t| self.target_want(t).is_some_and(|w| !w.has_nil()))
                {
                    self.fetch_read = Some(NodeId::of(&value));
                }
                let ty = self.expr(&value, true);
                self.fetch_read = None;
                let ty = ty?;
                (Src::Val(ty.clone()), ty)
            }
        };
        self.destructure(&targets, src)?;
        Some(ty)
    }

    fn target_receivers(&mut self, targets: &front::Targets<'_>) -> Option<()> {
        let rest = targets.rest.as_ref().and_then(|(_, t)| t.as_ref());
        let mut ok = true;
        for t in targets.lefts.iter().chain(rest).chain(&targets.rights) {
            if let Some(nested) = front::Targets::nested(t) {
                ok &= self.target_receivers(&nested).is_some();
            } else if let Some(i) = t.as_index_target_node() {
                ok &= self.expr(&i.receiver(), true).is_some();
            } else if let Some(c) = t.as_call_target_node() {
                ok &= self.expr(&c.receiver(), true).is_some();
            }
        }
        ok.then_some(())
    }

    fn list_src(
        &mut self,
        targets: &front::Targets<'_>,
        list: &ruby_prism::ArrayNode<'_>,
    ) -> Option<Src> {
        let elements = list.elements();
        let n = elements.len();
        let mut items = Vec::with_capacity(n);
        let mut ok = true;
        for (i, e) in elements.iter().enumerate() {
            let target = match targets.slot(i, n) {
                front::Slot::Left(j) => Some(&targets.lefts[j]),
                front::Slot::Right(j) => Some(&targets.rights[j]),
                front::Slot::Rest | front::Slot::Drop => None,
            };
            let nested = target.and_then(front::Targets::nested);
            let item = match (nested, front::literal_list(&e)) {
                (Some(nested), Some(inner)) => self.list_src(&nested, &inner),
                _ => {
                    // Not `T?` for `a[i], a[j] = a[j], a[i]`: the store could not
                    // take nil, so the read raises outside like `fetch`.
                    let into_index = target.is_some_and(|t| t.as_index_target_node().is_some());
                    if into_index
                        && e.as_call_node()
                            .is_some_and(|c| c.name().as_slice() == b"[]")
                    {
                        self.fetch_read = Some(NodeId::of(&e));
                    }
                    let want = target.and_then(|t| self.target_want(t));
                    let ty = match want {
                        Some(want) => self
                            .expr_want(&e, &want)
                            .map(|t| self.nil_value(&e, t, &want, &None)),
                        None => self.expr(&e, true),
                    };
                    self.fetch_read = None;
                    ty.map(Src::Val)
                }
            };
            match item {
                Some(item) => items.push(item),
                None => ok = false,
            }
        }
        ok.then_some(Src::List(items))
    }

    fn target_want(&self, target: &Node<'_>) -> Option<Ty> {
        if let Some(t) = target.as_local_variable_target_node() {
            let i = *self.locals.index.get(t.name().as_slice())?;
            return self.locals.types[i].clone();
        }
        let t = target.as_instance_variable_target_node()?;
        let c = self.class?;
        Some(self.env.class(c).ivar(t.name().as_slice())?.ty.clone())
    }

    fn destructure(&mut self, targets: &front::Targets<'_>, src: Src) -> Option<()> {
        let (l, r) = (targets.lefts.len(), targets.rights.len());
        let mut lefts: SmallVec<[Option<Src>; 4]> = smallvec::smallvec![None; l];
        let mut rights: SmallVec<[Option<Src>; 2]> = smallvec::smallvec![None; r];
        let rest_ty = match src {
            Src::Val(Ty::Tuple(ts)) => {
                return self.destructure(
                    targets,
                    Src::List(ts.iter().cloned().map(Src::Val).collect()),
                );
            }
            // Not one nil: `a, b = nil` gives each target nil.
            Src::Val(ty) if nilable_tuple(&ty).is_some() => {
                let ts = nilable_tuple(&ty).expect("matched");
                // Not allowed with a rest: nil gives `[]`, not nils.
                if let Some((splat, Some(_))) = &targets.rest {
                    let msg = "a rest cannot take a nilable tuple yet";
                    return self.error(splat, msg);
                }
                let items = (ts.iter()).map(|t| Src::Val(Ty::union([t.clone(), Ty::Nil])));
                return self.destructure(targets, Src::List(items.collect()));
            }
            Src::Val(ty) => match array_parts(&ty) {
                Some(elem) => {
                    for slot in lefts.iter_mut().chain(rights.iter_mut()) {
                        *slot = Some(Src::Elem(elem.clone()));
                    }
                    Some(Ty::Array(Box::new(elem.clone())))
                }
                None => return self.destructure(targets, Src::List(vec![Src::Val(ty)])),
            },
            Src::Elem(elem) => {
                return self.destructure(targets, Src::Val(elem_or_nil(&elem)));
            }
            Src::List(items) => {
                let n = items.len();
                let all: SmallVec<[Ty; 4]> = (items.iter())
                    .filter_map(|i| match i {
                        Src::Val(ty) if *ty != Ty::Nil => Some(ty.clone()),
                        Src::Elem(elem) => Some(elem_or_nil(elem)),
                        _ => None,
                    })
                    .collect();
                let mut rest: SmallVec<[Ty; 4]> = SmallVec::new();
                for (i, item) in items.into_iter().enumerate() {
                    match targets.slot(i, n) {
                        front::Slot::Left(j) => lefts[j] = Some(item),
                        front::Slot::Right(j) => rights[j] = Some(item),
                        front::Slot::Rest => match item {
                            Src::Val(ty) => rest.push(ty),
                            Src::Elem(elem) => rest.push(elem_or_nil(&elem)),
                            Src::List(_) => unreachable!("only a nested target takes a list"),
                        },
                        front::Slot::Drop => {}
                    }
                }
                match &targets.rest {
                    Some((splat, Some(target))) => Some(self.rest_ty(splat, target, rest, &all)?),
                    _ => None,
                }
            }
        };
        let mut ok = true;
        for (t, src) in targets.lefts.iter().zip(lefts) {
            ok &= self.bind(t, src.unwrap_or(Src::Val(Ty::Nil))).is_some();
        }
        if let (Some((_, Some(t))), Some(ty)) = (&targets.rest, rest_ty) {
            ok &= self.bind(t, Src::Val(ty)).is_some();
        }
        for (t, src) in targets.rights.iter().zip(rights) {
            ok &= self.bind(t, src.unwrap_or(Src::Val(Ty::Nil))).is_some();
        }
        ok.then_some(())
    }

    fn rest_ty(
        &mut self,
        splat: &Node<'_>,
        target: &Node<'_>,
        items: SmallVec<[Ty; 4]>,
        all: &[Ty],
    ) -> Option<Ty> {
        // Not an error for an empty rest: Ruby gives `[]`, typed by what the
        // target holds or else by the values beside it.
        let elem = if items.is_empty() {
            match self.target_want(target) {
                Some(Ty::Array(elem)) => *elem,
                _ if !all.is_empty() => self.env.union(all.iter().cloned()),
                _ => {
                    return self.error(
                        splat,
                        "the rest is always empty here, so its element type is unknown",
                    );
                }
            }
        } else {
            self.env.union(items)
        };
        if elem.array_elem_kind().is_none() || elem.untaggable() {
            let msg = format!(
                "the rest would hold {}, which an Array cannot hold yet",
                self.env.ruby_name(&elem)
            );
            return self.error(splat, msg);
        }
        let ty = Ty::Array(Box::new(elem));
        record(&mut self.checked.table.node_types, splat, ty.clone());
        Some(ty)
    }

    fn bind(&mut self, target: &Node<'_>, src: Src) -> Option<()> {
        if let Some(nested) = front::Targets::nested(target) {
            return self.destructure(&nested, src);
        }
        let (ty, elem) = match src {
            Src::Val(ty) => (ty, false),
            Src::Elem(e) => (elem_or_nil(&e), true),
            Src::List(_) => unreachable!("only a nested target takes a list"),
        };
        if let Some(t) = target.as_local_variable_target_node() {
            self.local_target(target, t.name().as_slice(), ty)?;
        } else if let Some(t) = target.as_instance_variable_target_node() {
            let name = t.name().as_slice();
            let c = self.class.expect("validated ivar is in a class");
            let ty = match self.env.class(c).ivar(name) {
                Some(ivar) => {
                    let want = ivar.ty.clone();
                    let ty = match elem {
                        true => self.missing_elem(target, ty, &want),
                        false => ty,
                    };
                    self.fit_target(target, ty, want)?
                }
                None => ty,
            };
            self.ivar(target, name)?;
            self.assign(target, name, Some(ty))?;
        } else if let Some(t) = target.as_constant_target_node() {
            let name = t.name().as_slice();
            let Some((_, BodyConst::Typed(full, want))) = self.body_const(target, name) else {
                let name = String::from_utf8_lossy(name);
                let at = NodeId::of(target);
                let declared = (self.class_spans.iter())
                    .filter(|(span, _)| span.start <= at.start && at.end <= span.end)
                    .any(|&(_, c)| {
                        let full = self.class_const_name(c, name.as_bytes());
                        self.env.constants.contains_key(&full)
                    });
                let msg = match declared {
                    true => format!("`{name}` must be assigned by a statement of the class body"),
                    false => format!(
                        "a constant assigned in a multiple assignment must have its type \
                         declared, as `{name}: T` in the class in RBS"
                    ),
                };
                return self.error(target, msg);
            };
            let (full, want) = (Rc::clone(full), want.clone());
            if ty == Ty::Nil && !want.has_nil() {
                let msg = format!(
                    "`{full}` is declared {}, but the value has too few elements",
                    self.env.ruby_name(&want)
                );
                return self.error(target, msg);
            }
            let ty = self.missing_elem(target, ty, &want);
            self.fit_target(target, ty, want.clone())?;
            record(&mut self.checked.table.typed_consts, target, (full, want));
        } else if let Some(t) = target.as_index_target_node() {
            let recv = t.receiver();
            let recv_ty = self.checked.table.node_types[&NodeId::of(&recv)].clone();
            let index = (t.arguments().and_then(|a| a.arguments().first())).expect("validated");
            self.preset.insert(NodeId::of(target), ty);
            let args = [index, t.as_node()];
            self.call(target, "[]=", Some(recv_ty), (false, false, None), &args)?;
        } else if let Some(t) = target.as_call_target_node() {
            let recv = t.receiver();
            let recv_ty = self.checked.table.node_types[&NodeId::of(&recv)].clone();
            let explicit_self = recv.as_self_node().is_some();
            let name = String::from_utf8_lossy(t.name().as_slice());
            self.preset.insert(NodeId::of(target), ty);
            let args = [t.as_node()];
            self.call(
                target,
                &name,
                Some(recv_ty),
                (explicit_self, false, None),
                &args,
            )?;
        } else {
            unreachable!("validated target")
        }
        Some(())
    }

    fn missing_elem(&mut self, target: &Node<'_>, ty: Ty, want: &Ty) -> Ty {
        if !self.nil_narrows_to(&ty, want) {
            return ty;
        }
        self.checked.table.fetch_targets.insert(NodeId::of(target));
        without_nil(&ty)
    }

    fn fit_target(&mut self, target: &Node<'_>, got: Ty, want: Ty) -> Option<Ty> {
        if got == want {
            return Some(got);
        }
        if self.env.fits(&got, &want) {
            self.widen(NodeId::of(target), want.clone());
            return Some(want);
        }
        let msg = format!(
            "type mismatch: the target holds {}, got {}",
            self.env.ruby_name(&want),
            self.env.ruby_name(&got)
        );
        self.error(target, msg)
    }

    fn widened_local(&self, name: &[u8]) -> Option<Ty> {
        let key = (self.scope(), Rc::from(name));
        self.widened.get(&key).map(|w| w.ty.clone())
    }

    fn local_target(&mut self, target: &Node<'_>, name: &[u8], got: Ty) -> Option<Ty> {
        let held = match self.locals.index.get(name) {
            Some(&i) => self.locals.types[i].clone(),
            // Not the value's type: a later write widened the local.
            None => self.widened_local(name),
        };
        let lift = (!self.locals.index.contains_key(name))
            .then(|| self.lifting_position(name))
            .flatten();
        let mut ty = match &held {
            Some(want) if self.env.fits(&got, want) => {
                self.fit_target(target, got.clone(), want.clone())?
            }
            _ => got.clone(),
        };
        if let Some(at) = lift {
            let nilable = self.env.union([ty.clone(), Ty::Nil]);
            if !nilable.untaggable() {
                if nilable != got {
                    self.widen(NodeId::of(target), nilable.clone());
                }
                self.lifting[at].declared = Some((usize::MAX, nilable.clone()));
                ty = nilable;
            }
        }
        let held = self.assign(target, name, Some(ty))?;
        if let Some(Lift {
            declared: Some((i, _)),
            ..
        }) = self.lifting.iter_mut().find(|l| &*l.name == name)
        {
            *i = self.locals.index[name];
        }
        if got != held {
            let i = self.locals.index[name];
            self.narrow_written(i, got);
        }
        Some(held)
    }

    // Not narrowed to bare nil: it has no value to unbox, and `puts x` on it
    // would refuse a program that was accepted before.
    // Not narrowed when a lambda assigns it: calling the lambda anywhere could
    // undo what a test proved.
    fn narrow(&mut self, i: usize, ty: Option<Ty>) {
        self.hold(i, ty.map(|ty| Held::live(i, ty)));
    }

    fn hold(&mut self, i: usize, held: Option<Held>) {
        let shared = self.locals.shared[i];
        let held = held
            .filter(|h| !shared && h.ty != Ty::Nil && Some(&h.ty) != self.locals.types[i].as_ref());
        self.ivar_narrowed |= held.is_some() && self.locals.ivar[i];
        let at = self.locals.narrow.iter().position(|h| h.local == i);
        match (at, held) {
            (Some(at), Some(held)) => self.locals.narrow[at] = held,
            (Some(at), None) => {
                self.locals.narrow.swap_remove(at);
            }
            (None, Some(held)) => self.locals.narrow.push(held),
            (None, None) => {}
        }
    }

    fn narrows_ivars(&self) -> bool {
        matches!(self.typing, Typing::NarrowIvars)
    }

    fn rechecking(&self) -> bool {
        matches!(self.typing, Typing::Recheck(_))
    }

    fn view(&self, node: &Node<'_>, i: usize) -> Option<&Ty> {
        let held = entry(&self.locals.narrow, i)?;
        let usable = !held.stale
            || matches!(&self.typing, Typing::Recheck(not) if !not.contains(&NodeId::of(node)));
        usable.then_some(&held.ty)
    }

    fn invalidate(&mut self, i: usize) {
        if !self.rechecking() {
            return self.narrow(i, None);
        }
        if let Some(held) = self.locals.narrow.iter_mut().find(|h| h.local == i) {
            held.stale = true;
        }
    }

    fn invalidate_facts(&self, facts: &mut Facts, mut holds: impl FnMut(&Held) -> bool) {
        if !self.rechecking() {
            return facts.retain(|h| holds(h));
        }
        for h in facts {
            h.stale |= !holds(h);
        }
    }

    // Not `join_narrow` alone when rechecking: what only a skipped path breaks
    // is still there to test at run time.
    fn join_skipped(&mut self, skipped: &[Held]) {
        if !self.rechecking() {
            return self.join_narrow(skipped);
        }
        let taken = self.locals.narrow.clone();
        self.join_narrow(skipped);
        for mut held in taken {
            if entry(&self.locals.narrow, held.local) != Some(&held) {
                held.stale = true;
                self.hold(held.local, Some(held));
            }
        }
    }

    // Not left unassigned for a fact without nil: a local never assigned
    // reads as nil, so `a && (x = v)` holding means `x` was assigned.
    fn apply(&mut self, facts: &Facts) {
        for held in facts {
            let (i, ty) = (&held.local, &held.ty);
            if !ty.has_nil() && !self.locals.defined.get(*i).copied().unwrap_or(false) {
                if self.locals.defined.len() <= *i {
                    self.locals.defined.resize(*i + 1, false);
                }
                self.locals.defined[*i] = true;
                let writes = self.locals.writes.iter().filter(|w| w.local == *i);
                (self.checked.table.fact_writes).extend(writes.map(|w| w.node));
            }
            self.hold(*i, Some(held.clone()));
        }
    }

    fn lifting_position(&self, name: &[u8]) -> Option<usize> {
        let scope = self.scope();
        (self.lifting.iter())
            .position(|l| l.scope == scope && &*l.name == name && l.declared.is_none())
    }

    fn lift_candidates(&self, begin: &ruby_prism::BeginNode<'_>) -> Vec<Rc<[u8]>> {
        let mut reads = Reads::default();
        let mut clause = begin.rescue_clause();
        while let Some(r) = clause {
            reads.visit(&r.as_node());
            clause = r.subsequent();
        }
        if let Some(e) = begin.ensure_clause() {
            reads.visit(&e.as_node());
        }
        if reads.0.is_empty() {
            return Vec::new();
        }
        let mut writes = Writes::default();
        if let Some(s) = begin.statements() {
            writes.visit(&s.as_node());
        }
        if let Some(e) = begin.else_clause() {
            writes.visit(&e.as_node());
        }
        let scope = self.scope();
        let mut names: Vec<Rc<[u8]>> = Vec::new();
        for name in writes.0 {
            if !reads.0.contains(&name) {
                continue;
            }
            let name: Rc<[u8]> = Rc::from(name);
            let fresh = !self.locals.index.contains_key(&name)
                && !self.captures.written.contains(&(Rc::clone(&name), scope));
            if fresh && reads.0.contains(&&*name) && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    fn forget_writes(&mut self, node: &Node<'_>) {
        if self.locals.narrow.is_empty() {
            return;
        }
        self.forget_local_writes(node);
        if !self.ivar_narrowed {
            return;
        }
        let mut touches = TouchesIvars(false);
        touches.visit(node);
        if touches.0 {
            self.forget_ivar_narrows();
        }
    }

    fn forget_named_writes(&mut self, node: &Node<'_>) {
        if self.locals.narrow.is_empty() {
            return;
        }
        self.forget_local_writes(node);
        if !self.ivar_narrowed {
            return;
        }
        let mut writes = NamedIvarWrites::default();
        writes.visit(node);
        for name in writes.0 {
            if let Some(&i) = self.locals.index.get(name) {
                self.invalidate(i);
            }
        }
    }

    // Not `forget_writes`: `node` is checked, so its types, not its syntax,
    // told whether it ran user code since `clobbers`.
    fn forget_checked_writes(&mut self, node: &Node<'_>, clobbers: u32) {
        self.forget_local_writes(node);
        if self.locals.ivar_clobbers != clobbers {
            self.forget_ivar_narrows();
        }
    }

    // Not all facts on a local written since `writes`: code that relies on one
    // every write kept true is still valid.
    fn drop_stale(&self, facts: &mut Facts, writes: usize, clobbered: bool) {
        self.invalidate_facts(facts, |h| {
            !(clobbered && self.locals.ivar[h.local])
                && self
                    .stored_since(h.local, writes)
                    .all(|t| self.env.fits(t, &h.ty))
        });
    }

    fn stored_since(&self, i: usize, writes: usize) -> impl Iterator<Item = &Ty> {
        (self.locals.writes[writes..].iter())
            .filter(move |w| w.local == i)
            .filter_map(move |w| w.stored.as_ref().or(self.locals.types[i].as_ref()))
    }

    // Not `narrow` alone: a fact tested before this write may hold after it.
    fn narrow_written(&mut self, i: usize, ty: Ty) {
        if let Some(w) = self.locals.writes.last_mut().filter(|w| w.local == i) {
            w.stored = Some(ty.clone());
        }
        self.narrow(i, Some(ty));
    }

    fn forget_local_writes(&mut self, node: &Node<'_>) {
        if self.locals.narrow.is_empty() {
            return;
        }
        let mut writes = Writes::default();
        writes.visit(node);
        for name in writes.0 {
            if let Some(&i) = self.locals.index.get(name) {
                self.narrow(i, None);
            }
        }
    }

    // A local holds, after a join, the union of what each arm left in it.
    fn join_narrow(&mut self, other: &[Held]) {
        let mut locals: SmallVec<[usize; 8]> = self.locals.narrow.iter().map(|h| h.local).collect();
        locals.extend(other.iter().map(|h| h.local));
        locals.sort_unstable();
        locals.dedup();
        for i in locals {
            let (mine, theirs) = (entry(&self.locals.narrow, i), entry(other, i));
            if mine == theirs {
                continue;
            }
            let declared = self.locals.types[i].as_ref();
            let side = |h: Option<&'_ Held>| h.map(|h| h.ty.clone()).or_else(|| declared.cloned());
            let stale = mine.is_some_and(|h| h.stale) || theirs.is_some_and(|h| h.stale);
            let joined = match (side(mine), side(theirs)) {
                (Some(a), Some(b)) => Some(Held {
                    local: i,
                    ty: self.env.union([a, b]),
                    stale,
                }),
                _ => None,
            };
            self.hold(i, joined);
        }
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
        let Some(narrow) = self.view(node, i).cloned() else {
            return self.locals.types[i].clone();
        };
        let declared = self.locals.types[i].clone();
        let declared = declared.expect("a narrowed local has a type");
        let ivar = self.locals.ivar[i];
        if entry(&self.locals.narrow, i).is_some_and(|h| h.stale) {
            let Some(accepts) = self.accepts(&declared, &narrow) else {
                return Some(declared);
            };
            let recheck = Recheck {
                name: String::from_utf8_lossy(name).into(),
                ty: self.env.ruby_name(&narrow).into(),
                accepts,
            };
            record(&mut self.checked.table.rechecks, node, recheck);
        } else if ivar {
            self.locals.narrowed_ivar_reads.push(i);
        }
        if self.narrows_ivars() || self.rechecking() || !ivar {
            record(
                &mut self.checked.table.narrowed,
                node,
                (declared, narrow.clone()),
            );
        }
        Some(narrow)
    }

    // Not a test for every type: `None` leaves the read at its declared type.
    fn accepts(&self, declared: &Ty, narrow: &Ty) -> Option<Box<[Accept]>> {
        if !narrow.has_nil() && without_nil(declared) == *narrow {
            return Some(Box::new([Accept::NotNil]));
        }
        let env = self.env;
        let mut accepts = Vec::new();
        for m in narrow.members() {
            let held = declared.members().contains(m);
            let class = |c: u32| Accept::Class(c, c + 1);
            accepts.push(match m {
                Ty::Instance(c, args) if args.is_empty() && !self.open_ended(m) => {
                    let decl = env.class(*c);
                    Accept::Class(decl.runtime_id, decl.subtree_end)
                }
                Ty::Symbols(set) => {
                    accepts.extend(set.iter().map(|s| Accept::Symbol(s.clone())));
                    continue;
                }
                _ if !held => return None,
                Ty::Nil => Accept::Nil,
                Ty::Int => Accept::Int,
                Ty::Float => Accept::Float,
                Ty::Bool => Accept::Bool,
                Ty::String => class(pleon_abi::CLASS_STRING),
                Ty::Symbol => class(pleon_abi::CLASS_SYMBOL),
                Ty::Array(_) => class(pleon_abi::CLASS_ARRAY),
                Ty::Hash(_) => class(pleon_abi::CLASS_HASH),
                Ty::Range(_) => class(pleon_abi::CLASS_RANGE),
                Ty::Tuple(_) => class(pleon_abi::CLASS_TUPLE),
                Ty::Proc(_) => class(pleon_abi::CLASS_PROC),
                _ => return None,
            });
        }
        Some(accepts.into())
    }

    fn assign(&mut self, node: &Node<'_>, name: &[u8], ty: Option<Ty>) -> Option<Ty> {
        self.write_local(node, name, ty, false)
    }

    fn write_local(
        &mut self,
        node: &Node<'_>,
        name: &[u8],
        ty: Option<Ty>,
        annotated: bool,
    ) -> Option<Ty> {
        let i = match self.locals.index.get(name) {
            Some(&i) => i,
            None => {
                let i = self.locals.types.len();
                let name: Rc<[u8]> = Rc::from(name);
                self.locals.index.insert(Rc::clone(&name), i);
                self.locals.types.push(ty.clone());
                self.locals.owners.push(self.scope());
                self.push_flags(&name);
                i
            }
        };
        if self.locals.defined.len() <= i {
            self.locals.defined.resize(i + 1, false);
        }
        self.locals.defined[i] = true;
        self.locals.writes.push(Write {
            local: i,
            node: NodeId::of(node),
            stored: None,
        });
        if name.starts_with(b"@") {
            self.locals.ivar_clobbers += 1;
        }
        self.narrow(i, None);
        let ty = ty?;
        match &self.locals.types[i] {
            Some(old) if old != &ty => {
                if let (Ty::Array(o), Ty::Array(n)) = (old, &ty) {
                    let key = (**o == Ty::Nil && !self.pending.is_empty())
                        .then(|| (self.locals.owners[i], Rc::<[u8]>::from(name)));
                    if key.as_ref().is_some_and(|k| self.pending.contains(k)) {
                        let key = key.unwrap();
                        if !holds_placeholder(n) {
                            self.give_elem_hint(key, (**n).clone());
                        }
                        return Some(ty);
                    }
                }
                // Not any widening from a `#:` write: it states a type the local
                // must already take, except where a non-parameter's nil, number
                // or Symbol join gives exactly that type.
                let joined = (annotated && !self.locals.fixed[i] && !self.locals.param[i])
                    .then(|| self.nil_join(old, &ty))
                    .flatten();
                if !self.locals.fixed[i] && (!annotated || joined.as_ref() == Some(&ty)) {
                    let key = (self.locals.owners[i], Rc::from(name));
                    let old = old.clone();
                    if self.grow(key, &old, &ty, node.location().start()) {
                        return Some(ty);
                    }
                }
                let held = self.locals.types[i].as_ref().expect("matched above");
                let old = joined.as_ref().filter(|j| **j != ty).unwrap_or(held);
                let msg = format!(
                    "`{}` holds {}; cannot assign {}",
                    String::from_utf8_lossy(name),
                    self.env.ruby_name(old),
                    self.env.ruby_name(&ty)
                );
                self.error(node, msg)
            }
            _ => Some(ty),
        }
    }

    fn fail_conflicts(&mut self) {
        for id in self.conflicts.drain(..) {
            self.unit.dead_arms.fail(id);
        }
    }

    fn grow(&mut self, key: (NodeId, Rc<[u8]>), old: &Ty, new: &Ty, at: u32) -> bool {
        let entry = self.widened.get(&key);
        let joined = self.joined_local(old, new).and_then(|u| match entry {
            Some(w) => (self.joined_local(&w.ty, &u))
                .filter(|g| g.members().iter().any(|m| !w.ty.members().contains(m))),
            None => Some(u),
        });
        let Some(ty) = joined else {
            // Not only this write at fault: dropping the bodies that never
            // run may leave a type it fits.
            let dead = entry.into_iter().flat_map(|w| w.dead.iter().copied());
            self.conflicts.extend(dead);
            return false;
        };
        let mut dead = entry.map(|w| w.dead.clone()).unwrap_or_default();
        dead.extend(self.in_dead.iter().copied());
        self.widened.insert(key, Widened { ty, at, dead });
        self.widenings += 1;
        self.rewidened = true;
        true
    }

    // Not `joined_local`: only a `T` and nil, numbers, or Symbols.
    fn nil_join(&self, old: &Ty, new: &Ty) -> Option<Ty> {
        let numeric = |t: &Ty| t.members().iter().all(|m| matches!(m, Ty::Int | Ty::Float));
        if numeric(old) && numeric(new) || old.is_symbol() && new.is_symbol() {
            return Some(self.env.union([old.clone(), new.clone()]));
        }
        if !old.has_nil() && !new.has_nil() {
            return None;
        }
        let same = matches!(old, Ty::Nil)
            || matches!(new, Ty::Nil)
            || without_nil(old) == without_nil(new);
        if !same {
            return None;
        }
        let u = self.env.union([old.clone(), new.clone()]);
        (!u.untaggable()).then_some(u)
    }

    // Not any union: it needs one run-time representation, and Float only
    // beside Integer, since only numeric calls take it apart. Not an error on
    // `:a | :b` and then another Symbol: both are Symbols.
    fn joined_local(&self, old: &Ty, new: &Ty) -> Option<Ty> {
        let numeric = |t: &Ty| t.members().iter().all(|m| matches!(m, Ty::Int | Ty::Float));
        if numeric(old) && numeric(new) || old.is_symbol() && new.is_symbol() {
            return Some(self.env.union([old.clone(), new.clone()]));
        }
        let u = self.env.union([old.clone(), new.clone()]);
        let members = u.members();
        let float = members.contains(&Ty::Float);
        // Not left to `untaggable`, which passes a member with a type
        // parameter: `x = [x]` would then nest without end.
        let repeats = (members.iter().enumerate())
            .any(|(i, a)| members[..i].iter().any(|b| same_shape(a, b)));
        // Not an empty literal still waiting for its element type: it gets one
        // only when it is not joined first.
        let unfilled = members.len() > 1 && members.iter().any(is_unfilled);
        (!u.untaggable() && !float && !repeats && !unfilled).then_some(u)
    }

    // A def, block or lambda body: statements, or a `begin` when it has
    // `rescue` or `ensure`.
    fn body(&mut self, body: Option<Node<'_>>, used: bool, want: Option<&Ty>) -> Option<Ty> {
        match body {
            Some(b) if b.as_begin_node().is_some() => self.expr_as(&b, used, want),
            b => self.statements(b.and_then(|b| b.as_statements_node()), used, want),
        }
    }

    fn statements(
        &mut self,
        stmts: Option<StatementsNode<'_>>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let Some(stmts) = stmts else {
            return Some(Ty::Nil);
        };
        let body = stmts.body();
        let last = body.len().saturating_sub(1);
        let mut ty = Some(Ty::Nil);
        for (i, stmt) in body.iter().enumerate() {
            let kept = self.lifting.len();
            self.lift_loop_writes(&stmt, body.iter().skip(i + 1));
            ty = if i == last {
                self.expr_as(&stmt, used, want)
            } else {
                self.expr(&stmt, false)
            };
            if self.lifting.len() > kept {
                self.lifted_by_loop(&stmt, kept);
            }
        }
        ty
    }

    // Not left unassigned after the loop: Ruby reads a local first written
    // in a loop body as nil when the body never ran.
    fn lift_loop_writes<'n>(&mut self, stmt: &Node<'n>, later: impl Iterator<Item = Node<'n>>) {
        let body = match (stmt.as_while_node(), stmt.as_until_node()) {
            (Some(w), _) => w.statements(),
            (_, Some(u)) => u.statements(),
            _ => return,
        };
        let Some(body) = body else { return };
        let mut writes = Writes::default();
        writes.visit(&body.as_node());
        if writes.0.is_empty() {
            return;
        }
        let mut reads = Reads::default();
        for s in later {
            reads.visit(&s);
        }
        let scope = self.scope();
        for name in writes.0 {
            if !reads.0.contains(&name) {
                continue;
            }
            let name: Rc<[u8]> = Rc::from(name);
            let fresh = !self.locals.index.contains_key(&name)
                && !self.captures.written.contains(&(Rc::clone(&name), scope));
            let listed = self
                .lifting
                .iter()
                .any(|l| l.scope == scope && l.name == name);
            if fresh && !listed {
                self.lifting.push(Lift {
                    scope,
                    name,
                    declared: None,
                });
            }
        }
    }

    fn lifted_by_loop(&mut self, stmt: &Node<'_>, kept: usize) {
        let mut table = Vec::new();
        for l in self.lifting.drain(kept..) {
            let Some((i, t)) = l.declared else { continue };
            if self.locals.defined.len() <= i {
                self.locals.defined.resize(i + 1, false);
            }
            self.locals.defined[i] = true;
            table.push((l.name, t));
        }
        if !table.is_empty() {
            self.checked.table.lifted.insert(NodeId::of(stmt), table);
        }
    }

    // Not truthiness on any value: besides bool, only a type holding nil or
    // false may be tested, since an Integer or String is always true.
    // `strict` admits bool only, where the value is used.
    fn condition(&mut self, node: &Node<'_>, strict: bool) -> Option<Split> {
        if let Some(inner) = node.as_parentheses_node().and_then(|p| front::inner(&p)) {
            return self.condition(&inner, strict);
        }
        if node.as_and_node().is_some() || node.as_or_node().is_some() {
            let split = self.logical(node, strict)?;
            record(&mut self.checked.table.node_types, node, Ty::Bool);
            return Some(split);
        }
        if let Some(operand) = front::negated(node) {
            let (t, e) = self.condition(&operand, strict)?;
            record(&mut self.checked.table.node_types, node, Ty::Bool);
            return Some((e, t));
        }
        let ty = match strict {
            true => self.expr(node, true)?,
            false => self.tested(node)?,
        };
        // Not in a value: `&&` and `||` give bool there, which `defined?` is not.
        let known = !strict && node.as_defined_node().is_some();
        let falsy = ty.has_nil() || matches!(&ty, Ty::Union(m) if m.contains(&Ty::Bool));
        if ty != Ty::Bool && !known && (strict || !falsy) {
            let msg = format!("condition must be bool, got {}", self.env.ruby_name(&ty));
            return self.error(node, msg);
        }
        Some(self.facts(node))
    }

    fn retested(&self, node: &Node<'_>) -> Option<(usize, Ty)> {
        if let Some(inner) = node.as_parentheses_node().and_then(|p| front::inner(&p)) {
            return self.retested(&inner);
        }
        let read = node.as_instance_variable_read_node()?;
        if !self.narrows_ivars() {
            return None;
        }
        let i = *self.locals.index.get(read.name().as_slice())?;
        let narrow = live(&self.locals.narrow, i)?;
        (self.locals.types[i].as_ref()?.has_nil()).then(|| (i, narrow.clone()))
    }

    // Not for a class with its own `==`: Ruby calls it with nil.
    fn is_nil_comparison(&self, recv: &Node<'_>, name: &str, args: &[Node<'_>]) -> bool {
        matches!(name, "==" | "!=")
            && matches!(args, [a] if a.as_nil_node().is_some())
            && self
                .retested(recv)
                .is_some_and(|(_, t)| self.user_decl(Some(&t), "==").is_none())
    }

    // Not the narrowed type: it may not be testable, and testing an ivar again
    // is valid Ruby.
    fn tested(&mut self, node: &Node<'_>) -> Option<Ty> {
        let Some((i, narrow)) = self.retested(node) else {
            return self.expr(node, true);
        };
        // Not ignored when it rules out more than nil: the facts of this test
        // start from it, so a loop head must not keep it past user code.
        if self.locals.types[i].as_ref().map(without_nil).as_ref() != Some(&narrow) {
            self.locals.narrowed_ivar_reads.push(i);
        }
        self.narrow(i, None);
        let ty = self.expr(node, true);
        self.narrow(i, Some(narrow));
        ty
    }

    // Not a value of either operand: `&&` and `||` give bool, so an operand
    // that is not bool is allowed only in a condition.
    fn logical(&mut self, node: &Node<'_>, strict: bool) -> Option<Split> {
        let (left, right, and) = match (node.as_and_node(), node.as_or_node()) {
            (Some(n), _) => (n.left(), n.right(), true),
            (_, Some(n)) => (n.left(), n.right(), false),
            _ => unreachable!("an `&&` or `||`"),
        };
        let l = self.condition(&left, strict);
        self.logical_rest(&left, l, &right, and, strict)
    }

    fn logical_rest(
        &mut self,
        left: &Node<'_>,
        l: Option<Split>,
        right: &Node<'_>,
        and: bool,
        strict: bool,
    ) -> Option<Split> {
        let (before, reachable) = (self.snapshot(), self.reachable);
        let narrow = self.locals.narrow.clone();
        let (clobbers, writes) = (self.locals.ivar_clobbers, self.locals.writes.len());
        if let Some((t, e)) = &l {
            self.apply(if and { t } else { e });
        }
        // Not typed when the left already decides: the right may name what
        // `defined?` found missing, as in `defined?(X) && X.foo`.
        let decided = self.checked.table.folded(left).is_some_and(|t| t != and);
        let r = match decided {
            true => Some((Facts::new(), Facts::new())),
            false => self.condition(right, strict),
        };
        self.locals.narrow = narrow;
        self.forget_local_writes(right);
        let clobbered = self.locals.ivar_clobbers != clobbers;
        if clobbered {
            self.forget_ivar_narrows();
        }
        self.restore(before);
        self.reachable = reachable;
        let ((mut lt, mut le), (rt, re)) = (l?, r?);
        // Not kept when the right side may break it: the caller applies these
        // after the right side ran.
        self.drop_stale(&mut lt, writes, clobbered);
        self.drop_stale(&mut le, writes, clobbered);
        let joined = |mut a: Facts, b: Facts| {
            a.extend(b);
            a
        };
        Some(if and {
            (joined(lt, rt), Facts::new())
        } else {
            (Facts::new(), joined(le, re))
        })
    }

    // Not one method each: an `unless` is an `if` with its arms swapped, so
    // `then_body` runs when the condition holds and `subsequent` when it does not.
    fn conditional<'pr>(
        &mut self,
        node: &Node<'_>,
        predicate: &Node<'_>,
        then_body: &dyn Fn() -> Option<StatementsNode<'pr>>,
        subsequent: &dyn Fn() -> Option<Node<'pr>>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let facts = self.condition(predicate, false);
        let ok = facts.is_some();
        let otherwise = subsequent();
        // Not dropped at once: its type still shapes the result, so only a
        // body that fails the check is dropped.
        let id = NodeId::of(node);
        let dead = self.never_truthy(predicate).filter(|_| ok);
        let kept = dead.is_some() && self.unit.dead_arms.keep(id);
        let skipped = dead.filter(|_| !kept);
        if let Some(condition) = skipped {
            self.checked.table.dead_thens.insert(id);
            if let Some(body) = then_body() {
                let at = body.location().start();
                self.unit.dead_arms.skip(id, at, condition);
            }
        }
        let always = ok && self.always_truthy(predicate);
        let errors = self.diagnostics.len();
        let lasts = [
            last(then_body()),
            subsequent().and_then(|s| match (s.as_else_node(), s.as_statements_node()) {
                (Some(e), _) => last(e.statements()),
                (_, Some(st)) => last(Some(st)),
                _ => Some(s),
            }),
        ];
        let facts = facts.unwrap_or_default();
        // Not blamed on this body: errors the else part has of its own.
        let mut else_errors = 0;
        let else_ = |cx: &mut Self| {
            let errors = cx.diagnostics.len();
            let ty = match otherwise {
                Some(s) => match (s.as_else_node(), s.as_statements_node()) {
                    (Some(e), _) => cx.statements(e.statements(), used, want),
                    (_, Some(st)) => cx.statements(Some(st), used, want),
                    _ => cx.expr_as(&s, used, want),
                },
                None => Some(Ty::Nil),
            };
            else_errors = cx.diagnostics.len() - errors;
            ty
        };
        let ty = if skipped.is_some() {
            else_(self)
        } else {
            let diverged = std::cell::Cell::new(false);
            let then_ = |cx: &mut Self| {
                if kept {
                    cx.in_dead.push(id);
                }
                let ty = cx.statements(then_body(), used, want);
                if kept {
                    cx.in_dead.pop();
                }
                diverged.set(!cx.reachable);
                ty
            };
            // Not checked when the condition always holds and the body
            // completes: the else part never runs, so what it leaves does
            // not join the body's. Not skipped after a body that never
            // completes: the else part's type and locals are all that code
            // after the `if` has.
            let else_ = |cx: &mut Self| {
                if always && !diverged.get() {
                    cx.checked.table.dead_elses.insert(id);
                    cx.reachable = false;
                    return Some(Ty::Nil);
                }
                else_(cx)
            };
            self.branches_by(node, used, want, (facts, lasts), then_, else_)
        };
        if kept && self.diagnostics.len() > errors + else_errors {
            self.unit.dead_arms.fail(id);
        }
        ty.filter(|_| ok)
    }

    fn or_value(
        &mut self,
        node: &Node<'_>,
        or: &ruby_prism::OrNode<'_>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let (left, right) = (&or.left(), &or.right());
        let lt = match self.retested(left) {
            Some((_, Ty::Bool)) => self.expr(left, true)?,
            _ => self.tested(left)?,
        };
        if lt == Ty::Bool {
            self.logical_rest(left, Some(self.facts(left)), right, false, true)?;
            return Some(Ty::Bool);
        }
        // Not with a bool member: `false || r` is `r` too, which the tagged
        // nil test would miss.
        if lt == Ty::Nil || !lt.has_nil() || lt.members().contains(&Ty::Bool) {
            let msg = format!(
                "the left of `||` must be bool, or nilable and not bool, got {}",
                self.env.ruby_name(&lt)
            );
            return self.error(left, msg);
        }
        let inner = without_nil(&lt);
        let facts = self.facts(left);
        let lasts = [None, Some(or.right())];
        let ty = self.branches_by(
            node,
            true,
            want,
            (facts, lasts),
            |_| Some(inner),
            |cx| cx.expr_as(right, true, want),
        )?;
        record(&mut self.checked.table.or_values, node, (lt, ty.clone()));
        Some(if used { ty } else { Ty::Nil })
    }

    fn resolve(&mut self, node: &Node<'_>, resolution: Resolution) {
        if resolution.runs_user_method() {
            // Not a listed Symbol: `&:m` resolves there, inside a listed call.
            debug_assert!(
                may_assign_ivars(node) || node.as_symbol_node().is_some(),
                "a loop head would keep a narrow past this node"
            );
            self.forget_ivar_narrows();
        }
        record(&mut self.checked.table.calls, node, resolution);
    }

    // Not only bool on the right: `a && b` is false or `b`, as Ruby gives it.
    fn and_value(
        &mut self,
        node: &Node<'_>,
        and: &ruby_prism::AndNode<'_>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let (left, right) = (&and.left(), &and.right());
        let lt = self.expr(left, true)?;
        if lt != Ty::Bool {
            let msg = format!("condition must be bool, got {}", self.env.ruby_name(&lt));
            return self.error(left, msg);
        }
        let facts = self.facts(left);
        let lasts = [Some(and.right()), None];
        let ty = self.branches_by(
            node,
            true,
            want,
            (facts, lasts),
            |cx| cx.expr_as(right, true, want),
            |_| Some(Ty::Bool),
        )?;
        if ty != Ty::Bool {
            record(&mut self.checked.table.and_values, node, ty.clone());
        }
        Some(if used { ty } else { Ty::Nil })
    }

    // Not kept past user code: a method it runs may assign the ivar, so
    // `if @x` narrows `@x` only until the next such call.
    fn may_run_user_code(&self, node: &Node<'_>) -> bool {
        if !may_assign_ivars(node) {
            return false;
        }
        if node.as_yield_node().is_some()
            || node.as_super_node().is_some()
            || node.as_forwarding_super_node().is_some()
            || is_attr_write(node)
        {
            return true;
        }
        let table = &self.checked.table;
        // Not user code: it only stores the message of the exception it builds.
        if let Some(raise) = table.raises.get(&NodeId::of(node))
            && matches!(
                raise.source,
                RaiseSource::Built {
                    message: Some(_),
                    ..
                }
            )
        {
            return false;
        }
        let resolution = table.calls.get(&NodeId::of(node));
        let Some(call) = node.as_call_node() else {
            return resolution.is_some_and(|r| {
                r.runs_user_method()
                    || !(r.sig.params.iter().chain([&r.sig.ret])).all(is_plain_data)
            });
        };
        // Not the parentheses node itself: it records no type.
        let plain = |mut n: Node<'_>| {
            while let Some(inner) = n.as_parentheses_node().and_then(|p| front::inner(&p)) {
                n = inner;
            }
            (table.node_types.get(&NodeId::of(&n))).is_some_and(is_plain_data)
        };
        resolution.is_none_or(Resolution::runs_user_method)
            || (call.block()).is_some_and(|b| b.as_block_argument_node().is_some())
            || !call.receiver().is_none_or(plain)
            || !front::arg_values(&call).all(plain)
    }

    fn loop_may_run_user_code(&self, node: &Node<'_>, clean_loops: &[NodeId]) -> bool {
        let mut found = UserCode {
            checker: self,
            clean_loops,
            found: false,
        };
        found.visit(node);
        found.found
    }

    fn ivar_narrows(&self) -> SmallVec<[usize; 4]> {
        (self.locals.narrow.iter())
            .filter(|h| !h.stale && self.locals.ivar[h.local])
            .map(|h| h.local)
            .collect()
    }

    fn forget_ivar_narrows(&mut self) {
        self.locals.ivar_clobbers += 1;
        self.drop_ivar_narrows();
    }

    fn drop_ivar_narrows(&mut self) {
        for i in self.ivar_narrows() {
            self.invalidate(i);
        }
    }

    fn never_truthy(&self, node: &Node<'_>) -> Option<&'static str> {
        if let Some(inner) = node.as_parentheses_node().and_then(|p| front::inner(&p)) {
            return self.never_truthy(&inner);
        }
        if let Some(n) = node.as_and_node() {
            let part = self.never_truthy(&n.left());
            let part = part.or_else(|| self.never_truthy(&n.right()));
            return part.map(|_| "never true");
        }

        let id = NodeId::of(node);
        let table = &self.checked.table;
        if table.node_types.get(&id) == Some(&Ty::Nil) {
            return Some("nil");
        }
        if table.folded(node) == Some(false) {
            return Some("never true");
        }
        table.never_tests.contains(&id).then_some("never true")
    }

    // Not on a local alone: `is_a?` of a class every member of the
    // receiver's type is an instance of always holds.
    fn always_truthy(&self, node: &Node<'_>) -> bool {
        if let Some(inner) = node.as_parentheses_node().and_then(|p| front::inner(&p)) {
            return self.always_truthy(&inner);
        }
        if self.checked.table.folded(node) == Some(true) {
            return true;
        }
        let Some(recv) = node.as_call_node().and_then(|c| c.receiver()) else {
            return false;
        };
        let id = NodeId::of(node);
        let table = &self.checked.table;
        let is_a = (table.calls.get(&id)).is_some_and(|r| r.method == MethodId::IS_A);
        let (Some(test), Some(ty)) = (
            table.tests.get(&id),
            table.node_types.get(&NodeId::of(&recv)),
        ) else {
            return false;
        };
        let probe = Probe::Is(test.ty.clone());
        is_a && inspectable(ty)
            && (ty.members().iter()).all(|m| probe.narrowed(self.env, m, false).is_none())
    }

    // Not an attribute or a prelude def: neither is a body the program may
    // never run.
    fn skips(&self, index: usize) -> bool {
        let def = &self.checked.shared.defs[index];
        def.kind == DefKind::Def
            && def.node.start < self.unit.prelude
            && (self.live.as_ref()).is_some_and(|l| !l.contains(def.name.as_bytes()))
    }

    fn def_at(&self, d: &Diagnostic) -> Option<usize> {
        let off = d.offset?;
        let defs = &self.checked.shared.defs;
        (0..defs.len())
            .filter(|&i| defs[i].node.start <= off && off < defs[i].node.end)
            .min_by_key(|&i| defs[i].node.end - defs[i].node.start)
    }

    fn assigned_elsewhere(&self, name: &[u8]) -> bool {
        let first = self.constants.and_then(|c| c.get(name));
        first.is_some_and(|&u| u != self.index)
    }

    // What a tested local holds on each side: `x`, `x = v`, `x.nil?`,
    // `x == nil`, `x != nil` and `x.is_a?(C)`.
    fn facts(&self, node: &Node<'_>) -> Split {
        let local = |n: &Node<'_>| {
            let name = match n.as_local_variable_write_node() {
                Some(w) => w.name(),
                None => match n.as_local_variable_read_node() {
                    Some(r) => r.name(),
                    None => match n.as_instance_variable_read_node() {
                        Some(r) if self.narrows_ivars() => r.name(),
                        Some(_) => return None,
                        None => n.as_constant_read_node()?.name(),
                    },
                },
            };
            let i = *self.locals.index.get(name.as_slice())?;
            let ty = self.view(n, i).or(self.locals.types[i].as_ref())?;
            Some((i, ty))
        };
        if let Some(call) = node.as_call_node()
            && let eq @ ("==" | "!=") = &*String::from_utf8_lossy(call.name().as_slice())
            && let Some((i, Ty::Symbols(set))) = call.receiver().and_then(|r| local(&r))
            && let Some(sym) = (call.arguments().map(|a| a.arguments()))
                .filter(|a| a.len() == 1)
                .and_then(|a| a.first()?.as_symbol_node())
        {
            let name = String::from_utf8_lossy(sym.unescaped());
            let side = |is: bool| -> Facts {
                let names: Box<[Box<str>]> = (set.iter())
                    .filter(|n| (***n == *name) == is)
                    .cloned()
                    .collect();
                match names.is_empty() {
                    true => Facts::new(),
                    false => smallvec::smallvec![Held::live(i, Ty::Symbols(names))],
                }
            };
            let (a, b) = (side(true), side(false));
            return if eq == "==" { (a, b) } else { (b, a) };
        }
        let ((i, ty), test) = if let Some(x) = local(node) {
            (x, Probe::Truthy)
        } else if let Some(call) = node.as_call_node() {
            let Some(x) = call.receiver().and_then(|r| local(&r)) else {
                return Split::default();
            };
            let table = &self.checked.table;
            let id = NodeId::of(node);
            let Some(res) = table.calls.get(&id) else {
                return Split::default();
            };
            match (res.method, res.overload) {
                (MethodId::NIL_P, 0) => (x, Probe::Is(Ty::Nil)),
                (MethodId::NIL_P, _) => (x, Probe::IsNot(Ty::Nil)),
                (MethodId::IS_A, _) => match table.tests.get(&id) {
                    Some(t) => (x, Probe::Is(t.ty.clone())),
                    None => return Split::default(),
                },
                _ => return Split::default(),
            }
        } else {
            return Split::default();
        };
        let env = self.env;
        let side = |holds: bool| -> Facts {
            let members: SmallVec<[Ty; 4]> = (ty.members().iter())
                .filter_map(|m| test.narrowed(env, m, holds))
                .collect();
            match members.is_empty() {
                true => Facts::new(),
                false => smallvec::smallvec![Held::live(i, env.union(members))],
            }
        };
        (side(true), side(false))
    }

    fn branches<'pr>(
        &mut self,
        node: &Node<'_>,
        used: bool,
        want: Option<&Ty>,
        ((if_true, if_false), lasts): (Split, [Option<Node<'pr>>; 2]),
        then_: Option<StatementsNode<'pr>>,
        else_: impl FnOnce(&mut Self) -> Option<Ty>,
    ) -> Option<Ty> {
        let then_ = |cx: &mut Self| cx.statements(then_, used, want);
        self.branches_by(node, used, want, ((if_true, if_false), lasts), then_, else_)
    }

    fn branches_by(
        &mut self,
        node: &Node<'_>,
        used: bool,
        want: Option<&Ty>,
        ((if_true, if_false), lasts): (Split, [Option<Node<'_>>; 2]),
        then_: impl FnOnce(&mut Self) -> Option<Ty>,
        else_: impl FnOnce(&mut Self) -> Option<Ty>,
    ) -> Option<Ty> {
        let (before, reachable) = (self.snapshot(), self.reachable);
        let narrow = self.locals.narrow.clone();
        self.apply(&if_true);
        let t = then_(self);
        let after_then = std::mem::replace(&mut self.locals.defined, before);
        let then_reached = std::mem::replace(&mut self.reachable, reachable);
        let then_narrow = std::mem::replace(&mut self.locals.narrow, narrow);
        self.apply(&if_false);
        let e = else_(self);
        let else_reached = self.reachable;
        match (then_reached, else_reached) {
            (true, true) => self.join_narrow(&then_narrow),
            (true, false) => self.locals.narrow = then_narrow,
            _ => {}
        }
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
            return Some(Ty::Nil);
        }
        // Not joined with a branch that returned: its value never arrives.
        let ty = match (then_reached, else_reached) {
            (true, true) => self.join_arms(node, want, [t?, e?], lasts)?,
            (true, false) => t?,
            (false, true) => e?,
            (false, false) => Ty::Nil,
        };
        Some(ty)
    }

    // The union of both arms, or `want` when both fit it; each arm's last
    // value widens to it. An arm without one is nil, which MIR fills in.
    // Not one n-way join: each `when` is an `if` whose `else` is the rest,
    // so locals, narrowing and widening follow `elsif`, keyed by the next `when`.
    fn when_arms<'pr>(
        &mut self,
        level: &Node<'_>,
        mut subject: Option<Subject>,
        whens: &[ruby_prism::WhenNode<'pr>],
        else_: Option<&ruby_prism::ElseNode<'pr>>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let Some((w, rest)) = whens.split_first() else {
            return match else_ {
                Some(e) => self.statements(e.statements(), used, want),
                None => Some(Ty::Nil),
            };
        };
        let facts = self.when_test(subject.as_mut(), w);
        // Not reached when the classes so far cover every member.
        let covered = subject.as_ref().is_some_and(|s| s.left.is_empty());
        let ok = facts.is_some();
        let next = rest.first().map(|n| n.as_node());
        let lasts = [
            last(w.statements()),
            match rest.first() {
                Some(n) => Some(n.as_node()),
                None => else_.and_then(|e| last(e.statements())),
            },
        ];
        let facts = facts.unwrap_or_default();
        let ty = self.branches(level, used, want, (facts, lasts), w.statements(), |cx| {
            if covered {
                cx.reachable = false;
                cx.skip_when_arms(whens, else_);
                return Some(Ty::Nil);
            }
            let Some(next) = &next else {
                return match else_ {
                    Some(e) => cx.statements(e.statements(), used, want),
                    None => Some(Ty::Nil),
                };
            };
            let ty = cx.when_arms(next, subject, rest, else_, used, want)?;
            record(&mut cx.checked.table.node_types, next, ty.clone());
            Some(ty)
        });
        ty.filter(|_| ok)
    }

    fn skip_when_arms(
        &mut self,
        whens: &[ruby_prism::WhenNode<'_>],
        else_: Option<&ruby_prism::ElseNode<'_>>,
    ) {
        let rest = whens.iter().skip(1).filter_map(|w| last(w.statements()));
        self.skip_arms(rest, else_);
        if let Some(w) = whens.last() {
            self.skipped.insert(NodeId::of(&w.as_node()));
        }
    }

    fn skip_arms<'pr>(
        &mut self,
        rest: impl Iterator<Item = Node<'pr>>,
        else_: Option<&ruby_prism::ElseNode<'pr>>,
    ) {
        let else_ = else_.and_then(|e| last(e.statements()));
        for n in rest.chain(else_) {
            self.skipped.insert(NodeId::of(&n));
        }
    }

    // Not `===` in general: for the values `when` takes yet, it is `==`, or
    // `include?` for a range of integers. Only the first
    // value always runs, so locals the others assign stay unassigned.
    fn when_test(
        &mut self,
        mut subject: Option<&mut Subject>,
        w: &ruby_prism::WhenNode<'_>,
    ) -> Option<Split> {
        let conds = w.conditions();
        let single = conds.len() == 1;
        let mut ok = true;
        let mut facts = None;
        let mut saved = None;
        let mut matched: SmallVec<[Ty; 4]> = SmallVec::new();
        let mut all_classes = true;
        let writes = self.locals.writes.len();
        let mut all_symbols = true;
        for (i, c) in conds.iter().enumerate() {
            let c = &c;
            if i == 1 {
                saved = Some((self.snapshot(), self.locals.narrow.clone()));
            }
            let Some(subj) = subject.as_deref_mut() else {
                let split = self.condition(c, false);
                ok &= split.is_some();
                facts = split.filter(|_| single);
                continue;
            };
            if let Some(class) = self.class_cond(c) {
                ok &= self.when_class(c, subj, &class, &mut matched).is_some();
                continue;
            }
            all_classes = false;
            let Some(symbol) = self.when_symbol(c, subj, &mut matched) else {
                ok = false;
                continue;
            };
            all_symbols &= symbol;
            let subject = &*subj.ty.erased();
            let Some(ty) = self.expr(c, true) else {
                ok = false;
                continue;
            };
            // Not rejected on `T?`: nil equals no `T`, so the comparison runs on
            // `T` once the subject is not nil.
            let inner = without_nil(subject);
            // Not for other `T`: Symbol and the like compare nil-safe as is, so a
            // guard would only add a branch.
            let guard = subject.has_nil()
                && !ty.has_nil()
                && matches!(inner, Ty::Int | Ty::String)
                && (ty == inner || matches!(ty, Ty::Range(_)));
            if matches!((&inner, &ty), (Ty::Int, Ty::Range(e)) if **e == Ty::Int) {
                record(
                    &mut self.checked.table.whens,
                    c,
                    (MethodId::RANGE_INCLUDE, 0),
                );
                if guard {
                    let entry = (subject.clone(), inner.clone());
                    record(&mut self.checked.table.when_guards, c, entry);
                }
                continue;
            }
            let on = if guard { &inner } else { subject };
            let eq = builtin(Some(on), "==", Some(&ty)).filter(|b| b.param.as_ref() == Some(&ty));
            match eq {
                Some(b) => {
                    record(&mut self.checked.table.whens, c, (b.method, b.overload));
                    if guard {
                        let entry = (subject.clone(), inner.clone());
                        record(&mut self.checked.table.when_guards, c, entry);
                    }
                }
                None => {
                    let msg = format!(
                        "`when` cannot compare {} with {} yet",
                        self.env.ruby_name(subject),
                        self.env.ruby_name(&ty)
                    );
                    self.error::<()>(c, msg);
                    ok = false;
                }
            }
        }
        if let Some((defined, narrow)) = saved {
            self.restore(defined);
            self.join_skipped(&narrow);
        }
        if let Some(s) = subject.as_deref_mut()
            && let Some(i) = s.local
        {
            s.tested_writes
                .extend(self.stored_since(i, writes).cloned());
        }
        if let Some(
            s @ Subject {
                local: Some(i),
                left,
                ..
            },
        ) = subject.as_deref()
            && (all_classes || all_symbols)
            && !matched.is_empty()
        {
            let then_: Facts = smallvec::smallvec![Held::live(*i, self.env.union(matched))];
            let else_: Facts = match left.is_empty() {
                true => Facts::new(),
                false => smallvec::smallvec![Held::live(*i, self.env.union(left.iter().cloned()))],
            };
            let (mut then_, mut else_) = (then_, else_);
            self.invalidate_facts(&mut then_, |h| s.keeps(self.env, h));
            self.invalidate_facts(&mut else_, |h| s.keeps(self.env, h));
            facts = Some((then_, else_));
        }
        ok.then(|| facts.unwrap_or_default())
    }

    fn case_in(
        &mut self,
        node: &Node<'_>,
        n: &ruby_prism::CaseMatchNode<'_>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let p = n.predicate().expect("`case/in` has a subject");
        let ty = self.expr(&p, true)?;
        let local = (p.as_local_variable_read_node())
            .and_then(|r| self.locals.index.get(r.name().as_slice()).copied());
        let subject = Subject {
            left: ty.members().iter().cloned().collect(),
            ty,
            local,
            tested_writes: SmallVec::new(),
        };
        let arms: SmallVec<[ruby_prism::InNode<'_>; 4]> = (n.conditions().iter())
            .map(|w| w.as_in_node().expect("validated `in`"))
            .collect();
        let else_ = n.else_clause();
        if arms.len() == 1 && else_.is_none() {
            self.checked.table.detailed.insert(NodeId::of(node));
        }
        self.in_arms(node, subject, &arms, else_.as_ref(), used, want)
    }

    fn in_arms<'pr>(
        &mut self,
        level: &Node<'_>,
        mut subject: Subject,
        arms: &[ruby_prism::InNode<'pr>],
        else_: Option<&ruby_prism::ElseNode<'pr>>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let Some((arm, rest)) = arms.split_first() else {
            return match else_ {
                Some(e) => self.statements(e.statements(), used, want),
                None => {
                    self.reachable = false;
                    Some(Ty::Nil)
                }
            };
        };
        let (pattern, guard) = front::guarded(arm.pattern());
        let mut binds = Vec::new();
        let cover = self.pat(&pattern, &subject.ty, &subject.left, &mut binds);
        let ok = cover.is_some();
        let cover = cover.unwrap_or_default();
        let mut facts: Split = match subject.local {
            Some(i)
                if !cover.matched.is_empty()
                    && cover.matched.len() < subject.ty.members().len() =>
            {
                let then_ = smallvec::smallvec![Held::live(
                    i,
                    self.env.union(cover.matched.iter().cloned())
                )];
                (then_, Facts::new())
            }
            _ => Split::default(),
        };
        self.invalidate_facts(&mut facts.0, |h| subject.keeps(self.env, h));
        if guard.is_none() {
            subject.left.retain(|m| !cover.full.contains(m));
        }
        let covered = subject.left.is_empty();
        let next = rest.first().map(|n| n.as_node());
        let lasts = [
            last(arm.statements()),
            match rest.first() {
                Some(n) => Some(n.as_node()),
                None => else_.and_then(|e| last(e.statements())),
            },
        ];
        let stmts = arm.statements();
        // Not just what held before the guard: a later arm also runs after it.
        let guarded = std::cell::Cell::new(None);
        let local = subject.local;
        let then_ = |cx: &mut Self| {
            // Not checked when the pattern failed: its variables would cascade.
            if !ok {
                return None;
            }
            let writes = cx.locals.writes.len();
            cx.bind_pattern(&binds)?;
            if let Some((g, unless)) = &guard {
                let (t, e) = cx.condition(g, false)?;
                let stored: SmallVec<[Ty; 0]> = match local {
                    Some(i) => cx.stored_since(i, writes).cloned().collect(),
                    None => SmallVec::new(),
                };
                guarded.set(Some((cx.locals.narrow.clone(), stored)));
                cx.apply(if *unless { &e } else { &t });
            }
            cx.statements(stmts, used, want)
        };
        let ty = self.branches_by(level, used, want, (facts, lasts), then_, |cx| {
            if let Some((narrow, stored)) = guarded.take() {
                cx.join_skipped(&narrow);
                subject.tested_writes.extend(stored);
            }
            if covered {
                cx.reachable = false;
                cx.skip_arms((rest.iter()).filter_map(|a| last(a.statements())), else_);
                return Some(Ty::Nil);
            }
            let Some(next) = &next else {
                return cx.in_arms(level, subject, &[], else_, used, want);
            };
            let ty = cx.in_arms(next, subject, rest, else_, used, want)?;
            record(&mut cx.checked.table.node_types, next, ty.clone());
            Some(ty)
        });
        ty.filter(|_| ok)
    }

    fn match_one(
        &mut self,
        node: &Node<'_>,
        value: &Node<'_>,
        pattern: &Node<'_>,
        required: bool,
    ) -> Option<Ty> {
        let ty = self.expr(value, true)?;
        let left: SmallVec<[Ty; 4]> = ty.members().iter().cloned().collect();
        let mut binds = Vec::new();
        self.pat(pattern, &ty, &left, &mut binds)?;
        if !required {
            let saved = self.snapshot();
            self.bind_pattern(&binds)?;
            self.restore(saved);
            return Some(Ty::Bool);
        }
        self.checked.table.detailed.insert(NodeId::of(node));
        self.bind_pattern(&binds)?;
        Some(Ty::Nil)
    }

    fn bind_pattern(&mut self, binds: &[(Node<'_>, Ty)]) -> Option<()> {
        let mut ok = true;
        for (target, ty) in binds {
            let name = target
                .as_local_variable_target_node()
                .expect("a pattern variable")
                .name();
            ok &= self
                .local_target(target, name.as_slice(), ty.clone())
                .is_some();
        }
        ok.then_some(())
    }

    fn pat<'pr>(
        &mut self,
        pat: &Node<'pr>,
        ty: &Ty,
        left: &[Ty],
        binds: &mut Vec<(Node<'pr>, Ty)>,
    ) -> Option<Cover> {
        let all = || Cover {
            matched: left.iter().cloned().collect(),
            full: left.iter().cloned().collect(),
        };
        let (test, cover) = if let Some(t) = pat.as_local_variable_target_node() {
            let bound = self.env.union(left.iter().cloned());
            if !is_underscore(pat) {
                record(&mut self.checked.table.pat_binds, pat, bound.clone());
                binds.push((t.as_node(), bound));
            }
            (Pat::Any, all())
        } else if let Some(c) = pat.as_capture_pattern_node() {
            let cover = self.pat(&c.value(), ty, left, binds)?;
            let target = c.target();
            let bound = self.env.union(cover.matched.iter().cloned());
            record(
                &mut self.checked.table.pat_binds,
                &target.as_node(),
                bound.clone(),
            );
            binds.push((target.as_node(), bound));
            (Pat::Capture, cover)
        } else if let Some(a) = pat.as_alternation_pattern_node() {
            let before = binds.len();
            let l = self.pat(&a.left(), ty, left, binds);
            let r = self.pat(&a.right(), ty, left, binds);
            let named = |(n, _): &(Node<'pr>, Ty)| {
                n.as_local_variable_target_node()
                    .is_some_and(|t| !t.name().as_slice().starts_with(b"_"))
            };
            if binds[before..].iter().any(named) {
                return self.error(pat, "variables in an alternative pattern are not allowed");
            }
            let (mut l, r) = (l?, r?);
            for m in r.matched {
                if !l.matched.contains(&m) {
                    l.matched.push(m);
                }
            }
            for m in r.full {
                if !l.full.contains(&m) {
                    l.full.push(m);
                }
            }
            (Pat::Alt, l)
        } else if let Some(a) = pat.as_array_pattern_node() {
            self.array_pat(pat, &a, ty, left, binds)?
        } else if let Some(h) = pat.as_hash_pattern_node() {
            self.hash_pat(pat, &h, ty, left, binds)?
        } else if let Some(class) = self.class_cond(pat) {
            let union = self.env.union(left.iter().cloned());
            let test = match self.class_test(&union, &class) {
                Ok(t) => t,
                Err(_) => {
                    return self.error(
                        pat,
                        format!("`in {class}` on a module is not supported yet"),
                    );
                }
            };
            let Some(test) = test else {
                let shown = if pat.as_nil_node().is_some() {
                    "nil"
                } else {
                    &class
                };
                let msg = format!("`{shown}` never matches {}", self.env.ruby_name(&union));
                return self.error(pat, msg);
            };
            let probe = Probe::Is(test.ty.clone());
            let mut cover = Cover::default();
            for m in left {
                if let Some(n) = probe.narrowed(self.env, m, true) {
                    if probe.narrowed(self.env, m, false).is_none() {
                        cover.full.push(m.clone());
                    }
                    cover.matched.push(n);
                }
            }
            let test = IsA {
                always: test.always || cover.full.len() == left.len(),
                ..test
            };
            let test = if test.always {
                Pat::Any
            } else {
                Pat::Class(test)
            };
            (test, cover)
        } else {
            self.value_pat(pat, ty, left)?
        };
        record(&mut self.checked.table.pats, pat, (test, ty.clone()));
        Some(cover)
    }

    fn member_test(
        &mut self,
        pat: &Node<'_>,
        ty: &Ty,
        left: &[Ty],
        what: &str,
        fits: fn(&Ty) -> bool,
    ) -> Option<(Option<IsA>, Ty)> {
        let found: SmallVec<[&Ty; 2]> = left.iter().filter(|m| fits(m)).collect();
        match found[..] {
            [m] if m == ty => Some((None, m.clone())),
            [m] => {
                let always = left.len() == 1;
                let test = IsA {
                    ty: m.clone(),
                    always,
                    class: None,
                };
                Some(((!always).then_some(test), m.clone()))
            }
            [] => {
                let msg = format!("{what} pattern never matches {}", self.env.ruby_name(ty));
                self.error(pat, msg)
            }
            _ => {
                let msg = format!(
                    "{what} pattern on {} is not supported yet",
                    self.env.ruby_name(ty)
                );
                self.error(pat, msg)
            }
        }
    }

    fn array_pat<'pr>(
        &mut self,
        pat: &Node<'pr>,
        a: &ruby_prism::ArrayPatternNode<'pr>,
        ty: &Ty,
        left: &[Ty],
        binds: &mut Vec<(Node<'pr>, Ty)>,
    ) -> Option<(Pat, Cover)> {
        let (class, member) = self.member_test(pat, ty, left, "an array", |m| {
            matches!(m, Ty::Array(_) | Ty::Tuple(_))
        })?;
        let pre: SmallVec<[Node<'pr>; 4]> = a.requireds().iter().collect();
        let post: SmallVec<[Node<'pr>; 2]> = a.posts().iter().collect();
        let rest = a.rest().and_then(|r| r.as_splat_node());
        let fixed = pre.len() + post.len();
        let mut full = class.is_none() || left.len() == 1;
        let test = match &member {
            Ty::Tuple(ts) => {
                let n = ts.len();
                if fixed > n || (rest.is_none() && fixed != n) {
                    let msg = format!(
                        "this pattern never matches {}: it takes {fixed}{} values",
                        self.env.ruby_name(&member),
                        if rest.is_some() { " or more" } else { "" }
                    );
                    return self.error(pat, msg);
                }
                let slots = (0..pre.len()).chain(n - post.len()..n);
                for (p, i) in pre.iter().chain(&post).zip(slots) {
                    let t = &ts[i];
                    let c = self.pat(p, t, t.members(), binds)?;
                    full &= c.full.len() == t.members().len();
                }
                if let Some(t) = rest
                    .as_ref()
                    .and_then(|r| r.expression())
                    .filter(|t| !is_underscore(t))
                {
                    let slice = Ty::Tuple(ts[pre.len()..n - post.len()].into());
                    record(&mut self.checked.table.pat_binds, &t, slice.clone());
                    binds.push((t, slice));
                }
                Pat::Tuple {
                    class: class.clone(),
                    member: member.clone(),
                }
            }
            Ty::Array(elem) => {
                for p in pre.iter().chain(&post) {
                    self.pat(p, elem, elem.members(), binds)?;
                }
                if let Some(t) = rest
                    .as_ref()
                    .and_then(|r| r.expression())
                    .filter(|t| !is_underscore(t))
                {
                    record(&mut self.checked.table.pat_binds, &t, member.clone());
                    binds.push((t, member.clone()));
                }
                full = false;
                Pat::Array {
                    class: class.clone(),
                    member: member.clone(),
                    min: fixed as u32,
                    rest: rest.is_some(),
                }
            }
            _ => unreachable!("an array member"),
        };
        let cover = Cover {
            matched: smallvec::smallvec![member.clone()],
            full: if full {
                smallvec::smallvec![member]
            } else {
                SmallVec::new()
            },
        };
        Some((test, cover))
    }

    fn hash_pat<'pr>(
        &mut self,
        pat: &Node<'pr>,
        h: &ruby_prism::HashPatternNode<'pr>,
        ty: &Ty,
        left: &[Ty],
        binds: &mut Vec<(Node<'pr>, Ty)>,
    ) -> Option<(Pat, Cover)> {
        let (class, member) =
            self.member_test(pat, ty, left, "a hash", |m| matches!(m, Ty::Hash(_)))?;
        let Ty::Hash(kv) = &member else {
            unreachable!("a hash member")
        };
        let (k, v) = &**kv;
        if !k.is_symbol() {
            let msg = format!(
                "a hash pattern needs Symbol keys, got {}",
                self.env.ruby_name(&member)
            );
            return self.error(pat, msg);
        }
        let elements = h.elements();
        for e in &elements {
            let assoc = e.as_assoc_node().expect("validated");
            let value = assoc.value();
            match value.as_implicit_node() {
                Some(imp) => {
                    let target = imp.value();
                    if !is_underscore(&target) {
                        record(&mut self.checked.table.pat_binds, &target, v.clone());
                        binds.push((target, v.clone()));
                    }
                }
                None => {
                    self.pat(&value, v, v.members(), binds)?;
                }
            }
        }
        let exact = h.rest().is_some() || (elements.is_empty() && h.opening_loc().is_some());
        let test = Pat::Hash {
            class,
            member: member.clone(),
            exact,
        };
        let full = elements.is_empty() && !exact;
        let cover = Cover {
            matched: smallvec::smallvec![member.clone()],
            full: if full && left.len() == 1 {
                smallvec::smallvec![member]
            } else {
                SmallVec::new()
            },
        };
        Some((test, cover))
    }

    fn value_pat(&mut self, pat: &Node<'_>, ty: &Ty, left: &[Ty]) -> Option<(Pat, Cover)> {
        let pinned = match pat.as_pinned_variable_node() {
            Some(p) => Some(p.variable()),
            None => pat.as_pinned_expression_node().map(|p| p.expression()),
        };
        let vty = self.expr(pinned.as_ref().unwrap_or(pat), true)?;
        let (member, eq) = match &vty {
            Ty::Nil => {
                return self.class_pat_nil(pat, ty, left);
            }
            Ty::Range(e) if **e == Ty::Int => (Ty::Int, (MethodId::RANGE_INCLUDE, 0)),
            Ty::Bool => (Ty::Bool, (MethodId::BOOL_NOT, 0)),
            t => {
                let eq = builtin(Some(t), "==", Some(t)).filter(|b| b.param.as_ref() == Some(t));
                match eq {
                    Some(b) => (t.clone(), (b.method, b.overload)),
                    None => {
                        let msg = format!(
                            "a pattern cannot compare with {} yet",
                            self.env.ruby_name(t)
                        );
                        return self.error(pat, msg);
                    }
                }
            }
        };
        if !left.contains(&member) {
            let msg = format!(
                "this pattern never matches {}",
                self.env.ruby_name(&self.env.union(left.iter().cloned()))
            );
            return self.error(pat, msg);
        }
        let class = (left.len() > 1 || ty != &member).then(|| IsA {
            ty: member.clone(),
            always: left.len() == 1,
            class: None,
        });
        let class = class.filter(|c| !c.always);
        let cover = Cover {
            matched: smallvec::smallvec![member.clone()],
            full: SmallVec::new(),
        };
        Some((Pat::Value { class, member, eq }, cover))
    }

    fn class_pat_nil(&mut self, pat: &Node<'_>, ty: &Ty, left: &[Ty]) -> Option<(Pat, Cover)> {
        if !left.contains(&Ty::Nil) {
            let msg = format!("`nil` never matches {}", self.env.ruby_name(ty));
            return self.error(pat, msg);
        }
        let always = left.len() == 1;
        let test = IsA {
            ty: Ty::Nil,
            always,
            class: None,
        };
        let cover = Cover {
            matched: smallvec::smallvec![Ty::Nil],
            full: smallvec::smallvec![Ty::Nil],
        };
        Some((if always { Pat::Any } else { Pat::Class(test) }, cover))
    }

    // Not `==` for `nil`: `nil === x` is `x.nil?`, which narrows like `NilClass`.
    fn class_cond<'n>(&self, c: &'n Node<'_>) -> Option<Cow<'n, str>> {
        if c.as_nil_node().is_some() {
            return Some(Cow::Borrowed("NilClass"));
        }
        let name = front::written_constant(c)?;
        if let Some(core) = CORE_CLASSES.iter().find(|core| **core == name) {
            return Some(Cow::Borrowed(core));
        }
        let user = self.env.class_named(&self.full_name(&name)).is_some();
        user.then_some(Cow::Owned(name))
    }

    fn when_symbol(
        &mut self,
        c: &Node<'_>,
        subject: &mut Subject,
        matched: &mut SmallVec<[Ty; 4]>,
    ) -> Option<bool> {
        let (Ty::Symbols(set), Some(sym)) = (&subject.ty, c.as_symbol_node()) else {
            return Some(false);
        };
        let name = String::from_utf8_lossy(sym.unescaped());
        if !set.iter().any(|n| **n == *name) {
            let msg = format!(
                "`when :{name}` never matches {}",
                self.env.ruby_name(&subject.ty)
            );
            return self.error(c, msg);
        }
        let mut rest = SmallVec::new();
        for m in &subject.left {
            let Ty::Symbols(s) = m else {
                rest.push(m.clone());
                continue;
            };
            if s.iter().any(|n| **n == *name) {
                matched.push(Ty::Symbols(Box::new([name.as_ref().into()])));
            }
            let kept: Box<[Box<str>]> = s.iter().filter(|n| ***n != *name).cloned().collect();
            if !kept.is_empty() {
                rest.push(Ty::Symbols(kept));
            }
        }
        if rest.is_empty() {
            self.checked.table.when_exhausts.insert(NodeId::of(c));
        }
        subject.left = rest;
        Some(true)
    }

    fn when_class(
        &mut self,
        c: &Node<'_>,
        subject: &mut Subject,
        class: &str,
        matched: &mut SmallVec<[Ty; 4]>,
    ) -> Option<()> {
        record(&mut self.checked.table.whens, c, (MethodId::IS_A, 0));
        if subject.left.is_empty() {
            return Some(());
        }
        let left = self.env.union(subject.left.iter().cloned());
        let test = match self.class_test(&left, class) {
            Ok(test) => test,
            Err(_) => {
                return self.error(
                    c,
                    format!("`when {class}` on a module is not supported yet"),
                );
            }
        };
        let Some(test) = test else {
            return Some(());
        };
        let probe = Probe::Is(test.ty.clone());
        let mut rest = SmallVec::new();
        for m in &subject.left {
            matched.extend(probe.narrowed(self.env, m, true));
            rest.extend(probe.narrowed(self.env, m, false));
        }
        subject.left = rest;
        record(&mut self.checked.table.tests, c, test);
        Some(())
    }

    fn join_arms(
        &mut self,
        node: &Node<'_>,
        want: Option<&Ty>,
        arms: [Ty; 2],
        lasts: [Option<Node<'_>>; 2],
    ) -> Option<Ty> {
        let [t, e] = &arms;
        if t == e {
            return Some(t.clone());
        }
        let joined = match want {
            Some(w) if self.env.fits(t, w) && self.env.fits(e, w) => w.clone(),
            _ => self.env.union([t.clone(), e.clone()]),
        };
        if joined.untaggable() {
            let msg = format!(
                "branches have different types: {} and {}",
                self.env.ruby_name(t),
                self.env.ruby_name(e)
            );
            return self.error(node, msg);
        }
        for (ty, last) in arms.iter().zip(&lasts) {
            if let Some(last) = last.as_ref().filter(|_| ty != &joined) {
                self.coerce(last, joined.clone());
            }
        }
        Some(joined)
    }

    // Not the locals the body assigns at a `rescue`: a raise may come before
    // any of them, so each clause starts from what held at `begin`.
    fn begin_(
        &mut self,
        node: &Node<'_>,
        begin: &ruby_prism::BeginNode<'_>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let ensure = begin.ensure_clause();
        if begin.rescue_clause().is_none() && ensure.is_none() {
            return self.statements(begin.statements(), used, want);
        }
        if front::retries(begin) {
            // Not narrowed at the start: `retry` runs it again after the clauses' writes.
            self.forget_writes(node);
        }
        let entry = self.locals.defined.clone();
        let (reachable, narrow) = (self.reachable, self.locals.narrow.clone());
        let clobbers = self.locals.ivar_clobbers;
        let lifts = self.lift_candidates(begin);
        let kept = self.lifting.len();
        let scope = self.scope();
        self.lifting.extend(lifts.into_iter().map(|name| Lift {
            scope,
            name,
            declared: None,
        }));
        let else_ = || begin.else_clause().and_then(|e| e.statements());
        let (t, last_main) = match else_() {
            Some(e) => {
                let body = self.statements(begin.statements(), false, None);
                (
                    body.and(self.statements(Some(e), used, want)),
                    last(else_()),
                )
            }
            None => (
                self.statements(begin.statements(), used, want),
                last(begin.statements()),
            ),
        };
        let lifted: Vec<(Rc<[u8]>, usize, Ty)> = self
            .lifting
            .drain(kept..)
            .filter_map(|l| {
                let (i, t) = l.declared?;
                Some((l.name, i, t))
            })
            .collect();
        let mut entry = entry;
        for (_, i, _) in &lifted {
            if entry.len() <= *i {
                entry.resize(*i + 1, false);
            }
            entry[*i] = true;
        }
        if !lifted.is_empty() {
            let table = lifted.iter().map(|(n, _, t)| (Rc::clone(n), t.clone()));
            let table = table.collect();
            self.checked.table.lifted.insert(NodeId::of(node), table);
        }
        let mut exits = vec![self.exit(t, last_main)];
        let body = begin.statements().map(|s| s.as_node());
        let mut clause = begin.rescue_clause();
        while let Some(r) = clause {
            self.locals.defined.clone_from(&entry);
            (self.reachable, self.locals.narrow) = (reachable, narrow.clone());
            if let Some(b) = &body {
                self.forget_checked_writes(b, clobbers);
            }
            let t = self.rescue_clause(&r, begin, used, want);
            exits.push(self.exit(t, last(r.statements())));
            clause = r.subsequent();
        }
        let ty = self.join_exits(node, exits, used, want);
        let Some(e) = ensure else {
            return ty;
        };
        self.ensure(node, &e, &entry, reachable, &narrow, clobbers)
            .and(ty)
    }

    // Not a value: `ensure` runs on every way out, and the `begin` gives what
    // its body or a clause gave.
    fn ensure(
        &mut self,
        node: &Node<'_>,
        ensure: &ruby_prism::EnsureNode<'_>,
        entry: &[bool],
        reachable: bool,
        narrow: &Narrow,
        clobbers: u32,
    ) -> Option<()> {
        let after = std::mem::replace(&mut self.locals.defined, entry.to_vec());
        let joined = std::mem::replace(&mut self.locals.narrow, narrow.clone());
        let left = std::mem::replace(&mut self.reachable, reachable);
        self.forget_checked_writes(node, clobbers);
        let clobbers = self.locals.ivar_clobbers;
        // Not the clause's `$!`: on the way out of a raise it is that exception.
        let handling = self.handling.take();
        let ok = self.statements(ensure.statements(), false, None).is_some();
        self.handling = handling;
        let ensured = std::mem::replace(&mut self.locals.defined, after);
        for (i, _) in (ensured.iter().enumerate())
            .filter(|&(i, &d)| d && !entry.get(i).copied().unwrap_or(false))
        {
            if self.locals.defined.len() <= i {
                self.locals.defined.resize(i + 1, false);
            }
            self.locals.defined[i] = true;
        }
        self.locals.narrow = joined;
        self.forget_checked_writes(&ensure.as_node(), clobbers);
        self.reachable &= left;
        ok.then_some(())
    }

    fn rescue_modifier(
        &mut self,
        node: &Node<'_>,
        n: &ruby_prism::RescueModifierNode<'_>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let entry = self.locals.defined.clone();
        let (reachable, narrow) = (self.reachable, self.locals.narrow.clone());
        let clobbers = self.locals.ivar_clobbers;
        let (expr, fallback) = (n.expression(), n.rescue_expression());
        let t = self.expr_as(&expr, used, want);
        let mut exits = vec![self.exit(t, Some(n.expression()))];
        self.locals.defined = entry;
        (self.reachable, self.locals.narrow) = (reachable, narrow);
        self.forget_checked_writes(&expr, clobbers);
        let standard = self
            .env
            .class_named("StandardError")
            .expect("core declares it");
        let info = self.rescue_info(&[standard]);
        record(&mut self.checked.table.rescues, node, info);
        let current = Some(Ty::Instance(standard, Box::new([])));
        let outer = std::mem::replace(&mut self.handling, current);
        let t = self.expr_as(&fallback, used, want);
        self.handling = outer;
        exits.push(self.exit(t, Some(fallback)));
        self.join_exits(node, exits, used, want)
    }

    fn rescue_clause(
        &mut self,
        r: &ruby_prism::RescueNode<'_>,
        begin: &ruby_prism::BeginNode<'_>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let classes = self.rescued(r);
        if let Some(cs) = &classes {
            let info = self.rescue_info(cs);
            record(&mut self.checked.table.rescues, &r.as_node(), info);
        }
        let bound = match (r.reference(), &classes) {
            (Some(target), Some(cs)) => self.bind_rescued(&target, cs, begin),
            (Some(_), None) => None,
            (None, _) => Some(()),
        };
        let current = classes
            .as_ref()
            .map(|cs| Ty::Instance(self.common_class(cs), Box::new([])));
        let outer = std::mem::replace(&mut self.handling, current);
        let t = self.statements(r.statements(), used, want);
        self.handling = outer;
        classes.and(bound).and(t)
    }

    fn rescued(&mut self, r: &ruby_prism::RescueNode<'_>) -> Option<SmallVec<[ClassId; 2]>> {
        let mut classes = SmallVec::new();
        for e in &r.exceptions() {
            let text = front::class_ref(&e).expect("validated class name");
            let class = self.class_ref(&e).filter(|&c| self.is_exception(c));
            match class {
                Some(c) => classes.push(c),
                None => {
                    self.error::<()>(&e, format!("`{text}` is not an exception class"));
                }
            }
        }
        if classes.len() < r.exceptions().len() {
            return None;
        }
        if classes.is_empty() {
            classes.push(
                self.env
                    .class_named("StandardError")
                    .expect("core declares it"),
            );
        }
        Some(classes)
    }

    fn rescue_info(&self, classes: &[ClassId]) -> RescueInfo {
        let env = self.env;
        let ranges: SmallVec<[(u32, u32); 2]> = (classes.iter())
            .map(|&c| (env.class(c).runtime_id, env.class(c).subtree_end))
            .collect();
        let mut info = RescueInfo { ranges, kinds: 0 };
        for (k, name) in pleon_abi::EXC_KINDS.iter().enumerate() {
            if env
                .class_named(name)
                .is_some_and(|c| info.catches(env.class(c).runtime_id))
            {
                info.kinds |= 1 << k;
            }
        }
        info
    }

    // Not each clause's own classes: clauses that bind one name share its
    // type, the closest class above all they catch.
    fn bind_rescued(
        &mut self,
        target: &Node<'_>,
        classes: &[ClassId],
        begin: &ruby_prism::BeginNode<'_>,
    ) -> Option<()> {
        let name = target
            .as_local_variable_target_node()
            .expect("validated local")
            .name();
        let name = name.as_slice();
        let mut all: SmallVec<[ClassId; 4]> = SmallVec::from_slice(classes);
        let mut clause = begin.rescue_clause();
        while let Some(r) = clause {
            let same = r
                .reference()
                .as_ref()
                .and_then(|t| t.as_local_variable_target_node());
            if same.is_some_and(|l| l.name().as_slice() == name) {
                all.extend(self.quiet_rescued(&r));
            }
            clause = r.subsequent();
        }
        let common = self.common_class(&all);
        let ty = Ty::Instance(common, Box::new([]));
        let at = self.locals.index.get(name).copied();
        let held = match at {
            Some(i) => self.locals.types[i].clone(),
            None => self.widened_local(name),
        };
        // Not one type: a local that holds other values too is narrowed to the
        // class bound here.
        let (declared, bound) = match (held, at) {
            (Some(h @ Ty::Instance(..)), _) if self.env.fits(&ty, &h) => (h.clone(), h),
            // Not widened inside a loop or block: a read before the rebind
            // would see the wider class's object under the narrower type.
            (Some(Ty::Instance(h, _)), Some(i))
                if self.rescue_bound.contains(&i) && self.jumps.is_empty() =>
            {
                let wide = Ty::Instance(self.common_class(&[h, common]), Box::new([]));
                self.locals.types[i] = Some(wide.clone());
                (wide.clone(), wide)
            }
            (Some(h), _) if self.env.fits(&ty, &h) => (h, ty),
            _ => (ty.clone(), ty),
        };
        record(&mut self.checked.table.node_types, target, bound.clone());
        if declared != bound {
            self.widen(NodeId::of(target), declared.clone());
        }
        let held = self.assign(target, name, Some(declared))?;
        let i = self.locals.index[name];
        if held != bound {
            self.narrow_written(i, bound);
        }
        self.rescue_bound.insert(i);
        Some(())
    }

    fn quiet_rescued(&self, r: &ruby_prism::RescueNode<'_>) -> SmallVec<[ClassId; 2]> {
        let mut out: SmallVec<[ClassId; 2]> = (r.exceptions().iter())
            .filter_map(|e| self.class_ref(&e))
            .filter(|&c| self.is_exception(c))
            .collect();
        if r.exceptions().iter().next().is_none() {
            out.extend(self.env.class_named("StandardError"));
        }
        out
    }

    fn common_class(&self, classes: &[ClassId]) -> ClassId {
        let env = self.env;
        let mut common = classes[0];
        for &c in &classes[1..] {
            while !env.is_subclass(c, common) {
                common = env
                    .class(common)
                    .superclass
                    .expect("Exception is above every rescued class");
            }
        }
        common
    }

    fn exit<'n>(&self, ty: Option<Ty>, last: Option<Node<'n>>) -> Exit<'n> {
        Exit {
            defined: self.locals.defined.clone(),
            narrow: self.locals.narrow.clone(),
            reachable: self.reachable,
            ty,
            last,
        }
    }

    // The union of what each live way out gives, or `want` when all fit it,
    // and the locals every one of them assigns.
    fn join_exits(
        &mut self,
        node: &Node<'_>,
        exits: Vec<Exit<'_>>,
        used: bool,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let failed = exits.iter().any(|e| e.ty.is_none());
        let live: SmallVec<[&Exit<'_>; 2]> = exits.iter().filter(|e| e.reachable).collect();
        let Some((first, rest)) = live.split_first() else {
            self.reachable = false;
            return (!failed).then_some(Ty::Nil);
        };
        self.locals.defined.clone_from(&first.defined);
        self.locals.narrow = first.narrow.clone();
        for e in rest {
            join(&mut self.locals.defined, &e.defined);
            self.join_narrow(&e.narrow);
        }
        self.reachable = true;
        if failed {
            return None;
        }
        if !used {
            return Some(Ty::Nil);
        }
        let tys: SmallVec<[Ty; 2]> = live
            .iter()
            .map(|e| e.ty.clone().expect("checked"))
            .collect();
        if tys.iter().all(|t| t == &tys[0]) {
            return Some(tys[0].clone());
        }
        let joined = match want {
            Some(w) if tys.iter().all(|t| self.env.fits(t, w)) => w.clone(),
            _ => self.env.union(tys.iter().cloned()),
        };
        if joined.untaggable() {
            let other = tys.iter().find(|t| *t != &tys[0]).expect("not all equal");
            let msg = format!(
                "branches have different types: {} and {}",
                self.env.ruby_name(&tys[0]),
                self.env.ruby_name(other)
            );
            return self.error(node, msg);
        }
        for (e, ty) in live.iter().zip(&tys) {
            if let Some(last) = e.last.as_ref().filter(|_| ty != &joined) {
                self.coerce(last, joined.clone());
            }
        }
        Some(joined)
    }

    fn loop_(
        &mut self,
        predicate: &Node<'_>,
        body: Option<StatementsNode<'_>>,
        until: bool,
        test_after: bool,
    ) -> Option<Ty> {
        let id = NodeId::of(predicate);
        let body_node = body.as_ref().map(|b| b.as_node());
        let parts = [Some(predicate), body_node.as_ref()];
        // Not optimistic in a generic instance when rechecking: it is checked
        // after the unit, too late to check again.
        let optimistic =
            !self.clobbering_loops.contains(&id) && !(self.rechecking() && self.subst.is_some());
        // Not narrowed at the head: a later iteration sees the body's writes.
        for part in parts.into_iter().flatten() {
            if optimistic {
                self.forget_named_writes(part);
            } else {
                self.forget_writes(part);
            }
        }
        // Not decided from syntax: only the checked types tell whether a call
        // runs user code.
        let head = self.ivar_narrows();
        let verify = optimistic && !head.is_empty();
        let reads = self.locals.narrowed_ivar_reads.len();
        let (clean, dirty) = (self.clean_loops.len(), self.user_code_loops);
        let exit = if test_after {
            self.test_after_loop(predicate, body, until)
        } else {
            self.test_before_loop(predicate, body, until)
        };
        if verify {
            // Not scanned again: each nested loop would rescan all it holds.
            let runs_user_code = self.user_code_loops != dirty
                || parts
                    .into_iter()
                    .flatten()
                    .any(|p| self.loop_may_run_user_code(p, &self.clean_loops[clean..]));
            if !runs_user_code {
                self.clean_loops.truncate(clean);
                self.clean_loops.push(id);
            } else {
                self.user_code_loops += 1;
                let mut read = self.locals.narrowed_ivar_reads[reads..].iter();
                if !read.any(|i| head.contains(i)) {
                    // Not checked again: nothing in the loop relied on them.
                    self.forget_ivar_narrows();
                } else if self.subst.is_some() {
                    // Not queued in a generic instance: it is checked after the
                    // unit, too late to check again.
                    let msg =
                        "a call in this loop may assign an instance variable tested before it";
                    return self.error(predicate, msg);
                } else {
                    self.found_clobbering.push(id);
                }
            }
        }
        // Not applied before the above: it would drop what the exit test proved.
        if let Some(facts) = &exit {
            self.apply(facts);
        }
        exit.map(|_| Ty::Nil)
    }

    fn test_before_loop(
        &mut self,
        predicate: &Node<'_>,
        body: Option<StatementsNode<'_>>,
        until: bool,
    ) -> Option<Facts> {
        let facts = self.condition(predicate, false);
        // Not a fixed point: types never change and the body only adds
        // assignments, so the loop head sees what it saw on entry.
        let (entry, reachable) = (self.snapshot(), self.reachable);
        let narrow = self.locals.narrow.clone();
        if let Some((t, e)) = &facts {
            self.apply(if until { e } else { t });
        }
        self.jumps.push(Jumps::default());
        self.statements(body, false, None);
        let jumps = self.jumps.pop();
        self.locals.narrow = narrow;
        self.restore(entry);
        self.reachable = reachable;
        // Not kept after a `break`: it leaves with the body's facts.
        let escapes = jumps.is_some_and(|j| !j.breaks.is_empty());
        facts.map(|(t, e)| match (escapes, until) {
            (true, _) => Facts::new(),
            (false, true) => t,
            (false, false) => e,
        })
    }

    // Not always tested with the body's locals defined: a `next` can skip
    // the writes before the test, and a `break` leaves before the test.
    fn test_after_loop(
        &mut self,
        predicate: &Node<'_>,
        body: Option<StatementsNode<'_>>,
        until: bool,
    ) -> Option<Facts> {
        let (entry, reachable) = (self.snapshot(), self.reachable);
        let narrow = self.locals.narrow.clone();
        self.jumps.push(Jumps::default());
        self.statements(body, false, None);
        let jumps = self.jumps.pop();
        self.locals.narrow = narrow;
        let skippable = jumps.as_ref().is_some_and(|j| !j.nexts.is_empty());
        let escapes = jumps.is_some_and(|j| !j.breaks.is_empty());
        self.reachable = reachable;
        if skippable {
            self.restore(entry.clone());
        }
        let facts = self.condition(predicate, false);
        if escapes {
            self.restore(entry);
        }
        facts.map(|(t, e)| {
            if escapes {
                return Facts::new();
            }
            let mut after = if until { t } else { e };
            // Not marking a local assigned here: MIR carries out of this loop
            // only the locals assigned before it.
            after.retain(|h| self.locals.defined.get(h.local) == Some(&true));
            after
        })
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
        let message = message.into();
        let notes = self.widening_notes(node, &message);
        self.diagnostics.push(self.unit.error(node, message));
        self.diagnostics.extend(notes);
        None
    }

    // Not left to the message alone: a widened local's type comes from a write
    // that may be far from the read that fails.
    fn widening_notes(&self, node: &Node<'_>, message: &str) -> SmallVec<[Diagnostic; 1]> {
        let mut notes = SmallVec::new();
        if self.widened.is_empty() {
            return notes;
        }
        let call = node.as_call_node();
        let receiver = call.as_ref().and_then(|c| c.receiver());
        let args = call.as_ref().and_then(|c| c.arguments());
        let args = args.iter().flat_map(|a| a.arguments().iter());
        let read = |n: &Node<'_>| {
            let name = (n.as_local_variable_read_node().map(|r| r.name()))
                .or_else(|| Some(n.as_local_variable_operator_write_node()?.name()))?;
            let i = *self.locals.index.get(name.as_slice())?;
            let key = (self.locals.owners[i], Rc::from(name.as_slice()));
            let Widened { ty, at, .. } = self.widened.get(&key)?;
            let ty = self.env.ruby_name(ty);
            let name = String::from_utf8_lossy(name.as_slice());
            message.contains(&*ty).then(|| Diagnostic {
                severity: Severity::Note,
                ..(self.unit)
                    .error_offset(*at, format!("`{name}` is {ty} because of this assignment"))
            })
        };
        notes.extend(read(node));
        notes.extend(receiver.iter().filter_map(read));
        notes.extend(args.filter_map(|a| read(&a)));
        notes
    }
}

type Shadowed = SmallVec<[(Rc<[u8]>, Option<usize>); 4]>;

fn io_method(name: &str, argc: usize) -> Option<(MethodId, u32, Option<Ty>, Ty)> {
    Some(match (name, argc) {
        ("puts", 1) => (MethodId::IO_WRITE, 1, Some(Ty::String), Ty::Nil),
        ("print", 1) => (MethodId::IO_WRITE, 0, Some(Ty::String), Ty::Nil),
        ("gets", 0) => (MethodId::IO_GETS, 0, None, Ty::union([Ty::String, Ty::Nil])),
        ("close", 0) => (MethodId::IO_CLOSE, 0, None, Ty::Nil),
        _ => return None,
    })
}

// The keys `pleon_rt_array_sort_by` orders.
fn sortable(key: &Ty) -> bool {
    match key {
        Ty::Int | Ty::Float | Ty::String => true,
        Ty::Union(m) => {
            m.len() == 2
                && m.iter().any(|t| matches!(t, Ty::Int))
                && m.iter().any(|t| matches!(t, Ty::Float))
        }
        _ => false,
    }
}

pub fn iterator(receiver: &Ty, name: &str) -> Option<MethodId> {
    match (receiver, name) {
        (Ty::Int, "times") => Some(MethodId::INTEGER_TIMES),
        (Ty::Int, "upto") => Some(MethodId::INTEGER_UPTO),
        (Ty::Int, "step") => Some(MethodId::INTEGER_STEP),
        (Ty::Array(_), "each") => Some(MethodId::ARRAY_EACH),
        (Ty::Array(_), "each_with_index") => Some(MethodId::ARRAY_EACH_WITH_INDEX),
        (Ty::Array(_), "map") => Some(MethodId::ARRAY_MAP),
        (Ty::Array(_), "select" | "filter") => Some(MethodId::ARRAY_SELECT),
        (Ty::Hash(_), "each" | "each_pair") => Some(MethodId::HASH_EACH),
        (Ty::Hash(_), "each_key") => Some(MethodId::HASH_EACH_KEY),
        (Ty::Hash(_), "each_value") => Some(MethodId::HASH_EACH_VALUE),
        (Ty::Range(_), "each") => Some(MethodId::RANGE_EACH),
        (Ty::Range(_), "step") => Some(MethodId::RANGE_STEP),
        (Ty::Range(_), "map") => Some(MethodId::ARRAY_MAP),
        (Ty::Range(_), "select" | "filter") => Some(MethodId::ARRAY_SELECT),
        _ => None,
    }
}

// What a condition asks of a local's value.
enum Probe {
    Truthy,
    Is(Ty),
    IsNot(Ty),
}

impl Probe {
    // What a value of member `m` is known to be when the probe gives
    // `holds`, or `None` when it cannot give that.
    fn narrowed(&self, env: &Env, m: &Ty, holds: bool) -> Option<Ty> {
        let may = match self {
            // Not one side only: `false` is a bool and falsy.
            Probe::Truthy if m == &Ty::Bool => true,
            Probe::Truthy => (m != &Ty::Nil) == holds,
            Probe::Is(t @ Ty::Instance(c, _)) => match m {
                Ty::Instance(a, _) if env.is_subclass(*a, *c) => holds,
                // Not ruled out: a subclass of `m` may be one of `c`'s.
                Ty::Instance(a, _) if env.is_subclass(*c, *a) => {
                    return Some(if holds { t.clone() } else { m.clone() });
                }
                _ => !holds,
            },
            Probe::Is(t) => (m == t) == holds,
            Probe::IsNot(t) => (m != t) == holds,
        };
        may.then(|| m.clone())
    }
}

// Not an error on a conflict: the first binding stands, and the argument
// that disagrees then fails to fit its parameter.
fn unify(want: &Ty, got: &Ty, map: &mut Vec<(TyVarId, Ty)>) {
    match (want, got) {
        (Ty::Var(v), _) => {
            if !map.iter().any(|(k, _)| k == v) {
                map.push((*v, got.clone()));
            }
        }
        (Ty::Array(w), Ty::Array(g)) => unify(w, g, map),
        (Ty::Hash(w), Ty::Hash(g)) => {
            unify(&w.0, &g.0, map);
            unify(&w.1, &g.1, map);
        }
        (Ty::Proc(w), Ty::Proc(g)) if w.params.len() == g.params.len() => {
            for (w, g) in w.params.iter().zip(&g.params) {
                unify(w, g, map);
            }
            unify(&w.ret, &g.ret, map);
        }
        _ => {}
    }
}

const CORE_CLASSES: [&str; 7] = [
    "Integer", "Float", "String", "Symbol", "NilClass", "Array", "Hash",
];

// Not a call per element: MIR compares these slot by slot.
// Not `Symbol` where `:a | :b` is wanted and holds it: the literal is that set's member.
fn symbol_literal(sym: &ruby_prism::SymbolNode<'_>, want: Option<&Ty>) -> Ty {
    let name = String::from_utf8_lossy(sym.unescaped());
    let held = want.is_some_and(|w| w.holds_symbol(&name));
    match held {
        true => Ty::Symbols(Box::new([name.into()])),
        false => Ty::Symbol,
    }
}

fn comparable(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::String | Ty::Symbol | Ty::Symbols(_) => true,
        Ty::Tuple(ts) => ts.iter().all(comparable),
        _ => false,
    }
}

// Not an interface or an untyped value: the runtime knows only the
// layouts of concrete types.
fn inspectable(ty: &Ty) -> bool {
    ty.members()
        .iter()
        .all(|m| !matches!(m, Ty::Interface(..) | Ty::Untyped | Ty::Var(_)))
}

struct Subject {
    ty: Ty,
    local: Option<usize>,
    left: SmallVec<[Ty; 4]>,
    // Not every write since `case`: an earlier arm's body does not run before
    // a later arm.
    tested_writes: SmallVec<[Ty; 0]>,
}

impl Subject {
    fn keeps(&self, env: &Env, fact: &Held) -> bool {
        self.tested_writes.iter().all(|t| env.fits(t, &fact.ty))
    }
}

#[derive(Clone)]
enum Src {
    Val(Ty),
    Elem(Ty),
    List(Vec<Src>),
}

pub fn array_parts(ty: &Ty) -> Option<&Ty> {
    match ty {
        Ty::Array(elem) => Some(elem),
        Ty::Union(m) if m.len() == 2 && ty.has_nil() => match m.iter().find(|t| **t != Ty::Nil) {
            Some(Ty::Array(elem)) => Some(elem),
            _ => None,
        },
        _ => None,
    }
}

// Not `Float?`: no union holds a Float, so a missing one raises as `[]` does.
pub fn elem_or_nil(elem: &Ty) -> Ty {
    match elem {
        Ty::Float => Ty::Float,
        _ => Ty::union([elem.clone(), Ty::Nil]),
    }
}

fn innermost<'pr>(node: Node<'pr>) -> Node<'pr> {
    match node.as_parentheses_node().and_then(|p| front::inner(&p)) {
        Some(inner) => innermost(inner),
        None => node,
    }
}

fn last_in_parens(node: Node<'_>) -> Node<'_> {
    match node.as_parentheses_node().and_then(|p| front::last(&p)) {
        Some(last) => last_in_parens(last),
        None => node,
    }
}

fn ty_elem_unsupported(ty: &Ty) -> bool {
    matches!(ty, Ty::Array(e) if e.array_elem_kind().is_none())
}

// A local a lambda reaches, and the scope that owns it.
type Reached = (Rc<[u8]>, NodeId);

// Which locals lambdas reach outside themselves. Prism's `depth` counts the
// block and lambda scopes between a use and the scope that owns the local.
#[derive(Default)]
struct Captures {
    closure_names: FxHashSet<Box<[u8]>>,
    closure_blocks: FxHashSet<NodeId>,
    classes: u32,
    scopes: Vec<(NodeId, bool)>,
    // Per lambda: the outer locals it reaches, with the scope owning each.
    lambdas: FxHashMap<NodeId, Vec<Reached>>,
    written: FxHashSet<Reached>,
    self_users: FxHashSet<NodeId>,
}

impl Captures {
    fn of(unit: &SourceUnit<'_>, closure_names: FxHashSet<Box<[u8]>>) -> Self {
        let mut c = Captures {
            closure_names,
            ..Captures::default()
        };
        let program = unit.ast.node();
        c.scopes.push((NodeId::of(&program), false));
        c.visit(&program);
        c
    }

    fn scoped(&mut self, node: &Node<'_>, lambda: bool, visit: impl FnOnce(&mut Self)) {
        self.scopes.push((NodeId::of(node), lambda));
        visit(self);
        self.scopes.pop();
    }

    fn reach(&mut self, name: &[u8], depth: u32, write: bool) {
        let Some(owner) = self.scopes.len().checked_sub(1 + depth as usize) else {
            return;
        };
        let crossed = &self.scopes[owner + 1..];
        if !crossed.iter().any(|&(_, lambda)| lambda) {
            return;
        }
        let scope = self.scopes[owner].0;
        let known = (self.written.iter())
            .chain(self.lambdas.values().flatten())
            .find(|(n, o)| *o == scope && **n == *name);
        let name = match known {
            Some((n, _)) => Rc::clone(n),
            None => Rc::from(name),
        };
        let reached = (name, scope);
        for &(id, _) in crossed.iter().filter(|&&(_, lambda)| lambda) {
            let names = self.lambdas.entry(id).or_default();
            if !names.contains(&reached) {
                names.push(reached.clone());
            }
        }
        if write {
            self.written.insert(reached);
        }
    }

    fn use_self(&mut self) {
        let lambdas = self.scopes.iter().filter(|&&(_, lambda)| lambda);
        self.self_users.extend(lambdas.map(|&(id, _)| id));
    }
}

impl<'pr> Visit<'pr> for Captures {
    fn visit_def_node(&mut self, node: &ruby_prism::DefNode<'pr>) {
        self.scoped(&node.as_node(), false, |c| {
            ruby_prism::visit_def_node(c, node)
        });
    }

    fn visit_block_node(&mut self, node: &ruby_prism::BlockNode<'pr>) {
        let id = NodeId::of(&node.as_node());
        let closure = self.closure_blocks.contains(&id);
        if closure {
            self.lambdas.entry(id).or_default();
        }
        self.scoped(&node.as_node(), closure, |c| {
            ruby_prism::visit_block_node(c, node)
        });
    }

    fn visit_class_node(&mut self, node: &ruby_prism::ClassNode<'pr>) {
        self.classes += 1;
        ruby_prism::visit_class_node(self, node);
        self.classes -= 1;
    }

    fn visit_module_node(&mut self, node: &ruby_prism::ModuleNode<'pr>) {
        self.classes += 1;
        ruby_prism::visit_module_node(self, node);
        self.classes -= 1;
    }

    fn visit_lambda_node(&mut self, node: &ruby_prism::LambdaNode<'pr>) {
        let id = NodeId::of(&node.as_node());
        self.lambdas.entry(id).or_default();
        self.scoped(&node.as_node(), true, |c| {
            ruby_prism::visit_lambda_node(c, node)
        });
    }

    fn visit_self_node(&mut self, _: &ruby_prism::SelfNode<'pr>) {
        self.use_self();
    }

    fn visit_instance_variable_read_node(&mut self, _: &ruby_prism::InstanceVariableReadNode<'pr>) {
        self.use_self();
    }

    fn visit_instance_variable_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableWriteNode<'pr>,
    ) {
        self.use_self();
        ruby_prism::visit_instance_variable_write_node(self, node);
    }

    fn visit_instance_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableOperatorWriteNode<'pr>,
    ) {
        self.use_self();
        ruby_prism::visit_instance_variable_operator_write_node(self, node);
    }

    fn visit_instance_variable_or_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableOrWriteNode<'pr>,
    ) {
        self.use_self();
        ruby_prism::visit_instance_variable_or_write_node(self, node);
    }

    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        // Not a block's scope: the method it defines has its own locals.
        if let Some(m @ front::Method::Block(..)) = front::Method::of(&node.as_node()) {
            return self.scoped(&node.as_node(), false, |c| {
                m.parameters().inspect(|p| c.visit(p));
                m.body().inspect(|b| c.visit(b));
            });
        }
        if node.receiver().is_none() {
            self.use_self();
        }
        if let Some(b) = node.block().and_then(|b| b.as_block_node())
            && (node.receiver().is_none()
                && self.classes == 0
                && self.closure_names.contains(node.name().as_slice())
                || front::fiber_call(node) == Some("new"))
        {
            self.closure_blocks.insert(NodeId::of(&b.as_node()));
        }
        ruby_prism::visit_call_node(self, node);
    }

    fn visit_super_node(&mut self, node: &ruby_prism::SuperNode<'pr>) {
        self.use_self();
        ruby_prism::visit_super_node(self, node);
    }

    fn visit_forwarding_super_node(&mut self, _: &ruby_prism::ForwardingSuperNode<'pr>) {
        self.use_self();
    }

    fn visit_local_variable_read_node(&mut self, node: &ruby_prism::LocalVariableReadNode<'pr>) {
        self.reach(node.name().as_slice(), node.depth(), false);
    }

    fn visit_local_variable_write_node(&mut self, node: &ruby_prism::LocalVariableWriteNode<'pr>) {
        self.reach(node.name().as_slice(), node.depth(), true);
        ruby_prism::visit_local_variable_write_node(self, node);
    }

    fn visit_local_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
    ) {
        self.reach(node.name().as_slice(), node.depth(), true);
        ruby_prism::visit_local_variable_operator_write_node(self, node);
    }

    fn visit_local_variable_target_node(
        &mut self,
        node: &ruby_prism::LocalVariableTargetNode<'pr>,
    ) {
        self.reach(node.name().as_slice(), node.depth(), true);
    }

    fn visit_instance_variable_target_node(
        &mut self,
        _: &ruby_prism::InstanceVariableTargetNode<'pr>,
    ) {
        self.use_self();
    }
}

#[derive(Default)]
struct CallArgs<'pr>(FxHashMap<NodeId, (&'pr [u8], SmallVec<[NodeId; 3]>)>);

impl<'pr> Visit<'pr> for CallArgs<'pr> {
    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        let ids = (node.receiver().into_iter())
            .chain(front::arg_values(node))
            .map(|n| NodeId::of(&n))
            .collect();
        self.0
            .insert(NodeId::of(&node.as_node()), (node.name().as_slice(), ids));
        ruby_prism::visit_call_node(self, node);
    }
}

// Not a read that sees nil: `x.to_s`, `if x`, `x == y` or passing `x` on
// would go on with nil in Ruby, so only reads that would fail on it count.
fn fetch_locals(body: &Node<'_>) -> FxHashSet<Box<[u8]>> {
    #[derive(Default)]
    struct Uses<'pr> {
        writes: FxHashMap<&'pr [u8], (u32, bool)>,
        reads: FxHashMap<&'pr [u8], u32>,
        needs: FxHashMap<&'pr [u8], u32>,
    }
    fn read<'pr>(n: &Node<'pr>) -> Option<&'pr [u8]> {
        let n = match n.as_parentheses_node() {
            Some(p) => {
                let body = p.body()?.as_statements_node()?.body();
                if body.len() != 1 {
                    return None;
                }
                return read(&body.iter().next()?);
            }
            None => n,
        };
        n.as_local_variable_read_node().map(|r| r.name().as_slice())
    }
    impl<'pr> Uses<'pr> {
        fn need(&mut self, n: &Node<'pr>) {
            if let Some(name) = read(n) {
                *self.needs.entry(name).or_default() += 1;
            }
        }
    }
    impl<'pr> Visit<'pr> for Uses<'pr> {
        fn visit_local_variable_read_node(
            &mut self,
            node: &ruby_prism::LocalVariableReadNode<'pr>,
        ) {
            *self.reads.entry(node.name().as_slice()).or_default() += 1;
        }
        fn visit_local_variable_write_node(
            &mut self,
            node: &ruby_prism::LocalVariableWriteNode<'pr>,
        ) {
            let v = node.value();
            let element = v.as_call_node().is_some_and(|c| {
                c.name().as_slice() == b"[]"
                    && c.receiver().is_some()
                    // Not `a[b..e]`: a slice is an Array, never a missing element.
                    && c.arguments().is_some_and(|a| {
                        a.arguments().len() == 1
                            && a.arguments().iter().all(|x| x.as_range_node().is_none())
                    })
                    && c.block().is_none()
            });
            let e = self.writes.entry(node.name().as_slice()).or_default();
            e.0 += 1;
            e.1 = element;
            ruby_prism::visit_local_variable_write_node(self, node);
        }
        fn visit_local_variable_target_node(
            &mut self,
            node: &ruby_prism::LocalVariableTargetNode<'pr>,
        ) {
            self.writes.entry(node.name().as_slice()).or_default().0 += 2;
        }
        fn visit_local_variable_operator_write_node(
            &mut self,
            node: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
        ) {
            self.writes.entry(node.name().as_slice()).or_default().0 += 2;
            ruby_prism::visit_local_variable_operator_write_node(self, node);
        }
        fn visit_local_variable_or_write_node(
            &mut self,
            node: &ruby_prism::LocalVariableOrWriteNode<'pr>,
        ) {
            self.writes.entry(node.name().as_slice()).or_default().0 += 2;
            ruby_prism::visit_local_variable_or_write_node(self, node);
        }
        fn visit_local_variable_and_write_node(
            &mut self,
            node: &ruby_prism::LocalVariableAndWriteNode<'pr>,
        ) {
            self.writes.entry(node.name().as_slice()).or_default().0 += 2;
            ruby_prism::visit_local_variable_and_write_node(self, node);
        }
        fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
            let name = node.name().as_slice();
            if let Some(r) = node.receiver()
                && !node.is_safe_navigation()
                && !is_nil_method(&String::from_utf8_lossy(name))
                && !matches!(
                    name,
                    b"==" | b"!=" | b"!" | b"===" | b"=~" | b"<=>" | b"equal?"
                )
            {
                self.need(&r);
            }
            let operator = matches!(
                name,
                b"+" | b"-"
                    | b"*"
                    | b"/"
                    | b"%"
                    | b"**"
                    | b"<<"
                    | b">>"
                    | b"&"
                    | b"|"
                    | b"^"
                    | b"<"
                    | b"<="
                    | b">"
                    | b">="
            );
            if operator && node.receiver().is_some() {
                for a in front::arg_values(node) {
                    self.need(&a);
                }
            }
            ruby_prism::visit_call_node(self, node);
        }
        fn visit_return_node(&mut self, node: &ruby_prism::ReturnNode<'pr>) {
            for a in node.arguments().iter().flat_map(|a| a.arguments().iter()) {
                self.need(&a);
            }
            ruby_prism::visit_return_node(self, node);
        }
    }
    let mut uses = Uses::default();
    uses.visit(body);
    (uses.writes.into_iter())
        .filter(|(name, (count, element))| {
            *count == 1
                && *element
                && uses
                    .reads
                    .get(name)
                    .is_some_and(|&r| r > 0 && uses.needs.get(name) == Some(&r))
        })
        .map(|(name, _)| name.into())
        .collect()
}

#[derive(Default)]
struct Reads<'pr>(SmallVec<[&'pr [u8]; 4]>);

impl<'pr> Visit<'pr> for Reads<'pr> {
    fn visit_local_variable_read_node(&mut self, node: &ruby_prism::LocalVariableReadNode<'pr>) {
        self.0.push(node.name().as_slice());
    }
}

#[derive(Default)]
struct Writes<'pr>(SmallVec<[&'pr [u8]; 4]>);

// Not told apart by callee: before the code is checked, any call may run a
// method that assigns an ivar.
struct TouchesIvars(bool);

impl<'pr> Visit<'pr> for TouchesIvars {
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        self.0 |= may_assign_ivars(&node);
    }
    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        self.0 |= may_assign_ivars(&node);
    }
}

struct UserCode<'c, 'a, 'u> {
    checker: &'c Checker<'a, 'u>,
    clean_loops: &'c [NodeId],
    found: bool,
}

impl UserCode<'_, '_, '_> {
    fn check(&mut self, node: &Node<'_>) {
        // Not checked for a plain ivar write: it runs nothing, and the loop head has
        // already dropped the narrow of the ivar it names.
        if self.found || !may_assign_ivars(node) || ivar_write_without_call(node).is_some() {
            return;
        }
        // Not `may_run_user_code` alone: a node with no checked resolution is not
        // proven harmless.
        let table = &self.checker.checked.table;
        let id = NodeId::of(node);
        let resolved = table.calls.contains_key(&id) || table.raises.contains_key(&id);
        self.found = !resolved || self.checker.may_run_user_code(node);
    }

    fn is_clean(&self, predicate: &Node<'_>) -> bool {
        self.clean_loops.contains(&NodeId::of(predicate))
    }
}

impl<'pr> Visit<'pr> for UserCode<'_, '_, '_> {
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        self.check(&node);
    }
    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        self.check(&node);
    }
    fn visit_statements_node(&mut self, node: &StatementsNode<'pr>) {
        if !self.found {
            ruby_prism::visit_statements_node(self, node);
        }
    }
    fn visit_while_node(&mut self, node: &ruby_prism::WhileNode<'pr>) {
        if !self.is_clean(&node.predicate()) {
            ruby_prism::visit_while_node(self, node);
        }
    }
    fn visit_until_node(&mut self, node: &ruby_prism::UntilNode<'pr>) {
        if !self.is_clean(&node.predicate()) {
            ruby_prism::visit_until_node(self, node);
        }
    }
}

fn ivar_write_without_call<'pr>(node: &Node<'pr>) -> Option<&'pr [u8]> {
    let name = if let Some(w) = node.as_instance_variable_write_node() {
        w.name()
    } else if let Some(w) = node.as_instance_variable_or_write_node() {
        w.name()
    } else if let Some(w) = node.as_instance_variable_and_write_node() {
        w.name()
    } else {
        node.as_instance_variable_target_node()?.name()
    };
    Some(name.as_slice())
}

#[derive(Default)]
struct NamedIvarWrites<'pr>(SmallVec<[&'pr [u8]; 4]>);

impl<'pr> NamedIvarWrites<'pr> {
    fn collect(&mut self, node: &Node<'pr>) {
        let name = ivar_write_without_call(node).or_else(|| {
            let w = node.as_instance_variable_operator_write_node()?;
            Some(w.name().as_slice())
        });
        self.0.extend(name);
    }
}

impl<'pr> Visit<'pr> for NamedIvarWrites<'pr> {
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        self.collect(&node);
    }
    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        self.collect(&node);
    }
}

impl<'pr> Visit<'pr> for Writes<'pr> {
    fn visit_local_variable_write_node(&mut self, node: &ruby_prism::LocalVariableWriteNode<'pr>) {
        self.0.push(node.name().as_slice());
        ruby_prism::visit_local_variable_write_node(self, node);
    }

    fn visit_local_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
    ) {
        self.0.push(node.name().as_slice());
        ruby_prism::visit_local_variable_operator_write_node(self, node);
    }

    fn visit_local_variable_or_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOrWriteNode<'pr>,
    ) {
        self.0.push(node.name().as_slice());
        ruby_prism::visit_local_variable_or_write_node(self, node);
    }

    fn visit_local_variable_and_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableAndWriteNode<'pr>,
    ) {
        self.0.push(node.name().as_slice());
        ruby_prism::visit_local_variable_and_write_node(self, node);
    }

    fn visit_local_variable_target_node(
        &mut self,
        node: &ruby_prism::LocalVariableTargetNode<'pr>,
    ) {
        self.0.push(node.name().as_slice());
    }
}

// Not a match by position for keywords: callers name them, so only the
// set and which have defaults must agree with the RBS.
fn shape_mismatch(name: &str, decl: &MethodDecl, def: &front::Method<'_>) -> Option<String> {
    let params = def.params();
    let count = |kind| params.iter().filter(|p| p.kind == kind).count();
    let (required, optional) = (
        count(front::ParamKind::Required),
        count(front::ParamKind::Optional),
    );
    let (shape, site) = (&decl.params, &decl.site);
    if shape.is_positional() && params.len() == required {
        return (required != shape.required).then(|| {
            format!(
                "`{name}` takes {} parameters as declared at {site}, but defines {required}",
                shape.required
            )
        });
    }
    let (want, got) = (shape.required + shape.optional, required + optional);
    if want != got {
        return Some(format!(
            "`{name}` takes {want} positional parameters as declared at {site}, but defines {got}"
        ));
    }
    if let Some((i, p)) = (params.iter().enumerate().take(got))
        .find(|(i, p)| (*i < shape.required) == p.default.is_some())
    {
        let label = String::from_utf8_lossy(p.name);
        return Some(defaults_differ(
            "parameter",
            &label,
            name,
            i < shape.required,
            site,
        ));
    }
    let keywords = params
        .iter()
        .filter(|p| p.kind == front::ParamKind::Keyword);
    for p in keywords.clone() {
        let label = String::from_utf8_lossy(p.name);
        let Some(i) = shape.keyword(p.name) else {
            return Some(format!(
                "`{name}` defines keyword `{label}:`, which is not declared at {site}"
            ));
        };
        let required = shape.keywords[i - shape.required - shape.optional].required;
        if required == p.default.is_some() {
            let label = format!("{label}:");
            return Some(defaults_differ("keyword", &label, name, required, site));
        }
    }
    let missing =
        (shape.keywords.iter()).find(|k| !keywords.clone().any(|p| p.name == k.name.as_bytes()));
    missing.map(|k| {
        format!(
            "`{name}` declares keyword `{}:` at {site}, but does not define it",
            k.name
        )
    })
}

fn defaults_differ(what: &str, label: &str, name: &str, required: bool, site: &str) -> String {
    let (rbs, rb) = if required {
        ("required", "has a default")
    } else {
        ("optional", "has no default")
    };
    format!("{what} `{label}` of `{name}` is {rbs} as declared at {site}, but {rb} here")
}

fn branch_arms<'pr>(node: &Node<'pr>) -> (SmallVec<[Option<Node<'pr>>; 4]>, SmallVec<[NodeId; 4]>) {
    let mut arms: SmallVec<[Option<Node<'pr>>; 4]> = SmallVec::new();
    let mut levels: SmallVec<[NodeId; 4]> = smallvec::smallvec![NodeId::of(node)];
    if let Some(i) = node.as_if_node() {
        arms.push(last(i.statements()));
        arms.push(match i.subsequent() {
            Some(s) => match s.as_else_node() {
                Some(e) => last(e.statements()),
                None => Some(s),
            },
            None => None,
        });
    } else if let Some(u) = node.as_unless_node() {
        arms.push(last(u.statements()));
        arms.push(u.else_clause().and_then(|e| last(e.statements())));
    } else if let Some(c) = node.as_case_node() {
        for w in c.conditions().iter() {
            arms.push(w.as_when_node().and_then(|w| last(w.statements())));
            levels.push(NodeId::of(&w));
        }
        arms.push(c.else_clause().and_then(|e| last(e.statements())));
    } else if let Some(c) = node.as_case_match_node() {
        for w in c.conditions().iter() {
            arms.push(w.as_in_node().and_then(|w| last(w.statements())));
            levels.push(NodeId::of(&w));
        }
        // Not an arm when missing: no match raises instead of giving nil.
        if let Some(e) = c.else_clause() {
            arms.push(last(e.statements()));
        }
    }
    (arms, levels)
}

fn is_branching(node: &Node<'_>) -> bool {
    node.as_if_node().is_some()
        || node.as_unless_node().is_some()
        || node.as_case_node().is_some()
        || node.as_case_match_node().is_some()
}

fn last<'pr>(stmts: Option<StatementsNode<'pr>>) -> Option<Node<'pr>> {
    stmts.and_then(|s| s.body().iter().last())
}

fn local_name(node: &Node<'_>) -> Option<Rc<[u8]>> {
    node.as_local_variable_read_node()
        .map(|r| Rc::from(r.name().as_slice()))
}

fn holds_placeholder(ty: &Ty) -> bool {
    match ty {
        Ty::Array(e) => **e == Ty::Nil || holds_placeholder(e),
        _ => false,
    }
}

fn is_unfilled(ty: &Ty) -> bool {
    holds_placeholder(ty) || matches!(ty, Ty::Hash(kv) if **kv == (Ty::Nil, Ty::Nil))
}

fn same_shape(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Instance(a, _), Ty::Instance(b, _)) => a == b,
        (Ty::Var(_), Ty::Var(_)) => false,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

fn is_empty_hash(node: &Node<'_>) -> bool {
    node.as_hash_node().is_some_and(|h| h.elements().is_empty())
}

fn is_hash_literal(node: &Node<'_>) -> bool {
    node.as_hash_node().is_some() || is_frozen_hash(node)
}

fn is_frozen_hash(node: &Node<'_>) -> bool {
    front::frozen_value(node).is_some_and(|r| r.as_hash_node().is_some())
}

fn is_empty_list(node: &Node<'_>) -> bool {
    is_empty_array(node)
        || node.as_call_node().is_some_and(|c| {
            c.name().as_slice() == b"new"
                && c.arguments().is_none()
                && c.block().is_none()
                && c.receiver()
                    .and_then(|r| r.as_constant_read_node())
                    .is_some_and(|r| r.name().as_slice() == b"Array")
        })
}

// Not typed on its own: `[]` and `{}` take their types from where they go.
fn is_empty_array(node: &Node<'_>) -> bool {
    node.as_array_node()
        .is_some_and(|a| a.elements().iter().next().is_none())
        || node
            .as_hash_node()
            .is_some_and(|h| h.elements().iter().next().is_none())
}

// Not typed on its own either: a lambda's parameter types come from where it goes.
// Not the whole union for an Array or Hash literal: `[1]` for
// `Symbol | Array[Integer]` is checked as the Array. Not narrowed with two
// candidates: either could be meant.
fn literal_want<'t>(node: &Node<'_>, want: &'t Ty) -> &'t Ty {
    let Ty::Union(members) = want else {
        return want;
    };
    let mut fit = members.iter().filter(|m| match m {
        // Not only a literal: a call here is `Array.new`.
        Ty::Array(_) | Ty::Tuple(_) => {
            node.as_array_node().is_some() || node.as_call_node().is_some()
        }
        Ty::Hash(_) => node.as_hash_node().is_some(),
        _ => false,
    });
    match (fit.next(), fit.next()) {
        (Some(m), None) => m,
        _ => want,
    }
}

fn literal_of_literals(node: &Node<'_>) -> bool {
    if let Some(array) = node.as_array_node() {
        return array.elements().iter().all(|e| literal_of_literals(&e));
    }
    if let Some(hash) = node.as_hash_node() {
        return hash.elements().iter().all(|e| {
            (e.as_assoc_node())
                .is_some_and(|a| literal_of_literals(&a.key()) && literal_of_literals(&a.value()))
        });
    }
    node.as_integer_node().is_some()
        || node.as_float_node().is_some()
        || node.as_string_node().is_some()
        || node.as_symbol_node().is_some()
        || node.as_true_node().is_some()
        || node.as_false_node().is_some()
}

fn unrecord_literal(table: &mut TypeTable, node: &Node<'_>) {
    let id = NodeId::of(node);
    table.node_types.remove(&id);
    table.coercions.remove(&id);
    if let Some(array) = node.as_array_node() {
        for e in array.elements().iter() {
            unrecord_literal(table, &e);
        }
    }
    if let Some(hash) = node.as_hash_node() {
        for e in hash.elements().iter().filter_map(|e| e.as_assoc_node()) {
            unrecord_literal(table, &e.key());
            unrecord_literal(table, &e.value());
        }
    }
}

pub fn nilable_tuple(ty: &Ty) -> Option<&[Ty]> {
    match ty {
        Ty::Union(m) if m.len() == 2 && m.contains(&Ty::Nil) => m.iter().find_map(|t| match t {
            Ty::Tuple(ts) => Some(&ts[..]),
            _ => None,
        }),
        _ => None,
    }
}

fn needs_want(node: &Node<'_>) -> bool {
    is_empty_array(node)
        || node.as_lambda_node().is_some()
        || (node.as_call_node()).is_some_and(|c| front::fiber_call(&c) == Some("new"))
        || method_literal(node)
}

// Not a Method of any other call: only the Symbol literal names the method here.
fn method_literal(node: &Node<'_>) -> bool {
    if let Some(c) = node.as_call_node() {
        return c.name().as_slice() == b"method"
            && (c.arguments()).is_some_and(|a| {
                let mut args = a.arguments().iter();
                args.next().is_some_and(|x| x.as_symbol_node().is_some()) && args.next().is_none()
            });
    }
    if let Some(inner) = node.as_parentheses_node().and_then(|p| front::inner(&p)) {
        return method_literal(&inner);
    }
    let Some(branch) = node.as_if_node() else {
        return false;
    };
    fn lone<'pr>(s: Option<ruby_prism::StatementsNode<'pr>>) -> Option<Node<'pr>> {
        let body = s?.body();
        if body.len() == 1 { body.first() } else { None }
    }
    let other = branch
        .subsequent()
        .and_then(|e| e.as_else_node().and_then(|e| lone(e.statements())));
    lone(branch.statements()).is_some_and(|t| method_literal(&t))
        && other.is_some_and(|e| method_literal(&e))
}

// Not objects: Ruby prints them through `to_s`, which user classes may override.
fn printable(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::String | Ty::Symbol | Ty::Symbols(_) => true,
        Ty::Array(elem) => printable(elem),
        // Not a union slot yet: each slot prints through its own type's `puts`.
        Ty::Tuple(ts) => ts
            .iter()
            .all(|t| !matches!(t, Ty::Union(_)) && printable(t)),
        Ty::Union(members) => members.iter().all(|m| m == &Ty::Nil || printable(m)),
        _ => false,
    }
}

fn join(defined: &mut Vec<bool>, other: &[bool]) {
    defined.truncate(other.len());
    for (d, &o) in defined.iter_mut().zip(other) {
        *d &= o;
    }
}

fn cyclic(edges: &[SmallVec<[usize; 2]>]) -> Vec<usize> {
    const UNSEEN: usize = usize::MAX;
    let n = edges.len();
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0; n];
    let mut on_stack = vec![false; n];
    let mut scc = Vec::new();
    let mut work: Vec<(usize, usize)> = Vec::new();
    let mut next = 0;
    let mut found = Vec::new();
    for root in 0..n {
        if index[root] != UNSEEN {
            continue;
        }
        work.push((root, 0));
        while let Some(&mut (v, ref mut at)) = work.last_mut() {
            if *at == 0 {
                index[v] = next;
                low[v] = next;
                next += 1;
                scc.push(v);
                on_stack[v] = true;
            }
            if let Some(&w) = edges[v].get(*at) {
                *at += 1;
                if index[w] == UNSEEN {
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let start = scc.iter().rposition(|&w| w == v).unwrap();
                let members = &scc[start..];
                if members.len() > 1 || edges[v].contains(&v) {
                    found.extend_from_slice(members);
                }
                for &w in members {
                    on_stack[w] = false;
                }
                scc.truncate(start);
            }
        }
    }
    found.sort_unstable();
    found
}

type ProgramNames<'a> = (
    FxHashSet<&'a str>,
    FxHashSet<&'a [u8]>,
    FxHashSet<(&'a str, &'a [u8])>,
    FxHashSet<&'a str>,
);

fn program_names(program: &FxHashSet<Key>) -> ProgramNames<'_> {
    let (mut methods, mut ivars) = (FxHashSet::default(), FxHashSet::default());
    let (mut pairs, mut unsealed) = (FxHashSet::default(), FxHashSet::default());
    for k in program {
        match k {
            Key::Method(_, name) => {
                methods.insert(&**name);
            }
            // Not a constant: `Class#@name` is the only frozen key with a `#`.
            Key::Frozen(name) => {
                if let Some((class, ivar)) = name.split_once('#') {
                    ivars.insert(ivar.as_bytes());
                    pairs.insert((class, ivar.as_bytes()));
                }
            }
            Key::Unsealed(name) => {
                unsealed.insert(&**name);
            }
            Key::Class(_) => {}
        }
    }
    (methods, ivars, pairs, unsealed)
}

// Not past the first other statement: code from there on may call a method
// before a later constant is assigned, where Ruby raises NameError.
fn literal_constants(
    stmts: &ruby_prism::NodeList<'_>,
    user: &FxHashSet<&str>,
) -> (Named<Literal>, Named<Ty>) {
    let mut lits = FxHashMap::default();
    let mut arrays = FxHashMap::default();
    for stmt in stmts.iter() {
        if front::Method::of(&stmt).is_some()
            || front::is_definition(&stmt)
            || front::require_path(&stmt).is_some()
        {
            continue;
        }
        let Some(w) = stmt.as_constant_write_node() else {
            break;
        };
        let name = Rc::from(w.name().as_slice());
        if let Some(lit) = literal_value(&w.value(), &lits) {
            lits.insert(name, lit);
        } else if let Some(ty) = literal_array(&w.value(), &lits) {
            arrays.insert(name, ty);
        } else if !runs_no_user_code(&w.value(), &lits, user) {
            break;
        }
    }
    (lits, arrays)
}

type Named<T> = FxHashMap<Rc<[u8]>, T>;

fn literal_hash(node: &Node<'_>, lits: &Named<Literal>) -> Option<Named<Literal>> {
    let hash = front::frozen_value(node)?.as_hash_node()?;
    let mut map = FxHashMap::default();
    for e in &hash.elements() {
        let assoc = e.as_assoc_node()?;
        let key = assoc.key().as_symbol_node()?;
        map.insert(
            Rc::from(key.unescaped()),
            literal_value(&assoc.value(), lits)?,
        );
    }
    Some(map)
}

// Not a nested class that only defines: its body runs no code that could read
// a constant before the enclosing body assigns it.
fn body_runs_code(def: &front::Definition<'_>, user: &FxHashSet<&str>) -> bool {
    if let Some((_, call)) = &def.record {
        return call.block().is_some();
    }
    let mut lits = FxHashMap::default();
    def.body().any(|s| {
        if let Some(nested) = front::Definition::of(&s) {
            return body_runs_code(&nested, user);
        }
        if let Some(w) = s.as_constant_write_node() {
            let value = w.value();
            if let Some(lit) = literal_value(&value, &lits) {
                lits.insert(Rc::from(w.name().as_slice()), lit);
                return false;
            }
            return literal_array(&value, &lits).is_none()
                && literal_hash(&value, &lits).is_none()
                && !runs_no_user_code(&value, &lits, user);
        }
        front::body_code(&s)
    })
}

// Not a break either: built-ins alone run no method that could read a
// constant before its assignment. Not `new` on a user class: it runs `initialize`.
fn runs_no_user_code(node: &Node<'_>, lits: &Named<Literal>, user: &FxHashSet<&str>) -> bool {
    let literals = node
        .as_array_node()
        .is_some_and(|a| (a.elements().iter()).all(|e| literal_value(&e, lits).is_some()));
    if literals {
        return true;
    }
    struct Calls<'s>(&'s FxHashSet<&'s str>, bool);
    impl<'pr> Visit<'pr> for Calls<'_> {
        fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
            if !self.1 {
                return;
            }
            let name = node.name().as_slice();
            let core_new = name == b"new"
                && (node.receiver().as_ref())
                    .and_then(|r| r.as_constant_read_node())
                    .is_some_and(|r| matches!(r.name().as_slice(), b"Array" | b"Hash" | b"String"));
            self.1 = core_new
                || (name != b"new" && std::str::from_utf8(name).is_ok_and(|n| !self.0.contains(n)));
            ruby_prism::visit_call_node(self, node);
        }
        fn visit_block_argument_node(&mut self, _: &ruby_prism::BlockArgumentNode<'pr>) {
            self.1 = false;
        }
    }
    let mut calls = Calls(user, true);
    calls.visit(node);
    calls.1
}

fn literal_array(node: &Node<'_>, lits: &Named<Literal>) -> Option<Ty> {
    let array = node.as_array_node()?;
    let mut ty = None;
    for e in &array.elements() {
        let t = literal_value(&e, lits)?.ty();
        if ty.get_or_insert_with(|| t.clone()) != &t {
            return None;
        }
    }
    Some(Ty::Array(Box::new(ty?)))
}

fn literal_value(node: &Node<'_>, lits: &Named<Literal>) -> Option<Literal> {
    if let Some(int) = node.as_integer_node() {
        return front::integer_value(&int).map(Literal::Int);
    }
    if let Some(float) = node.as_float_node() {
        return Some(Literal::Float(float.value()));
    }
    if node.as_true_node().is_some() || node.as_false_node().is_some() {
        return Some(Literal::Bool(node.as_true_node().is_some()));
    }
    if let Some(r) = node.as_constant_read_node() {
        return lits.get(r.name().as_slice()).copied();
    }
    if let Some(p) = node.as_parentheses_node() {
        return literal_value(&front::inner(&p)?, lits);
    }
    let call = node.as_call_node()?;
    let (Some(recv), Some(args)) = (call.receiver(), call.arguments()) else {
        return None;
    };
    let [arg] = &args.arguments().iter().collect::<SmallVec<[_; 1]>>()[..] else {
        return None;
    };
    let (Literal::Int(a), Literal::Int(b)) =
        (literal_value(&recv, lits)?, literal_value(arg, lits)?)
    else {
        return None;
    };
    // Not folded past 64 bits: a constant is an i64 literal, and a Bignum is computed where it runs.
    match call.name().as_slice() {
        b"+" => a.checked_add(b),
        b"-" => a.checked_sub(b),
        b"*" => a.checked_mul(b),
        _ => None,
    }
    .map(Literal::Int)
}

// Not user `==`: the runtime compares only elements whose equality it knows.
fn runtime_eq(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::String | Ty::Symbol | Ty::Symbols(_) | Ty::Nil => true,
        Ty::Array(e) => runtime_eq(e),
        Ty::Union(m) => m
            .iter()
            .all(|t| matches!(t, Ty::Int | Ty::Bool | Ty::String | Ty::Nil)),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    Nothing,
    Str,
    Int,
    Float,
    Class,
    Tagged,
}

pub fn interpolable(ty: &Ty) -> Option<Interp> {
    if *ty == Ty::Nil {
        return Some(Interp::Nothing);
    }
    match without_nil(ty) {
        Ty::String | Ty::Symbol | Ty::Symbols(_) => Some(Interp::Str),
        Ty::Int => Some(Interp::Int),
        Ty::Float => Some(Interp::Float),
        Ty::Class(_) => Some(Interp::Class),
        _ => value_to_s(ty).then_some(Interp::Tagged),
    }
}

fn int_float(ty: &Ty) -> bool {
    matches!(ty, Ty::Union(m) if **m == [Ty::Int, Ty::Float])
}

fn numeric_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Float) || int_float(ty)
}

fn numeric_arg(receiver: Option<&Ty>, arg_tys: &[Option<Ty>]) -> bool {
    receiver.is_some_and(numeric_ty) && matches!(arg_tys, [Some(a)] if int_float(a))
}

// Not objects: a user class may override `to_s`, which a union would
// have to dispatch to.
pub fn value_to_s(ty: &Ty) -> bool {
    let scalar = |m: &Ty| {
        matches!(
            m,
            Ty::Nil | Ty::Int | Ty::Float | Ty::Bool | Ty::String | Ty::Symbol | Ty::Symbols(_)
        )
    };
    match ty {
        Ty::Bool => true,
        Ty::Union(ms) => ms
            .iter()
            .all(|m| scalar(m) || matches!(m, Ty::Array(e) if printable(e))),
        _ => false,
    }
}

// Not `T` alone: a constant starts unset, which reads as nil.
pub fn const_held(ty: &Ty) -> Ty {
    Ty::union([ty.clone(), Ty::Nil])
}

pub fn without_nil(ty: &Ty) -> Ty {
    Ty::union(ty.members().iter().filter(|t| **t != Ty::Nil).cloned())
}

// Not any index: `a[e % a.size]` on a local or constant `a` is inside `a`
// for every Integer `e` that cannot rebind `a`, so it never reads nil.
fn index_in_size<'p>(call: &ruby_prism::CallNode<'p>) -> Option<Node<'p>> {
    let recv = call.receiver()?;
    let name = |n: &Node<'_>| {
        n.as_local_variable_read_node()
            .map(|r| r.name().as_slice().to_vec())
            .or_else(|| {
                n.as_constant_read_node()
                    .map(|c| c.name().as_slice().to_vec())
            })
    };
    let arr = name(&recv)?;
    let mut args = front::arg_values(call);
    let (Some(arg), None) = (args.next(), args.next()) else {
        return None;
    };
    let m = arg.as_call_node().filter(|m| m.name().as_slice() == b"%")?;
    let (Some(e), Some(size)) = (m.receiver(), front::arg_values(&m).next()) else {
        return None;
    };
    let size = size.as_call_node()?;
    (matches!(size.name().as_slice(), b"size" | b"length")
        && size.arguments().is_none()
        && size.block().is_none()
        && size
            .receiver()
            .is_some_and(|r| name(&r).as_ref() == Some(&arr)))
    .then_some(e)
}

fn last_value(body: Option<Node<'_>>) -> Option<Node<'_>> {
    let stmts = body?.as_statements_node()?;
    let last = stmts.body().iter().last()?;
    let plain = !is_branching(&last)
        && last.as_case_match_node().is_none()
        && last.as_begin_node().is_none()
        && last.as_return_node().is_none();
    plain.then_some(last)
}

fn operand_nil_error(recv: Option<&Ty>, name: &str) -> Option<(usize, &'static str)> {
    use pleon_abi::exc::{KIND_ARGUMENT, KIND_TYPE};
    let arith = matches!(
        name,
        "+" | "-"
            | "*"
            | "/"
            | "%"
            | "**"
            | "&"
            | "|"
            | "^"
            | "divmod"
            | "fdiv"
            | "div"
            | "modulo"
            | "pow"
    );
    let compare = matches!(name, "<" | "<=" | ">" | ">=");
    match recv? {
        Ty::Int if arith => Some((KIND_TYPE, "nil can't be coerced into Integer")),
        Ty::Float if arith => Some((KIND_TYPE, "nil can't be coerced into Float")),
        Ty::Int if matches!(name, "<<" | ">>") => {
            Some((KIND_TYPE, "no implicit conversion of nil into Integer"))
        }
        Ty::Int if name == "to_s" => {
            Some((KIND_TYPE, "no implicit conversion from nil to integer"))
        }
        Ty::String if name == "+" => Some((KIND_TYPE, "no implicit conversion of nil into String")),
        Ty::String if name == "*" => {
            Some((KIND_TYPE, "no implicit conversion from nil to integer"))
        }
        Ty::String if compare => Some((KIND_ARGUMENT, "comparison of String with nil failed")),
        Ty::Int if compare => Some((KIND_ARGUMENT, "comparison of Integer with nil failed")),
        Ty::Float if compare => Some((KIND_ARGUMENT, "comparison of Float with nil failed")),
        _ => None,
    }
}

fn ivar_reads(unit: &SourceUnit<'_>) -> FxHashSet<Box<[u8]>> {
    struct Reads(FxHashSet<Box<[u8]>>);
    impl Reads {
        fn note(&mut self, name: &[u8]) {
            if !self.0.contains(name) {
                self.0.insert(name.into());
            }
        }
    }
    impl<'pr> Visit<'pr> for Reads {
        fn visit_instance_variable_read_node(
            &mut self,
            node: &ruby_prism::InstanceVariableReadNode<'pr>,
        ) {
            self.note(node.name().as_slice());
        }
        fn visit_instance_variable_operator_write_node(
            &mut self,
            node: &ruby_prism::InstanceVariableOperatorWriteNode<'pr>,
        ) {
            self.note(node.name().as_slice());
            ruby_prism::visit_instance_variable_operator_write_node(self, node);
        }
        fn visit_instance_variable_or_write_node(
            &mut self,
            node: &ruby_prism::InstanceVariableOrWriteNode<'pr>,
        ) {
            self.note(node.name().as_slice());
            ruby_prism::visit_instance_variable_or_write_node(self, node);
        }
        fn visit_instance_variable_and_write_node(
            &mut self,
            node: &ruby_prism::InstanceVariableAndWriteNode<'pr>,
        ) {
            self.note(node.name().as_slice());
            ruby_prism::visit_instance_variable_and_write_node(self, node);
        }
    }
    let mut reads = Reads(FxHashSet::default());
    reads.visit(&unit.ast.node());
    reads.0
}

// Not any object: the runtime formats these without calling Ruby's `to_s`.
fn formattable(ty: &Ty, outer: bool) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::String | Ty::Nil | Ty::Bool | Ty::Symbol | Ty::Symbols(_) => true,
        Ty::Union(m) => m.iter().all(|t| formattable(t, outer)),
        Ty::Array(e) if outer => formattable(e, false),
        Ty::Tuple(ts) if outer => ts.iter().all(|t| formattable(t, false)),
        _ => false,
    }
}

// Not rows of `BUILTINS`: they take two arguments or give a union or an Array.
fn string_method(name: &str, argc: usize) -> Option<(MethodId, &'static [Ty], Ty)> {
    const INT: &[Ty] = &[Ty::Int];
    const INTS: &[Ty] = &[Ty::Int, Ty::Int];
    const STRING: &[Ty] = &[Ty::String];
    const STRING_INT: &[Ty] = &[Ty::String, Ty::Int];
    const STRINGS: &[Ty] = &[Ty::String, Ty::String];
    let nilable = |t| Ty::union([t, Ty::Nil]);
    Some(match (name, argc) {
        ("[]", 2) => (MethodId::STRING_SLICE, INTS, nilable(Ty::String)),
        ("getbyte", 1) => (MethodId::STRING_GETBYTE, INT, nilable(Ty::Int)),
        ("setbyte", 2) => (MethodId::STRING_SETBYTE, INTS, Ty::Int),
        ("bytes", 0) => (MethodId::STRING_BYTES, &[], Ty::Array(Box::new(Ty::Int))),
        ("bytesize", 0) => (MethodId::STRING_BYTESIZE, &[], Ty::Int),
        ("*", 1) => (MethodId::STRING_MUL, INT, Ty::String),
        ("<=>", 1) => (MethodId::STRING_CMP, STRING, Ty::Int),
        ("<", 1) => (MethodId::STRING_LT, STRING, Ty::Bool),
        ("<=", 1) => (MethodId::STRING_LE, STRING, Ty::Bool),
        (">", 1) => (MethodId::STRING_GT, STRING, Ty::Bool),
        (">=", 1) => (MethodId::STRING_GE, STRING, Ty::Bool),
        ("index", 1) => (MethodId::STRING_INDEX, STRING, nilable(Ty::Int)),
        ("index", 2) => (MethodId::STRING_INDEX, STRING_INT, nilable(Ty::Int)),
        ("split", 1) => (
            MethodId::STRING_SPLIT,
            STRING,
            Ty::Array(Box::new(Ty::String)),
        ),
        ("strip", 0) => (MethodId::STRING_STRIP, &[], Ty::String),
        ("lstrip", 0) => (MethodId::STRING_LSTRIP, &[], Ty::String),
        ("rstrip", 0) => (MethodId::STRING_RSTRIP, &[], Ty::String),
        ("to_i", 0) => (MethodId::STRING_TO_I, &[], Ty::Int),
        ("start_with?", 1) => (MethodId::STRING_START_WITH, STRING, Ty::Bool),
        ("end_with?", 1) => (MethodId::STRING_END_WITH, STRING, Ty::Bool),
        ("include?", 1) => (MethodId::STRING_INCLUDE, STRING, Ty::Bool),
        ("gsub", 2) => (MethodId::STRING_GSUB, STRINGS, Ty::String),
        ("sub", 2) => (MethodId::STRING_SUB, STRINGS, Ty::String),
        ("tr", 2) => (MethodId::STRING_TR, STRINGS, Ty::String),
        _ => return None,
    })
}

pub fn nil_conversion(name: &str) -> Option<Ty> {
    match name {
        "to_i" => Some(Ty::Int),
        "to_f" => Some(Ty::Float),
        "to_s" => Some(Ty::String),
        _ => None,
    }
}

fn is_nil_array(node: &Node<'_>) -> bool {
    node.as_array_node().is_some_and(|a| {
        let elements = a.elements();
        elements.len() == 1 && elements.iter().all(|e| e.as_nil_node().is_some())
    })
}

fn nil_responds(name: &str) -> bool {
    matches!(
        name,
        "!" | "!="
            | "!~"
            | "&"
            | "<=>"
            | "=="
            | "==="
            | "=~"
            | "^"
            | "|"
            | "__id__"
            | "__send__"
            | "class"
            | "clone"
            | "define_singleton_method"
            | "display"
            | "dup"
            | "enum_for"
            | "eql?"
            | "equal?"
            | "extend"
            | "freeze"
            | "frozen?"
            | "hash"
            | "inspect"
            | "instance_eval"
            | "instance_exec"
            | "instance_of?"
            | "instance_variable_defined?"
            | "instance_variable_get"
            | "instance_variable_set"
            | "instance_variables"
            | "is_a?"
            | "itself"
            | "kind_of?"
            | "method"
            | "methods"
            | "nil?"
            | "object_id"
            | "private_methods"
            | "protected_methods"
            | "public_method"
            | "public_methods"
            | "public_send"
            | "rationalize"
            | "remove_instance_variable"
            | "respond_to?"
            | "send"
            | "singleton_class"
            | "singleton_method"
            | "singleton_methods"
            | "tap"
            | "then"
            | "to_a"
            | "to_c"
            | "to_enum"
            | "to_f"
            | "to_h"
            | "to_i"
            | "to_r"
            | "to_s"
            | "yield_self"
    )
}

fn is_nil_chain(value: &Node<'_>) -> bool {
    match value.as_instance_variable_write_node() {
        Some(w) => is_nil_chain(&w.value()),
        None => value.as_nil_node().is_some(),
    }
}

// Not read like `fetch` for a call to these: CRuby's nil answers them.
fn is_nil_method(name: &str) -> bool {
    matches!(
        name,
        "nil?"
            | "=="
            | "!="
            | "==="
            | "=~"
            | "!"
            | "is_a?"
            | "kind_of?"
            | "instance_of?"
            | "class"
            | "inspect"
            | "to_s"
            | "to_a"
            | "to_h"
            | "to_i"
            | "to_f"
            | "itself"
            | "frozen?"
            | "hash"
            | "eql?"
            | "equal?"
            | "object_id"
            | "dup"
            | "clone"
            | "freeze"
            | "tap"
            | "then"
            | "respond_to?"
            | "instance_variables"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(src: &str) -> (Result<Checked, Vec<Diagnostic>>, usize, usize) {
        let unit = front::parse("a.rb", src.as_bytes()).unwrap();
        let r = check_unit(&unit, &types::load_env(&[]).0);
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
    fn a_call_resolved_to_a_def_left_unchecked_is_reported() {
        let unit = front::parse("t.rb", b"def f\nend\nf\n").unwrap();
        let sig = "class Object\ndef f: () -> void\nend\n";
        let (env, _) = types::load_env(&[("t.rbs".into(), sig.into())]);
        let collected = collect(&unit, &env, Typing::Declared)
            .unwrap()
            .only(Rc::default());
        let program = collected.defines().collect();
        let constants = FxHashMap::default();
        let checking = collected.check_top(&program, &constants, 0);
        let missed: Vec<_> = checking.expect("checks").missed().collect();
        assert_eq!(missed, [b"f".to_vec()]);
    }

    fn folds(rbs: &str, src: &str) -> usize {
        let (env, diags) = types::load_env(&[("s.rbs".into(), rbs.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        let unit = front::parse("a.rb", src.as_bytes()).unwrap();
        let r = check_unit_with_core(&unit, &env).unwrap_or_else(|d| panic!("{d:?}"));
        r.table.literal_consts.len()
    }

    #[test]
    fn a_nested_class_that_only_defines_keeps_later_constants_folded() {
        let rbs = "class Gauge\n  MODE: Hash[Symbol, Integer]\n  BUF: Array[Integer]\n  class Error < StandardError\n  end\n  class Helper\n    def twice: (Integer x) -> Integer\n    attr_reader size: Integer\n  end\n  def limit: () -> Integer\n  def mode: () -> Integer?\n  def buf: () -> Integer\nend\n";
        let body = "  LIMIT = 4\n  MODE = { a: 1 }.freeze\n  BUF = Array.new(3, 0)\n  def limit = LIMIT\n  def mode = MODE[:a]\n  def buf = BUF.size\n";
        let nested = [
            "  class Error < StandardError; end\n",
            "  class Helper\n    attr_reader :size\n    def twice(x) = x * 2\n    LIMIT = 9\n    LIST = [1, 2]\n  end\n",
        ];
        for lead in nested {
            let src = format!("class Gauge\n{lead}{body}end\n");
            assert_eq!(folds(rbs, &src), 2, "{src}");
        }
        let src = format!("class Gauge\n{body}end\n");
        assert_eq!(folds(rbs, &src), 2, "{src}");
    }

    #[test]
    fn a_nested_class_that_runs_code_keeps_later_constants_in_slots() {
        let rbs = "class Gauge\n  MODE: Hash[Symbol, Integer]\n  class Inner\n    FIRST: Integer\n  end\n  def limit: () -> Integer\n  def mode: () -> Integer?\n  def self.probe: () -> Integer\nend\n";
        let src = "class Gauge\n  def self.probe = 1\n  class Inner\n    FIRST = Gauge.probe\n  end\n  LIMIT = 4\n  MODE = { a: 1 }.freeze\n  def limit = LIMIT\n  def mode = MODE[:a]\nend\n";
        assert_eq!(folds(rbs, src), 0, "{src}");
    }

    #[test]
    fn fibers_must_all_yield_one_type() {
        let rbs = "class Object\n  def fa: () -> Fiber[Integer?]\n  def fb: () -> Fiber[Integer | bool]\nend\n";
        let (env, diags) = types::load_env(&[("s.rbs".into(), rbs.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        let src = "def fa\n  Fiber.new { 1 }\nend\n\ndef fb\n  Fiber.new { true }\nend\n\nFiber.yield 1\n";
        let unit = front::parse("a.rb", src.as_bytes()).unwrap();
        let errs = check_unit(&unit, &env).expect_err("two yield types");
        assert_eq!(errs.len(), 3, "{errs:?}");
        for e in &errs {
            assert!(e.to_string().contains("fibers yield both"), "{e}");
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
    fn block_is_rejected_where_not_yielded_to() {
        assert_eq!(
            messages("puts(1) { }"),
            ["a.rb:1:1: error: `puts` does not take a block"]
        );
    }

    #[test]
    fn unknown_method_is_rejected_for_its_receiver_type() {
        assert_eq!(
            messages("1.foo"),
            ["a.rb:1:1: error: undefined method `foo` for Integer"]
        );
    }

    #[test]
    fn a_core_method_pleon_lacks_is_named_with_its_rbs_signature() {
        let (env, diags) = crate::types::load_env(&[]);
        assert!(diags.is_empty(), "{diags:?}");
        let src = "e = KeyError.new(\"x\")\nputs e.detailed_message\nputs e.no_such\n";
        let unit = front::parse("a.rb", src.as_bytes()).unwrap();
        let diags = check_unit_with_core(&unit, &env).expect_err("expected diagnostics");
        let messages: Vec<String> = diags.iter().map(|d| d.to_string()).collect();
        assert_eq!(
            messages,
            [
                "a.rb:2:6: error: `Exception#detailed_message` is not supported by Pleon yet: \
                 (?highlight: bool?, **untyped ignored) -> String",
                "a.rb:3:6: error: undefined method `no_such` for KeyError",
            ]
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

// Not every Integer ivar: only those no code outside the class's own unit can
// write, whose every write stores a fixnum literal or an `initialize` param
// that every `new` fills with one.
pub type FixnumIvars = FxHashMap<(ClassId, u32), (i64, i64)>;

#[derive(Clone, Copy)]
enum IvarWrite {
    Lit(i64),
    Param(usize),
    Unknown,
}

#[derive(Clone, Copy, PartialEq)]
enum WriteScope {
    Top,
    Class(ClassId),
    Opaque,
}

type Names<'pr> = SmallVec<[&'pr [u8]; 4]>;

struct IvarWrites<'e, 'pr> {
    env: &'e Env,
    scope: WriteScope,
    init: Option<(Names<'pr>, Names<'pr>)>,
    // Not per class: a call named `initialize` can reach any class's.
    reinit: bool,
    writes: FxHashMap<(ClassId, Box<[u8]>), Vec<IvarWrite>>,
    opaque: FxHashSet<Box<[u8]>>,
    ns: Vec<Rc<str>>,
}

impl<'pr> IvarWrites<'_, 'pr> {
    fn full_name(&self, path: &Node<'_>) -> Option<String> {
        let (absolute, path) = front::constant_path(path)?;
        Some(front::qualify(self.ns.last(), absolute, &path))
    }

    fn note(&mut self, name: &[u8], w: IvarWrite) {
        match self.scope {
            WriteScope::Class(c) => self.writes.entry((c, name.into())).or_default().push(w),
            _ => {
                self.opaque.insert(name.into());
            }
        }
    }

    fn classify(&self, value: &Node<'pr>) -> IvarWrite {
        if let Some(n) = value.as_integer_node() {
            return match front::integer_value(&n) {
                Some(v) if (pleon_abi::FIXNUM_MIN..=pleon_abi::FIXNUM_MAX).contains(&v) => {
                    IvarWrite::Lit(v)
                }
                _ => IvarWrite::Unknown,
            };
        }
        let (Some(r), Some((params, written))) = (value.as_local_variable_read_node(), &self.init)
        else {
            return IvarWrite::Unknown;
        };
        let name = r.name().as_slice();
        match params.iter().position(|&p| p == name) {
            Some(k) if r.depth() == 0 && !written.contains(&name) => IvarWrite::Param(k),
            _ => IvarWrite::Unknown,
        }
    }

    fn within(&mut self, scope: WriteScope, f: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.scope, scope);
        f(self);
        self.scope = outer;
    }
}

impl<'pr> Visit<'pr> for IvarWrites<'_, 'pr> {
    // Not by scope: front allows `class` only where definitions go, so
    // one inside a module or class is still a definition.
    fn visit_class_node(&mut self, node: &ruby_prism::ClassNode<'pr>) {
        let full = self.full_name(&node.constant_path());
        let named = full.as_deref().and_then(|n| self.env.class_named(n));
        let scope = match named {
            Some(c) => WriteScope::Class(c),
            None => WriteScope::Opaque,
        };
        let opened = full.is_some();
        self.ns.extend(full.map(Rc::from));
        self.within(scope, |s| ruby_prism::visit_class_node(s, node));
        if opened {
            self.ns.pop();
        }
    }

    fn visit_module_node(&mut self, node: &ruby_prism::ModuleNode<'pr>) {
        let full = self.full_name(&node.constant_path());
        let opened = full.is_some();
        self.ns.extend(full.map(Rc::from));
        self.within(WriteScope::Opaque, |s| {
            ruby_prism::visit_module_node(s, node)
        });
        if opened {
            self.ns.pop();
        }
    }

    fn visit_singleton_class_node(&mut self, node: &ruby_prism::SingletonClassNode<'pr>) {
        self.within(WriteScope::Opaque, |s| {
            ruby_prism::visit_singleton_class_node(s, node)
        });
    }

    fn visit_def_node(&mut self, node: &ruby_prism::DefNode<'pr>) {
        if node.receiver().is_some() {
            return self.within(WriteScope::Opaque, |s| ruby_prism::visit_def_node(s, node));
        }
        let init = (node.name().as_slice() == b"initialize").then(|| {
            let params = (front::def_params(node).iter())
                .take_while(|p| p.kind == front::ParamKind::Required)
                .map(|p| p.name)
                .collect();
            let mut writes = Writes::default();
            if let Some(body) = node.body() {
                writes.visit(&body);
            }
            (params, writes.0)
        });
        let outer = std::mem::replace(&mut self.init, init);
        ruby_prism::visit_def_node(self, node);
        self.init = outer;
    }

    fn visit_block_node(&mut self, node: &ruby_prism::BlockNode<'pr>) {
        let outer = self.init.take();
        ruby_prism::visit_block_node(self, node);
        self.init = outer;
    }

    fn visit_lambda_node(&mut self, node: &ruby_prism::LambdaNode<'pr>) {
        let outer = self.init.take();
        ruby_prism::visit_lambda_node(self, node);
        self.init = outer;
    }

    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        self.reinit |= node.name().as_slice() == b"initialize";
        ruby_prism::visit_call_node(self, node);
    }

    fn visit_symbol_node(&mut self, node: &ruby_prism::SymbolNode<'pr>) {
        self.reinit |= node.unescaped() == b"initialize";
    }

    fn visit_string_node(&mut self, node: &ruby_prism::StringNode<'pr>) {
        self.reinit |= node.unescaped() == b"initialize";
    }

    fn visit_instance_variable_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableWriteNode<'pr>,
    ) {
        let w = self.classify(&node.value());
        self.note(node.name().as_slice(), w);
        ruby_prism::visit_instance_variable_write_node(self, node);
    }

    fn visit_instance_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableOperatorWriteNode<'pr>,
    ) {
        self.note(node.name().as_slice(), IvarWrite::Unknown);
        ruby_prism::visit_instance_variable_operator_write_node(self, node);
    }

    fn visit_instance_variable_or_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableOrWriteNode<'pr>,
    ) {
        self.note(node.name().as_slice(), IvarWrite::Unknown);
        ruby_prism::visit_instance_variable_or_write_node(self, node);
    }

    fn visit_instance_variable_and_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableAndWriteNode<'pr>,
    ) {
        self.note(node.name().as_slice(), IvarWrite::Unknown);
        ruby_prism::visit_instance_variable_and_write_node(self, node);
    }

    fn visit_instance_variable_target_node(
        &mut self,
        node: &ruby_prism::InstanceVariableTargetNode<'pr>,
    ) {
        self.note(node.name().as_slice(), IvarWrite::Unknown);
    }
}

struct NewSites<'t, 'pr> {
    news: &'t [&'t FxHashMap<NodeId, NewInfo>],
    seen: FxHashSet<NodeId>,
    sites: Vec<(u32, SmallVec<[Option<i64>; 4]>)>,
    opaque: Vec<u32>,
    _pr: std::marker::PhantomData<&'pr ()>,
}

impl<'pr> Visit<'pr> for NewSites<'_, 'pr> {
    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        let id = NodeId::of(&node.as_node());
        if node.name().as_slice() == b"new"
            && let Some(info) = self.news.iter().find_map(|t| t.get(&id))
        {
            self.seen.insert(id);
            let args: SmallVec<[Node<'pr>; 4]> = node
                .arguments()
                .into_iter()
                .flat_map(|a| a.arguments().iter())
                .collect();
            let plain = (args.iter()).all(|a| {
                a.as_splat_node().is_none()
                    && a.as_keyword_hash_node().is_none()
                    && a.as_block_argument_node().is_none()
                    && a.as_forwarding_arguments_node().is_none()
            }) && node
                .block()
                .is_none_or(|b| b.as_block_argument_node().is_none());
            match plain {
                true => self.sites.push((
                    info.class_id,
                    (args.iter())
                        .map(|a| {
                            let v = front::integer_value(&a.as_integer_node()?)?;
                            (pleon_abi::FIXNUM_MIN..=pleon_abi::FIXNUM_MAX)
                                .contains(&v)
                                .then_some(v)
                        })
                        .collect(),
                )),
                false => self.opaque.push(info.class_id),
            }
        }
        ruby_prism::visit_call_node(self, node);
    }
}

fn ivar_owner(env: &Env, c: ClassId, name: &[u8]) -> ClassId {
    let mut owner = c;
    while let Some(s) = env.class(owner).superclass
        && env.class(s).ivar(name).is_some()
    {
        owner = s;
    }
    owner
}

// Not per unit: a class whose `initialize` is in another unit, or that has
// none anywhere, proves nothing in the unit that reads or allocates it.
pub fn late_slots<'u>(
    env: &Env,
    units: impl IntoIterator<Item = &'u UnitTable> + Clone,
) -> FxHashSet<(ClassId, u32)> {
    let mut late: FxHashSet<(ClassId, Rc<[u8]>)> = FxHashSet::default();
    let mut inits: FxHashSet<ClassId> = FxHashSet::default();
    for u in units {
        late.extend(u.late_marks.iter().cloned());
        inits.extend(u.inits.iter().copied());
    }
    for (i, class) in env.classes.iter().enumerate() {
        let c = ClassId(i as u32);
        // Not for a singleton class: its class body assigns its ivars,
        // and an unassigned one is an error there.
        if class.core || class.module || class.singleton_of.is_some() {
            continue;
        }
        if inits.contains(&c) {
            continue;
        }
        for ivar in &class.ivars[class.own_ivars..] {
            if !ivar.ty.has_nil() {
                late.insert((c, Rc::clone(&ivar.name)));
            }
        }
    }
    if late.is_empty() {
        return FxHashSet::default();
    }
    let owned: FxHashSet<(ClassId, u32)> = late
        .iter()
        .filter(|(c, name)| ivar_owner(env, *c, name) == *c)
        .filter_map(|(c, name)| Some((*c, env.class(*c).ivar(name)?.offset?)))
        .collect();
    let mut slots = FxHashSet::default();
    for (i, class) in env.classes.iter().enumerate() {
        let c = ClassId(i as u32);
        for ivar in &class.ivars {
            let Some(offset) = ivar.offset else { continue };
            let mut at = Some(c);
            while let Some(a) = at {
                if owned.contains(&(a, offset)) {
                    slots.insert((c, offset));
                    break;
                }
                at = env.class(a).superclass;
            }
        }
    }
    slots
}

pub fn fixnum_ivars(env: &Env, units: &[(&SourceUnit<'_>, &Checked)]) -> FixnumIvars {
    let mut writes = IvarWrites {
        env,
        scope: WriteScope::Top,
        init: None,
        reinit: false,
        writes: FxHashMap::default(),
        opaque: FxHashSet::default(),
        ns: Vec::new(),
    };
    let mut sites: FxHashMap<u32, Vec<SmallVec<[Option<i64>; 4]>>> = FxHashMap::default();
    let mut opaque_news: FxHashSet<u32> = FxHashSet::default();
    for &(unit, checked) in units {
        writes.visit(&unit.ast.node());
        let tables: SmallVec<[&FxHashMap<NodeId, NewInfo>; 4]> = std::iter::once(&checked.table)
            .chain(
                checked
                    .shared
                    .instances
                    .iter()
                    .filter_map(|i| Some(&*i.body.as_ref()?.1)),
            )
            .map(|t| &t.news)
            .collect();
        let mut news = NewSites {
            news: &tables,
            seen: FxHashSet::default(),
            sites: Vec::new(),
            opaque: Vec::new(),
            _pr: std::marker::PhantomData,
        };
        news.visit(&unit.ast.node());
        for (class, args) in news.sites {
            sites.entry(class).or_default().push(args);
        }
        opaque_news.extend(news.opaque);
        // Not trusted when a `new` was recorded for a node no call visit saw,
        // such as a `raise` that builds its exception.
        for t in &tables {
            opaque_news.extend(
                (t.iter())
                    .filter(|(id, _)| !news.seen.contains(id))
                    .map(|(_, i)| i.class_id),
            );
        }
    }
    let exception = env.class_named("Exception");
    let mut out = FixnumIvars::default();
    for (i, class) in env.classes.iter().enumerate() {
        let c = ClassId(i as u32);
        let closed = !class.core
            && !class.module
            && !class.interface
            && class.record.is_none()
            && class.includes.is_empty()
            && class.runtime_id + 1 == class.subtree_end
            && !opaque_news.contains(&class.runtime_id)
            && exception.is_none_or(|e| !env.is_subclass(c, e));
        if !closed {
            continue;
        }
        for ivar in &class.ivars[class.own_ivars..] {
            let (Ty::Int, Some(offset)) = (&ivar.ty, ivar.offset) else {
                continue;
            };
            let setter = format!("{}=", String::from_utf8_lossy(&ivar.name[1..]));
            if writes.opaque.contains(&*ivar.name) || env.lookup(c, &setter).is_some() {
                continue;
            }
            let Some(ws) = writes.writes.get(&(c, Box::from(&*ivar.name))) else {
                continue;
            };
            let calls = sites.get(&class.runtime_id).map_or(&[][..], |v| &v[..]);
            let mut range: Option<(i64, i64)> = None;
            let mut join = |v: i64| {
                range = Some(range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
            };
            let known = ws.iter().all(|w| match *w {
                IvarWrite::Lit(v) => {
                    join(v);
                    true
                }
                IvarWrite::Param(k) => {
                    !writes.reinit
                        && calls.iter().all(|args| match args.get(k) {
                            Some(&Some(v)) => {
                                join(v);
                                true
                            }
                            _ => false,
                        })
                }
                IvarWrite::Unknown => false,
            });
            if known && let Some(r) = range {
                out.insert((c, offset), r);
            }
        }
    }
    out
}

fn collect_fibers(t: &Ty, out: &mut Vec<Ty>) {
    match t {
        Ty::Fiber(y) => {
            if !out.contains(y) {
                out.push((**y).clone());
            }
            collect_fibers(y, out);
        }
        Ty::Instance(_, args) | Ty::Interface(_, args) | Ty::Union(args) | Ty::Tuple(args) => {
            args.iter().for_each(|a| collect_fibers(a, out));
        }
        Ty::Array(e) | Ty::Range(e) => collect_fibers(e, out),
        Ty::Hash(kv) => {
            collect_fibers(&kv.0, out);
            collect_fibers(&kv.1, out);
        }
        Ty::Proc(sig) => {
            sig.params.iter().for_each(|p| collect_fibers(p, out));
            collect_fibers(&sig.ret, out);
        }
        _ => {}
    }
}

impl Checker<'_, '_> {
    // Not a type of its own: a frozen value may only be read, so a flag on the node is enough.
    fn frozen_reads(&self) -> Vec<Diagnostic> {
        let table = &self.checked.table;
        let reads: FxHashSet<NodeId> = (table.typed_consts.iter())
            .filter(|(_, (full, _))| self.defined(&Key::Frozen(Rc::clone(full))))
            .map(|(&id, _)| id)
            .chain(table.frozen_ivar_nodes.iter().copied())
            .collect();
        if reads.is_empty() {
            return Vec::new();
        }
        let root = self.unit.ast.node();
        let mut find = FrozenScopes {
            reads: &reads,
            scopes: Vec::new(),
            stack: Vec::new(),
        };
        find.visit(&root);
        let scopes = find.scopes;
        let mut v = FrozenReads {
            table,
            unit: self.unit,
            void_defs: &self.void_defs,
            reads,
            locals: FxHashMap::default(),
            missed: Default::default(),
            grew: false,
            scopes: Vec::new(),
            allowed: FxHashSet::default(),
            seen: Vec::new(),
            diags: Vec::new(),
        };
        let mut walked = Vec::new();
        let mut unread = Vec::new();
        // Not the whole unit again: a local's taint stays in its scope, so only that scope is visited again.
        for (scope, has_read) in &scopes {
            if !has_read {
                continue;
            }
            v.locals.clear();
            // Not one pass: a loop may read a local before the write that taints it.
            loop {
                v.scopes.clear();
                v.allowed.clear();
                v.seen.clear();
                v.diags.clear();
                v.missed.get_mut().clear();
                v.grew = false;
                v.visit(scope);
                if !v.grew {
                    break;
                }
            }
            walked.append(&mut v.diags);
            for (id, at, kind) in std::mem::take(&mut v.seen) {
                if !v.allowed.contains(&id) {
                    let msg = match kind == Frozen::Deep {
                        true => {
                            "a frozen constant's value, and any Array or Hash inside it, \
                                 can only be read here: as the receiver of a method that does \
                                 not change it, or an argument of `==`, `puts`, `print` or `p`"
                        }
                        false => {
                            "a frozen ivar's value can only be read here: as the receiver \
                                  of a method that does not change it, or an argument of `==`, \
                                  `puts`, `print` or `p`"
                        }
                    };
                    unread.push(self.unit.error_offset(at, msg));
                }
            }
        }
        walked.append(&mut unread);
        walked.sort_by_key(|d| d.offset);
        walked
    }
}

// Not a block: a def, class, module, singleton class or the program owns its locals.
struct FrozenScopes<'a, 'pr> {
    reads: &'a FxHashSet<NodeId>,
    scopes: Vec<(Node<'pr>, bool)>,
    stack: Vec<usize>,
}

impl<'pr> FrozenScopes<'_, 'pr> {
    fn scope(&mut self, node: Node<'pr>, visit: impl FnOnce(&mut Self)) {
        self.scopes.push((node, false));
        self.stack.push(self.scopes.len() - 1);
        visit(self);
        self.stack.pop();
    }

    fn enter(&mut self, node: &Node<'pr>) {
        let constant = node.as_constant_read_node().is_some()
            || node.as_constant_path_node().is_some()
            || node.as_instance_variable_read_node().is_some()
            || node.as_instance_variable_write_node().is_some();
        if constant && self.reads.contains(&NodeId::of(node)) {
            if let Some(&i) = self.stack.last() {
                self.scopes[i].1 = true;
            }
        }
    }
}

impl<'pr> Visit<'pr> for FrozenScopes<'_, 'pr> {
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        self.enter(&node);
    }

    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        self.enter(&node);
    }

    fn visit_program_node(&mut self, node: &ruby_prism::ProgramNode<'pr>) {
        self.scope(node.as_node(), |s| ruby_prism::visit_program_node(s, node));
    }

    fn visit_def_node(&mut self, node: &ruby_prism::DefNode<'pr>) {
        self.scope(node.as_node(), |s| ruby_prism::visit_def_node(s, node));
    }

    fn visit_class_node(&mut self, node: &ruby_prism::ClassNode<'pr>) {
        self.scope(node.as_node(), |s| ruby_prism::visit_class_node(s, node));
    }

    fn visit_module_node(&mut self, node: &ruby_prism::ModuleNode<'pr>) {
        self.scope(node.as_node(), |s| ruby_prism::visit_module_node(s, node));
    }

    fn visit_singleton_class_node(&mut self, node: &ruby_prism::SingletonClassNode<'pr>) {
        self.scope(node.as_node(), |s| {
            ruby_prism::visit_singleton_class_node(s, node)
        });
    }
}

// Not a bool: a constant's elements are frozen too, but an ivar's `freeze` is shallow, as in Ruby.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Frozen {
    No,
    Shallow,
    Deep,
}

struct FrozenReads<'a, 'u> {
    table: &'a TypeTable,
    unit: &'a SourceUnit<'u>,
    void_defs: &'a FxHashSet<NodeId>,
    reads: FxHashSet<NodeId>,
    // Not a set of names: a local holding only an ivar's shallow-frozen value gives unfrozen elements.
    locals: FxHashMap<NodeId, FxHashMap<Box<[u8]>, Frozen>>,
    // Not the names: no allocation, and a collision only costs one more visit.
    missed: std::cell::RefCell<FxHashSet<u64>>,
    grew: bool,
    scopes: Vec<NodeId>,
    allowed: FxHashSet<NodeId>,
    seen: Vec<(NodeId, u32, Frozen)>,
    diags: Vec<Diagnostic>,
}

// Not `to_a`, `to_h`, `clone` or `freeze`: they return the value itself.
const FROZEN_READS: &[&str] = &[
    "[]", "fetch", "dig", "first", "last", "size", "length", "empty?", "include?", "member?",
    "key?", "has_key?", "keys", "values", "sum", "min", "max", "==", "!=", "inspect", "to_s",
    "join", "dup", "count", "sort", "reverse", "index", "take", "drop", "+", "-", "nil?", "!",
];

const FROZEN_ITERATORS: &[&str] = &[
    "each",
    "each_with_index",
    "each_key",
    "each_value",
    "each_pair",
    "map",
    "select",
    "filter",
    "reject",
    "any?",
    "all?",
    "none?",
    "find",
    "find_index",
    "reduce",
    "inject",
    "sum",
    "count",
    "sort_by",
    "min_by",
    "max_by",
];

// Not `map` or `select`: they give a new Array, while these give the receiver back.
const RETURNS_SELF: &[&str] = &[
    "each",
    "each_with_index",
    "each_key",
    "each_value",
    "each_pair",
];

const FRESH_RESULTS: &[&str] = &[
    "dup", "map", "select", "filter", "reject", "sort", "sort_by", "reverse", "+", "-", "take",
    "drop", "keys", "values",
];

// Not `map`: it keeps each block value. These only test or drop it.
const DROPS_BLOCK_VALUE: &[&str] = &[
    "each",
    "each_with_index",
    "each_key",
    "each_value",
    "each_pair",
    "reverse_each",
    "times",
    "upto",
    "downto",
    "loop",
    "select",
    "filter",
    "reject",
    "any?",
    "all?",
    "none?",
    "find",
    "find_index",
    "count",
];

impl FrozenReads<'_, '_> {
    // Not a Tuple immutable: `[]=` writes its slots.
    fn mutable(ty: &Ty) -> bool {
        match ty {
            Ty::Array(_) | Ty::Hash(_) | Ty::Tuple(_) | Ty::Untyped | Ty::Var(_) => true,
            Ty::Union(ts) => ts.iter().any(Self::mutable),
            _ => false,
        }
    }

    fn elements_mutable(ty: &Ty) -> bool {
        match ty {
            Ty::Array(e) => Self::mutable(e),
            Ty::Hash(kv) => Self::mutable(&kv.0) || Self::mutable(&kv.1),
            Ty::Union(ts) => ts.iter().any(Self::elements_mutable),
            Ty::Tuple(ts) => ts.iter().any(Self::mutable),
            _ => false,
        }
    }

    // Not `a[i]`: only a Range index copies, through `__array_range`.
    fn is_range_copy(&self, node: &Node<'_>, name: &str) -> bool {
        name == "[]" && self.table.prelude_calls.contains(&NodeId::of(node))
    }

    // Not a known type: it is taken as mutable, so the check fails closed.
    fn holds(&self, node: &Node<'_>) -> bool {
        (self.table.node_types.get(&NodeId::of(node))).is_none_or(Self::mutable)
    }

    fn builtin(&self, node: &Node<'_>) -> bool {
        (self.table.calls.get(&NodeId::of(node))).is_some_and(|r| !r.runs_user_method())
    }

    fn scope(&self, depth: u32) -> NodeId {
        self.scopes[self.scopes.len() - 1 - depth as usize]
    }

    // Not `grew` for a first write only: a read before a stronger one took the local as weaker.
    fn raise(&mut self, scope: NodeId, name: &[u8], to: Frozen) {
        let at = self.locals.entry(scope).or_default();
        let had = at.get(name).copied().unwrap_or(Frozen::No);
        if had >= to {
            return;
        }
        at.insert(name.into(), to);
        if had != Frozen::No || self.missed.get_mut().contains(&Self::hash(scope, name)) {
            self.grew = true;
        }
    }

    // Not shallow: a block param takes an element of a deep-frozen value.
    fn taint(&mut self, scope: NodeId, name: &[u8]) {
        self.raise(scope, name, Frozen::Deep);
    }

    fn hash(scope: NodeId, name: &[u8]) -> u64 {
        let mut h = rustc_hash::FxHasher::default();
        (scope, name).hash(&mut h);
        h.finish()
    }

    fn local(&self, scope: NodeId, name: &[u8]) -> Frozen {
        if let Some(&k) = self.locals.get(&scope).and_then(|s| s.get(name)) {
            return k;
        }
        self.missed.borrow_mut().insert(Self::hash(scope, name));
        Frozen::No
    }

    fn kind(&self, node: &Node<'_>) -> Frozen {
        let id = NodeId::of(node);
        if node.as_constant_read_node().is_some() || node.as_constant_path_node().is_some() {
            return self.kept(self.reads.contains(&id), Frozen::Deep, node);
        }
        // Not the value only: the write itself hands out the frozen Array too.
        if node.as_instance_variable_read_node().is_some()
            || node.as_instance_variable_write_node().is_some()
        {
            return self.kept(self.reads.contains(&id), Frozen::Shallow, node);
        }
        if let Some(r) = node.as_local_variable_read_node() {
            let k = self.local(self.scope(r.depth()), r.name().as_slice());
            return self.kept(k != Frozen::No, k, node);
        }
        if node.as_it_local_variable_read_node().is_some() {
            let k = self.local(self.scope(0), b"it");
            return self.kept(k != Frozen::No, k, node);
        }
        if let Some(w) = node.as_local_variable_write_node() {
            return self.kind(&w.value());
        }
        if let Some(o) = node.as_or_node() {
            return self.either(&o.left(), &o.right(), node);
        }
        if let Some(a) = node.as_and_node() {
            return self.either(&a.left(), &a.right(), node);
        }
        let Some(call) = node.as_call_node() else {
            return Frozen::No;
        };
        if !self.holds(node) {
            return Frozen::No;
        }
        let name = String::from_utf8_lossy(call.name().as_slice());
        let Some(recv) = call.receiver() else {
            if name != "p" || !self.builtin(node) {
                return Frozen::No;
            }
            let args = call
                .arguments()
                .into_iter()
                .flat_map(|a| a.arguments().iter());
            return args.map(|a| self.kind(&a)).max().unwrap_or(Frozen::No);
        };
        match self.kind(&recv) {
            Frozen::No => Frozen::No,
            // Not frozen past a shallow root: its `freeze` leaves the elements writable, and only a call that gives the receiver back still holds it.
            Frozen::Shallow if RETURNS_SELF.contains(&&*name) => Frozen::Shallow,
            Frozen::Shallow => Frozen::No,
            Frozen::Deep => match self.table.node_types.get(&NodeId::of(node)) {
                Some(ty) if FRESH_RESULTS.contains(&&*name) || self.is_range_copy(node, &name) => {
                    match Self::elements_mutable(ty) {
                        true => Frozen::Deep,
                        false => Frozen::No,
                    }
                }
                _ => Frozen::Deep,
            },
        }
    }

    // Not the right side once the left is Deep, nor `holds` for No: neither changes the result.
    fn either(&self, left: &Node<'_>, right: &Node<'_>, node: &Node<'_>) -> Frozen {
        let mut k = self.kind(left);
        if k != Frozen::Deep {
            k = k.max(self.kind(right));
        }
        match k {
            Frozen::No => Frozen::No,
            _ => self.kept(true, k, node),
        }
    }

    fn kept(&self, frozen: bool, kind: Frozen, node: &Node<'_>) -> Frozen {
        match frozen && self.holds(node) {
            true => kind,
            false => Frozen::No,
        }
    }

    // Not a value that is used: it is dropped, so no alias keeps it.
    fn drop_value(&mut self, node: Option<Node<'_>>) {
        let Some(node) = node else {
            return;
        };
        self.allowed.insert(NodeId::of(&node));
        if let Some(s) = node.as_statements_node() {
            for c in s.body().iter() {
                self.drop_value(Some(c));
            }
        } else if let Some(i) = node.as_if_node() {
            self.drop_value(i.statements().map(|s| s.as_node()));
            self.drop_value(i.subsequent());
        } else if let Some(u) = node.as_unless_node() {
            self.drop_value(u.statements().map(|s| s.as_node()));
            self.drop_value(u.else_clause().map(|e| e.as_node()));
        } else if let Some(e) = node.as_else_node() {
            self.drop_value(e.statements().map(|s| s.as_node()));
        } else if let Some(p) = node.as_parentheses_node() {
            self.drop_value(p.body());
        } else if let Some(b) = node.as_begin_node() {
            self.drop_value(b.statements().map(|s| s.as_node()));
            self.drop_value(b.rescue_clause().map(|r| r.as_node()));
            self.drop_value(b.else_clause().map(|e| e.as_node()));
        } else if let Some(r) = node.as_rescue_node() {
            self.drop_value(r.statements().map(|s| s.as_node()));
            self.drop_value(r.subsequent().map(|r| r.as_node()));
        } else if let Some(c) = node.as_case_node() {
            for w in c.conditions().iter() {
                self.drop_value(
                    w.as_when_node()
                        .and_then(|w| w.statements())
                        .map(|s| s.as_node()),
                );
            }
            self.drop_value(c.else_clause().map(|e| e.as_node()));
        }
    }

    fn params(&mut self, scope: NodeId, block: &ruby_prism::BlockNode<'_>) {
        for implicit in ["it", "_1", "_2", "_3", "_4", "_5", "_6", "_7", "_8", "_9"] {
            self.taint(scope, implicit.as_bytes());
        }
        let Some(p) = block
            .parameters()
            .and_then(|p| p.as_block_parameters_node())
        else {
            return;
        };
        let Some(p) = p.parameters() else {
            return;
        };
        let nodes = (p.requireds().iter()).chain(p.optionals().iter());
        let nodes = nodes.chain(p.rest()).chain(p.posts().iter());
        let nodes = nodes.chain(p.keywords().iter()).chain(p.keyword_rest());
        for n in nodes {
            self.taint_target(scope, &n);
        }
    }

    fn taint_target(&mut self, scope: NodeId, node: &Node<'_>) {
        if let Some(n) = node.as_required_parameter_node() {
            self.taint(scope, n.name().as_slice());
        } else if let Some(n) = node.as_optional_parameter_node() {
            self.taint(scope, n.name().as_slice());
        } else if let Some(n) = node.as_rest_parameter_node() {
            n.name()
                .iter()
                .for_each(|n| self.taint(scope, n.as_slice()));
        } else if let Some(n) = node.as_required_keyword_parameter_node() {
            self.taint(scope, n.name().as_slice());
        } else if let Some(n) = node.as_optional_keyword_parameter_node() {
            self.taint(scope, n.name().as_slice());
        } else if let Some(n) = node.as_keyword_rest_parameter_node() {
            n.name()
                .iter()
                .for_each(|n| self.taint(scope, n.as_slice()));
        } else if let Some(n) = node.as_local_variable_target_node() {
            self.taint(scope, n.name().as_slice());
        } else if let Some(n) = node.as_splat_node() {
            n.expression()
                .iter()
                .for_each(|e| self.taint_target(scope, e));
        } else if let Some(m) = node.as_multi_target_node() {
            let rest = m.rest().into_iter();
            let all = m.lefts().iter().chain(rest).chain(m.rights().iter());
            all.for_each(|n| self.taint_target(scope, &n));
        }
    }

    fn error(&mut self, at: u32, msg: String) {
        self.diags.push(self.unit.error_offset(at, msg));
    }
}

impl<'pr> Visit<'pr> for FrozenReads<'_, '_> {
    fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
        let kind = self.kind(&node);
        if kind != Frozen::No {
            self.seen
                .push((NodeId::of(&node), node.location().start(), kind));
        }
    }

    fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
        let kind = self.kind(&node);
        if kind != Frozen::No {
            self.seen
                .push((NodeId::of(&node), node.location().start(), kind));
        }
    }

    fn visit_program_node(&mut self, node: &ruby_prism::ProgramNode<'pr>) {
        // Not here: a scope nested in this one is visited on its own.
        if !self.scopes.is_empty() {
            return;
        }
        self.scopes.push(NodeId::of(&node.as_node()));
        self.drop_value(Some(node.statements().as_node()));
        ruby_prism::visit_program_node(self, node);
        self.scopes.pop();
    }

    fn visit_def_node(&mut self, node: &ruby_prism::DefNode<'pr>) {
        // Not here: a scope nested in this one is visited on its own.
        if !self.scopes.is_empty() {
            return;
        }
        let id = NodeId::of(&node.as_node());
        self.scopes.push(id);
        if self.void_defs.contains(&id) {
            self.drop_value(node.body());
        }
        ruby_prism::visit_def_node(self, node);
        self.scopes.pop();
    }

    fn visit_class_node(&mut self, node: &ruby_prism::ClassNode<'pr>) {
        // Not here: a scope nested in this one is visited on its own.
        if !self.scopes.is_empty() {
            return;
        }
        self.scopes.push(NodeId::of(&node.as_node()));
        self.drop_value(node.body());
        ruby_prism::visit_class_node(self, node);
        self.scopes.pop();
    }

    fn visit_module_node(&mut self, node: &ruby_prism::ModuleNode<'pr>) {
        // Not here: a scope nested in this one is visited on its own.
        if !self.scopes.is_empty() {
            return;
        }
        self.scopes.push(NodeId::of(&node.as_node()));
        self.drop_value(node.body());
        ruby_prism::visit_module_node(self, node);
        self.scopes.pop();
    }

    fn visit_singleton_class_node(&mut self, node: &ruby_prism::SingletonClassNode<'pr>) {
        // Not here: a scope nested in this one is visited on its own.
        if !self.scopes.is_empty() {
            return;
        }
        self.scopes.push(NodeId::of(&node.as_node()));
        self.drop_value(node.body());
        ruby_prism::visit_singleton_class_node(self, node);
        self.scopes.pop();
    }

    fn visit_block_node(&mut self, node: &ruby_prism::BlockNode<'pr>) {
        self.scopes.push(NodeId::of(&node.as_node()));
        ruby_prism::visit_block_node(self, node);
        self.scopes.pop();
    }

    fn visit_lambda_node(&mut self, node: &ruby_prism::LambdaNode<'pr>) {
        self.scopes.push(NodeId::of(&node.as_node()));
        ruby_prism::visit_lambda_node(self, node);
        self.scopes.pop();
    }

    fn visit_statements_node(&mut self, node: &StatementsNode<'pr>) {
        let body = node.body();
        let last = body.len().saturating_sub(1);
        for (i, c) in body.iter().enumerate() {
            if i < last {
                self.drop_value(Some(c));
            }
        }
        ruby_prism::visit_statements_node(self, node);
    }

    fn visit_while_node(&mut self, node: &ruby_prism::WhileNode<'pr>) {
        self.drop_value(node.statements().map(|s| s.as_node()));
        self.test(&node.predicate());
        ruby_prism::visit_while_node(self, node);
    }

    fn visit_until_node(&mut self, node: &ruby_prism::UntilNode<'pr>) {
        self.drop_value(node.statements().map(|s| s.as_node()));
        self.test(&node.predicate());
        ruby_prism::visit_until_node(self, node);
    }

    fn visit_if_node(&mut self, node: &ruby_prism::IfNode<'pr>) {
        self.test(&node.predicate());
        ruby_prism::visit_if_node(self, node);
    }

    fn visit_unless_node(&mut self, node: &ruby_prism::UnlessNode<'pr>) {
        self.test(&node.predicate());
        ruby_prism::visit_unless_node(self, node);
    }

    fn visit_and_node(&mut self, node: &ruby_prism::AndNode<'pr>) {
        self.test(&node.left());
        self.test(&node.right());
        ruby_prism::visit_and_node(self, node);
    }

    fn visit_or_node(&mut self, node: &ruby_prism::OrNode<'pr>) {
        self.test(&node.left());
        self.test(&node.right());
        ruby_prism::visit_or_node(self, node);
    }

    fn visit_local_variable_write_node(&mut self, node: &ruby_prism::LocalVariableWriteNode<'pr>) {
        self.keep(
            self.scope(node.depth()),
            node.name().as_slice(),
            &node.value(),
        );
        ruby_prism::visit_local_variable_write_node(self, node);
    }

    fn visit_local_variable_or_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOrWriteNode<'pr>,
    ) {
        self.keep(
            self.scope(node.depth()),
            node.name().as_slice(),
            &node.value(),
        );
        ruby_prism::visit_local_variable_or_write_node(self, node);
    }

    fn visit_local_variable_and_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableAndWriteNode<'pr>,
    ) {
        self.keep(
            self.scope(node.depth()),
            node.name().as_slice(),
            &node.value(),
        );
        ruby_prism::visit_local_variable_and_write_node(self, node);
    }

    fn visit_local_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
    ) {
        let kind = self.local(self.scope(node.depth()), node.name().as_slice());
        if kind != Frozen::No {
            let whose = if kind == Frozen::Deep {
                "constant's"
            } else {
                "ivar's"
            };
            let msg = format!("`{}` may change a frozen {whose} value", {
                String::from_utf8_lossy(node.binary_operator().as_slice())
            });
            self.error(node.location().start(), msg);
        }
        ruby_prism::visit_local_variable_operator_write_node(self, node);
    }

    fn visit_call_node(&mut self, call: &CallNode<'pr>) {
        let node = call.as_node();
        let name = String::from_utf8_lossy(call.name().as_slice());
        let block = call.block();
        let literal_block = block.as_ref().and_then(|b| b.as_block_node());
        let recv_kind = call.receiver().map_or(Frozen::No, |r| self.kind(&r));
        if let Some(recv) = call.receiver().filter(|_| recv_kind != Frozen::No) {
            self.allowed.insert(NodeId::of(&recv));
            let reads = match (&block, &literal_block) {
                (None, _) => FROZEN_READS.contains(&&*name),
                (Some(_), Some(_)) => FROZEN_ITERATORS.contains(&&*name),
                _ => false,
            };
            let deep = recv_kind == Frozen::Deep;
            if let (true, true, Some(b)) = (reads, deep, &literal_block) {
                self.params(NodeId::of(&b.as_node()), b);
            } else if !reads {
                let whose = if deep { "constant's" } else { "ivar's" };
                let msg = format!("`{name}` may change a frozen {whose} value");
                self.error(call.location().start(), msg);
            }
        }
        // Not any call: only the builtins that compare, or print, their arguments.
        let compares = matches!(&*name, "==" | "!=");
        let prints = call.receiver().is_none() && matches!(&*name, "puts" | "print" | "p");
        if (compares || prints) && self.builtin(&node) {
            for a in call
                .arguments()
                .into_iter()
                .flat_map(|a| a.arguments().iter())
            {
                self.test(&a);
            }
        }
        if let Some(b) = literal_block.filter(|_| DROPS_BLOCK_VALUE.contains(&&*name)) {
            if self.builtin(&node) {
                self.drop_value(b.body());
            }
        }
        ruby_prism::visit_call_node(self, call);
    }
}

impl FrozenReads<'_, '_> {
    fn test(&mut self, node: &Node<'_>) {
        if self.kind(node) != Frozen::No {
            self.allowed.insert(NodeId::of(node));
        }
    }

    fn keep(&mut self, scope: NodeId, name: &[u8], value: &Node<'_>) {
        let kind = self.kind(value);
        if kind != Frozen::No {
            self.allowed.insert(NodeId::of(value));
            self.raise(scope, name, kind);
        }
    }
}
