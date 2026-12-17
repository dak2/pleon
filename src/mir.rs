use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use ruby_prism::{
    BlockNode, DefNode, ElseNode, InterpolatedStringNode, LocalVariableOperatorWriteNode,
    LocalVariableWriteNode, Node, ReturnNode, StatementsNode, Visit, WhenNode,
};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::{SmallVec, smallvec};

use crate::check::{
    self, Checked, DefInfo, DefKind, Fill, Interp, LambdaOwner, MethodId, MethodOpWrite, NodeId,
    OrWriteTys, Promote, Resolution, TypeTable, UnitTable,
};
use crate::front::{self, SourceUnit};
pub use crate::types::Boxed;
use crate::types::{ClassId, MethodDecl, Params, Repr, Ty};

mod headers;
mod pure;
mod ranges;
mod rotate;
mod scalar;
mod settle;
mod speculate;
mod unset;

pub use pure::unroll_pure_recursion;
pub use rotate::rotate_tail_calls;
pub use settle::settle_ivars;
pub use speculate::{speculate, version_holes};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Value(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FuncId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SiteId(pub u32);

impl SiteId {
    // Not a frame: a call under it is left out of backtraces.
    pub const NONE: SiteId = SiteId(u32::MAX);
}

// One `file:line:in 'label'` of a backtrace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SiteFrame {
    pub file: Arc<str>,
    pub line: u32,
    pub label: Arc<str>,
}

// Not one frame per site: inlined methods and blocks keep the frames CRuby
// would show for them, innermost first.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Site {
    pub frames: Box<[SiteFrame]>,
    // What error_highlight appends to the message of an ArgumentError here.
    pub note: Option<Box<str>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuntimeFn {
    Init,
    Shutdown,
    PutsI64,
    PutsBool,
    PutsStr,
    StrConcat,
    StrEq,
    StrLength,
    IntToS,
    StrBufNew,
    StrBufPushStr,
    StrBufFinish,
    ZeroDivision,
    Alloc,
    ArrayNew,
    ArrayWithCapacity,
    ArrayGrow,
    IndexError,
    PutsArray,
    BoxFloat,
    PutsTagged,
    PutsF64,
    FloatToS,
    IntFloatCmp,
    StrBufPushFloat,
    SymToS,
    StrToSym,
    HashNew,
    HashFind,
    HashFindObj,
    HashFindStr,
    HashInsert,
    HashInsertObj,
    HashRemoveAt,
    HashKeys,
    HashValues,
    KeyError,
    KeyErrorObj,
    HashFrozenError,
    ObjectId,
    StepError,
    ArraySlot,
    HoleError,
    NegativeSize,
    RaiseObject,
    ExcTake,
    ExcRestore,
    ExcMessage,
    ErrinfoGet,
    ErrinfoSet,
    Reraise,
    ClassName,
    PutsClass,
    Exit,
    Abort,
    ExitNow,
    ExcFullMessage,
    ExcBacktrace,
    ExcWithMessage,
    ArraySlice,
    InspectObj,
    InspectTagged,
    NoMatch,
    InspectRest,
    RaiseKind,
    Argv,
    GcRoot,
    PrintStr,
    PrintF64,
    PrintBool,
    PutcI64,
    PutcStr,
    IntChr,
    ChrError,
    ArrayShift,
    ArrayEq,
    ArrayReverse,
    ArrayRotate,
    ArrayFillFirst,
    ArraySplice,
    ArrayTimes,
    StrAt,
    WriteStr,
    FileOpen,
    FileDelete,
    IoWrite,
    IoGets,
    IoClose,
    ClockGettime,
    ClockGettimeInt,
    ClockId,
    FloatRound,
    ArraySortBy,
    ArrayPackBytes,
    ArrayTranspose,
    HashDup,
    StrLit,
    StrDup,
    StrB,
    StrUplus,
    StrUminus,
    StrFreeze,
    StrFrozen,
    StrAppend,
    StrAppendCp,
    HashInsertStr,
    StrBytesize,
    StrGetbyte,
    StrGetbyteFetch,
    StrSetbyte,
    StrSlice,
    StrMul,
    StrGsub,
    StrSub,
    StrTr,
    StrFormat,
    StrFormatN,
    FileBinread,
    FileBinwrite,
    FileReadable,
    FileBasename,
    FileExpandPath,
    StrCmp,
    StrIndex,
    StrSplit,
    StrStrip,
    StrAffix,
    StrInclude,
    IntAdd,
    IntSub,
    IntMul,
    IntNeg,
    IntAbs,
    IntCmp,
    IntEq,
    IntFromI64,
    IntToLong,
    IntToSTagged,
    PutsIntTagged,
    PrintIntTagged,
    StrBufPushIntTagged,
    IntDiv,
    IntMod,
    IntPow,
    IntShift,
    IntToF,
    IntFloatCmpTagged,
    FloatToInt,
    IntFromDecimal,
    IntegerOfStrTagged,
    StrToITagged,
    IntBits,
    IntLowWord,
    IntToSRadix,
    NumCmp,
    CmpFail,
    IntEven,
    StrBytesTagged,
    RangeToATagged,
    RangeSumTagged,
    FiberNew,
    FiberResume,
    FiberYield,
    ToSTagged,
    ToITagged,
    StrBufPushTagged,
    CompiledOut,
}

impl RuntimeFn {
    pub const COUNT: usize = 167;

    pub fn symbol(self) -> &'static str {
        match self {
            RuntimeFn::Init => "pleon_rt_init",
            RuntimeFn::Shutdown => "pleon_rt_shutdown",
            RuntimeFn::PutsI64 => "pleon_rt_puts_i64",
            RuntimeFn::PutsBool => "pleon_rt_puts_bool",
            RuntimeFn::PutsStr => "pleon_rt_puts_str",
            RuntimeFn::StrConcat => "pleon_rt_str_concat",
            RuntimeFn::StrEq => "pleon_rt_str_eq",
            RuntimeFn::StrLength => "pleon_rt_str_length",
            RuntimeFn::IntToS => "pleon_rt_int_to_s",
            RuntimeFn::StrBufNew => "pleon_rt_strbuf_new",
            RuntimeFn::StrBufPushStr => "pleon_rt_strbuf_push_str",
            RuntimeFn::StrBufFinish => "pleon_rt_strbuf_finish",
            RuntimeFn::ZeroDivision => "pleon_rt_zero_division",
            RuntimeFn::Alloc => "pleon_rt_alloc",
            RuntimeFn::ArrayNew => "pleon_rt_array_new",
            RuntimeFn::ArrayWithCapacity => "pleon_rt_array_with_capacity",
            RuntimeFn::ArrayGrow => "pleon_rt_array_grow",
            RuntimeFn::IndexError => "pleon_rt_index_error",
            RuntimeFn::PutsArray => "pleon_rt_puts_array",
            RuntimeFn::BoxFloat => "pleon_rt_box_float",
            RuntimeFn::PutsTagged => "pleon_rt_puts_tagged",
            RuntimeFn::PutsF64 => "pleon_rt_puts_f64",
            RuntimeFn::FloatToS => "pleon_rt_float_to_s",
            RuntimeFn::IntFloatCmp => "pleon_rt_int_float_cmp",
            RuntimeFn::StrBufPushFloat => "pleon_rt_strbuf_push_float",
            RuntimeFn::SymToS => "pleon_rt_sym_to_s",
            RuntimeFn::StrToSym => "pleon_rt_str_to_sym",
            RuntimeFn::HashNew => "pleon_rt_hash_new",
            RuntimeFn::HashFind => "pleon_rt_hash_find",
            RuntimeFn::HashFindObj => "pleon_rt_hash_find_obj",
            RuntimeFn::HashFindStr => "pleon_rt_hash_find_str",
            RuntimeFn::HashInsert => "pleon_rt_hash_insert",
            RuntimeFn::HashInsertObj => "pleon_rt_hash_insert_obj",
            RuntimeFn::HashRemoveAt => "pleon_rt_hash_remove_at",
            RuntimeFn::HashKeys => "pleon_rt_hash_keys",
            RuntimeFn::HashValues => "pleon_rt_hash_values",
            RuntimeFn::KeyError => "pleon_rt_key_error",
            RuntimeFn::KeyErrorObj => "pleon_rt_key_error_obj",
            RuntimeFn::HashFrozenError => "pleon_rt_hash_frozen_error",
            RuntimeFn::ObjectId => "pleon_rt_object_id",
            RuntimeFn::StepError => "pleon_rt_step_error",
            RuntimeFn::ArraySlot => "pleon_rt_array_slot",
            RuntimeFn::HoleError => "pleon_rt_hole_error",
            RuntimeFn::NegativeSize => "pleon_rt_negative_size",
            RuntimeFn::RaiseObject => "pleon_rt_raise_object",
            RuntimeFn::ExcTake => "pleon_rt_exc_take",
            RuntimeFn::ExcRestore => "pleon_rt_exc_restore",
            RuntimeFn::ExcMessage => "pleon_rt_exc_message",
            RuntimeFn::ErrinfoGet => "pleon_rt_errinfo_get",
            RuntimeFn::ErrinfoSet => "pleon_rt_errinfo_set",
            RuntimeFn::Reraise => "pleon_rt_reraise",
            RuntimeFn::ClassName => "pleon_rt_class_name",
            RuntimeFn::PutsClass => "pleon_rt_puts_class",
            RuntimeFn::Exit => "pleon_rt_exit",
            RuntimeFn::Abort => "pleon_rt_abort",
            RuntimeFn::ExitNow => "pleon_rt_exit_now",
            RuntimeFn::CompiledOut => "pleon_rt_compiled_out",
            RuntimeFn::ExcFullMessage => "pleon_rt_exc_full_message",
            RuntimeFn::ExcBacktrace => "pleon_rt_exc_backtrace",
            RuntimeFn::ExcWithMessage => "pleon_rt_exc_with_message",
            RuntimeFn::ArraySlice => "pleon_rt_array_slice",
            RuntimeFn::ArrayRotate => "pleon_rt_array_rotate",
            RuntimeFn::ArrayFillFirst => "pleon_rt_array_fill_first",
            RuntimeFn::ArraySplice => "pleon_rt_array_splice",
            RuntimeFn::ArrayTimes => "pleon_rt_array_times",
            RuntimeFn::InspectObj => "pleon_rt_inspect_obj",
            RuntimeFn::InspectTagged => "pleon_rt_inspect_tagged",
            RuntimeFn::NoMatch => "pleon_rt_no_match",
            RuntimeFn::InspectRest => "pleon_rt_inspect_rest",
            RuntimeFn::FiberNew => "pleon_rt_fiber_new",
            RuntimeFn::FiberResume => "pleon_rt_fiber_resume",
            RuntimeFn::FiberYield => "pleon_rt_fiber_yield",
            RuntimeFn::RaiseKind => "pleon_rt_raise_kind",
            RuntimeFn::Argv => "pleon_rt_argv",
            RuntimeFn::IntAdd => "pleon_rt_int_add",
            RuntimeFn::IntSub => "pleon_rt_int_sub",
            RuntimeFn::IntMul => "pleon_rt_int_mul",
            RuntimeFn::IntNeg => "pleon_rt_int_neg",
            RuntimeFn::IntAbs => "pleon_rt_int_abs",
            RuntimeFn::IntCmp => "pleon_rt_int_cmp",
            RuntimeFn::IntEq => "pleon_rt_int_eq",
            RuntimeFn::IntFromI64 => "pleon_rt_int_from_i64",
            RuntimeFn::IntToLong => "pleon_rt_int_to_long",
            RuntimeFn::IntToSTagged => "pleon_rt_int_to_s_tagged",
            RuntimeFn::PutsIntTagged => "pleon_rt_puts_int_tagged",
            RuntimeFn::PrintIntTagged => "pleon_rt_print_int_tagged",
            RuntimeFn::StrBufPushIntTagged => "pleon_rt_strbuf_push_int_tagged",
            RuntimeFn::IntDiv => "pleon_rt_int_div",
            RuntimeFn::IntMod => "pleon_rt_int_mod",
            RuntimeFn::IntPow => "pleon_rt_int_pow",
            RuntimeFn::IntShift => "pleon_rt_int_shift",
            RuntimeFn::IntToF => "pleon_rt_int_to_f",
            RuntimeFn::IntFloatCmpTagged => "pleon_rt_int_float_cmp_tagged",
            RuntimeFn::FloatToInt => "pleon_rt_float_to_int",
            RuntimeFn::IntFromDecimal => "pleon_rt_int_from_decimal",
            RuntimeFn::IntegerOfStrTagged => "pleon_rt_integer_of_str_tagged",
            RuntimeFn::StrToITagged => "pleon_rt_str_to_i_tagged",
            RuntimeFn::IntBits => "pleon_rt_int_bits",
            RuntimeFn::IntLowWord => "pleon_rt_int_low_word",
            RuntimeFn::IntToSRadix => "pleon_rt_int_to_s_radix",
            RuntimeFn::NumCmp => "pleon_rt_num_cmp",
            RuntimeFn::CmpFail => "pleon_rt_cmp_fail",
            RuntimeFn::IntEven => "pleon_rt_int_even",
            RuntimeFn::StrBytesTagged => "pleon_rt_str_bytes_tagged",
            RuntimeFn::RangeToATagged => "pleon_rt_range_to_a_tagged",
            RuntimeFn::RangeSumTagged => "pleon_rt_range_sum_tagged",
            RuntimeFn::ToSTagged => "pleon_rt_to_s_tagged",
            RuntimeFn::ToITagged => "pleon_rt_to_i_tagged",
            RuntimeFn::StrBufPushTagged => "pleon_rt_strbuf_push_tagged",

            RuntimeFn::GcRoot => "pleon_rt_gc_root",
            RuntimeFn::PrintStr => "pleon_rt_print_str",
            RuntimeFn::PrintF64 => "pleon_rt_print_f64",
            RuntimeFn::PrintBool => "pleon_rt_print_bool",
            RuntimeFn::PutcI64 => "pleon_rt_putc_i64",
            RuntimeFn::PutcStr => "pleon_rt_putc_str",
            RuntimeFn::IntChr => "pleon_rt_int_chr",
            RuntimeFn::ChrError => "pleon_rt_chr_error",
            RuntimeFn::ArrayShift => "pleon_rt_array_shift",
            RuntimeFn::ArrayEq => "pleon_rt_array_eq",
            RuntimeFn::ArrayReverse => "pleon_rt_array_reverse",
            RuntimeFn::StrAt => "pleon_rt_str_at",
            RuntimeFn::WriteStr => "pleon_rt_write_str",
            RuntimeFn::FileOpen => "pleon_rt_file_open",
            RuntimeFn::FileDelete => "pleon_rt_file_delete",
            RuntimeFn::IoWrite => "pleon_rt_io_write",
            RuntimeFn::IoGets => "pleon_rt_io_gets",
            RuntimeFn::IoClose => "pleon_rt_io_close",
            RuntimeFn::ClockGettime => "pleon_rt_clock_gettime",
            RuntimeFn::ClockGettimeInt => "pleon_rt_clock_gettime_int",
            RuntimeFn::ClockId => "pleon_rt_clock_id",
            RuntimeFn::FloatRound => "pleon_rt_float_round",
            RuntimeFn::ArraySortBy => "pleon_rt_array_sort_by",
            RuntimeFn::ArrayPackBytes => "pleon_rt_array_pack_bytes",
            RuntimeFn::ArrayTranspose => "pleon_rt_array_transpose",
            RuntimeFn::HashDup => "pleon_rt_hash_dup",
            RuntimeFn::StrLit => "pleon_rt_str_lit",
            RuntimeFn::StrDup => "pleon_rt_str_dup",
            RuntimeFn::StrB => "pleon_rt_str_b",
            RuntimeFn::StrUplus => "pleon_rt_str_uplus",
            RuntimeFn::StrUminus => "pleon_rt_str_uminus",
            RuntimeFn::StrFreeze => "pleon_rt_str_freeze",
            RuntimeFn::StrFrozen => "pleon_rt_str_frozen",
            RuntimeFn::StrAppend => "pleon_rt_str_append",
            RuntimeFn::StrAppendCp => "pleon_rt_str_append_cp",
            RuntimeFn::HashInsertStr => "pleon_rt_hash_insert_str",
            RuntimeFn::StrBytesize => "pleon_rt_str_bytesize",
            RuntimeFn::StrGetbyte => "pleon_rt_str_getbyte",
            RuntimeFn::StrGetbyteFetch => "pleon_rt_str_getbyte_fetch",
            RuntimeFn::StrSetbyte => "pleon_rt_str_setbyte",
            RuntimeFn::StrSlice => "pleon_rt_str_slice",
            RuntimeFn::StrMul => "pleon_rt_str_mul",
            RuntimeFn::StrGsub => "pleon_rt_str_gsub",
            RuntimeFn::StrSub => "pleon_rt_str_sub",
            RuntimeFn::StrTr => "pleon_rt_str_tr",
            RuntimeFn::StrFormat => "pleon_rt_str_format",
            RuntimeFn::StrFormatN => "pleon_rt_str_format_n",
            RuntimeFn::FileBinread => "pleon_rt_file_binread",
            RuntimeFn::FileBinwrite => "pleon_rt_file_binwrite",
            RuntimeFn::FileReadable => "pleon_rt_file_readable",
            RuntimeFn::FileBasename => "pleon_rt_file_basename",
            RuntimeFn::FileExpandPath => "pleon_rt_file_expand_path",
            RuntimeFn::StrCmp => "pleon_rt_str_cmp",
            RuntimeFn::StrIndex => "pleon_rt_str_index",
            RuntimeFn::StrSplit => "pleon_rt_str_split",
            RuntimeFn::StrStrip => "pleon_rt_str_strip",
            RuntimeFn::StrAffix => "pleon_rt_str_affix",
            RuntimeFn::StrInclude => "pleon_rt_str_include",
        }
    }

    pub fn signature(self) -> Sig {
        use Repr::{F64, I8, I64, Ptr, Raw, Tagged};
        let sig = Sig::new;
        match self {
            RuntimeFn::Init => sig(&[I64, Raw], None),
            RuntimeFn::Shutdown => sig(&[], None),
            RuntimeFn::GcRoot => sig(&[Raw], None).effects(Effects::Output),
            RuntimeFn::ArrayShift | RuntimeFn::ArrayReverse => {
                sig(&[Ptr], None).effects(Effects::ArgWrite)
            }
            RuntimeFn::ArrayEq => sig(&[Ptr, Ptr], Some(I8)).effects(Effects::ReadOnly),
            RuntimeFn::WriteStr => sig(&[I64, Ptr, I8], None),
            RuntimeFn::FileOpen => sig(&[Ptr, Ptr, Ptr], None).site(),
            RuntimeFn::FileDelete => sig(&[Ptr], Some(I64)).site(),
            RuntimeFn::IoWrite => sig(&[Ptr, Ptr, I8], None).site(),
            RuntimeFn::IoGets => sig(&[Ptr], Some(Ptr)).site(),
            RuntimeFn::IoClose => sig(&[Ptr], None),
            RuntimeFn::ClockGettime => sig(&[I64], Some(F64)).site(),
            RuntimeFn::ClockGettimeInt => sig(&[I64, I64], Some(I64)).site(),
            RuntimeFn::ClockId => sig(&[I64], Some(I64)).effects(Effects::Pure),
            RuntimeFn::FloatRound => sig(&[F64, I64], Some(F64)).effects(Effects::Pure),
            RuntimeFn::ArraySortBy => sig(&[Ptr, Ptr], Some(Ptr)).site(),
            RuntimeFn::ArrayPackBytes => sig(&[Ptr], Some(Ptr)).site(),
            RuntimeFn::ArrayTranspose => sig(&[Ptr, I64], Some(Ptr)).site(),
            RuntimeFn::HashDup => sig(&[Ptr, I64], Some(Ptr)),
            RuntimeFn::StrLit
            | RuntimeFn::StrDup
            | RuntimeFn::StrB
            | RuntimeFn::StrUplus
            | RuntimeFn::StrUminus => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::StrFreeze => sig(&[Ptr], None).effects(Effects::ArgWrite),
            RuntimeFn::StrFrozen => sig(&[Ptr], Some(I8)).effects(Effects::ReadOnly),
            RuntimeFn::StrAppend => sig(&[Ptr, Ptr], None).site(),
            RuntimeFn::StrAppendCp => sig(&[Ptr, I64], None).site(),
            RuntimeFn::HashInsertStr => sig(&[Ptr, Ptr], Some(I64)),
            RuntimeFn::StrBytesize => sig(&[Ptr], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::StrGetbyte => sig(&[Ptr, I64], Some(Tagged)).effects(Effects::ReadOnly),
            RuntimeFn::StrGetbyteFetch => sig(&[Ptr, I64], Some(I64)).site(),
            RuntimeFn::StrSetbyte => sig(&[Ptr, I64, I64], None).site(),
            RuntimeFn::StrSlice => sig(&[Ptr, I64, I64], Some(Ptr)),
            RuntimeFn::StrMul => sig(&[Ptr, I64], Some(Ptr)).site(),
            RuntimeFn::StrGsub | RuntimeFn::StrSub | RuntimeFn::StrTr => {
                sig(&[Ptr, Ptr, Ptr], Some(Ptr)).site()
            }
            RuntimeFn::StrFormat => sig(&[Ptr, Tagged], Some(Ptr)).site(),
            RuntimeFn::StrFormatN => {
                sig(&[Ptr, I64, Tagged, Tagged, Tagged, Tagged], Some(Ptr)).site()
            }
            RuntimeFn::FileBinread => sig(&[Ptr], Some(Ptr)).site(),
            RuntimeFn::FileBinwrite => sig(&[Ptr, Ptr], Some(I64)).site(),
            RuntimeFn::FileReadable => sig(&[Ptr], Some(I8)).site(),
            RuntimeFn::FileBasename => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::FileExpandPath => sig(&[Ptr, Ptr], Some(Ptr)).site(),
            RuntimeFn::StrCmp => sig(&[Ptr, Ptr], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::StrIndex => sig(&[Ptr, Ptr, I64], Some(Tagged)).effects(Effects::ReadOnly),
            RuntimeFn::StrSplit => sig(&[Ptr, Ptr], Some(Ptr)),
            RuntimeFn::StrStrip => sig(&[Ptr, I64], Some(Ptr)),
            RuntimeFn::StrAffix => sig(&[Ptr, Ptr, I64], Some(I8)).effects(Effects::ReadOnly),
            RuntimeFn::StrInclude => sig(&[Ptr, Ptr], Some(I8)).effects(Effects::ReadOnly),
            RuntimeFn::ZeroDivision | RuntimeFn::NegativeSize => sig(&[], None).raises(),
            RuntimeFn::PutsF64 => sig(&[F64], None).effects(Effects::Output),
            RuntimeFn::PrintF64 => sig(&[F64], None).effects(Effects::Output),
            RuntimeFn::PutcI64 => sig(&[I64], None).effects(Effects::Output),
            RuntimeFn::PrintStr | RuntimeFn::PutcStr => {
                sig(&[Ptr], None).effects(Effects::OutputStr)
            }
            RuntimeFn::IntChr => sig(&[I64], Some(Ptr)).effects(Effects::Pure),
            RuntimeFn::ChrError => sig(&[I64], None).raises(),
            RuntimeFn::StrAt => sig(&[Ptr, I64], Some(Ptr)),
            RuntimeFn::FloatToS => sig(&[F64], Some(Ptr)),
            RuntimeFn::IntFloatCmp => sig(&[I64, F64], Some(I64)).effects(Effects::Pure),
            RuntimeFn::StrBufPushFloat => sig(&[Raw, F64], None).effects(Effects::BufWrite),
            RuntimeFn::PutsI64 => sig(&[I64], None).effects(Effects::Output),
            RuntimeFn::BoxFloat => sig(&[F64], Some(Ptr)),
            RuntimeFn::StepError => sig(&[I64], None).raises(),
            RuntimeFn::PutsTagged => sig(&[Tagged], None),
            RuntimeFn::PutsBool => sig(&[I8], None),
            RuntimeFn::PrintBool => sig(&[I8], None).effects(Effects::Output),
            RuntimeFn::PutsStr | RuntimeFn::PutsArray => sig(&[Ptr], None),
            RuntimeFn::SymToS => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::StrToSym => sig(&[Ptr], Some(Ptr)).effects(Effects::ReadAlloc),
            RuntimeFn::StrLength => sig(&[Ptr], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::ArrayGrow => sig(&[Ptr], Some(Raw)),
            // Not `captures(none)` on the builder: it is kept in the runtime's spare slot.
            RuntimeFn::StrBufFinish => sig(&[Raw], Some(Ptr)),
            RuntimeFn::StrBufPushStr => sig(&[Raw, Ptr], None).effects(Effects::BufWrite),
            RuntimeFn::StrConcat => sig(&[Ptr, Ptr], Some(Ptr)),
            RuntimeFn::StrEq => sig(&[Ptr, Ptr], Some(I8)).effects(Effects::ReadOnly),
            RuntimeFn::IntToS => sig(&[I64], Some(Ptr)),
            RuntimeFn::StrBufNew => sig(&[I64], Some(Raw)).effects(Effects::Output),
            RuntimeFn::ArrayNew | RuntimeFn::ArrayWithCapacity | RuntimeFn::HashNew => {
                sig(&[I64, I64], Some(Ptr))
            }
            RuntimeFn::IndexError => sig(&[I64, I64], None).raises(),
            RuntimeFn::Alloc => sig(&[I64, I64, Raw], Some(Ptr)),
            RuntimeFn::ArraySlot => sig(&[Ptr, I64, I64], Some(Raw)).site(),
            RuntimeFn::HoleError => sig(&[I64], None).raises(),
            RuntimeFn::HashFind => sig(&[Ptr, I64], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::HashFindObj => sig(&[Ptr, Ptr], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::HashFindStr => sig(&[Ptr, Ptr], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::HashInsert => sig(&[Ptr, I64], Some(I64)),
            RuntimeFn::HashInsertObj => sig(&[Ptr, Ptr], Some(I64)),
            RuntimeFn::HashRemoveAt => sig(&[Ptr, I64], None),
            RuntimeFn::HashKeys | RuntimeFn::HashValues => sig(&[Ptr, I64], Some(Ptr)),
            RuntimeFn::KeyError => sig(&[Ptr, I64], None).raises(),
            RuntimeFn::KeyErrorObj => sig(&[Ptr, Ptr], None).raises(),
            RuntimeFn::HashFrozenError => sig(&[Ptr], None).raises(),
            RuntimeFn::ObjectId => sig(&[Tagged], Some(Tagged)),
            RuntimeFn::RaiseObject => sig(&[Ptr], None).raises(),
            RuntimeFn::ExcTake => sig(&[], Some(Ptr)),
            RuntimeFn::ExcRestore => sig(&[Ptr], None),
            RuntimeFn::ExcMessage => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::ErrinfoGet => sig(&[], Some(Ptr)).effects(Effects::ReadOnly),
            RuntimeFn::ErrinfoSet => sig(&[Ptr], None),
            RuntimeFn::Reraise => sig(&[], None).raises(),
            RuntimeFn::ClassName => sig(&[I64], Some(Ptr)),
            RuntimeFn::PutsClass => sig(&[I64], None),
            RuntimeFn::Exit => sig(&[I64], None).raises(),
            RuntimeFn::Abort => sig(&[Ptr], None).raises(),
            RuntimeFn::ExitNow => sig(&[I64], None).exits(),
            RuntimeFn::CompiledOut => sig(&[Ptr], None).exits(),
            RuntimeFn::ExcFullMessage => sig(&[Ptr, I64], Some(Ptr)).site(),
            RuntimeFn::ExcBacktrace => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::ExcWithMessage => sig(&[Ptr, Ptr], Some(Ptr)),
            RuntimeFn::ArraySlice => sig(&[Ptr, I64, I64, I64], Some(Ptr)),
            RuntimeFn::ArrayRotate => sig(&[Ptr, I64], None),
            RuntimeFn::ArrayFillFirst => sig(&[Ptr], None),
            RuntimeFn::ArraySplice => sig(&[Ptr, I64, I64, Ptr], None),
            RuntimeFn::ArrayTimes => sig(&[Ptr, I64, I64], Some(Ptr)),
            RuntimeFn::InspectObj => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::InspectTagged => sig(&[Tagged], Some(Ptr)),
            RuntimeFn::NoMatch => sig(&[Ptr, Ptr, I64], None).raises(),
            RuntimeFn::RaiseKind => sig(&[I64, Ptr], None).raises(),
            RuntimeFn::Argv => sig(&[], Some(Ptr)).effects(Effects::ReadOnly),
            RuntimeFn::IntAdd => sig(&[Tagged, Tagged], Some(Tagged)),
            RuntimeFn::IntSub => sig(&[Tagged, Tagged], Some(Tagged)),
            RuntimeFn::IntMul => sig(&[Tagged, Tagged], Some(Tagged)),
            RuntimeFn::IntNeg => sig(&[Tagged], Some(Tagged)),
            RuntimeFn::IntAbs => sig(&[Tagged], Some(Tagged)),
            RuntimeFn::IntCmp => sig(&[Tagged, Tagged], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::IntEq => sig(&[Tagged, Tagged], Some(I8)).effects(Effects::ReadOnly),
            RuntimeFn::IntFromI64 => sig(&[I64], Some(Tagged)),
            RuntimeFn::IntToLong => sig(&[Tagged], Some(I64)).site(),
            RuntimeFn::IntToSTagged => sig(&[Tagged], Some(Ptr)),
            RuntimeFn::PutsIntTagged => sig(&[Tagged], None).effects(Effects::Output),
            RuntimeFn::PrintIntTagged => sig(&[Tagged], None).effects(Effects::Output),
            RuntimeFn::StrBufPushIntTagged => sig(&[Raw, Tagged], None).effects(Effects::BufWrite),
            RuntimeFn::IntDiv => sig(&[Tagged, Tagged], Some(Tagged)),
            RuntimeFn::IntMod => sig(&[Tagged, Tagged], Some(Tagged)),
            RuntimeFn::IntPow => sig(&[Tagged, Tagged], Some(Tagged)).site(),
            RuntimeFn::IntShift => sig(&[Tagged, Tagged, I64], Some(Tagged)).site(),
            RuntimeFn::IntToF => sig(&[Tagged], Some(F64)).effects(Effects::ReadOnly),
            RuntimeFn::IntFloatCmpTagged => {
                sig(&[Tagged, F64], Some(I64)).effects(Effects::ReadOnly)
            }
            RuntimeFn::FloatToInt => sig(&[F64], Some(Tagged)).site(),
            RuntimeFn::IntFromDecimal => sig(&[Ptr], Some(Tagged)),
            RuntimeFn::IntegerOfStrTagged => sig(&[Ptr], Some(Tagged)).site(),
            RuntimeFn::StrToITagged => sig(&[Ptr], Some(Tagged)),
            RuntimeFn::IntBits => sig(&[Tagged, Tagged, I64], Some(Tagged)),
            RuntimeFn::IntLowWord => sig(&[Tagged], Some(I64)).effects(Effects::ReadOnly),
            RuntimeFn::IntToSRadix => sig(&[Tagged, I64], Some(Ptr)).site(),
            RuntimeFn::NumCmp => sig(&[Tagged, Tagged], Some(I64)).effects(Effects::Pure),
            RuntimeFn::CmpFail => sig(&[Tagged, Tagged], None).raises(),
            RuntimeFn::IntEven => sig(&[Tagged], Some(I8)).effects(Effects::ReadOnly),
            RuntimeFn::StrBytesTagged => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::RangeToATagged => sig(&[Tagged, Tagged], Some(Ptr)).site(),
            RuntimeFn::RangeSumTagged => sig(&[Tagged, Tagged], Some(Tagged)),
            RuntimeFn::ToSTagged => sig(&[Tagged], Some(Ptr)),
            RuntimeFn::ToITagged => sig(&[Tagged], Some(Tagged)).site(),
            RuntimeFn::StrBufPushTagged => sig(&[Raw, Tagged], None).effects(Effects::BufWrite),

            RuntimeFn::InspectRest => sig(&[Ptr, Ptr], Some(Ptr)),
            RuntimeFn::FiberNew => sig(&[Ptr], Some(Ptr)),
            RuntimeFn::FiberResume => sig(&[Ptr], Some(Tagged)).site(),
            RuntimeFn::FiberYield => sig(&[Tagged], None).site(),
        }
    }

    // Not only ArraySlot: message and to_s overrides, and the other side of
    // a fiber switch, run Ruby code that stores past an end.
    pub fn may_pad(self) -> bool {
        matches!(
            self,
            RuntimeFn::ArraySlot
                | RuntimeFn::ExcFullMessage
                | RuntimeFn::FiberResume
                | RuntimeFn::FiberYield
        )
    }

    // Not an allowlist of collecting functions: a forgotten entry would free
    // a live object, while a forgotten entry here only costs a root.
    pub fn may_collect(self) -> bool {
        !matches!(
            self,
            RuntimeFn::Init
                | RuntimeFn::Shutdown
                | RuntimeFn::GcRoot
                | RuntimeFn::PutsI64
                | RuntimeFn::PutsBool
                | RuntimeFn::PutsStr
                | RuntimeFn::PutsArray
                | RuntimeFn::PutsTagged
                | RuntimeFn::PrintStr
                | RuntimeFn::PrintF64
                | RuntimeFn::PrintBool
                | RuntimeFn::PutcI64
                | RuntimeFn::PutcStr
                | RuntimeFn::IntChr
                | RuntimeFn::WriteStr
                | RuntimeFn::IoClose
                | RuntimeFn::ClockGettime
                | RuntimeFn::ClockGettimeInt
                | RuntimeFn::ClockId
                | RuntimeFn::FloatRound
                | RuntimeFn::StrEq
                | RuntimeFn::StrLength
                | RuntimeFn::StrBufNew
                | RuntimeFn::StrBufPushStr
                | RuntimeFn::ArrayGrow
                | RuntimeFn::ArraySlot
                | RuntimeFn::ArraySplice
                | RuntimeFn::HoleError
                | RuntimeFn::ArrayShift
                | RuntimeFn::ArrayEq
                | RuntimeFn::ArrayReverse
                | RuntimeFn::ZeroDivision
                | RuntimeFn::IndexError
                | RuntimeFn::PutsF64
                | RuntimeFn::IntFloatCmp
                | RuntimeFn::StrBufPushFloat
                | RuntimeFn::HashFind
                | RuntimeFn::HashFindObj
                | RuntimeFn::HashFindStr
                | RuntimeFn::HashInsert
                | RuntimeFn::HashInsertObj
                | RuntimeFn::HashRemoveAt
                | RuntimeFn::KeyError
                | RuntimeFn::KeyErrorObj
                | RuntimeFn::HashFrozenError
                | RuntimeFn::NoMatch
                | RuntimeFn::RaiseKind
                | RuntimeFn::IntCmp
                | RuntimeFn::IntEq
                | RuntimeFn::IntToLong
                | RuntimeFn::PutsIntTagged
                | RuntimeFn::PrintIntTagged
                | RuntimeFn::StrBufPushIntTagged
                | RuntimeFn::StrBufPushTagged
                | RuntimeFn::IntToF
                | RuntimeFn::IntFloatCmpTagged
                | RuntimeFn::IntLowWord
                | RuntimeFn::NumCmp
                | RuntimeFn::IntEven
                | RuntimeFn::Argv
                | RuntimeFn::RaiseObject
                | RuntimeFn::ExcRestore
                | RuntimeFn::ErrinfoGet
                | RuntimeFn::ErrinfoSet
                | RuntimeFn::StepError
                | RuntimeFn::ChrError
                | RuntimeFn::NegativeSize
                | RuntimeFn::StrFreeze
                | RuntimeFn::StrFrozen
                | RuntimeFn::StrAppend
                | RuntimeFn::StrAppendCp
                | RuntimeFn::StrBytesize
                | RuntimeFn::StrGetbyte
                | RuntimeFn::StrGetbyteFetch
                | RuntimeFn::StrSetbyte
                | RuntimeFn::StrCmp
                | RuntimeFn::StrIndex
                | RuntimeFn::StrAffix
                | RuntimeFn::StrInclude
                | RuntimeFn::StrToSym
        )
    }

    pub fn fresh(self) -> bool {
        matches!(
            self,
            RuntimeFn::IntToS
                | RuntimeFn::IntToSRadix
                | RuntimeFn::StrBufNew
                | RuntimeFn::StrBufFinish
                | RuntimeFn::Alloc
                | RuntimeFn::ArrayNew
                | RuntimeFn::ArrayWithCapacity
                | RuntimeFn::BoxFloat
                | RuntimeFn::FloatToS
                | RuntimeFn::SymToS
                | RuntimeFn::HashNew
                | RuntimeFn::HashKeys
                | RuntimeFn::HashValues
                | RuntimeFn::ClassName
                | RuntimeFn::ExcWithMessage
                | RuntimeFn::ArraySlice
                | RuntimeFn::ArrayTimes
                | RuntimeFn::ArraySortBy
                | RuntimeFn::ArrayPackBytes
                | RuntimeFn::ArrayTranspose
                | RuntimeFn::HashDup
                | RuntimeFn::InspectObj
                | RuntimeFn::InspectTagged
                | RuntimeFn::InspectRest
                | RuntimeFn::StrConcat
                | RuntimeFn::StrDup
                | RuntimeFn::StrB
                | RuntimeFn::StrBytesTagged
                | RuntimeFn::RangeToATagged
                | RuntimeFn::StrSplit
                | RuntimeFn::StrGsub
                | RuntimeFn::FiberNew
                | RuntimeFn::StrSub
                | RuntimeFn::StrTr
                | RuntimeFn::StrFormat
                | RuntimeFn::StrFormatN
                | RuntimeFn::FileBinread
                | RuntimeFn::FileBasename
                | RuntimeFn::FileExpandPath
        )
    }

    pub fn nonnull_params(self) -> &'static [u32] {
        match self {
            RuntimeFn::StrEq
            | RuntimeFn::ExcWithMessage
            | RuntimeFn::StrConcat
            | RuntimeFn::ArrayEq
            | RuntimeFn::StrAppend
            | RuntimeFn::HashInsertStr
            | RuntimeFn::HashInsertObj
            | RuntimeFn::HashFindStr
            | RuntimeFn::StrCmp
            | RuntimeFn::StrIndex
            | RuntimeFn::StrSplit
            | RuntimeFn::StrInclude
            | RuntimeFn::StrAffix => &[0, 1],
            RuntimeFn::StrGsub | RuntimeFn::StrSub | RuntimeFn::StrTr => &[0, 1, 2],
            RuntimeFn::StrFormat
            | RuntimeFn::StrFormatN
            | RuntimeFn::FileBinread
            | RuntimeFn::FileReadable
            | RuntimeFn::FileBasename
            | RuntimeFn::StrToSym => &[0],
            RuntimeFn::FileBinwrite | RuntimeFn::FileExpandPath => &[0, 1],
            RuntimeFn::StrLength
            | RuntimeFn::HashFind
            | RuntimeFn::HashFindObj
            | RuntimeFn::ArraySlot
            | RuntimeFn::ArrayGrow
            | RuntimeFn::ArrayShift
            | RuntimeFn::ArrayReverse
            | RuntimeFn::PutsStr
            | RuntimeFn::PrintStr
            | RuntimeFn::PutcStr
            | RuntimeFn::StrAt
            | RuntimeFn::ExcBacktrace
            | RuntimeFn::ExcFullMessage
            | RuntimeFn::StrDup
            | RuntimeFn::StrB
            | RuntimeFn::StrUplus
            | RuntimeFn::StrUminus
            | RuntimeFn::StrFreeze
            | RuntimeFn::StrFrozen
            | RuntimeFn::StrAppendCp
            | RuntimeFn::StrBytesize
            | RuntimeFn::StrGetbyte
            | RuntimeFn::StrGetbyteFetch
            | RuntimeFn::StrSetbyte
            | RuntimeFn::StrSlice
            | RuntimeFn::StrBytesTagged
            | RuntimeFn::StrMul
            | RuntimeFn::StrStrip
            | RuntimeFn::StrToITagged
            | RuntimeFn::IntegerOfStrTagged
            | RuntimeFn::IntFromDecimal => &[0],
            RuntimeFn::InspectRest => &[0, 1],
            RuntimeFn::FiberNew | RuntimeFn::FiberResume => &[0],
            RuntimeFn::NoMatch | RuntimeFn::GcRoot => &[0],
            RuntimeFn::WriteStr => &[1],
            RuntimeFn::FileOpen => &[0, 1, 2],
            RuntimeFn::IoWrite => &[0, 1],
            RuntimeFn::FileDelete | RuntimeFn::IoGets | RuntimeFn::IoClose => &[0],
            RuntimeFn::ArraySortBy => &[0, 1],
            RuntimeFn::ArrayPackBytes | RuntimeFn::ArrayTranspose | RuntimeFn::HashDup => &[0],
            RuntimeFn::ArraySplice => &[0, 3],
            RuntimeFn::ArrayRotate | RuntimeFn::ArrayFillFirst | RuntimeFn::ArrayTimes => &[0],
            RuntimeFn::RaiseKind => &[1],
            RuntimeFn::CompiledOut => &[0],
            RuntimeFn::Alloc => &[2],
            _ => &[],
        }
    }

    // Not a function that takes an Array or calls back into Ruby: only those
    // change an Array's length or buffer.
    pub fn keeps_arrays(self) -> bool {
        matches!(
            self,
            RuntimeFn::Alloc
                | RuntimeFn::BoxFloat
                | RuntimeFn::IntAdd
                | RuntimeFn::IntSub
                | RuntimeFn::IntMul
                | RuntimeFn::IntNeg
                | RuntimeFn::IntAbs
                | RuntimeFn::IntCmp
                | RuntimeFn::IntEq
                | RuntimeFn::IntFromI64
                | RuntimeFn::IntToLong
                | RuntimeFn::IntDiv
                | RuntimeFn::IntMod
                | RuntimeFn::IntPow
                | RuntimeFn::IntShift
                | RuntimeFn::IntToF
                | RuntimeFn::IntFloatCmp
                | RuntimeFn::IntFloatCmpTagged
                | RuntimeFn::FloatToInt
                | RuntimeFn::IntBits
                | RuntimeFn::IntLowWord
                | RuntimeFn::NumCmp
                | RuntimeFn::IntEven
        )
    }

    // An allow list: a missed entry only leaves a check in its loop, a wrong
    // one lets a write reach a frozen object. None of these runs Ruby code or
    // sets the frozen bit of an object compiled code already holds.
    pub fn keeps_frozen(self) -> bool {
        matches!(
            self,
            RuntimeFn::HashNew
                | RuntimeFn::HashDup
                | RuntimeFn::HashFind
                | RuntimeFn::HashFindObj
                | RuntimeFn::HashFindStr
                | RuntimeFn::HashInsert
                | RuntimeFn::HashInsertObj
                | RuntimeFn::HashInsertStr
                | RuntimeFn::HashRemoveAt
                | RuntimeFn::HashKeys
                | RuntimeFn::HashValues
                | RuntimeFn::KeyError
                | RuntimeFn::KeyErrorObj
                | RuntimeFn::HashFrozenError
                | RuntimeFn::StrFrozen
                | RuntimeFn::StrLit
                | RuntimeFn::ArrayGrow
                | RuntimeFn::PutsI64
                | RuntimeFn::PutsBool
                | RuntimeFn::PutsStr
                | RuntimeFn::PutsIntTagged
                | RuntimeFn::Alloc
                | RuntimeFn::BoxFloat
                | RuntimeFn::IntAdd
                | RuntimeFn::IntSub
                | RuntimeFn::IntMul
                | RuntimeFn::IntNeg
                | RuntimeFn::IntAbs
                | RuntimeFn::IntCmp
                | RuntimeFn::IntEq
                | RuntimeFn::IntFromI64
                | RuntimeFn::IntToLong
                | RuntimeFn::IntDiv
                | RuntimeFn::IntMod
                | RuntimeFn::IntPow
                | RuntimeFn::IntShift
                | RuntimeFn::IntToF
                | RuntimeFn::IntFloatCmp
                | RuntimeFn::IntFloatCmpTagged
                | RuntimeFn::FloatToInt
                | RuntimeFn::IntBits
                | RuntimeFn::IntLowWord
                | RuntimeFn::NumCmp
                | RuntimeFn::IntEven
        )
    }

    pub fn keeps_ivars(self) -> bool {
        self.keeps_frozen() || self.raised().is_some() || self == RuntimeFn::ArraySlot
    }

    pub fn allocates(self) -> bool {
        matches!(self, RuntimeFn::Alloc | RuntimeFn::BoxFloat)
    }

    pub fn returns_slot(self) -> bool {
        matches!(self, RuntimeFn::ArraySlot | RuntimeFn::ArrayGrow)
    }

    pub fn cold_preserving(self) -> bool {
        self.returns_slot() || self == RuntimeFn::IntToLong
    }

    pub fn returns_nonnull(self) -> bool {
        matches!(
            self,
            RuntimeFn::StrToSym
                | RuntimeFn::StrConcat
                | RuntimeFn::IntChr
                | RuntimeFn::StrUplus
                | RuntimeFn::StrUminus
                | RuntimeFn::StrMul
                | RuntimeFn::StrGsub
                | RuntimeFn::StrStrip
                | RuntimeFn::ToSTagged
        )
    }

    pub fn returns_array(self) -> bool {
        matches!(self, RuntimeFn::Argv)
    }

    pub fn params(self) -> &'static [Repr] {
        self.signature().params
    }

    pub fn ret(self) -> Option<Repr> {
        self.signature().ret
    }

    // Not in `Sig`: only the comparison results narrow, and LLVM drops the
    // dead arms of the `< 0` tests on them.
    pub fn ret_range(self) -> Option<(i64, i64)> {
        match self {
            RuntimeFn::IntCmp => Some((-1, 2)),
            RuntimeFn::IntEq | RuntimeFn::IntEven | RuntimeFn::FileReadable => Some((0, 2)),
            _ => None,
        }
    }

    pub fn effects(self) -> Effects {
        self.signature().effects
    }

    pub fn noreturn(self) -> bool {
        self.signature().noreturn
    }

    pub fn exits(self) -> bool {
        self.signature().exits
    }

    pub fn takes_site(self) -> bool {
        self.signature().site
    }

    fn name(self) -> &'static str {
        self.symbol().trim_start_matches("pleon_rt_")
    }

    // The runtime error this raises, when that is known before it runs.
    fn raised(self) -> Option<usize> {
        use pleon_abi::exc::*;
        Some(match self {
            RuntimeFn::ChrError => KIND_RANGE,
            RuntimeFn::ZeroDivision => KIND_ZERO_DIVISION,
            RuntimeFn::IndexError => KIND_INDEX,
            RuntimeFn::HoleError => KIND_TYPE,
            RuntimeFn::KeyError | RuntimeFn::KeyErrorObj => KIND_KEY,
            RuntimeFn::HashFrozenError => KIND_FROZEN,
            RuntimeFn::StepError | RuntimeFn::NegativeSize | RuntimeFn::CmpFail => KIND_ARGUMENT,
            RuntimeFn::Exit | RuntimeFn::Abort => KIND_SYSTEM_EXIT,
            _ => return None,
        })
    }

    // Not only `noreturn`: these return a value, or a dummy after a raise.
    pub fn may_raise(self) -> bool {
        self.noreturn() || self.takes_site()
    }
}

// Not the site in `params`: every function that raises ends its arguments
// with a `ConstSite` value, and codegen adds the raising function's frame
// after it, so a backtrace skips that frame's stale call site.
#[derive(Debug, Clone, Copy)]
pub struct Sig {
    pub params: &'static [Repr],
    pub ret: Option<Repr>,
    pub site: bool,
    pub noreturn: bool,
    pub exits: bool,
    pub effects: Effects,
}

impl Sig {
    const fn new(params: &'static [Repr], ret: Option<Repr>) -> Sig {
        Sig {
            params,
            ret,
            site: false,
            noreturn: false,
            exits: false,
            effects: Effects::Any,
        }
    }

    const fn site(mut self) -> Sig {
        self.site = true;
        self
    }

    const fn raises(mut self) -> Sig {
        self.noreturn = true;
        self.site()
    }

    // Not `raises`: nothing may catch it, so no handler looks for it.
    const fn exits(mut self) -> Sig {
        self.exits = true;
        self
    }

    // Not for one that can raise or collect: LLVM would drop, merge or move
    // calls past stores that a collection or a backtrace can observe.
    const fn effects(mut self, effects: Effects) -> Sig {
        self.effects = effects;
        self
    }

    pub fn arity(&self) -> usize {
        self.params.len() + usize::from(self.site)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effects {
    Pure,
    ReadOnly,
    ArgWrite,
    Output,
    OutputStr,
    BufWrite,
    ReadAlloc,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Ult,
}

impl CmpOp {
    fn name(self) -> &'static str {
        match self {
            CmpOp::Eq => "eq",
            CmpOp::Ne => "ne",
            CmpOp::Lt => "slt",
            CmpOp::Le => "sle",
            CmpOp::Gt => "sgt",
            CmpOp::Ge => "sge",
            CmpOp::Ult => "ult",
        }
    }

    fn swapped(self) -> CmpOp {
        match self {
            CmpOp::Lt => CmpOp::Gt,
            CmpOp::Gt => CmpOp::Lt,
            CmpOp::Le => CmpOp::Ge,
            CmpOp::Ge => CmpOp::Le,
            op => op,
        }
    }

    fn fname(self) -> &'static str {
        match self {
            CmpOp::Eq => "oeq",
            CmpOp::Ne => "une",
            CmpOp::Lt => "olt",
            CmpOp::Le => "ole",
            CmpOp::Gt => "ogt",
            CmpOp::Ge => "oge",
            CmpOp::Ult => "invalid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitOp {
    And,
    Or,
    Xor,
    Sar,
}

impl BitOp {
    fn name(self) -> &'static str {
        match self {
            BitOp::And => "iand",
            BitOp::Or => "ior",
            BitOp::Xor => "ixor",
            BitOp::Sar => "isar",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FOp {
    Add,
    Sub,
    Mul,
    Div,
    // Not IEEE `frem`: floored, like Ruby's `Float#%`.
    Mod,
    Pow,
    Atan2,
    Hypot,
}

impl FOp {
    fn name(self) -> &'static str {
        match self {
            FOp::Add => "fadd",
            FOp::Sub => "fsub",
            FOp::Mul => "fmul",
            FOp::Div => "fdiv",
            FOp::Mod => "fmod.floor",
            FOp::Pow => "fpow",
            FOp::Atan2 => "fatan2",
            FOp::Hypot => "fhypot",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FUn {
    Neg,
    Abs,
    Floor,
    Ceil,
    // Not to even: half away from zero, like Ruby's `Float#round`.
    Round,
    Sqrt,
    Cbrt,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
    Exp,
    Log,
    Log2,
    Log10,
}

impl FUn {
    pub const COUNT: usize = 23;

    const MATH: [FUn; 18] = [
        FUn::Sqrt,
        FUn::Cbrt,
        FUn::Sin,
        FUn::Cos,
        FUn::Tan,
        FUn::Asin,
        FUn::Acos,
        FUn::Atan,
        FUn::Sinh,
        FUn::Cosh,
        FUn::Tanh,
        FUn::Asinh,
        FUn::Acosh,
        FUn::Atanh,
        FUn::Exp,
        FUn::Log,
        FUn::Log2,
        FUn::Log10,
    ];

    pub fn symbol(self) -> &'static str {
        match self {
            FUn::Neg => "fneg",
            FUn::Abs => "llvm.fabs",
            FUn::Floor => "llvm.floor",
            FUn::Ceil => "llvm.ceil",
            FUn::Round => "llvm.round",
            FUn::Sqrt => "llvm.sqrt",
            FUn::Cbrt => "cbrt",
            FUn::Sin => "llvm.sin",
            FUn::Cos => "llvm.cos",
            FUn::Tan => "llvm.tan",
            FUn::Asin => "llvm.asin",
            FUn::Acos => "llvm.acos",
            FUn::Atan => "llvm.atan",
            FUn::Sinh => "llvm.sinh",
            FUn::Cosh => "llvm.cosh",
            FUn::Tanh => "llvm.tanh",
            FUn::Asinh => "asinh",
            FUn::Acosh => "acosh",
            FUn::Atanh => "atanh",
            FUn::Exp => "llvm.exp",
            FUn::Log => "llvm.log",
            FUn::Log2 => "llvm.log2",
            FUn::Log10 => "llvm.log10",
        }
    }

    fn name(self) -> &'static str {
        match self {
            FUn::Neg => "fneg",
            FUn::Abs => "fabs",
            FUn::Floor => "ffloor",
            FUn::Ceil => "fceil",
            FUn::Round => "fround",
            FUn::Sqrt => "fsqrt",
            FUn::Cbrt => "fcbrt",
            FUn::Sin => "fsin",
            FUn::Cos => "fcos",
            FUn::Tan => "ftan",
            FUn::Asin => "fasin",
            FUn::Acos => "facos",
            FUn::Atan => "fatan",
            FUn::Sinh => "fsinh",
            FUn::Cosh => "fcosh",
            FUn::Tanh => "ftanh",
            FUn::Asinh => "fasinh",
            FUn::Acosh => "facosh",
            FUn::Atanh => "fatanh",
            FUn::Exp => "fexp",
            FUn::Log => "flog",
            FUn::Log2 => "flog2",
            FUn::Log10 => "flog10",
        }
    }
}

// What `Inst::Test` asks of a nilable or tagged value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Test {
    Truthy,
    Int,
    Float,
    Bool,
    // A class ID in `lo..hi`: a class and its subclasses.
    Class(u32, u32),
    // Not `Class`: the operand is a live heap object, so it has a header
    // and no tag or nil check stands before it.
    ObjClass(u32, u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Inst {
    ConstInt {
        dst: Value,
        val: i64,
    },
    ConstBool {
        dst: Value,
        val: bool,
    },
    ConstStr {
        dst: Value,
        val: Box<[u8]>,
        binary: bool,
    },
    ConstSym {
        dst: Value,
        name: Box<[u8]>,
    },
    ConstFloat {
        dst: Value,
        val: f64,
    },
    ConstClass {
        dst: Value,
        pointers: Arc<[u32]>,
    },
    ConstMeta {
        dst: Value,
        class: Arc<str>,
        size: u32,
    },
    // A tuple shape's class descriptor: its pointer slots, then the element
    // kind of each slot, for `inspect` and hashing.
    ConstShape {
        dst: Value,
        kinds: Arc<[u32]>,
    },
    // Not a heap object unless boxed: a tuple value is otherwise its
    // elements, one register each.
    TupleMake {
        dst: Value,
        vals: Args,
    },
    TupleGet {
        dst: Value,
        tuple: Value,
        index: u32,
    },
    ConstAddr {
        dst: Value,
        name: Arc<str>,
    },
    // Not `nullable` for a slot assigned before any method runs: the load
    // then tells LLVM the pointer is a dereferenceable array.
    ConstGet {
        dst: Value,
        name: Arc<str>,
        nullable: bool,
    },
    GvarGet {
        dst: Value,
        name: Arc<str>,
        constant: bool,
    },
    GvarSet {
        name: Arc<str>,
        val: Value,
    },
    // nil of a union: a null `Ptr` or a `Tagged` 0.
    ConstNil {
        dst: Value,
    },
    Box {
        dst: Value,
        val: Value,
        from: Boxed,
    },
    IsNil {
        dst: Value,
        val: Value,
    },
    // An object's run-time class ID.
    ClassOf {
        dst: Value,
        obj: Value,
    },
    // The member a tagged value is known to hold, back in its own repr.
    Unbox {
        dst: Value,
        val: Value,
        to: Boxed,
    },
    Test {
        dst: Value,
        val: Value,
        test: Test,
    },
    IAddNsw {
        dst: Value,
        a: Value,
        b: Value,
    },
    ISubNsw {
        dst: Value,
        a: Value,
        b: Value,
    },
    IMulNsw {
        dst: Value,
        a: Value,
        b: Value,
    },
    ISubWrap {
        dst: Value,
        a: Value,
        b: Value,
    },
    Select {
        dst: Value,
        cond: Value,
        a: Value,
        b: Value,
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
    IDivOvf {
        dst: Value,
        a: Value,
        b: Value,
        on_ovf: BlockId,
    },
    IMod {
        dst: Value,
        a: Value,
        b: Value,
    },
    IBit {
        dst: Value,
        op: BitOp,
        a: Value,
        b: Value,
    },
    // Not LLVM's shifts: a negative count shifts the other way, a right
    // shift past the width gives the sign, and a left one that loses bits
    // overflows, like Ruby's `<<` and `>>` before a Bignum.
    IShift {
        dst: Value,
        left: bool,
        a: Value,
        b: Value,
        on_ovf: BlockId,
        in_width: bool,
    },
    ICmp {
        dst: Value,
        op: CmpOp,
        a: Value,
        b: Value,
    },
    BNot {
        dst: Value,
        a: Value,
    },
    // Not `Box` or `Unbox`: the same word, read as a tagged Integer or as the
    // i64 the fast paths do arithmetic on.
    Retag {
        dst: Value,
        val: Value,
    },
    HasBit {
        dst: Value,
        mask: Value,
        bit: u32,
    },
    FBin {
        dst: Value,
        op: FOp,
        a: Value,
        b: Value,
        contract: bool,
    },
    FCmp {
        dst: Value,
        op: CmpOp,
        a: Value,
        b: Value,
    },
    FUnary {
        dst: Value,
        op: FUn,
        a: Value,
    },
    IToF {
        dst: Value,
        a: Value,
    },
    FToI {
        dst: Value,
        a: Value,
    },
    IvarGet {
        dst: Value,
        obj: Value,
        offset: u32,
    },
    IvarSet {
        obj: Value,
        offset: u32,
        val: Value,
    },
    // Not `IvarGet`: a tuple slot at +16 would alias every class's first ivar.
    TupleSlotGet {
        dst: Value,
        obj: Value,
        offset: u32,
    },
    TupleSlotSet {
        obj: Value,
        offset: u32,
        val: Value,
    },
    ClosureGet {
        dst: Value,
        obj: Value,
        offset: u32,
    },
    ClosureSet {
        obj: Value,
        offset: u32,
        val: Value,
    },
    // Not a runtime call each: codegen inlines the common path and calls the
    // runtime only to grow or to raise.
    // Not a separate inst for a loop-cached access: `len` and `data` are the
    // registers a loop keeps of an array it never reassigns, and `arr` stays an
    // operand so the GC keeps the buffer alive. `None` reads the array itself.
    ArrayFetch {
        dst: Value,
        arr: Value,
        index: Value,
        site: SiteId,
        len: Option<Value>,
        data: Option<Value>,
    },
    // Not `ArrayFetch`: the index is already known to be inside the array.
    ArrayGet {
        dst: Value,
        arr: Value,
        index: Value,
        data: Option<Value>,
    },
    // Not folded into `ArrayGet`: a hole reads as nil in `a[i]` but raises where
    // the element must be a `T`, so each caller picks its arm.
    IsHole {
        dst: Value,
        val: Value,
    },
    // Not `IsHole`: an ivar slot is unset whatever the global pad flag says,
    // so the hole-free versions of a function keep this test.
    IsUnset {
        dst: Value,
        val: Value,
    },
    // Not `ArrayFetch`: yields the index, counted from the start, for a store to reuse.
    ArrayIndex {
        dst: Value,
        arr: Value,
        index: Value,
        site: SiteId,
        len: Option<Value>,
        // Not IndexError: the kind and message `a[i]`'s nil would raise.
        missing: Option<(Value, Value)>,
    },
    ArrayPush {
        arr: Value,
        val: Value,
    },
    // Not reloaded per store: a fill loop that calls nothing keeps the buffer.
    ArrayData {
        dst: Value,
        arr: Value,
    },
    DataSet {
        data: Value,
        index: Value,
        val: Value,
    },
    // Not bounds-checked: callers test the index against the length first.
    ArraySet {
        arr: Value,
        index: Value,
        val: Value,
        data: Option<Value>,
    },
    // Not a call: a constant `len` lets LLVM expand the move inline. Not
    // `copy_nonoverlapping`: `a[0, a.size] = a` is its own source.
    ArrayCopy {
        arr: Value,
        at: Value,
        src: Value,
        len: Value,
    },
    // Not `ArraySet`: the slot comes from the runtime, not from an index.
    SlotSet {
        slot: Value,
        val: Value,
    },
    ArrayInit {
        arr: Value,
        index: u32,
        val: Value,
    },
    ArrayLen {
        dst: Value,
        arr: Value,
    },
    ArraySetLen {
        arr: Value,
        len: Value,
    },
    HashLen {
        dst: Value,
        hash: Value,
    },
    // Not `IvarGet` of the header: a loop with a field load watches the slow
    // flag. Not pure either: a call may freeze the object between two tests,
    // so the header cache moves it only out of a loop that cannot freeze.
    Frozen {
        dst: Value,
        obj: Value,
    },
    // Not kept across an insert: growing moves the entries.
    HashEntry {
        dst: Value,
        hash: Value,
        index: Value,
    },
    // Word 0 of an entry is its key, word 1 its value.
    EntryGet {
        dst: Value,
        entry: Value,
        word: u32,
    },
    EntrySet {
        entry: Value,
        word: u32,
        val: Value,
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
    // A lambda's function, stored in the closures that run it.
    ConstFn {
        dst: Value,
        func: FuncId,
    },
    // Not checked against a signature: the checker typed the closure, and
    // its function takes the closure first.
    CallIndirect {
        dst: Option<Value>,
        callee: Value,
        args: Args,
    },
    CallRuntime {
        dst: Option<Value>,
        func: RuntimeFn,
        args: Args,
    },
    // Not stored at run time: the calls after it carry the site as their
    // location, and a backtrace maps each return address back to its call.
    SetSite {
        site: SiteId,
    },
    ConstSite {
        dst: Value,
        site: SiteId,
    },
    // Whether an exception is pending, after a call that may raise.
    ExcPending {
        dst: Value,
    },
    // The pending exception's class ID.
    ExcClass {
        dst: Value,
    },
    // Not `ExcTake`: a clause that binds nothing needs no object.
    ExcClear,
    // Not a second return value: a callee keeps one ABI for every caller,
    // and a caller that ignores the flag loses nothing but the early exit.
    SlowRan {
        dst: Value,
    },
    // Not a test per array: one flag says whether any typed array was padded.
    HolesSeen {
        dst: Value,
    },
    SlowMark,
    // Not `SlowMark`: that flag says a slow path ran, this one that holes exist.
    HolesMark,
    SlowClear,
    // Not a branch on the old value: LLVM would keep a conditional store
    // even though the flag is {0,1}.
    SlowSet {
        value: Value,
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

// The table `CallVtable` reads: one function per class ID from `base` on,
// or `None` for a class no unit defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vtable {
    pub symbol: String,
    pub base: u32,
    pub entries: Vec<Option<String>>,
    // Not in `entries`: a class without the method has a stub that raises this message.
    pub stubs: Vec<(String, String)>,
}

type Edge<'a> = (BlockId, &'a [Value]);

const _: () = assert!(std::mem::size_of::<Inst>() <= 40);

static TOO_FEW: (usize, Cow<'static, str>) = (
    pleon_abi::exc::KIND_INDEX,
    Cow::Borrowed("the value has too few elements"),
);

const I64_END: f64 = 9_223_372_036_854_775_808.0;
const EXACT_INT_END: i64 = 1 << 53;

macro_rules! operands {
    ($inst:expr, $f:ident, $it:ident) => {
        match $inst {
            Inst::ConstInt { .. }
            | Inst::ConstBool { .. }
            | Inst::ConstStr { .. }
            | Inst::ConstSym { .. }
            | Inst::ConstFloat { .. }
            | Inst::ConstClass { .. }
            | Inst::ConstMeta { .. }
            | Inst::ConstShape { .. }
            | Inst::ConstAddr { .. }
            | Inst::ConstGet { .. }
            | Inst::GvarGet { .. }
            | Inst::ConstFn { .. }
            | Inst::ConstNil { .. }
            | Inst::ConstSite { .. }
            | Inst::SetSite { .. }
            | Inst::ExcPending { .. }
            | Inst::ExcClass { .. }
            | Inst::ExcClear
            | Inst::SlowRan { .. }
            | Inst::HolesSeen { .. }
            | Inst::SlowMark
            | Inst::HolesMark
            | Inst::SlowClear
            | Inst::Unreachable => {}
            Inst::SlowSet { value } => $f(value),
            Inst::CallIndirect { callee, args, .. } => {
                $f(callee);
                for v in args.$it() {
                    $f(v)
                }
            }
            Inst::TupleMake { vals, .. } => {
                for v in vals.$it() {
                    $f(v)
                }
            }
            Inst::BNot { a, .. }
            | Inst::Retag { val: a, .. }
            | Inst::TupleGet { tuple: a, .. }
            | Inst::HasBit { mask: a, .. }
            | Inst::Box { val: a, .. }
            | Inst::IsNil { val: a, .. }
            | Inst::IsHole { val: a, .. }
            | Inst::IsUnset { val: a, .. }
            | Inst::ClassOf { obj: a, .. }
            | Inst::Unbox { val: a, .. }
            | Inst::Test { val: a, .. }
            | Inst::IvarGet { obj: a, .. }
            | Inst::TupleSlotGet { obj: a, .. }
            | Inst::ClosureGet { obj: a, .. }
            | Inst::ArrayLen { arr: a, .. }
            | Inst::ArrayData { arr: a, .. }
            | Inst::HashLen { hash: a, .. }
            | Inst::Frozen { obj: a, .. }
            | Inst::EntryGet { entry: a, .. }
            | Inst::FUnary { a, .. }
            | Inst::IToF { a, .. }
            | Inst::GvarSet { val: a, .. }
            | Inst::FToI { a, .. } => $f(a),
            Inst::IvarSet { obj, val, .. }
            | Inst::TupleSlotSet { obj, val, .. }
            | Inst::ClosureSet { obj, val, .. } => {
                $f(obj);
                $f(val);
            }
            Inst::ArraySet {
                arr,
                index,
                val,
                data,
            } => {
                $f(arr);
                $f(val);
                $f(index);
                if let Some(data) = data {
                    $f(data);
                }
            }
            Inst::DataSet { data, index, val } => {
                $f(data);
                $f(val);
                $f(index);
            }
            Inst::ArrayCopy { arr, at, src, len } => {
                $f(arr);
                $f(at);
                $f(src);
                $f(len);
            }
            Inst::Select { cond, a, b, .. } => {
                $f(cond);
                $f(a);
                $f(b);
            }
            Inst::ArrayFetch {
                arr,
                index,
                len,
                data,
                ..
            } => {
                $f(arr);
                $f(index);
                if let Some(len) = len {
                    $f(len);
                }
                if let Some(data) = data {
                    $f(data);
                }
            }
            Inst::ArrayGet {
                arr, index, data, ..
            } => {
                $f(arr);
                $f(index);
                if let Some(data) = data {
                    $f(data);
                }
            }
            Inst::ArrayIndex {
                arr,
                index,
                len,
                missing,
                ..
            } => {
                $f(arr);
                $f(index);
                if let Some(len) = len {
                    $f(len);
                }
                if let Some((kind, msg)) = missing {
                    $f(kind);
                    $f(msg);
                }
            }
            Inst::ArrayPush { arr: a, val: b }
            | Inst::ArraySetLen { arr: a, len: b }
            | Inst::HashEntry {
                hash: a, index: b, ..
            }
            | Inst::EntrySet {
                entry: a, val: b, ..
            }
            | Inst::SlotSet { slot: a, val: b }
            | Inst::ArrayInit { arr: a, val: b, .. }
            | Inst::IAddNsw { a, b, .. }
            | Inst::ISubNsw { a, b, .. }
            | Inst::IMulNsw { a, b, .. }
            | Inst::ISubWrap { a, b, .. }
            | Inst::IAddOvf { a, b, .. }
            | Inst::ISubOvf { a, b, .. }
            | Inst::IMulOvf { a, b, .. }
            | Inst::IDivOvf { a, b, .. }
            | Inst::IMod { a, b, .. }
            | Inst::IBit { a, b, .. }
            | Inst::IShift { a, b, .. }
            | Inst::ICmp { a, b, .. }
            | Inst::FBin { a, b, .. }
            | Inst::FCmp { a, b, .. } => {
                $f(a);
                $f(b);
            }
            Inst::CallStatic { args, .. }
            | Inst::CallVtable { args, .. }
            | Inst::CallRuntime { args, .. }
            | Inst::Jump { args, .. } => {
                for v in args.$it() {
                    $f(v)
                }
            }
            Inst::Branch { cond, then_, else_ } => {
                $f(cond);
                for v in then_.1.$it() {
                    $f(v)
                }
                for v in else_.1.$it() {
                    $f(v)
                }
            }
            Inst::Return { value } => {
                for v in value.$it() {
                    $f(v)
                }
            }
        }
    };
}

impl Inst {
    // Not a denylist: a new instruction takes a frame until someone shows it
    // cannot collect, call or raise.
    pub fn frame_free(&self) -> bool {
        matches!(
            self,
            Inst::ConstInt { .. }
                | Inst::ConstBool { .. }
                | Inst::ConstStr { .. }
                | Inst::ConstSym { .. }
                | Inst::ConstAddr { .. }
                | Inst::ConstGet { .. }
                | Inst::GvarGet { .. }
                | Inst::GvarSet { .. }
                | Inst::ConstFloat { .. }
                | Inst::ConstClass { .. }
                | Inst::ConstMeta { .. }
                | Inst::ConstShape { .. }
                | Inst::ConstNil { .. }
                | Inst::TupleMake { .. }
                | Inst::TupleGet { .. }
                | Inst::ConstFn { .. }
                | Inst::ConstSite { .. }
                | Inst::SetSite { .. }
                | Inst::ExcPending { .. }
                | Inst::ExcClass { .. }
                | Inst::ExcClear
                | Inst::SlowRan { .. }
                | Inst::HolesSeen { .. }
                | Inst::SlowMark
                | Inst::HolesMark
                | Inst::SlowClear
                | Inst::SlowSet { .. }
                | Inst::IsNil { .. }
                | Inst::ClassOf { .. }
                | Inst::Unbox { .. }
                | Inst::Test { .. }
                | Inst::IAddNsw { .. }
                | Inst::ISubNsw { .. }
                | Inst::IMulNsw { .. }
                | Inst::ISubWrap { .. }
                | Inst::Select { .. }
                | Inst::IAddOvf { .. }
                | Inst::ISubOvf { .. }
                | Inst::IMulOvf { .. }
                | Inst::IDivOvf { .. }
                | Inst::IMod { .. }
                | Inst::IBit { .. }
                | Inst::IShift { .. }
                | Inst::ICmp { .. }
                | Inst::BNot { .. }
                | Inst::Retag { .. }
                | Inst::HasBit { .. }
                | Inst::FBin { .. }
                | Inst::FCmp { .. }
                | Inst::FUnary { .. }
                | Inst::IToF { .. }
                | Inst::FToI { .. }
                | Inst::IvarGet { .. }
                | Inst::IvarSet { .. }
                | Inst::TupleSlotGet { .. }
                | Inst::TupleSlotSet { .. }
                | Inst::ClosureGet { .. }
                | Inst::ClosureSet { .. }
                | Inst::ArrayLen { .. }
                | Inst::ArrayGet { .. }
                | Inst::IsHole { .. }
                | Inst::IsUnset { .. }
                | Inst::ArraySet { .. }
                | Inst::ArrayData { .. }
                | Inst::DataSet { .. }
                | Inst::ArrayCopy { .. }
                | Inst::SlotSet { .. }
                | Inst::ArraySetLen { .. }
                | Inst::HashLen { .. }
                | Inst::Frozen { .. }
                | Inst::HashEntry { .. }
                | Inst::EntryGet { .. }
                | Inst::EntrySet { .. }
                | Inst::ArrayInit { .. }
                | Inst::Jump { .. }
                | Inst::Branch { .. }
                | Inst::Return { .. }
                | Inst::Unreachable
        )
    }

    pub fn is_terminator(&self) -> bool {
        matches!(
            self,
            Inst::Jump { .. } | Inst::Branch { .. } | Inst::Return { .. } | Inst::Unreachable
        )
    }

    pub fn dst(&self) -> Option<Value> {
        match self {
            Inst::ConstInt { dst, .. }
            | Inst::ConstBool { dst, .. }
            | Inst::ConstStr { dst, .. }
            | Inst::ConstSym { dst, .. }
            | Inst::ConstAddr { dst, .. }
            | Inst::ConstGet { dst, .. }
            | Inst::GvarGet { dst, .. }
            | Inst::ConstFloat { dst, .. }
            | Inst::ConstClass { dst, .. }
            | Inst::ConstMeta { dst, .. }
            | Inst::ConstShape { dst, .. }
            | Inst::ConstFn { dst, .. }
            | Inst::ConstSite { dst, .. }
            | Inst::ExcPending { dst }
            | Inst::SlowRan { dst }
            | Inst::HolesSeen { dst }
            | Inst::ExcClass { dst }
            | Inst::ConstNil { dst }
            | Inst::TupleMake { dst, .. }
            | Inst::TupleGet { dst, .. }
            | Inst::Box { dst, .. }
            | Inst::IsNil { dst, .. }
            | Inst::ClassOf { dst, .. }
            | Inst::Unbox { dst, .. }
            | Inst::Test { dst, .. }
            | Inst::IAddNsw { dst, .. }
            | Inst::ISubNsw { dst, .. }
            | Inst::IMulNsw { dst, .. }
            | Inst::ISubWrap { dst, .. }
            | Inst::Select { dst, .. }
            | Inst::ArrayData { dst, .. }
            | Inst::IAddOvf { dst, .. }
            | Inst::ISubOvf { dst, .. }
            | Inst::IMulOvf { dst, .. }
            | Inst::IDivOvf { dst, .. }
            | Inst::IMod { dst, .. }
            | Inst::IBit { dst, .. }
            | Inst::IShift { dst, .. }
            | Inst::ICmp { dst, .. }
            | Inst::BNot { dst, .. }
            | Inst::Retag { dst, .. }
            | Inst::HasBit { dst, .. }
            | Inst::FBin { dst, .. }
            | Inst::FCmp { dst, .. }
            | Inst::FUnary { dst, .. }
            | Inst::IToF { dst, .. }
            | Inst::FToI { dst, .. }
            | Inst::IvarGet { dst, .. }
            | Inst::TupleSlotGet { dst, .. }
            | Inst::ClosureGet { dst, .. }
            | Inst::ArrayFetch { dst, .. }
            | Inst::ArrayGet { dst, .. }
            | Inst::IsHole { dst, .. }
            | Inst::IsUnset { dst, .. }
            | Inst::ArrayIndex { dst, .. }
            | Inst::HashLen { dst, .. }
            | Inst::Frozen { dst, .. }
            | Inst::HashEntry { dst, .. }
            | Inst::EntryGet { dst, .. }
            | Inst::ArrayLen { dst, .. } => Some(*dst),
            Inst::CallStatic { dst, .. }
            | Inst::CallVtable { dst, .. }
            | Inst::CallIndirect { dst, .. }
            | Inst::CallRuntime { dst, .. } => *dst,
            Inst::IvarSet { .. }
            | Inst::TupleSlotSet { .. }
            | Inst::ClosureSet { .. }
            | Inst::ArrayPush { .. }
            | Inst::ArraySet { .. }
            | Inst::DataSet { .. }
            | Inst::ArrayCopy { .. }
            | Inst::SlotSet { .. }
            | Inst::GvarSet { .. }
            | Inst::ArraySetLen { .. }
            | Inst::EntrySet { .. }
            | Inst::ArrayInit { .. }
            | Inst::SetSite { .. }
            | Inst::ExcClear
            | Inst::SlowMark
            | Inst::HolesMark
            | Inst::SlowClear
            | Inst::SlowSet { .. }
            | Inst::Jump { .. }
            | Inst::Branch { .. }
            | Inst::Return { .. }
            | Inst::Unreachable => None,
        }
    }

    fn set_pure_dst(&mut self, v: Value) {
        match self {
            Inst::ConstInt { dst, .. }
            | Inst::ConstBool { dst, .. }
            | Inst::ICmp { dst, .. }
            | Inst::BNot { dst, .. }
            | Inst::IBit { dst, .. }
            | Inst::Retag { dst, .. }
            | Inst::Select { dst, .. } => *dst = v,
            _ => unreachable!("only pure instructions are copied"),
        }
    }

    fn dst_mut(&mut self) -> Option<&mut Value> {
        match self {
            Inst::ConstInt { dst, .. }
            | Inst::ConstBool { dst, .. }
            | Inst::ConstStr { dst, .. }
            | Inst::ConstSym { dst, .. }
            | Inst::ConstAddr { dst, .. }
            | Inst::ConstGet { dst, .. }
            | Inst::GvarGet { dst, .. }
            | Inst::ConstFloat { dst, .. }
            | Inst::ConstClass { dst, .. }
            | Inst::ConstMeta { dst, .. }
            | Inst::ConstShape { dst, .. }
            | Inst::ConstFn { dst, .. }
            | Inst::ConstSite { dst, .. }
            | Inst::ExcPending { dst }
            | Inst::SlowRan { dst }
            | Inst::HolesSeen { dst }
            | Inst::ExcClass { dst }
            | Inst::ConstNil { dst }
            | Inst::TupleMake { dst, .. }
            | Inst::TupleGet { dst, .. }
            | Inst::Box { dst, .. }
            | Inst::IsNil { dst, .. }
            | Inst::ClassOf { dst, .. }
            | Inst::Unbox { dst, .. }
            | Inst::Test { dst, .. }
            | Inst::IAddNsw { dst, .. }
            | Inst::ISubNsw { dst, .. }
            | Inst::IMulNsw { dst, .. }
            | Inst::ISubWrap { dst, .. }
            | Inst::Select { dst, .. }
            | Inst::ArrayData { dst, .. }
            | Inst::IAddOvf { dst, .. }
            | Inst::ISubOvf { dst, .. }
            | Inst::IMulOvf { dst, .. }
            | Inst::IDivOvf { dst, .. }
            | Inst::IMod { dst, .. }
            | Inst::IBit { dst, .. }
            | Inst::IShift { dst, .. }
            | Inst::ICmp { dst, .. }
            | Inst::BNot { dst, .. }
            | Inst::Retag { dst, .. }
            | Inst::HasBit { dst, .. }
            | Inst::FBin { dst, .. }
            | Inst::FCmp { dst, .. }
            | Inst::FUnary { dst, .. }
            | Inst::IToF { dst, .. }
            | Inst::FToI { dst, .. }
            | Inst::IvarGet { dst, .. }
            | Inst::TupleSlotGet { dst, .. }
            | Inst::ClosureGet { dst, .. }
            | Inst::ArrayFetch { dst, .. }
            | Inst::ArrayGet { dst, .. }
            | Inst::IsHole { dst, .. }
            | Inst::IsUnset { dst, .. }
            | Inst::ArrayIndex { dst, .. }
            | Inst::HashLen { dst, .. }
            | Inst::Frozen { dst, .. }
            | Inst::HashEntry { dst, .. }
            | Inst::EntryGet { dst, .. }
            | Inst::ArrayLen { dst, .. } => Some(dst),
            Inst::CallStatic { dst, .. }
            | Inst::CallVtable { dst, .. }
            | Inst::CallIndirect { dst, .. }
            | Inst::CallRuntime { dst, .. } => dst.as_mut(),
            Inst::IvarSet { .. }
            | Inst::TupleSlotSet { .. }
            | Inst::ClosureSet { .. }
            | Inst::ArrayPush { .. }
            | Inst::ArraySet { .. }
            | Inst::DataSet { .. }
            | Inst::ArrayCopy { .. }
            | Inst::SlotSet { .. }
            | Inst::GvarSet { .. }
            | Inst::ArraySetLen { .. }
            | Inst::EntrySet { .. }
            | Inst::ArrayInit { .. }
            | Inst::SetSite { .. }
            | Inst::ExcClear
            | Inst::SlowMark
            | Inst::HolesMark
            | Inst::SlowClear
            | Inst::SlowSet { .. }
            | Inst::Jump { .. }
            | Inst::Branch { .. }
            | Inst::Return { .. }
            | Inst::Unreachable => None,
        }
    }

    fn targets_mut(&mut self, mut f: impl FnMut(&mut BlockId)) {
        match self {
            Inst::IAddOvf { on_ovf, .. }
            | Inst::ISubOvf { on_ovf, .. }
            | Inst::IMulOvf { on_ovf, .. }
            | Inst::IDivOvf { on_ovf, .. }
            | Inst::IShift { on_ovf, .. } => f(on_ovf),
            Inst::Jump { target, .. } => f(target),
            Inst::Branch { then_, else_, .. } => {
                f(&mut then_.0);
                f(&mut else_.0);
            }
            _ => {}
        }
    }

    pub fn may_resize(&self) -> bool {
        match self {
            Inst::CallStatic { .. }
            | Inst::CallVtable { .. }
            | Inst::CallIndirect { .. }
            | Inst::ArraySetLen { .. } => true,
            Inst::CallRuntime { func, .. } => !func.noreturn(),
            _ => false,
        }
    }

    // Ruby code is reached only through a call, and `freeze` is one too.
    pub fn may_freeze(&self) -> bool {
        match self {
            Inst::CallStatic { .. } | Inst::CallVtable { .. } | Inst::CallIndirect { .. } => true,
            Inst::CallRuntime { func, .. } => !func.keeps_frozen(),
            _ => false,
        }
    }

    fn for_each_use(&self, mut f: impl FnMut(Value)) {
        let mut f = |v: &Value| f(*v);
        operands!(self, f, iter);
    }

    pub fn uses(&self) -> impl Iterator<Item = Value> + '_ {
        let mut out: SmallVec<[Value; 8]> = SmallVec::new();
        self.for_each_use(|v| out.push(v));
        out.into_iter()
    }

    // Not a second hand-written match: a rewrite needs each operand's place, and two lists drift.
    fn for_each_use_mut(&mut self, mut f: impl FnMut(&mut Value)) {
        operands!(self, f, iter_mut);
    }

    fn edges_mut(&mut self) -> SmallVec<[(BlockId, &mut Args); 2]> {
        debug_assert!(self.overflow_target().is_none());
        match self {
            Inst::Jump { target, args } => smallvec![(*target, args)],
            Inst::Branch { then_, else_, .. } => {
                let (t, e) = (&mut **then_, &mut **else_);
                smallvec![(t.0, &mut t.1), (e.0, &mut e.1)]
            }
            _ => SmallVec::new(),
        }
    }

    pub fn site(&self) -> Option<SiteId> {
        match self {
            Inst::SetSite { site } if *site == SiteId::NONE => None,
            Inst::SetSite { site }
            | Inst::ConstSite { site, .. }
            | Inst::ArrayFetch { site, .. }
            | Inst::ArrayIndex { site, .. } => Some(*site),
            _ => None,
        }
    }

    fn overflow_target(&self) -> Option<BlockId> {
        match self {
            Inst::IAddOvf { on_ovf, .. }
            | Inst::ISubOvf { on_ovf, .. }
            | Inst::IMulOvf { on_ovf, .. }
            | Inst::IDivOvf { on_ovf, .. }
            | Inst::IShift { on_ovf, .. } => Some(*on_ovf),
            _ => None,
        }
    }

    fn edge_targets(&self) -> SmallVec<[(BlockId, u8); 2]> {
        match self {
            Inst::Jump { target, .. } => smallvec![(*target, 0)],
            Inst::Branch { then_, else_, .. } => smallvec![(then_.0, 0), (else_.0, 1)],
            _ => SmallVec::new(),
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

#[derive(Debug, Default, Clone)]
pub struct Block {
    pub params: Args,
    pub insts: Vec<Inst>,
}

// Not found again by matching instructions: passes that edit a check take it
// from here.
#[derive(Debug, Clone, Copy)]
pub struct SlowCheck {
    pub block: BlockId,
    pub fast: BlockId,
    pub slow: BlockId,
    pub saved: Value,
    pub cond: Value,
}

#[derive(Debug, Default, Clone)]
pub struct Function {
    pub name: String,
    pub blocks: Vec<Block>,
    pub value_reprs: Vec<Repr>,
    non_entry_param: Vec<bool>,
    pub ret: Option<Repr>,
    pub external: bool,
    pub closure_bytes: Option<u32>,
    pub block_arg: Option<usize>,
    pub sites: Vec<Site>,
    // Whether raises return to look for a `rescue`, rather than exit.
    pub rescue: bool,
    pub cold: FxHashSet<BlockId>,
    pub nuw: FxHashSet<Value>,
    // Not a select on the sign: range analysis proved these reads' index nonnegative.
    pub nonneg_index: FxHashSet<Value>,
    pub plain_rem: FxHashSet<Value>,
    // Not `plain_rem`: the dividend may be negative, but the divisor is positive, so the
    // floor remainder is below it. LLVM cannot derive that from the select and add.
    pub below_div: FxHashSet<Value>,
    // Not a plain load: the header cache reads these before the loop's own nil test.
    pub nil_safe: FxHashSet<Value>,
    // Not nil: their hole test folded away, and only a non-nil element type has one.
    pub present: FxHashSet<Value>,
    // Not `noundef`: hoisted above the loop's first exit, so it may read a slot
    // the loop never would.
    pub speculated: FxHashSet<Value>,
    // Not reloaded after a call: no code writes these Arrays, so their length and buffer never change.
    pub sealed_arrays: FxHashSet<Value>,
    // Not rooted or heap-boxed: a proven fixnum is only a tag.
    pub fixnums: FxHashSet<Value>,
    // Not rooted: the runtime makes no Symbol, so a non-nil one is a static object.
    pub statics: FxHashSet<Value>,
    pub int_slow: FxHashSet<BlockId>,
    pub slow_checks: Vec<SlowCheck>,
    // Not checked here: the entry that calls this body has tested them.
    pub assume_fixnum: Vec<Value>,
    // Not a guess: whole-program writes bound these loads, so a range
    // analysis may take them as given.
    pub known: FxHashMap<Value, (i64, i64)>,
    // Not outside `known`: these loads may also hold the unset word, so a range on one must admit 0.
    pub holey: FxHashSet<Value>,
    // Not inlined: it runs only after an Integer leaves the fixnum range.
    pub cont: bool,
    // Not speculated: it runs only after the hole flag is set, and a copy of it costs more than it saves.
    pub hole_copy: bool,
    // Not a caller that counts for inlining: LLVM drops it when nothing reaches it.
    pub hole_wrapper: bool,
    pub self_class: Option<ClassId>,
    // Not inlined or sized for speed: it runs once, at load.
    pub body: bool,
    // Not optnone: the rest of a caller's loop runs here after one slow path.
    pub cont_loop: bool,
    // Not a callee that reads or writes memory: LLVM may merge equal calls.
    pub pure: bool,
    pub always_inline: bool,
    // Not inlined into the always-inline copies that call it: they would then
    // form a cycle that LLVM cannot unroll into itself.
    pub never_inline: bool,
    // Not `notail`: a dispatcher whose calls are its whole body jumps to them.
    pub tail_calls: bool,
    // Not `ret`: `Integer?` is tagged too, and a nil from a kernel would pass for its own.
    pub ret_int: bool,
    // Not sized for speed: the checked body of a big method runs until its object is set.
    pub optsize: bool,
    // Not an escape: what is handed to this function never comes back.
    pub handoff: Option<FuncId>,
    // Not `handoff`: the hole copy may set the slow flag like any callee.
    pub holes: Option<FuncId>,
    pub handoff_blocks: FxHashSet<BlockId>,
    pub quiet_callees: Arc<[bool]>,
    int_joins: Vec<BlockId>,
    below_facts: Vec<BelowFact>,
    step_sites: Vec<StepSite>,
    untag_adds: FxHashSet<Value>,
    untag_xors: FxHashSet<Value>,
}

#[derive(Debug, Clone, Copy)]
struct BelowFact {
    join: BlockId,
    result: Value,
    bounded: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Carry {
    Flag,
    Yes,
    No,
}

#[derive(Debug, Clone, Copy)]
struct StepSite {
    block: BlockId,
    cond: Value,
    value: Value,
    step: Value,
}

impl Function {
    pub fn external(name: impl Into<String>, has_self: bool, decl: &MethodDecl) -> Self {
        let mut f = Function::new(name);
        f.external = true;
        f.ret = decl.sig.ret.value_repr();
        if has_self {
            f.param(Repr::Ptr);
        }
        for ty in &decl.sig.params {
            ty.value_repr().map(|r| f.param(r));
        }
        if decl.params.flags() > 0 {
            f.param(Repr::I64);
        }
        if decl.block.is_some() {
            f.param(Repr::Ptr);
        }
        f
    }

    // Not a body: calls reach a generic method's instances, never the method.
    pub fn placeholder(name: impl Into<String>) -> Self {
        let mut f = Function::new(name);
        f.external = true;
        f
    }

    fn param(&mut self, repr: Repr) -> Value {
        let v = self.new_value(repr);
        self.push_param(BlockId(0), v);
        v
    }

    fn typed_param(&mut self, ty: &Ty) -> Option<Value> {
        let v = self.param(ty.value_repr()?);
        if matches!(ty, Ty::Symbol | Ty::Symbols(_)) {
            self.statics.insert(v);
        }
        Some(v)
    }

    pub fn new(name: impl Into<String>) -> Self {
        Function {
            name: name.into(),
            blocks: vec![Block::default()],
            ..Function::default()
        }
    }

    pub fn new_value(&mut self, repr: Repr) -> Value {
        self.value_reprs.push(repr);
        self.non_entry_param.push(false);
        Value(self.value_reprs.len() as u32 - 1)
    }

    pub fn push_param(&mut self, block: BlockId, v: Value) {
        self.blocks[block.0 as usize].params.push(v);
        self.mark_param(block, v);
    }

    fn insert_param(&mut self, block: BlockId, v: Value) {
        self.blocks[block.0 as usize].params.insert(0, v);
        self.mark_param(block, v);
    }

    fn mark_param(&mut self, block: BlockId, v: Value) {
        if block.0 != 0 {
            self.mark_non_entry(v);
        }
    }

    fn mark_non_entry(&mut self, v: Value) {
        let at = v.0 as usize;
        if self.non_entry_param.len() <= at {
            self.non_entry_param.resize(at + 1, false);
        }
        self.non_entry_param[at] = true;
    }

    pub fn is_non_entry_param(&self, v: Value) -> bool {
        self.non_entry_param
            .get(v.0 as usize)
            .copied()
            .unwrap_or(false)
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
        if self.external {
            return match &self.blocks[..] {
                [entry] if entry.insts.is_empty() => Ok(()),
                _ => Err("an external function has a body".into()),
            };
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
        let mut sites = vec![false; self.value_reprs.len()];
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::ConstSite { dst, .. } = inst {
                if let Some(slot) = sites.get_mut(dst.0 as usize) {
                    *slot = true;
                }
            }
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
                self.validate_types(inst)
                    .map_err(|e| format!("{b}: `{inst}`: {e}"))?;
                if let Some(site) = inst.site() {
                    if site.0 as usize >= self.sites.len() {
                        return Err(format!("{b} names missing s{}", site.0));
                    }
                }
                if let Inst::CallRuntime { func, args, .. } = inst {
                    if func.takes_site() && !args.last().is_some_and(|a| sites[a.0 as usize]) {
                        return Err(format!("{b}: {} has no site", func.name()));
                    }
                    let next = block.insts.get(j + 1);
                    let lands = self.rescue && next.is_some_and(Inst::is_terminator);
                    if func.noreturn() && !lands && !matches!(next, Some(Inst::Unreachable)) {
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
            Inst::ConstBool { dst, .. } => self.operand(*dst, Repr::I8),
            Inst::ConstStr { dst, .. }
            | Inst::ConstSym { dst, .. }
            | Inst::ConstMeta { dst, .. }
            | Inst::ConstGet { dst, .. } => self.operand(*dst, Repr::Ptr),
            Inst::ConstAddr { dst, .. } => self.operand(*dst, Repr::Raw),
            Inst::ConstFloat { dst, .. } => self.operand(*dst, Repr::F64),
            Inst::ConstClass { dst, .. }
            | Inst::ConstShape { dst, .. }
            | Inst::ConstFn { dst, .. }
            | Inst::ConstSite { dst, .. } => self.operand(*dst, Repr::Raw),
            Inst::ExcPending { dst } | Inst::SlowRan { dst } | Inst::HolesSeen { dst } => {
                self.operand(*dst, Repr::I8)
            }
            Inst::ExcClass { dst } => self.operand(*dst, Repr::I64),
            Inst::CallIndirect { callee, args, .. } => {
                self.operand(*callee, Repr::Raw)?;
                match args.first() {
                    Some(&closure) => self.operand(closure, Repr::Ptr),
                    None => Err("an indirect call without its closure".into()),
                }
            }
            Inst::ConstNil { dst } => self.nilable(*dst),
            Inst::TupleMake { dst, vals } => {
                let fields = self.tuple(*dst)?;
                if fields.len() != vals.len() {
                    return Err(format!(
                        "{dst} has {} fields, made of {}",
                        fields.len(),
                        vals.len()
                    ));
                }
                vals.iter()
                    .zip(fields.iter())
                    .try_for_each(|(&v, &r)| self.operand(v, r))
            }
            Inst::TupleGet { dst, tuple, index } => {
                let fields = self.tuple(*tuple)?;
                match fields.get(*index as usize) {
                    Some(&r) => self.operand(*dst, r),
                    None => Err(format!("{tuple} has no field {index}")),
                }
            }
            Inst::Box { dst, val, from } => {
                self.operand(*val, from.repr())?;
                self.operand(*dst, Repr::Tagged)
            }
            Inst::IsNil { dst, val } => {
                self.nilable(*val)?;
                self.operand(*dst, Repr::I8)
            }
            Inst::ClassOf { dst, obj } => {
                self.operand(*obj, Repr::Ptr)?;
                self.operand(*dst, Repr::I64)
            }
            Inst::Unbox { dst, val, to } => {
                self.operand(*val, Repr::Tagged)?;
                self.operand(*dst, to.repr())
            }
            Inst::Test { dst, val, test } => {
                match test {
                    Test::Truthy => self.nilable(*val)?,
                    // Not tagged only: an object of a class with subclasses may be one.
                    Test::Class(..) if self.known(*val)? == Repr::Ptr => {}
                    Test::ObjClass(..) => self.operand(*val, Repr::Ptr)?,
                    _ => self.operand(*val, Repr::Tagged)?,
                }
                self.operand(*dst, Repr::I8)
            }
            Inst::IAddNsw { dst, a, b }
            | Inst::ISubNsw { dst, a, b }
            | Inst::IMulNsw { dst, a, b }
            | Inst::ISubWrap { dst, a, b }
            | Inst::IAddOvf { dst, a, b, .. }
            | Inst::ISubOvf { dst, a, b, .. }
            | Inst::IMulOvf { dst, a, b, .. }
            | Inst::IDivOvf { dst, a, b, .. }
            | Inst::IMod { dst, a, b }
            | Inst::IBit { dst, a, b, .. }
            | Inst::IShift { dst, a, b, .. } => [dst, a, b]
                .iter()
                .try_for_each(|&&v| self.operand(v, Repr::I64)),
            // Not only integers: symbols compare by address, bools by value.
            Inst::ICmp { dst, op, a, b } => {
                let repr = match self.known(*a)? {
                    r @ (Repr::Ptr | Repr::I8) if matches!(op, CmpOp::Eq | CmpOp::Ne) => r,
                    _ => Repr::I64,
                };
                self.operand(*a, repr)?;
                self.operand(*b, repr)?;
                self.operand(*dst, Repr::I8)
            }
            Inst::BNot { dst, a } => {
                self.operand(*a, Repr::I8)?;
                self.operand(*dst, Repr::I8)
            }
            Inst::Retag { dst, val } => match (self.known(*val)?, self.known(*dst)?) {
                (Repr::I64, Repr::Tagged) | (Repr::Tagged, Repr::I64) => Ok(()),
                (a, d) => Err(format!(
                    "{val} is {a:?} and {dst} is {d:?}, not I64 and Tagged"
                )),
            },
            Inst::HasBit { dst, mask, .. } => {
                self.operand(*mask, Repr::I64)?;
                self.operand(*dst, Repr::I8)
            }
            Inst::FBin { dst, a, b, .. } => [dst, a, b]
                .iter()
                .try_for_each(|&&v| self.operand(v, Repr::F64)),
            Inst::FCmp { dst, op, a, b } => {
                if *op == CmpOp::Ult {
                    return Err("floats have no unsigned comparison".into());
                }
                self.operand(*a, Repr::F64)?;
                self.operand(*b, Repr::F64)?;
                self.operand(*dst, Repr::I8)
            }
            Inst::FUnary { dst, a, .. } => {
                self.operand(*a, Repr::F64)?;
                self.operand(*dst, Repr::F64)
            }
            Inst::IToF { dst, a } => {
                self.operand(*a, Repr::I64)?;
                self.operand(*dst, Repr::F64)
            }
            Inst::FToI { dst, a } => {
                self.operand(*a, Repr::F64)?;
                self.operand(*dst, Repr::I64)
            }
            Inst::IvarSet { obj, val, .. }
            | Inst::TupleSlotSet { obj, val, .. }
            | Inst::ClosureSet { obj, val, .. } => {
                if let Repr::Tuple(_) = self.known(*val)? {
                    return Err(format!("{val} is a tuple value, which no slot holds"));
                }
                self.operand(*obj, Repr::Ptr)
            }
            Inst::IvarGet { dst, obj, .. }
            | Inst::TupleSlotGet { dst, obj, .. }
            | Inst::ClosureGet { dst, obj, .. } => {
                if let Repr::Tuple(_) = self.known(*dst)? {
                    return Err(format!("{dst} is a tuple value, which no slot holds"));
                }
                self.operand(*obj, Repr::Ptr)
            }
            Inst::ArrayFetch {
                dst,
                arr,
                index,
                len,
                data,
                ..
            } => {
                self.operand(*arr, Repr::Ptr)?;
                self.cached(*len, Repr::I64)?;
                self.cached(*data, Repr::Raw)?;
                self.operand(*index, Repr::I64)?;
                self.element(*dst)
            }
            Inst::ArrayGet {
                dst,
                arr,
                index,
                data,
            } => {
                self.operand(*arr, Repr::Ptr)?;
                self.cached(*data, Repr::Raw)?;
                self.operand(*index, Repr::I64)?;
                self.element(*dst)
            }
            Inst::ArrayIndex {
                dst,
                arr,
                index,
                len,
                missing,
                ..
            } => {
                self.operand(*arr, Repr::Ptr)?;
                self.cached(*len, Repr::I64)?;
                self.operand(*index, Repr::I64)?;
                if let Some((kind, msg)) = missing {
                    self.operand(*kind, Repr::I64)?;
                    self.operand(*msg, Repr::Ptr)?;
                }
                self.operand(*dst, Repr::I64)
            }
            Inst::ArrayPush { arr, val } | Inst::ArrayInit { arr, val, .. } => {
                self.operand(*arr, Repr::Ptr)?;
                self.element(*val)
            }
            Inst::ArraySet {
                arr,
                index,
                val,
                data,
            } => {
                self.operand(*arr, Repr::Ptr)?;
                self.cached(*data, Repr::Raw)?;
                self.operand(*index, Repr::I64)?;
                self.element(*val)
            }
            Inst::Select { dst, cond, a, b } => {
                self.operand(*cond, Repr::I8)?;
                // Not only words: a min or max picks a Float, a String or a boxed number.
                let repr = match self.known(*a)? {
                    r @ (Repr::I8 | Repr::F64 | Repr::Tagged | Repr::Ptr) => r,
                    _ => Repr::I64,
                };
                [dst, a, b].iter().try_for_each(|&&v| self.operand(v, repr))
            }
            Inst::ArrayData { dst, arr } => {
                self.operand(*arr, Repr::Ptr)?;
                self.operand(*dst, Repr::Raw)
            }
            Inst::DataSet { data, index, val } => {
                self.operand(*data, Repr::Raw)?;
                self.operand(*index, Repr::I64)?;
                self.element(*val)
            }
            Inst::ArrayCopy { arr, at, src, len } => {
                self.operand(*arr, Repr::Ptr)?;
                self.operand(*at, Repr::I64)?;
                self.operand(*src, Repr::Ptr)?;
                self.operand(*len, Repr::I64)
            }
            Inst::SlotSet { slot, val } => {
                self.operand(*slot, Repr::Raw)?;
                self.element(*val)
            }
            Inst::GvarGet { dst: v, .. } | Inst::GvarSet { val: v, .. } => match self.known(*v)? {
                Repr::Ptr | Repr::Tagged => Ok(()),
                r => Err(format!("{v} is {r:?}, which no global slot holds")),
            },
            Inst::ArrayLen { dst: n, arr } | Inst::ArraySetLen { arr, len: n } => {
                self.operand(*arr, Repr::Ptr)?;
                self.operand(*n, Repr::I64)
            }
            Inst::IsHole { dst, val } | Inst::IsUnset { dst, val } => {
                self.element(*val)?;
                self.operand(*dst, Repr::I8)
            }
            Inst::HashLen { dst, hash } => {
                self.operand(*hash, Repr::Ptr)?;
                self.operand(*dst, Repr::I64)
            }
            Inst::Frozen { dst, obj } => {
                self.operand(*obj, Repr::Ptr)?;
                self.operand(*dst, Repr::I8)
            }
            Inst::HashEntry { dst, hash, index } => {
                self.operand(*hash, Repr::Ptr)?;
                self.operand(*index, Repr::I64)?;
                self.operand(*dst, Repr::Raw)
            }
            Inst::EntryGet {
                dst: v,
                entry,
                word,
            }
            | Inst::EntrySet {
                entry,
                word,
                val: v,
            } => {
                if *word > 1 {
                    return Err(format!("an entry has no word {word}"));
                }
                self.operand(*entry, Repr::Raw)?;
                self.element(*v)
            }
            Inst::CallRuntime { dst, func, args } => {
                let sig = func.signature();
                if args.len() != sig.arity() {
                    return Err(format!("{} takes {} args", func.name(), sig.arity()));
                }
                let site = sig.site.then_some(Repr::Raw);
                for (&a, r) in args.iter().zip(sig.params.iter().copied().chain(site)) {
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
            | Inst::SetSite { .. }
            | Inst::ExcClear
            | Inst::SlowMark
            | Inst::HolesMark
            | Inst::SlowClear
            | Inst::Jump { .. }
            | Inst::Unreachable => Ok(()),
            Inst::SlowSet { value } => self.operand(*value, Repr::I8),
        }
    }

    fn tuple(&self, v: Value) -> Result<&'static [Repr], String> {
        match self.known(v)? {
            Repr::Tuple(t) => Ok(t.fields()),
            r => Err(format!("{v} is {r:?}, expected a tuple")),
        }
    }

    fn nilable(&self, v: Value) -> Result<(), String> {
        match self.known(v)? {
            Repr::Ptr | Repr::Tagged => Ok(()),
            r => Err(format!("{v} is {r:?}, which cannot be nil")),
        }
    }

    fn cached(&self, v: Option<Value>, repr: Repr) -> Result<(), String> {
        v.map_or(Ok(()), |v| self.operand(v, repr))
    }

    fn element(&self, v: Value) -> Result<(), String> {
        match self.known(v)? {
            Repr::I64 | Repr::F64 | Repr::I8 | Repr::Ptr | Repr::Tagged => Ok(()),
            r => Err(format!("{v} is {r:?}, which no array slot holds")),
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

    /// Per value: whether it is a pointer live across a call that may
    /// collect, so the function must keep it in a GC root slot.
    // Not every pointer: one dead by the next collecting call needs no
    // root, and each root is a store that LLVM cannot remove.
    pub fn only_returns(&self) -> bool {
        matches!(self.blocks[0].insts[..], [Inst::Return { value: None }])
    }

    fn live_in_sets(&self, order: &[u32]) -> Vec<ValueSet> {
        let mut live_in: Vec<ValueSet> = (0..self.blocks.len())
            .map(|_| ValueSet::new(self.value_reprs.len()))
            .collect();
        let mut live = ValueSet::new(self.value_reprs.len());
        // Not a second pass to confirm: without a back edge the first one is exact.
        let mut pos = vec![u32::MAX; self.blocks.len()];
        for (i, &b) in order.iter().enumerate() {
            pos[b as usize] = i as u32;
        }
        let acyclic = order.iter().all(|&b| {
            self.blocks[b as usize]
                .insts
                .iter()
                .flat_map(Inst::successors)
                .all(|(s, _)| pos[s.0 as usize] > pos[b as usize])
        });
        loop {
            let mut changed = false;
            for &b in order.iter().rev() {
                self.live_through(b, &live_in, &mut live, |_, _| {});
                if live != live_in[b as usize] {
                    std::mem::swap(&mut live_in[b as usize], &mut live);
                    changed = true;
                }
            }
            if !changed || acyclic {
                break;
            }
        }
        live_in
    }

    pub fn gc_roots(&self) -> Vec<bool> {
        self.gc_roots_and_live_in().0
    }

    pub(crate) fn gc_roots_and_live_in(&self) -> (Vec<bool>, Vec<ValueSet>) {
        let n = self.value_reprs.len();
        let order = self.reverse_postorder();
        let live_in = self.live_in_sets(&order);
        let mut unrooted = ValueSet::new(n);
        // Not rooted: the constant's slot is itself a GC root and the GC does not move objects.
        for block in &self.blocks {
            for inst in &block.insts {
                if let Inst::ConstStr { dst, .. }
                | Inst::ConstSym { dst, .. }
                | Inst::ConstMeta { dst, .. }
                | Inst::ConstGet { dst, .. } = inst
                {
                    unrooted.insert(dst.0);
                }
            }
        }
        // Not ConstStr or ConstGet: only a symbol's address is the object itself, never a boxed copy.
        let mut symbols = ValueSet::new(n);
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::ConstSym { dst, .. } = inst {
                symbols.insert(dst.0);
            }
        }
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::Box {
                dst,
                val,
                from: Boxed::Ptr,
            } = inst
                && symbols.contains(val.0)
            {
                unrooted.insert(dst.0);
            }
        }
        for v in self.fixnums.iter().chain(&self.statics) {
            unrooted.insert(v.0);
        }
        self.unroot_params(&order, &mut unrooted);
        // Not rooted: static objects never move or die, as the GC is non-moving, and a fixnum is no object.
        let mut candidates = ValueSet::new(n);
        for (v, r) in self.value_reprs.iter().enumerate() {
            if r.pointers() > 0 && !unrooted.contains(v as u32) {
                candidates.insert(v as u32);
            }
        }
        let mut rooted = ValueSet::new(n);
        let mut scratch = ValueSet::new(n);
        for &b in &order {
            self.live_through(b, &live_in, &mut scratch, |inst, live| {
                let quiet = match inst {
                    Inst::CallStatic { func, .. } => self
                        .quiet_callees
                        .get(func.0 as usize)
                        .copied()
                        .unwrap_or(false),
                    _ => false,
                };
                let tag_only = matches!(inst, Inst::Box { dst, .. } if self.fixnums.contains(dst));
                if quiet || tag_only || !may_collect(inst) {
                    return;
                }
                rooted.union_and(live, &candidates);
            });
        }
        let mut roots = vec![false; n];
        for v in rooted.iter() {
            roots[v as usize] = true;
        }
        (roots, live_in)
    }

    // Not a slot per root: roots never live at the same time share one, so
    // the arms of a `case` that inlined many callees zero a frame sized for
    // one arm, not for all of them. A slot keeps a dead root's object alive
    // until it is overwritten, which a non-moving collector allows.
    pub(crate) fn gc_slots(
        &self,
        roots: &[bool],
        live_in: &[ValueSet],
        order: &[u32],
    ) -> (Vec<Option<u32>>, u32) {
        let mut slots = vec![None; self.value_reprs.len()];
        let widths: Vec<u32> = self
            .value_reprs
            .iter()
            .map(|r| r.pointers() as u32)
            .collect();
        let mut live = (0..roots.len() as u32).filter(|&v| roots[v as usize]);
        let (Some(first), second) = (live.next(), live.next()) else {
            return (slots, 0);
        };
        if second.is_none() {
            slots[first as usize] = Some(0);
            return (slots, widths[first as usize]);
        }
        let mut root_bits = ValueSet::new(self.value_reprs.len());
        for v in (0..roots.len() as u32).filter(|&v| roots[v as usize]) {
            root_bits.insert(v);
        }
        let mut size = 0u32;
        let mut busy: Vec<u64> = Vec::new();
        let mut kills: Vec<(usize, u32)> = Vec::new();
        let mut dead: Vec<bool> = Vec::new();
        let mut live = ValueSet::new(self.value_reprs.len());
        for &b in order {
            let block = &self.blocks[b as usize];
            kills.clear();
            dead.clear();
            dead.resize(block.insts.len(), false);
            live.clear();
            self.live_out(b, live_in, Some(&root_bits), &mut live);
            for (i, inst) in block.insts.iter().enumerate().rev() {
                if let Some(d) = inst.dst() {
                    dead[i] = roots[d.0 as usize] && !live.contains(d.0);
                    live.remove(d.0);
                }
                for v in inst.uses() {
                    if roots[v.0 as usize] && !live.contains(v.0) {
                        kills.push((i, v.0));
                        live.insert(v.0);
                    }
                }
            }
            kills.reverse();
            busy[..].fill(0);
            for v in live_in[b as usize].iter_and(&root_bits) {
                let at = slots[v as usize].expect("a live-in root is placed before its use");
                set_bits(&mut busy, at, widths[v as usize], true);
            }
            for p in block.params.iter().filter(|p| roots[p.0 as usize]) {
                place(&mut slots, &mut busy, &mut size, p.0, widths[p.0 as usize]);
            }
            for p in block.params.iter().filter(|p| roots[p.0 as usize]) {
                if !live.contains(p.0) {
                    let at = slots[p.0 as usize].unwrap();
                    set_bits(&mut busy, at, widths[p.0 as usize], false);
                }
            }
            let mut k = 0;
            for (i, inst) in block.insts.iter().enumerate() {
                while k < kills.len() && kills[k].0 == i {
                    let v = kills[k].1;
                    k += 1;
                    if let Some(at) = slots[v as usize] {
                        set_bits(&mut busy, at, widths[v as usize], false);
                    }
                }
                if let Some(d) = inst.dst().filter(|d| roots[d.0 as usize]) {
                    place(&mut slots, &mut busy, &mut size, d.0, widths[d.0 as usize]);
                    if dead[i] {
                        let at = slots[d.0 as usize].unwrap();
                        set_bits(&mut busy, at, widths[d.0 as usize], false);
                    }
                }
            }
        }
        debug_assert!((0..roots.len()).all(|v| !roots[v] || slots[v].is_some()));
        #[cfg(debug_assertions)]
        {
            let (mut defs, mut buf) = (Vec::new(), Vec::new());
            for &b in order {
                self.block_interference(b, roots, live_in, &mut defs, &mut buf);
                for &(d, lo, hi) in &defs {
                    let at = slots[d as usize].unwrap();
                    for &u in &buf[lo..hi] {
                        let other = slots[u as usize].unwrap();
                        assert!(
                            at + widths[d as usize] <= other || other + widths[u as usize] <= at,
                            "roots v{d} and v{u} are live together in overlapping slots"
                        );
                    }
                }
            }
        }
        (slots, size)
    }

    // Not used to place: it lists every interfering pair, quadratic in live roots.
    #[cfg(debug_assertions)]
    fn block_interference(
        &self,
        b: u32,
        roots: &[bool],
        live_in: &[ValueSet],
        defs: &mut Vec<(u32, usize, usize)>,
        buf: &mut Vec<u32>,
    ) {
        defs.clear();
        buf.clear();
        let params = &self.blocks[b as usize].params;
        for (i, p) in params
            .iter()
            .enumerate()
            .filter(|(_, p)| roots[p.0 as usize])
        {
            let lo = buf.len();
            buf.extend(
                params[..i]
                    .iter()
                    .map(|q| q.0)
                    .filter(|&q| roots[q as usize]),
            );
            buf.extend(live_in[b as usize].iter().filter(|&v| roots[v as usize]));
            defs.push((p.0, lo, buf.len()));
        }
        let first_inst = defs.len();
        let mut scratch = ValueSet::new(self.value_reprs.len());
        self.live_through(b, live_in, &mut scratch, |inst, live| {
            if let Some(d) = inst.dst().filter(|d| roots[d.0 as usize]) {
                let lo = buf.len();
                buf.extend(live.iter().filter(|&v| roots[v as usize] && v != d.0));
                defs.push((d.0, lo, buf.len()));
            }
        });
        defs[first_inst..].reverse();
    }

    // Not rooted: a param every incoming edge feeds an unrooted value, so a
    // `const meta` kept across a join stays a constant.
    fn unroot_params(&self, order: &[u32], unrooted: &mut ValueSet) {
        let mut edges: Vec<(u32, &[Value])> = Vec::new();
        for &b in order {
            for inst in &self.blocks[b as usize].insts {
                edges.extend(inst.successors().map(|(s, args)| (s.0, args)));
            }
        }
        let mut candidate = ValueSet::new(self.value_reprs.len());
        let mut fed = vec![false; self.blocks.len()];
        for &(t, _) in &edges {
            fed[t as usize] = true;
        }
        for &b in order.iter().filter(|&&b| b != 0 && fed[b as usize]) {
            for p in &self.blocks[b as usize].params {
                candidate.insert(p.0);
            }
        }
        if candidate.iter().next().is_none() {
            return;
        }
        let mut feeds: Vec<(u32, u32)> = Vec::new();
        let mut work: Vec<u32> = Vec::new();
        for &(t, args) in &edges {
            for (i, p) in self.blocks[t as usize].params.iter().enumerate() {
                if !candidate.contains(p.0) {
                    continue;
                }
                match args.get(i) {
                    Some(a) if candidate.contains(a.0) => feeds.push((a.0, p.0)),
                    Some(a) if unrooted.contains(a.0) => {}
                    _ => {
                        candidate.remove(p.0);
                        work.push(p.0);
                    }
                }
            }
        }
        feeds.sort_unstable();
        while let Some(v) = work.pop() {
            let start = feeds.partition_point(|&(a, _)| a < v);
            for &(_, p) in feeds[start..].iter().take_while(|&&(a, _)| a == v) {
                if candidate.contains(p) {
                    candidate.remove(p);
                    work.push(p);
                }
            }
        }
        for v in candidate.iter() {
            unrooted.insert(v);
        }
    }

    // Walks block `b` backwards from its live-out set, calling `at` with each
    // instruction and the values live just after it (its result excluded).
    // Adds what b's successors need from it (their live-in minus the params
    // they define), restricted to `mask`. Not a loop over each live value:
    // that is quadratic in live values times blocks for a large function.
    fn live_out(&self, b: u32, live_in: &[ValueSet], mask: Option<&ValueSet>, live: &mut ValueSet) {
        let mut unset: Vec<u32> = Vec::new();
        for inst in &self.blocks[b as usize].insts {
            for (s, _) in inst.successors() {
                let (set, params) = (&live_in[s.0 as usize], &self.blocks[s.0 as usize].params);
                unset.clear();
                unset.extend(params.iter().map(|p| p.0).filter(|&p| !live.contains(p)));
                match mask {
                    Some(m) => live.union_and(set, m),
                    None => live.union_and(set, set),
                }
                for &p in &unset {
                    live.remove(p);
                }
            }
        }
    }

    fn live_through(
        &self,
        b: u32,
        live_in: &[ValueSet],
        live: &mut ValueSet,
        mut at: impl FnMut(&Inst, &ValueSet),
    ) {
        let block = &self.blocks[b as usize];
        live.clear();
        self.live_out(b, live_in, None, live);
        for inst in block.insts.iter().rev() {
            if let Some(d) = inst.dst() {
                live.remove(d.0);
            }
            at(inst, live);
            for v in inst.uses() {
                live.insert(v.0);
            }
        }
        for p in &block.params {
            live.remove(p.0);
        }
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

    // Not left Tagged: LLVM cannot see through a box behind a call, so `a[i] == 1`
    // would box an element only to unbox it again.
    fn unbox_params(&mut self) {
        let n = self.value_reprs.len();
        let mut cand = vec![false; n];
        for b in self.blocks.iter().skip(1) {
            for &p in &b.params {
                cand[p.0 as usize] = self.repr(p) == Repr::Tagged;
            }
        }
        if !cand.contains(&true) {
            return;
        }
        let mut made: Vec<Option<Option<(Boxed, Value)>>> = vec![None; n];
        let mut used = vec![false; n];
        let mut other = vec![false; n];
        let mut to = vec![None::<Boxed>; n];
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            match *inst {
                Inst::Box { dst, val, from } if from != Boxed::Ptr => {
                    made[dst.0 as usize] = Some(Some((from, val)));
                }
                Inst::ConstNil { dst } => made[dst.0 as usize] = Some(None),
                _ => {}
            }
            match *inst {
                Inst::Jump { .. } => {}
                Inst::Branch { cond, .. } => {
                    used[cond.0 as usize] = true;
                    other[cond.0 as usize] = true;
                }
                _ => inst.for_each_use(|v| {
                    let v = v.0 as usize;
                    used[v] = true;
                    match *inst {
                        Inst::IsNil { .. } => {}
                        Inst::Unbox { to: t, .. }
                            if t != Boxed::Ptr && to[v].is_none_or(|x| x == t) =>
                        {
                            to[v] = Some(t);
                        }
                        _ => other[v] = true,
                    }
                }),
            }
        }
        let mut from = vec![None::<Boxed>; n];
        let mut bad = vec![false; n];
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for b in &self.blocks {
            for (target, args) in b.insts.last().into_iter().flat_map(Inst::successors) {
                for (&a, &q) in args.iter().zip(&self.blocks[target.0 as usize].params) {
                    let (a, q) = (a.0 as usize, q.0 as usize);
                    used[a] = true;
                    if !cand[q] {
                        other[a] = true;
                        continue;
                    }
                    match made[a] {
                        Some(Some((f, _))) => match from[q] {
                            None => from[q] = Some(f),
                            Some(g) => bad[q] |= g != f,
                        },
                        Some(None) => {}
                        None if cand[a] => edges.push((a, q)),
                        None => bad[q] = true,
                    }
                }
            }
        }
        let mut grew = true;
        while grew {
            grew = false;
            for &(a, q) in &edges {
                match (from[a], from[q]) {
                    (Some(f), None) => {
                        from[q] = Some(f);
                        grew = true;
                    }
                    (Some(f), Some(g)) if f != g && !bad[q] => {
                        bad[q] = true;
                        grew = true;
                    }
                    _ => {}
                }
            }
        }
        let mut shrank = true;
        while shrank {
            shrank = false;
            for p in 0..n {
                let keeps = used[p]
                    && !other[p]
                    && !bad[p]
                    && from[p].is_some_and(|f| to[p].is_none_or(|t| t == f));
                if cand[p] && !keeps {
                    cand[p] = false;
                    shrank = true;
                }
            }
            for &(a, q) in &edges {
                if cand[a] != cand[q] {
                    cand[a] = false;
                    cand[q] = false;
                    shrank = true;
                }
            }
        }
        if !cand.contains(&true) {
            return;
        }
        let mut split: Vec<Option<(Value, Value)>> = vec![None; n];
        let mut plan: Vec<Vec<(usize, Boxed)>> = vec![Vec::new(); self.blocks.len()];
        let mut new_params = Vec::new();
        for (bi, block) in self.blocks.iter_mut().enumerate().skip(1) {
            let mut flags = SmallVec::<[Value; 2]>::new();
            for k in 0..block.params.len() {
                let p = block.params[k].0 as usize;
                let Some(f) = from[p].filter(|_| cand[p]) else {
                    continue;
                };
                let raw = Value(self.value_reprs.len() as u32);
                self.value_reprs.push(f.repr());
                let nil = Value(self.value_reprs.len() as u32);
                self.value_reprs.push(Repr::I8);
                block.params[k] = raw;
                flags.push(nil);
                new_params.push(raw);
                new_params.push(nil);
                split[p] = Some((raw, nil));
                plan[bi].push((k, f));
            }
            block.params.extend(flags);
        }
        for v in new_params {
            self.mark_non_entry(v);
        }
        for block in &mut self.blocks {
            let Some(term) = block.insts.last_mut() else {
                continue;
            };
            let mut consts = Vec::new();
            for (target, args) in term.edges_mut() {
                let mut flags = SmallVec::<[Value; 2]>::new();
                for &(k, f) in &plan[target.0 as usize] {
                    let a = args[k];
                    let (val, flag) = match (split[a.0 as usize], made[a.0 as usize]) {
                        (Some(pair), _) => pair,
                        (None, Some(Some((_, val)))) => {
                            let flag = Value(self.value_reprs.len() as u32);
                            self.value_reprs.push(Repr::I8);
                            consts.push(Inst::ConstBool {
                                dst: flag,
                                val: false,
                            });
                            (val, flag)
                        }
                        (None, None) => {
                            unreachable!("a split edge passes a box, nil or a split parameter")
                        }
                        (None, Some(None)) => {
                            let zero = Value(self.value_reprs.len() as u32);
                            self.value_reprs.push(f.repr());
                            consts.push(match f {
                                Boxed::Int => Inst::ConstInt { dst: zero, val: 0 },
                                Boxed::Bool => Inst::ConstBool {
                                    dst: zero,
                                    val: false,
                                },
                                Boxed::Float => Inst::ConstFloat {
                                    dst: zero,
                                    val: 0.0,
                                },
                                Boxed::Ptr => unreachable!("a pointer is never split"),
                            });
                            let flag = Value(self.value_reprs.len() as u32);
                            self.value_reprs.push(Repr::I8);
                            consts.push(Inst::ConstBool {
                                dst: flag,
                                val: true,
                            });
                            (zero, flag)
                        }
                    };
                    args[k] = val;
                    flags.push(flag);
                }
                args.extend(flags);
            }
            let at = block.insts.len() - 1;
            block.insts.splice(at..at, consts);
        }
        let mut renames: Vec<Option<Value>> = vec![None; n];
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            match *inst {
                Inst::IsNil { dst, val } => {
                    renames[dst.0 as usize] = split[val.0 as usize].map(|(_, nil)| nil);
                }
                Inst::Unbox { dst, val, .. } => {
                    renames[dst.0 as usize] = split[val.0 as usize].map(|(raw, _)| raw);
                }
                _ => {}
            }
        }
        for block in &mut self.blocks {
            block.insts.retain(|i| {
                !i.dst()
                    .is_some_and(|d| renames.get(d.0 as usize).is_some_and(Option::is_some))
            });
            for inst in &mut block.insts {
                inst.for_each_use_mut(|v| {
                    if let Some(Some(to)) = renames.get(v.0 as usize) {
                        *v = *to;
                    }
                });
            }
        }
        self.drop_unused_boxes();
    }

    fn drop_unused_boxes(&mut self) {
        let mut used = vec![false; self.value_reprs.len()];
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            inst.for_each_use(|v| used[v.0 as usize] = true);
        }
        for block in &mut self.blocks {
            block.insts.retain(|i| {
                !matches!(i, Inst::Box { dst, .. } | Inst::ConstNil { dst } if !used[dst.0 as usize])
            });
        }
    }

    // Not a new String where every use only reads it: none of them can tell
    // the static object from a fresh one. Not through block arguments: a
    // join may reach a mutation. Safe to run again after inlining.
    pub fn borrow_static_strings(&mut self) {
        let mut lits: FxHashMap<Value, Value> = FxHashMap::default();
        // Not a use: the word of a String is the String, and the call that
        // reads it is the use.
        let mut words: FxHashMap<Value, Value> = FxHashMap::default();
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            match inst {
                Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrLit,
                    args,
                } => {
                    lits.insert(*dst, args[0]);
                }
                Inst::Box {
                    dst,
                    val,
                    from: Boxed::Ptr,
                } => {
                    words.insert(*dst, *val);
                }
                _ => {}
            }
        }
        if lits.is_empty() {
            return;
        }
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            match inst {
                Inst::CallRuntime { func, args, .. } => {
                    for (i, a) in args.iter().enumerate() {
                        if !reads_string(*func, i) {
                            lits.remove(a);
                            if let Some(s) = words.get(a) {
                                lits.remove(s);
                            }
                        }
                    }
                }
                Inst::IsNil { .. } | Inst::Test { .. } => {}
                Inst::Box {
                    from: Boxed::Ptr, ..
                } => {}
                _ => inst.for_each_use(|v| {
                    lits.remove(&v);
                    if let Some(s) = words.get(&v) {
                        lits.remove(s);
                    }
                }),
            }
        }
        if lits.is_empty() {
            return;
        }
        for b in &mut self.blocks {
            b.insts.retain(|inst| {
                !matches!(inst, Inst::CallRuntime { dst: Some(d), func: RuntimeFn::StrLit, .. } if lits.contains_key(d))
            });
            for inst in &mut b.insts {
                inst.for_each_use_mut(|v| {
                    // Not one lookup: a borrowed `[i]` result is itself a borrowed literal's source.
                    while let Some(&src) = lits.get(v) {
                        *v = src;
                    }
                });
            }
        }
    }

    // Not a bound on `+ 1` alone: only the taken edge of a fixnum `i < n`
    // leaves `i + 1 <= n`, so the step trusts a flag that the bignum compare
    // never sets, and falls back to the runtime otherwise.
    fn bound_steps(&mut self) {
        if self.step_sites.is_empty() || self.below_facts.is_empty() {
            return;
        }
        let mut words = FxHashMap::default();
        let mut ones = FxHashSet::default();
        let mut below_max = FxHashSet::default();
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::ConstInt { dst, val } = *inst {
                words.insert(dst, val);
            }
        }
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::Retag { dst, val } = *inst
                && let Some(&word) = words.get(&val)
            {
                if word == 3 {
                    ones.insert(dst);
                }
                if word & 1 == 1 && (word >> 1) < pleon_abi::FIXNUM_MAX {
                    below_max.insert(dst);
                }
            }
        }
        let mut header_params: FxHashMap<Value, (BlockId, usize)> = FxHashMap::default();
        for (i, b) in self.blocks.iter().enumerate() {
            for (k, &p) in b.params.iter().enumerate() {
                header_params.insert(p, (BlockId(i as u32), k));
            }
        }
        let n = self.blocks.len();
        let edges = || {
            self.blocks.iter().enumerate().flat_map(|(i, b)| {
                (b.insts.iter().flat_map(|inst| inst.successors()))
                    .map(move |(t, _)| (i as u32, t.0))
            })
        };
        let mut entries = vec![0u32; n];
        for (_, t) in edges() {
            entries[t as usize] += 1;
        }
        let dom = Dominators::cooper_harvey_kennedy(&Graph::from_edges(n, edges()));
        let mut incoming: FxHashMap<BlockId, Vec<(u32, &[Value])>> = FxHashMap::default();
        for (bi, b) in self.blocks.iter().enumerate() {
            if let Some(last) = b.insts.last() {
                for (t, args) in last.successors() {
                    incoming.entry(t).or_default().push((bi as u32, args));
                }
            }
        }
        let chained: Vec<_> = self
            .step_sites
            .iter()
            .filter(|s| ones.contains(&s.step))
            .filter_map(|s| header_params.get(&s.value).map(|&(h, k)| (*s, h, k)))
            // Not every block parameter: a join's flag is a phi LLVM cannot fold
            // back, and it slowed sudoku by 28%.
            .filter(|&(_, h, _)| {
                incoming
                    .get(&h)
                    .is_some_and(|edges| edges.iter().any(|&(bi, _)| dom.dominates(h.0, bi)))
            })
            .collect();
        let mut rewrites = Vec::new();
        for fact in &self.below_facts {
            let join = &self.blocks[fact.join.0 as usize];
            let Some(Inst::Branch { cond, then_, else_ }) = join.insts.last() else {
                continue;
            };
            let negated = join
                .insts
                .iter()
                .any(|i| matches!(*i, Inst::BNot { dst, a } if dst == *cond && a == fact.result));
            let (cont, other) = match (*cond == fact.result, negated) {
                (true, _) => (then_.0.0, else_.0.0),
                (_, true) => (else_.0.0, then_.0.0),
                _ => continue,
            };
            if cont == other || entries[cont as usize] != 1 {
                continue;
            }
            for site in self
                .step_sites
                .iter()
                .filter(|s| ones.contains(&s.step) && dom.dominates(cont, s.block.0))
            {
                if site.value == fact.bounded {
                    rewrites.push((fact.join, *site, None));
                }
            }
            for &(site, head, k) in &chained {
                let kind = |bi: u32, arg: Value| {
                    if arg == fact.bounded && dom.dominates(cont, bi) {
                        Carry::Flag
                    } else if below_max.contains(&arg) {
                        Carry::Yes
                    } else {
                        Carry::No
                    }
                };
                if site.value == fact.bounded {
                    continue;
                }
                let carries: Vec<(u32, Carry)> = incoming
                    .get(&head)
                    .into_iter()
                    .flatten()
                    .map(|&(bi, args)| (bi, kind(bi, args[k])))
                    .collect();
                if carries.iter().any(|&(_, c)| c == Carry::Flag) {
                    rewrites.push((fact.join, site, Some((head, k, carries))));
                }
            }
        }
        let mut flags: FxHashMap<BlockId, Value> = FxHashMap::default();
        let mut head_flags: FxHashMap<(BlockId, BlockId), Value> = FxHashMap::default();
        for (join, site, head) in rewrites {
            let Some(Inst::Branch { cond, then_, .. }) =
                self.blocks[site.block.0 as usize].insts.last()
            else {
                continue;
            };
            if *cond != site.cond {
                continue;
            }
            let fast = then_.0;
            let Some(at) = self.blocks[fast.0 as usize]
                .insts
                .iter()
                .position(|i| matches!(i, Inst::IAddOvf { .. }))
            else {
                continue;
            };
            let flag = match flags.get(&join) {
                Some(&f) => f,
                None => {
                    let f = self.add_fixnum_flag(join);
                    flags.insert(join, f);
                    f
                }
            };
            let flag = match head {
                None => flag,
                Some((head, k, carries)) => *head_flags
                    .entry((join, head))
                    .or_insert_with(|| self.add_carried_flag(head, k, flag, &carries)),
            };
            if let Some(Inst::Branch { cond, .. }) =
                self.blocks[site.block.0 as usize].insts.last_mut()
            {
                *cond = flag;
            }
            let inst = &mut self.blocks[fast.0 as usize].insts[at];
            if let Inst::IAddOvf { dst, a, b, .. } = *inst {
                *inst = Inst::IAddNsw { dst, a, b };
            }
        }
    }

    // Not a proof by the header parameter alone: the flag says the value
    // entered below the fixnum maximum or came from a taken `< n`. An edge
    // that passes the parameter back unchanged repeats the header's flag; any
    // other edge is tested where it leaves.
    fn add_carried_flag(
        &mut self,
        head: BlockId,
        k: usize,
        flag: Value,
        carries: &[(u32, Carry)],
    ) -> Value {
        let carried_flag = self.new_value(Repr::I8);
        self.push_param(head, carried_flag);
        let param = self.blocks[head.0 as usize].params[k];
        let mut edges = carries.iter();
        for bi in 0..self.blocks.len() {
            let Some(last) = self.blocks[bi].insts.last() else {
                continue;
            };
            let sides = last.successors().filter(|&(t, _)| t == head).count();
            for side in 0..sides {
                let &(_, carry) = edges.next().expect("edges match the listing");
                let arg = match carry {
                    Carry::Flag => flag,
                    Carry::Yes => self.push_const_flag(bi, true),
                    // Not false: a value no fact bounds is tested here, once per
                    // edge, so the step stays inline rather than calling the runtime.
                    Carry::No => {
                        let last = self.blocks[bi].insts.last().expect("a terminator");
                        let (_, args) = (last.successors().filter(|&(t, _)| t == head))
                            .nth(side)
                            .expect("an edge");
                        let passed = args[k];
                        if passed == param {
                            carried_flag
                        } else {
                            self.push_fixnum_below_max(bi, passed)
                        }
                    }
                };
                match self.blocks[bi].insts.last_mut() {
                    Some(Inst::Jump { args, .. }) => args.push(arg),
                    Some(Inst::Branch { then_, else_, .. }) => {
                        let first = then_.0 == head;
                        let edge = if first && side == 0 { then_ } else { else_ };
                        edge.1.push(arg);
                    }
                    _ => unreachable!("only a jump or branch targets a block"),
                }
            }
        }
        carried_flag
    }

    fn push_const_flag(&mut self, bi: usize, val: bool) -> Value {
        let dst = self.new_value(Repr::I8);
        let block = &mut self.blocks[bi];
        let at = block.insts.len() - 1;
        block.insts.insert(at, Inst::ConstBool { dst, val });
        dst
    }

    // Not a runtime call: an odd word below the limit is a fixnum whose `+ 1` cannot overflow.
    fn push_fixnum_below_max(&mut self, bi: usize, arg: Value) -> Value {
        let word = self.new_value(Repr::I64);
        let one = self.new_value(Repr::I64);
        let low = self.new_value(Repr::I64);
        let zero = self.new_value(Repr::I64);
        let odd = self.new_value(Repr::I8);
        let limit = self.new_value(Repr::I64);
        let below = self.new_value(Repr::I8);
        let no = self.new_value(Repr::I8);
        let dst = self.new_value(Repr::I8);
        let insts = [
            Inst::Retag {
                dst: word,
                val: arg,
            },
            Inst::ConstInt { dst: one, val: 1 },
            Inst::IBit {
                dst: low,
                op: BitOp::And,
                a: word,
                b: one,
            },
            Inst::ConstInt { dst: zero, val: 0 },
            Inst::ICmp {
                dst: odd,
                op: CmpOp::Ne,
                a: low,
                b: zero,
            },
            Inst::ConstInt {
                dst: limit,
                val: pleon_abi::FIXNUM_MAX << 1,
            },
            Inst::ICmp {
                dst: below,
                op: CmpOp::Lt,
                a: word,
                b: limit,
            },
            Inst::ConstBool {
                dst: no,
                val: false,
            },
            Inst::Select {
                dst,
                cond: odd,
                a: below,
                b: no,
            },
        ];
        let block = &mut self.blocks[bi];
        let at = block.insts.len() - 1;
        block.insts.splice(at..at, insts);
        dst
    }

    // Not set by the runtime compare: only the inline one proves two fixnums.
    fn add_fixnum_flag(&mut self, join: BlockId) -> Value {
        let flag = self.new_value(Repr::I8);
        self.push_param(join, flag);
        for i in 0..self.blocks.len() {
            let cold = self.cold.contains(&BlockId(i as u32));
            let Some(Inst::Jump { target, .. }) = self.blocks[i].insts.last() else {
                continue;
            };
            if *target != join {
                continue;
            }
            let val = self.new_value(Repr::I8);
            let block = &mut self.blocks[i];
            let at = block.insts.len() - 1;
            block.insts.insert(
                at,
                Inst::ConstBool {
                    dst: val,
                    val: !cold,
                },
            );
            if let Some(Inst::Jump { args, .. }) = block.insts.last_mut() {
                args.push(val);
            }
        }
        flag
    }

    // Not the untag on an operand that loops back through this add or xor: there
    // it lengthens the recurrence by a cycle each time round, while the other
    // operand's untag is off the chain. Only sites lowered by `promote_integer`,
    // where both operands are fixnum words, so `x + (y ^ 1) == y + (x ^ 1)` and
    // `k ^ (o - 1) == o ^ (k - 1)`.
    fn untag_off_recurrences(&mut self) {
        if self.untag_adds.is_empty() && self.untag_xors.is_empty() {
            return;
        }
        let n = self.value_reprs.len();
        let mut deps: Vec<SmallVec<[u32; 2]>> = vec![SmallVec::new(); n];
        let mut ones = FxHashSet::default();
        let mut untags: FxHashMap<Value, (Value, Value)> = FxHashMap::default();
        let mut sites = Vec::new();
        for (bi, b) in self.blocks.iter().enumerate() {
            for (j, inst) in b.insts.iter().enumerate() {
                match *inst {
                    Inst::ConstInt { dst, val: 1 } => {
                        ones.insert(dst);
                    }
                    Inst::IBit {
                        dst,
                        op: BitOp::Xor,
                        a,
                        b,
                    }
                    | Inst::ISubNsw { dst, a, b }
                        if ones.contains(&b) =>
                    {
                        untags.insert(dst, (a, b));
                    }
                    _ => {}
                }
                if let Inst::IAddOvf { dst, a, b, .. }
                | Inst::IAddNsw { dst, a, b }
                | Inst::IBit {
                    dst,
                    op: BitOp::Xor,
                    a,
                    b,
                } = *inst
                    && untags.contains_key(&b)
                    && (self.untag_adds.contains(&dst) || self.untag_xors.contains(&dst))
                {
                    sites.push((bi, j, dst, a, b));
                }
                if let Some(d) = inst.dst() {
                    inst.for_each_use(|u| deps[d.0 as usize].push(u.0));
                }
                for (t, args) in inst.successors() {
                    for (&p, &a) in self.blocks[t.0 as usize].params.iter().zip(args) {
                        deps[p.0 as usize].push(a.0);
                    }
                }
            }
        }
        if sites.is_empty() {
            return;
        }
        let scc = strongly_connected(&deps);
        let mut replaced = Vec::new();
        for (bi, j, dst, keep, e) in sites.into_iter().rev() {
            let (off, one) = untags[&e];
            let cyclic = |v: Value| scc[v.0 as usize] == scc[dst.0 as usize];
            if !cyclic(off) || cyclic(keep) {
                continue;
            }
            replaced.push(e);
            let moved = self.new_value(Repr::I64);
            let untag = if self.untag_adds.contains(&dst) {
                Inst::IBit {
                    dst: moved,
                    op: BitOp::Xor,
                    a: keep,
                    b: one,
                }
            } else {
                Inst::ISubNsw {
                    dst: moved,
                    a: keep,
                    b: one,
                }
            };
            let block = &mut self.blocks[bi];
            match &mut block.insts[j] {
                Inst::IAddOvf { a, b, .. }
                | Inst::IAddNsw { a, b, .. }
                | Inst::IBit { a, b, .. } => {
                    *a = off;
                    *b = moved;
                }
                _ => unreachable!("collected an add or xor"),
            }
            block.insts.insert(j, untag);
        }
        let mut uses = FxHashSet::default();
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            inst.for_each_use(|u| {
                uses.insert(u);
            });
        }
        replaced.retain(|e| !uses.contains(e));
        if !replaced.is_empty() {
            for b in &mut self.blocks {
                b.insts
                    .retain(|i| !i.dst().is_some_and(|d| replaced.contains(&d)));
            }
        }
    }

    // Not a join that LLVM must thread: a frame is linked before the first
    // call, and a base case that shares its exit with the runtime path has
    // already paid for it by then.
    fn thread_joins(&mut self) {
        let mut ix = EdgeIndex::new(self);
        let mut targets = Vec::new();
        for j in std::mem::take(&mut self.int_joins) {
            for clone in self.split_edges(&mut ix, j, true) {
                if let Some(last) = self.blocks[clone.0 as usize].insts.last() {
                    targets.extend(last.successors().map(|(t, _)| t));
                }
            }
        }
        for t in targets {
            let onward = match &self.blocks[t.0 as usize].insts[..] {
                [Inst::Jump { target, .. }] => Some(*target),
                _ => None,
            };
            self.split_edges(&mut ix, t, false);
            if let Some(onward) = onward {
                self.split_edges(&mut ix, onward, false);
            }
        }
    }

    fn split_edges(&mut self, ix: &mut EdgeIndex, block: BlockId, branches: bool) -> Vec<BlockId> {
        let b = block.0 as usize;
        let pure = |inst: &Inst| {
            matches!(
                inst,
                Inst::ConstInt { .. }
                    | Inst::ConstBool { .. }
                    | Inst::ICmp { .. }
                    | Inst::BNot { .. }
                    | Inst::IBit { .. }
                    | Inst::Retag { .. }
                    | Inst::Unbox { to: Boxed::Int, .. }
                    | Inst::Select { .. }
            )
        };
        let Some((last, body)) = self.blocks[b].insts.split_last() else {
            return Vec::new();
        };
        let terminal = match last {
            Inst::Branch { then_, else_, .. } => branches && then_.0 != block && else_.0 != block,
            Inst::Return { .. } | Inst::Unreachable => true,
            Inst::Jump { target, .. } => body.is_empty() && *target != block,
            _ => false,
        };
        if b == 0 || !terminal || body.len() > 6 || !body.iter().all(pure) || ix.pinned(b) {
            return Vec::new();
        }
        let incoming = std::mem::take(&mut ix.preds[b]);
        let params = self.blocks[b].params.clone();
        let well_formed = incoming.iter().all(|&(p, i, which)| {
            match &self.blocks[p as usize].insts[i as usize] {
                Inst::Jump { args, .. } => args.len() == params.len(),
                Inst::Branch { then_, else_, .. } => {
                    let edge = if which == 0 { then_ } else { else_ };
                    edge.1.len() == params.len()
                }
                _ => false,
            }
        });
        // Not a skipped edge: it would keep pointing at a block that becomes unreachable.
        if incoming.len() < 2 || !well_formed {
            ix.preds[b] = incoming;
            return Vec::new();
        }
        let body = std::mem::take(&mut self.blocks[b].insts);
        for inst in &body {
            for v in inst.uses() {
                ix.use_in(v, b, false);
            }
            for (t, _) in inst.successors() {
                ix.preds[t.0 as usize].retain(|e| e.0 as usize != b);
            }
        }
        let mut clones = Vec::new();
        for (p, i, which) in incoming {
            let (p, i) = (p as usize, i as usize);
            let args = match &self.blocks[p].insts[i] {
                Inst::Jump { args, .. } => args.clone(),
                Inst::Branch { then_, else_, .. } => {
                    if which == 0 {
                        then_.1.clone()
                    } else {
                        else_.1.clone()
                    }
                }
                _ => unreachable!("an edge"),
            };
            for &v in &args {
                ix.use_in(v, p, false);
            }
            let mut map: FxHashMap<Value, Value> = params.iter().copied().zip(args).collect();
            let copy = self.new_block();
            ix.add_block();
            for inst in &body {
                let mut inst = inst.clone();
                inst.for_each_use_mut(|v| {
                    if let Some(&m) = map.get(v) {
                        *v = m;
                    }
                });
                if let Some(old) = inst.dst() {
                    let fresh = self.new_value(self.repr(old));
                    inst.set_pure_dst(fresh);
                    map.insert(old, fresh);
                    ix.define(fresh, copy.0 as usize);
                }
                for v in inst.uses() {
                    ix.use_in(v, copy.0 as usize, true);
                }
                self.blocks[copy.0 as usize].insts.push(inst);
            }
            let copy_insts = &self.blocks[copy.0 as usize].insts;
            for (at, inst) in copy_insts.iter().enumerate() {
                for (t, which) in inst.edge_targets() {
                    ix.preds[t.0 as usize].push((copy.0, at as u32, which));
                }
            }
            if self.cold.contains(&block) {
                self.cold.insert(copy);
            }
            if self.handoff_blocks.contains(&block) {
                self.handoff_blocks.insert(copy);
            }
            match &mut self.blocks[p].insts[i] {
                Inst::Jump { target, args } => {
                    *target = copy;
                    args.clear();
                }
                Inst::Branch { then_, else_, .. } => {
                    let edge = if which == 0 { then_ } else { else_ };
                    edge.0 = copy;
                    edge.1.clear();
                }
                _ => unreachable!("an edge"),
            }
            ix.preds[copy.0 as usize].push((p as u32, i as u32, which));
            clones.push(copy);
        }
        self.blocks[b].params.clear();
        self.blocks[b].insts = vec![Inst::Unreachable];
        clones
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

// Not recursive: a long def chain would overflow the stack.
fn strongly_connected(edges: &[SmallVec<[u32; 2]>]) -> Vec<u32> {
    const UNSEEN: u32 = u32::MAX;
    let n = edges.len();
    let (mut index, mut low, mut comp) = (vec![UNSEEN; n], vec![0u32; n], vec![UNSEEN; n]);
    let (mut on_stack, mut stack, mut next, mut comps) = (vec![false; n], Vec::new(), 0u32, 0u32);
    for root in 0..n as u32 {
        if index[root as usize] != UNSEEN {
            continue;
        }
        let mut work = vec![(root, 0usize)];
        index[root as usize] = next;
        low[root as usize] = next;
        next += 1;
        stack.push(root);
        on_stack[root as usize] = true;
        while let Some(&mut (v, ref mut k)) = work.last_mut() {
            if let Some(&w) = edges[v as usize].get(*k) {
                *k += 1;
                if index[w as usize] == UNSEEN {
                    index[w as usize] = next;
                    low[w as usize] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w as usize] = true;
                    work.push((w, 0));
                } else if on_stack[w as usize] {
                    low[v as usize] = low[v as usize].min(index[w as usize]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent as usize] = low[parent as usize].min(low[v as usize]);
            }
            if low[v as usize] == index[v as usize] {
                while let Some(w) = stack.pop() {
                    on_stack[w as usize] = false;
                    comp[w as usize] = comps;
                    if w == v {
                        break;
                    }
                }
                comps += 1;
            }
        }
    }
    comp
}

// Not per-node dominator sets: those take quadratic memory, and every
// overflow-checked op adds a node.
struct Dominators {
    span: Vec<(u32, u32)>,
    idom: Vec<u32>,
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
        let mut span = vec![(Self::UNREACHED, 0); n];
        let mut clock = 0;
        span[0].0 = clock;
        let mut stack = vec![(0, 0)];
        while let Some((node, next)) = stack.last_mut() {
            let node = *node;
            match children.edges(node).get(*next) {
                Some(&child) => {
                    *next += 1;
                    clock += 1;
                    span[child as usize].0 = clock;
                    stack.push((child, 0));
                }
                None => {
                    span[node as usize].1 = clock;
                    stack.pop();
                }
            }
        }
        Dominators { span, idom }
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
        self.span[node as usize].0 != Self::UNREACHED
    }

    fn enter(&self, node: u32) -> u32 {
        self.span[node as usize].0
    }

    // Not a sentinel span alone: an unreachable `b` would sit inside every `a`.
    #[inline]
    fn dominates(&self, a: u32, b: u32) -> bool {
        let (ea, xa) = self.span[a as usize];
        let (eb, xb) = self.span[b as usize];
        ea <= eb && xb <= xa && eb != Self::UNREACHED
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

fn cache_operands(
    f: &mut fmt::Formatter<'_>,
    len: Option<Value>,
    data: Option<Value>,
) -> fmt::Result {
    match (len, data) {
        (None, None) => Ok(()),
        (Some(len), None) => write!(f, " cached(len={len})"),
        (None, Some(data)) => write!(f, " cached(data={data})"),
        (Some(len), Some(data)) => write!(f, " cached(len={len}, data={data})"),
    }
}

impl fmt::Display for Inst {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(d) = self.dst() {
            write!(f, "{d} = ")?;
        }
        match self {
            Inst::ConstInt { val, .. } => write!(f, "const {val}"),
            Inst::ConstBool { val, .. } => write!(f, "const {val}"),
            Inst::ConstStr { val, binary, .. } => {
                let b = if *binary { ".b" } else { "" };
                write!(f, "const{b} {:?}", String::from_utf8_lossy(val))
            }
            Inst::ConstSym { name, .. } => write!(f, "const :{:?}", String::from_utf8_lossy(name)),
            Inst::ConstAddr { name, .. } => write!(f, "const.addr {name}"),
            Inst::ConstGet {
                name,
                nullable: true,
                ..
            } => write!(f, "const.get.nullable {name}"),
            Inst::ConstGet { name, .. } => write!(f, "const.get {name}"),
            Inst::GvarGet { name, .. } => write!(f, "gvar.get {name}"),
            Inst::GvarSet { name, val } => write!(f, "gvar.set {name}, {val}"),
            Inst::ConstFloat { val, .. } => write!(f, "const {val:?}"),
            Inst::ConstClass { pointers, .. } => write!(f, "const class {pointers:?}"),
            Inst::ConstMeta { class, .. } => write!(f, "const meta {class}"),
            Inst::ConstShape { kinds, .. } => write!(f, "const shape {kinds:?}"),
            Inst::ConstFn { func, .. } => write!(f, "const f{}", func.0),
            Inst::CallIndirect { callee, args, .. } => {
                write!(f, "call.indirect {callee}(")?;
                list(f, args)?;
                f.write_str(")")
            }
            Inst::ConstNil { .. } => write!(f, "const nil"),
            Inst::TupleMake { vals, .. } => {
                f.write_str("tuple (")?;
                list(f, vals)?;
                f.write_str(")")
            }
            Inst::TupleGet { tuple, index, .. } => write!(f, "{tuple}.{index}"),
            Inst::Box { val, from, .. } => write!(f, "box.{} {val}", from.name()),
            Inst::Unbox { val, to, .. } => write!(f, "unbox.{} {val}", to.name()),
            Inst::IsNil { val, .. } => write!(f, "isnil {val}"),
            Inst::ClassOf { obj, .. } => write!(f, "class.of {obj}"),
            Inst::Test { val, test, .. } => match test {
                Test::Truthy => write!(f, "truthy {val}"),
                Test::Int => write!(f, "is.int {val}"),
                Test::Float => write!(f, "is.float {val}"),
                Test::Bool => write!(f, "is.bool {val}"),
                Test::Class(c, end) if *end == c + 1 => write!(f, "is.class {val}, {c}"),
                Test::Class(c, end) => write!(f, "is.class {val}, {c}..{end}"),
                Test::ObjClass(c, end) if *end == c + 1 => write!(f, "is.obj.class {val}, {c}"),
                Test::ObjClass(c, end) => write!(f, "is.obj.class {val}, {c}..{end}"),
            },
            Inst::IAddNsw { a, b, .. } => write!(f, "iadd.nsw {a}, {b}"),
            Inst::ISubNsw { a, b, .. } => write!(f, "isub.nsw {a}, {b}"),
            Inst::IMulNsw { a, b, .. } => write!(f, "imul.nsw {a}, {b}"),
            Inst::ISubWrap { a, b, .. } => write!(f, "isub.wrap {a}, {b}"),
            Inst::Select { cond, a, b, .. } => write!(f, "select {cond}, {a}, {b}"),
            Inst::ArrayData { arr, .. } => write!(f, "array.data {arr}"),
            Inst::DataSet { data, index, val } => write!(f, "data.set {data}, {index}, {val}"),
            Inst::ArrayCopy { arr, at, src, len } => {
                write!(f, "array.copy {arr}, {at}, {src}, {len}")
            }
            Inst::IAddOvf { a, b, on_ovf, .. } => write!(f, "iadd.ovf {a}, {b} else {on_ovf}"),
            Inst::ISubOvf { a, b, on_ovf, .. } => write!(f, "isub.ovf {a}, {b} else {on_ovf}"),
            Inst::IMulOvf { a, b, on_ovf, .. } => write!(f, "imul.ovf {a}, {b} else {on_ovf}"),
            Inst::IDivOvf { a, b, on_ovf, .. } => {
                write!(f, "idiv.floor.ovf {a}, {b} else {on_ovf}")
            }
            Inst::IMod { a, b, .. } => write!(f, "imod.floor {a}, {b}"),
            Inst::IBit { op, a, b, .. } => write!(f, "{} {a}, {b}", op.name()),
            Inst::IShift {
                left,
                a,
                b,
                on_ovf,
                in_width,
                ..
            } => {
                let op = if *left { "ishl" } else { "ishr" };
                let w = if *in_width { ".inwidth" } else { "" };
                write!(f, "{op}{w}.ovf {a}, {b} else {on_ovf}")
            }
            Inst::ICmp { op, a, b, .. } => write!(f, "icmp.{} {a}, {b}", op.name()),
            Inst::BNot { a, .. } => write!(f, "bnot {a}"),
            Inst::Retag { val, .. } => write!(f, "retag {val}"),
            Inst::HasBit { mask, bit, .. } => write!(f, "hasbit {mask}, {bit}"),
            Inst::FBin {
                op, a, b, contract, ..
            } => {
                let c = if *contract { ".contract" } else { "" };
                write!(f, "{}{c} {a}, {b}", op.name())
            }
            Inst::FCmp { op, a, b, .. } => write!(f, "fcmp.{} {a}, {b}", op.fname()),
            Inst::FUnary { op, a, .. } => write!(f, "{} {a}", op.name()),
            Inst::IToF { a, .. } => write!(f, "itof {a}"),
            Inst::FToI { a, .. } => write!(f, "ftoi {a}"),
            Inst::IvarGet { obj, offset, .. } => write!(f, "ivar.get {obj}, {offset}"),
            Inst::IvarSet { obj, offset, val } => write!(f, "ivar.set {obj}, {offset}, {val}"),
            Inst::TupleSlotGet { obj, offset, .. } => write!(f, "tuple.get {obj}, {offset}"),
            Inst::TupleSlotSet { obj, offset, val } => {
                write!(f, "tuple.set {obj}, {offset}, {val}")
            }
            Inst::ClosureGet { obj, offset, .. } => write!(f, "closure.get {obj}, {offset}"),
            Inst::ClosureSet { obj, offset, val } => {
                write!(f, "closure.set {obj}, {offset}, {val}")
            }
            Inst::ArrayFetch {
                arr,
                index,
                site,
                len,
                data,
                ..
            } => {
                write!(f, "array.fetch {arr}, {index}")?;
                cache_operands(f, *len, *data)?;
                write!(f, " at s{}", site.0)
            }
            Inst::ArrayGet {
                arr, index, data, ..
            } => {
                write!(f, "array.get {arr}, {index}")?;
                cache_operands(f, None, *data)
            }
            Inst::ArrayIndex {
                arr,
                index,
                site,
                len,
                missing,
                ..
            } => {
                write!(f, "array.index {arr}, {index}")?;
                cache_operands(f, *len, None)?;
                if let Some((kind, msg)) = missing {
                    write!(f, " else raise({kind}, {msg})")?;
                }
                write!(f, " at s{}", site.0)
            }
            Inst::ArrayPush { arr, val } => write!(f, "array.push {arr}, {val}"),
            Inst::ArraySet {
                arr,
                index,
                val,
                data,
            } => {
                write!(f, "array.set {arr}, {index}, {val}")?;
                cache_operands(f, None, *data)
            }
            Inst::ArrayInit { arr, index, val } => write!(f, "array.init {arr}, {index}, {val}"),
            Inst::ArrayLen { arr, .. } => write!(f, "array.len {arr}"),
            Inst::IsHole { val, .. } => write!(f, "is.hole {val}"),
            Inst::IsUnset { val, .. } => write!(f, "is.unset {val}"),
            Inst::SlotSet { slot, val } => write!(f, "slot.set {slot}, {val}"),
            Inst::ArraySetLen { arr, len } => write!(f, "array.setlen {arr}, {len}"),
            Inst::HashLen { hash, .. } => write!(f, "hash.len {hash}"),
            Inst::Frozen { obj, .. } => write!(f, "frozen {obj}"),
            Inst::HashEntry { hash, index, .. } => write!(f, "hash.entry {hash}, {index}"),
            Inst::EntryGet { entry, word, .. } => {
                write!(f, "entry.{} {entry}", ["key", "value"][*word as usize])
            }
            Inst::EntrySet { entry, word, val } => {
                write!(
                    f,
                    "entry.set{} {entry}, {val}",
                    ["key", "value"][*word as usize]
                )
            }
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
            Inst::SetSite { site } if *site == SiteId::NONE => write!(f, "site.set none"),
            Inst::SetSite { site } => write!(f, "site.set s{}", site.0),
            Inst::ExcPending { .. } => write!(f, "exc.pending"),
            Inst::ExcClass { .. } => write!(f, "exc.class"),
            Inst::ExcClear => write!(f, "exc.clear"),
            Inst::SlowRan { .. } => write!(f, "slow.ran"),
            Inst::HolesSeen { .. } => write!(f, "holes.seen"),
            Inst::SlowMark => write!(f, "slow.mark"),
            Inst::HolesMark => write!(f, "holes.mark"),
            Inst::SlowClear => write!(f, "slow.clear"),
            Inst::SlowSet { value } => write!(f, "slow.set {value}"),
            Inst::ConstSite { site, .. } => write!(f, "const s{}", site.0),
            Inst::Return { value: Some(v) } => write!(f, "ret {v}"),
            Inst::Return { value: None } => write!(f, "ret"),
            Inst::Unreachable => write!(f, "unreachable"),
        }
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.external {
            // Not printed: the placeholder of a prelude def, which a unit may
            // carry without calling it, as it holds only a function id.
            if self.params().is_empty()
                && self
                    .name
                    .trim_start_matches("_PLEONObject.I.")
                    .starts_with("__array_")
            {
                return Ok(());
            }
            write!(f, "extern fn {}(", self.name)?;
            for (j, &p) in self.params().iter().enumerate() {
                if j > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{:?}", self.repr(p))?;
            }
            f.write_str(")")?;
            if let Some(r) = self.ret {
                write!(f, " -> {r:?}")?;
            }
            return writeln!(f);
        }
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
                let flag = match inst.dst() {
                    Some(d) if self.nuw.contains(&d) => " nuw",
                    Some(d) if self.plain_rem.contains(&d) => " plain",
                    Some(d) if self.below_div.contains(&d) => " below",
                    Some(d) if self.nil_safe.contains(&d) => " nil_safe",
                    Some(d) if self.fixnums.contains(&d) => " fixnum",
                    _ => "",
                };
                // Not in the chain above: a fixnum load can be present too.
                let present = inst.dst().is_some_and(|d| self.present.contains(&d));
                let holey = inst.dst().is_some_and(|d| self.holey.contains(&d));
                writeln!(
                    f,
                    "  {inst}{flag}{}{}",
                    if present { " present" } else { "" },
                    if holey { " holey" } else { "" }
                )?;
            }
        }
        for (i, site) in self.sites.iter().enumerate() {
            write!(f, "s{i}:")?;
            for (j, fr) in site.frames.iter().enumerate() {
                let sep = if j == 0 { " " } else { " < " };
                write!(f, "{sep}{}:{} {}", fr.file, fr.line, fr.label)?;
            }
            if site.note.is_some() {
                f.write_str(" (highlighted)")?;
            }
            writeln!(f)?;
        }
        writeln!(f, "}}")
    }
}

// Not through HIR: locals and structured control flow lower directly to
// blocks, and nothing yet needs a tree between the AST and MIR.
// Not an error on untyped nodes: reaching one means an earlier stage let
// invalid code through, so panic.
pub fn lower_unit(
    unit: &SourceUnit<'_>,
    checked: &Checked,
    name: &str,
    origin: &Origin,
    rescue: bool,
    inline_small: bool,
    method_symbol: impl Fn(Option<&str>, &str) -> String,
) -> Vec<Function> {
    let shared = &checked.shared;
    let _boxed = crate::types::BoxedTuples::set(&shared.boxed_tuples);
    let src = Src {
        file: Arc::clone(&origin.file),
        source: unit.source(),
        starts: unit.line_starts(),
        prelude: match unit.prelude as usize == unit.source().len() {
            true => u32::MAX,
            false => unit.line_of(unit.prelude),
        },
    };
    let top = Scope {
        method: Arc::clone(&origin.top),
        depth: 0,
        outer: Arc::clone(&origin.outer),
    };
    let mut nodes = Vec::new();
    for stmt in &unit.statements() {
        if let Some(def) = front::Method::of(&stmt) {
            nodes.push(def);
        } else if front::is_definition(&stmt) {
            for nested in front::definitions([stmt]) {
                nodes.extend(nested.def.body().filter_map(|d| front::Method::of(&d)));
            }
        }
    }
    let mut nodes = nodes.into_iter();
    let defs: Vec<Option<front::Method<'_>>> = (checked.shared.defs.iter())
        .map(|info| {
            (info.kind == DefKind::Def).then(|| {
                let def = nodes.next().expect("one method node per checked def");
                debug_assert_eq!(info.node, NodeId::of(&def.node()));
                def
            })
        })
        .collect();
    debug_assert!(nodes.next().is_none());
    let unit_cx = UnitCx {
        shared,
        main: &checked.table,
        defs: &defs,
        src: &src,
        rescue,
        inline_small,
    };
    let main = Function::new(name);
    let mut cx = Lower::new(&checked.table, &unit_cx, top.clone(), main);
    cx.unit_main = true;
    cx.outline_base = (1 + defs.len() + checked.shared.externs.len()) as u32
        + (checked.shared.lambdas.len() + checked.shared.instances.len()) as u32;
    cx.unit_name = Arc::from(name);
    cx.open_cells(NodeId::of(&unit.ast.node()));
    for stmt in &unit.statements() {
        if let Some(def) = front::Definition::of(&stmt).filter(|_| front::is_definition(&stmt)) {
            cx.definition(&stmt, &def);
        } else if front::Method::of(&stmt).is_none() && front::require_path(&stmt).is_none() {
            cx.expr(&stmt);
        }
    }
    cx.finish(None);
    let outlined = std::mem::take(&mut cx.outlined);
    let mut funcs = vec![cx.f];
    for (info, def) in checked.shared.defs.iter().zip(&defs) {
        let name = method_symbol(info.class.as_ref().map(|c| &*c.1), &info.name);
        funcs.push(match (info.kind, def) {
            // Not lowered as declared: each instance lowers with its types.
            _ if !info.decl.type_params.is_empty() => Function::placeholder(name),
            (DefKind::Def, Some(def)) => lower_def(
                &checked.table,
                &unit_cx,
                method_label(info.class.as_ref().map(|c| &*c.1), &info.name),
                info.class.as_ref().map(|c| c.0),
                &info.decl,
                def,
                &name,
            ),
            (DefKind::Reader(offset) | DefKind::Writer(offset), _) => {
                let writer = matches!(info.kind, DefKind::Writer(_));
                let f = Function::new(name);
                let scope = Scope {
                    method: method_label(info.class.as_ref().map(|c| &*c.1), &info.name),
                    depth: 0,
                    outer: Arc::from([]),
                };
                let cx = Lower::new(&checked.table, &unit_cx, scope, f);
                cx.accessor(info, offset, writer)
            }
            (DefKind::Fields(i), _) => {
                let offsets = &checked.shared.fields[i as usize];
                let f = Function::new(name);
                let cx = Lower::new(&checked.table, &unit_cx, top.clone(), f);
                cx.fields(info, offsets)
            }
            (DefKind::Def, None) => unreachable!("a def has its node"),
        });
    }
    for e in &checked.shared.externs {
        let name = method_symbol(e.class.as_ref().map(|c| &*c.1), &e.name);
        funcs.push(match e.decl.type_params.is_empty() {
            true => Function::external(name, e.class.is_some(), &e.decl),
            false => Function::placeholder(name),
        });
    }
    let mut lambdas = LambdaNodes {
        nodes: FxHashMap::default(),
        classes: Vec::new(),
        scope: top.clone(),
    };
    if !checked.shared.lambdas.is_empty() {
        lambdas.visit(&unit.ast.node());
    }
    for (i, info) in checked.shared.lambdas.iter().enumerate() {
        if let Some(target) = info.target {
            let name = format!("_PLEONmethod{i}${name}");
            funcs.push(match info.owner {
                LambdaOwner::Generic => Function::placeholder(name),
                LambdaOwner::Main => {
                    lower_method_fn(&checked.table, &unit_cx, &top, info, target, name)
                }
                LambdaOwner::Instance(k) => {
                    let (_, table) = shared.instances[k as usize].body.as_ref().expect("a body");
                    lower_method_fn(table, &unit_cx, &top, info, target, name)
                }
            });
            continue;
        }
        let (node, scope) = &lambdas.nodes[&info.node];
        let lambda = match node.as_lambda_node() {
            Some(l) => (front::lambda_params(&l), l.body(), false),
            None => {
                let b = node.as_block_node().expect("a lambda or block node");
                (front::block_params(&b), b.body(), true)
            }
        };
        let name = format!("_PLEONlambda{i}${name}");
        let scope = scope.clone();
        funcs.push(match info.owner {
            LambdaOwner::Generic => Function::placeholder(name),
            LambdaOwner::Main => lower_lambda(&checked.table, &unit_cx, scope, info, lambda, name),
            LambdaOwner::Instance(k) => {
                let (_, table) = shared.instances[k as usize].body.as_ref().expect("a body");
                lower_lambda(table, &unit_cx, scope, info, lambda, name)
            }
        });
    }
    for inst in &checked.shared.instances {
        let name = method_symbol(inst.class.as_ref().map(|c| &*c.1), &inst.name);
        funcs.push(match &inst.body {
            Some((index, table)) => {
                let def = defs[*index].as_ref().expect("a generic method is a def");
                lower_def(
                    table,
                    &unit_cx,
                    method_label(inst.class.as_ref().map(|c| &*c.1), &inst.name),
                    inst.class.as_ref().map(|c| c.0),
                    &inst.decl,
                    def,
                    &name,
                )
            }
            None => Function::external(name, inst.class.is_some(), &inst.decl),
        });
    }
    funcs.extend(outlined);
    scalar::replace_objects(&mut funcs);
    funcs.iter_mut().for_each(Function::unbox_params);
    funcs.iter_mut().for_each(Function::eliminate_checks);
    funcs
        .iter_mut()
        .for_each(Function::drop_repeat_unset_checks);
    funcs.iter_mut().for_each(Function::bound_steps);
    funcs.iter_mut().for_each(Function::untag_off_recurrences);
    funcs.iter_mut().for_each(Function::thread_joins);
    funcs.iter_mut().for_each(Function::borrow_static_strings);
    if rescue {
        drop_exc_checks(&mut funcs);
    }
    mark_quiet_callees(&mut funcs);
    funcs
}

// Not a root across a call that never collects: after LLVM inlines it, the
// root store is all that keeps a dead object, such as one only read by an
// `attr_reader`, from being dropped.
fn mark_quiet_callees(funcs: &mut [Function]) {
    let mut collects: Vec<bool> = funcs.iter().map(|f| f.external).collect();
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); funcs.len()];
    for (i, f) in funcs.iter().enumerate() {
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            match inst {
                Inst::CallStatic { func, .. } => match callers.get_mut(func.0 as usize) {
                    Some(c) if c.last() == Some(&i) => {}
                    Some(c) => c.push(i),
                    None => collects[i] = true,
                },
                inst if may_collect(inst) => collects[i] = true,
                _ => {}
            }
        }
    }
    let mut work: Vec<usize> = (0..funcs.len()).filter(|&i| collects[i]).collect();
    while let Some(i) = work.pop() {
        for &c in &callers[i] {
            if !collects[c] {
                collects[c] = true;
                work.push(c);
            }
        }
    }
    let quiet: Arc<[bool]> = collects.iter().map(|&c| !c).collect();
    for f in funcs.iter_mut() {
        f.quiet_callees = Arc::clone(&quiet);
    }
}

// Not a check after a call that cannot raise: a function raises only if it
// has a raising instruction or calls one that may, least fixed point first.
fn drop_exc_checks(funcs: &mut [Function]) {
    let mut raises: Vec<bool> = funcs.iter().map(|f| f.external).collect();
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); funcs.len()];
    for (i, f) in funcs.iter().enumerate() {
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            match inst {
                Inst::CallStatic { func, .. } => match callers.get_mut(func.0 as usize) {
                    Some(c) => c.push(i),
                    None => raises[i] = true,
                },
                Inst::CallVtable { .. } | Inst::CallIndirect { .. } => raises[i] = true,
                Inst::CallRuntime { func, .. } => raises[i] |= func.may_raise(),
                _ => {}
            }
        }
    }
    let mut work: Vec<usize> = (0..funcs.len()).filter(|&i| raises[i]).collect();
    while let Some(i) = work.pop() {
        for &c in &callers[i] {
            if !raises[c] {
                raises[c] = true;
                work.push(c);
            }
        }
    }
    for f in funcs.iter_mut() {
        for b in &mut f.blocks {
            let n = b.insts.len();
            let [
                ..,
                call,
                Inst::ExcPending { dst },
                Inst::Branch { cond, else_, .. },
            ] = &b.insts[..]
            else {
                continue;
            };
            let Inst::CallStatic { func, .. } = call else {
                continue;
            };
            if cond != dst || raises.get(func.0 as usize).copied().unwrap_or(true) {
                continue;
            }
            let target = else_.0;
            b.insts.truncate(n - 2);
            b.insts.push(Inst::Jump {
                target,
                args: Args::new(),
            });
        }
    }
}

// Each lambda's node and the scope it is written in; labels are textual,
// so a lambda's frame names the method and blocks around it.
struct LambdaNodes<'pr> {
    nodes: FxHashMap<NodeId, (Node<'pr>, Scope)>,
    classes: Vec<String>,
    scope: Scope,
}

impl<'pr> LambdaNodes<'pr> {
    fn method_scope(&self, name: &[u8]) -> Scope {
        let name = String::from_utf8_lossy(name);
        let label = match self.classes.is_empty() {
            true => format!("Object#{name}"),
            false => format!("{}#{name}", self.classes.join("::")),
        };
        Scope {
            method: label.into(),
            depth: 0,
            outer: Arc::from([]),
        }
    }

    fn nested(&mut self, scope: Scope, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.scope, scope);
        visit(self);
        self.scope = outer;
    }
}

impl<'pr> Visit<'pr> for LambdaNodes<'pr> {
    fn visit_lambda_node(&mut self, node: &ruby_prism::LambdaNode<'pr>) {
        let scope = self.scope.block(Arc::from([]));
        (self.nodes).insert(NodeId::of(&node.as_node()), (node.as_node(), scope.clone()));
        self.nested(scope, |v| ruby_prism::visit_lambda_node(v, node));
    }

    fn visit_block_node(&mut self, node: &BlockNode<'pr>) {
        let scope = self.scope.block(Arc::from([]));
        (self.nodes).insert(NodeId::of(&node.as_node()), (node.as_node(), scope.clone()));
        self.nested(scope, |v| ruby_prism::visit_block_node(v, node));
    }

    fn visit_class_node(&mut self, node: &ruby_prism::ClassNode<'pr>) {
        let name = node.constant_path().location().as_slice();
        self.classes
            .push(String::from_utf8_lossy(name).into_owned());
        ruby_prism::visit_class_node(self, node);
        self.classes.pop();
    }

    fn visit_module_node(&mut self, node: &ruby_prism::ModuleNode<'pr>) {
        let name = node.constant_path().location().as_slice();
        self.classes
            .push(String::from_utf8_lossy(name).into_owned());
        ruby_prism::visit_module_node(self, node);
        self.classes.pop();
    }

    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        let Some(m @ front::Method::Block(..)) = front::Method::of(&node.as_node()) else {
            return ruby_prism::visit_call_node(self, node);
        };
        let scope = self.method_scope(m.name());
        self.nested(scope, |v| {
            m.parameters().inspect(|p| v.visit(p));
            m.body().inspect(|b| v.visit(b));
        });
    }

    fn visit_def_node(&mut self, node: &DefNode<'pr>) {
        let scope = self.method_scope(node.name().as_slice());
        self.nested(scope, |v| ruby_prism::visit_def_node(v, node));
    }
}

fn method_label(class: Option<&str>, name: &str) -> Arc<str> {
    let class = class.unwrap_or("Object");
    if let Some(owner) = crate::types::singleton_owner(class) {
        return format!("{owner}.{name}").into();
    }
    format!("{class}#{name}").into()
}

// Not a body with the caller's locals: a lambda may run after its scope
// ends, so it reaches them through the cells its closure holds.
// What every function of a unit lowers against.
const OUTLINE_MIN_STATEMENTS: usize = 8;

struct UnitCx<'a, 'pr> {
    shared: &'a UnitTable,
    // Not a generic instance's table: a def that is not generic is typed here.
    main: &'a TypeTable,
    defs: &'a [Option<front::Method<'pr>>],
    src: &'a Src<'a>,
    rescue: bool,
    inline_small: bool,
}

fn lower_lambda<'pr>(
    table: &TypeTable,
    unit: &UnitCx<'_, 'pr>,
    scope: Scope,
    info: &check::LambdaInfo,
    (params, body, block): (Names<'pr>, Option<Node<'pr>>, bool),
    name: String,
) -> Function {
    let mut f = Function::new(name);
    f.ret = info.sig.ret.value_repr();
    let mut cx = Lower::new(table, unit, scope, f);
    let obj = cx.f.param(Repr::Ptr);
    let slots = u32::from(info.uses_self) + info.captures.len() as u32;
    cx.f.closure_bytes = Some(CLOSURE_SLOTS + 8 * slots);
    let mut offset = CLOSURE_SLOTS;
    let mut slot = |cx: &mut Lower<'_, 'pr>| {
        let at = offset;
        offset += 8;
        cx.value(Repr::Ptr, |dst| Inst::ClosureGet {
            dst,
            obj,
            offset: at,
        })
    };
    if info.uses_self {
        cx.self_val = Some(slot(&mut cx));
    }
    for name in &info.captures {
        let cell = slot(&mut cx);
        cx.index.insert(name[..].into(), cx.vars.len());
        cx.vars.push(Var::Cell(cell));
    }
    cx.open_cells(info.node);
    for (p, ty) in params.iter().zip(&info.sig.params) {
        let v = cx.f.typed_param(ty);
        cx.bind_param(info.node, p, v);
    }
    // Not a lambda's `next`, which Prism rejects: a block's ends its run.
    if block {
        cx.jumps.push(Jumps {
            handlers: 0,
            nexts: Vec::new(),
            value: cx.f.ret,
            sink: 0,
        });
    }
    let v = cx.body(body);
    let v = if block { cx.close_body(v) } else { v };
    cx.finish(v);
    cx.f
}

// Not the method's own function: a Method is called as a closure, so this
// one takes the closure and passes its receiver on.
fn lower_method_fn(
    table: &TypeTable,
    unit: &UnitCx<'_, '_>,
    scope: &Scope,
    info: &check::LambdaInfo,
    target: check::MethodTarget,
    name: String,
) -> Function {
    let mut f = Function::new(name);
    f.ret = info.sig.ret.value_repr();
    let mut cx = Lower::new(table, unit, scope.clone(), f);
    // Not a frame of its own: a backtrace goes from the method to the caller.
    cx.called_from = Some(Arc::from([]));
    cx.thunk = true;
    let obj = cx.f.param(Repr::Ptr);
    cx.f.closure_bytes = Some(CLOSURE_SLOTS + 8 * u32::from(info.uses_self));
    let mut operands = Args::new();
    if info.uses_self {
        let offset = CLOSURE_SLOTS;
        operands.push(cx.value(Repr::Ptr, |dst| Inst::ClosureGet { dst, obj, offset }));
    }
    for ty in &info.sig.params {
        operands.extend(cx.f.typed_param(ty));
    }
    let v = if target.method == MethodId::ARRAY_SET {
        let ops = cx.raw_indices(target.method, 0, &operands);
        let elem = &info.sig.params[1];
        let slot = cx.slot_word(ops[2], elem);
        cx.array_store(ops[0], ops[1], slot, elem.has_nil());
        info.sig.ret.value_repr().map(|_| ops[2])
    } else {
        cx.dispatch(&info.sig.ret, target.method, target.slot, &operands)
    };
    cx.finish(v);
    cx.f
}

fn lower_def<'pr>(
    table: &TypeTable,
    unit: &UnitCx<'_, 'pr>,
    label: Arc<str>,
    class: Option<ClassId>,
    decl: &MethodDecl,
    def: &front::Method<'pr>,
    name: &str,
) -> Function {
    let mut f = Function::new(name);
    f.self_class = class;
    let sig = &decl.sig;
    f.ret = sig.ret.value_repr();
    f.ret_int = sig.ret == Ty::Int;
    let scope = Scope {
        method: label,
        depth: 0,
        outer: Arc::from([]),
    };
    let mut cx = Lower::new(table, unit, scope, f);
    // Not inlined into itself: a recursive call stays a call.
    let id = NodeId::of(&def.node());
    let own =
        (unit.defs.iter()).position(|d| d.as_ref().is_some_and(|d| NodeId::of(&d.node()) == id));
    cx.inlining.extend(own);
    if class.is_some() {
        let v = cx.f.new_value(Repr::Ptr);
        cx.f.push_param(BlockId(0), v);
        cx.self_val = Some(v);
        cx.self_class = class;
    }
    let vals: SmallVec<[Option<Value>; 4]> =
        (sig.params.iter()).map(|ty| cx.f.typed_param(ty)).collect();
    let shape = &decl.params;
    let mask = (shape.flags() > 0).then(|| cx.f.param(Repr::I64));
    let given: SmallVec<[Given; 4]> = (vals.iter().zip(shape.flag_slots()))
        .map(|(&v, slot)| match (mask, slot) {
            (Some(mask), Some(bit)) => Given::Flag(mask, bit as u32, v),
            _ => Given::Arg(v),
        })
        .collect();
    if let Some(yields) = &decl.block {
        cx.f.block_arg = Some(cx.f.params().len());
        let obj = cx.f.param(Repr::Ptr);
        let ret = (!yields.void)
            .then(|| yields.sig.ret.value_repr())
            .flatten();
        cx.closure_block = Some((obj, yields.sig.params.len(), ret, def.block_param()));
    }
    // Not lowered: nothing that runs names this def, so its body is unchecked.
    // Not a bare `unreachable`: a call the compiler failed to see must stop the
    // program, not run whatever code follows.
    if unit.shared.stubs.contains(&NodeId::of(&def.node())) {
        cx.compiled_out(def);
        return cx.f;
    }
    cx.bind_params(def, shape, &given);
    let v = cx.body(def.body());
    cx.finish(v);
    cx.f
}

// How a parameter gets its value: from the caller, from its default, or
// from the caller when its bit in the mask says the caller passed it.
#[derive(Clone, Copy)]
enum Given {
    Arg(Option<Value>),
    Default,
    Flag(Value, u32, Option<Value>),
}

// Not rescanned per join: each split would otherwise walk every instruction of the function.
struct EdgeIndex {
    def: Vec<u32>,
    outside_uses: Vec<u32>,
    overflow_target: Vec<bool>,
    preds: Vec<SmallVec<[(u32, u32, u8); 2]>>,
}

impl EdgeIndex {
    fn new(f: &Function) -> Self {
        let n = f.blocks.len();
        let mut ix = Self {
            def: vec![u32::MAX; f.value_reprs.len()],
            outside_uses: vec![0; n],
            overflow_target: vec![false; n],
            preds: vec![SmallVec::new(); n],
        };
        for (p, blk) in f.blocks.iter().enumerate() {
            for v in blk
                .params
                .iter()
                .copied()
                .chain(blk.insts.iter().filter_map(Inst::dst))
            {
                ix.def[v.0 as usize] = p as u32;
            }
        }
        for (p, blk) in f.blocks.iter().enumerate() {
            for (i, inst) in blk.insts.iter().enumerate() {
                for v in inst.uses() {
                    ix.use_in(v, p, true);
                }
                if let Some(t) = inst.overflow_target() {
                    ix.overflow_target[t.0 as usize] = true;
                }
                for (t, which) in inst.edge_targets() {
                    ix.preds[t.0 as usize].push((p as u32, i as u32, which));
                }
            }
        }
        ix
    }

    fn pinned(&self, b: usize) -> bool {
        self.outside_uses[b] > 0 || self.overflow_target[b]
    }

    fn add_block(&mut self) {
        self.outside_uses.push(0);
        self.overflow_target.push(false);
        self.preds.push(SmallVec::new());
    }

    fn define(&mut self, v: Value, block: usize) {
        let at = v.0 as usize;
        if self.def.len() <= at {
            self.def.resize(at + 1, u32::MAX);
        }
        self.def[at] = block as u32;
    }

    fn use_in(&mut self, v: Value, block: usize, added: bool) {
        let Some(&def) = self.def.get(v.0 as usize) else {
            return;
        };
        if def as usize == block || def == u32::MAX {
            return;
        }
        let count = &mut self.outside_uses[def as usize];
        if added {
            *count += 1;
        } else {
            *count -= 1;
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct ValueSet(Box<[u64]>);

impl ValueSet {
    fn new(values: usize) -> Self {
        Self(vec![0; values.div_ceil(64)].into())
    }

    fn insert(&mut self, v: u32) {
        self.0[v as usize / 64] |= 1 << (v % 64);
    }

    fn contains(&self, v: u32) -> bool {
        self.0[v as usize / 64] >> (v % 64) & 1 == 1
    }

    fn remove(&mut self, v: u32) {
        self.0[v as usize / 64] &= !(1 << (v % 64));
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.bits(None)
    }

    fn iter_and<'a>(&'a self, other: &'a ValueSet) -> impl Iterator<Item = u32> + 'a {
        self.bits(Some(other))
    }

    fn bits<'a>(&'a self, mask: Option<&'a ValueSet>) -> Bits<'a> {
        Bits {
            words: &self.0,
            mask: mask.map(|m| &*m.0),
            next: 0,
            rest: 0,
        }
    }

    fn clear(&mut self) {
        self.0.fill(0);
    }

    // `self |= a & b`, a word at a time.
    fn union_and(&mut self, a: &ValueSet, b: &ValueSet) {
        for ((w, &a), &b) in self.0.iter_mut().zip(&*a.0).zip(&*b.0) {
            *w |= a & b;
        }
    }
}

struct Bits<'a> {
    words: &'a [u64],
    mask: Option<&'a [u64]>,
    next: usize,
    rest: u64,
}

impl Iterator for Bits<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        while self.rest == 0 {
            let w = *self.words.get(self.next)?;
            self.rest = w & self.mask.map_or(!0, |m| m[self.next]);
            self.next += 1;
        }
        let bit = self.rest.trailing_zeros();
        self.rest &= self.rest - 1;
        Some((self.next as u32 - 1) * 64 + bit)
    }
}

fn set_bits(busy: &mut Vec<u64>, at: u32, width: u32, on: bool) {
    for k in at..at + width {
        let w = k as usize / 64;
        if busy.len() <= w {
            busy.resize(w + 1, 0);
        }
        if on {
            busy[w] |= 1 << (k % 64);
        } else {
            busy[w] &= !(1 << (k % 64));
        }
    }
}

fn place(slots: &mut [Option<u32>], busy: &mut Vec<u64>, size: &mut u32, v: u32, width: u32) {
    let is_busy = |busy: &[u64], k: u32| {
        busy.get(k as usize / 64)
            .is_some_and(|w| w >> (k % 64) & 1 == 1)
    };
    let mut at = 0;
    if width == 1 {
        at = busy
            .iter()
            .position(|&w| w != u64::MAX)
            .map_or(busy.len() as u32 * 64, |i| {
                i as u32 * 64 + (!busy[i]).trailing_zeros()
            });
    } else {
        while let Some(k) = (at..at + width).find(|&k| is_busy(busy, k)) {
            at = k + 1;
        }
    }
    set_bits(busy, at, width, true);
    slots[v as usize] = Some(at);
    *size = (*size).max(at + width);
}

fn may_collect(inst: &Inst) -> bool {
    match inst {
        Inst::CallStatic { .. } | Inst::CallVtable { .. } | Inst::CallIndirect { .. } => true,
        Inst::CallRuntime { func, .. } => func.may_collect(),
        // Not only a tag: an Integer outside 63 bits, or a Float outside
        // the flonum range, is boxed on the heap.
        Inst::Box {
            from: Boxed::Int | Boxed::Float,
            ..
        } => true,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Var {
    Unset,
    Nil,
    Val(Value),
    // A local a lambda shares: its cell, which holds the value.
    Cell(Value),
}

impl Var {
    fn of(v: Option<Value>) -> Self {
        v.map_or(Var::Nil, Var::Val)
    }
}

// A range's ends, and the object that holds them once it has one.
#[derive(Clone, Copy)]
struct RangeParts {
    first: Value,
    last: Value,
    max: Value,
    obj: Option<Value>,
}

const CELL_SLOT: u32 = 16;

// Not a name a program can write: the hidden local that holds the
// exception a clause handles.
const CURRENT_EXCEPTION: &[u8] = b"$!";

fn exit_fn(exit: front::Exit) -> RuntimeFn {
    match exit {
        front::Exit::Now => RuntimeFn::ExitNow,
        _ => RuntimeFn::Exit,
    }
}

fn fixnum_args(call: &ruby_prism::CallNode<'_>) -> bool {
    call.arguments().is_some_and(|args| {
        args.arguments().iter().all(|a| {
            a.as_integer_node()
                .and_then(|i| front::integer_value(&i))
                .is_some_and(|n| (pleon_abi::FIXNUM_MIN..=pleon_abi::FIXNUM_MAX).contains(&n))
        })
    })
}

// Whether code run while an exception is handled may observe `$!`: it reads
// it, raises (the new exception's cause), or calls what might do either.
fn needs_errinfo(table: &TypeTable, body: Option<Node<'_>>) -> bool {
    struct Find<'t>(&'t TypeTable, bool);
    impl<'pr> Visit<'pr> for Find<'_> {
        fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
            if self.1 {
                return;
            }
            let quiet = (self.0.calls.get(&NodeId::of(&node.as_node()))).is_some_and(|r| {
                // Not quiet once `first` or `last` excludes nil: it raises.
                let raises = matches!(r.method, MethodId::ARRAY_FIRST | MethodId::ARRAY_LAST)
                    && !r.sig.ret.has_nil();
                !raises && r.method.quiet() || r.method.quiet_on_fixnum() && fixnum_args(node)
            });
            self.1 |= !quiet || front::is_raise(node);
            ruby_prism::visit_call_node(self, node);
        }
        fn visit_block_argument_node(&mut self, _: &ruby_prism::BlockArgumentNode<'pr>) {
            self.1 = true;
        }
        fn visit_global_variable_read_node(
            &mut self,
            node: &ruby_prism::GlobalVariableReadNode<'pr>,
        ) {
            self.1 |= node.name().as_slice() == b"$!";
        }
        fn visit_yield_node(&mut self, _: &ruby_prism::YieldNode<'pr>) {
            self.1 = true;
        }
        fn visit_super_node(&mut self, _: &ruby_prism::SuperNode<'pr>) {
            self.1 = true;
        }
        fn visit_forwarding_super_node(&mut self, _: &ruby_prism::ForwardingSuperNode<'pr>) {
            self.1 = true;
        }
        // Not its body: a lambda runs where it is called.
        fn visit_lambda_node(&mut self, _: &ruby_prism::LambdaNode<'pr>) {}
    }
    let mut find = Find(table, false);
    if let Some(b) = body {
        find.visit(&b);
    }
    find.1
}

type Names<'pr> = SmallVec<[&'pr [u8]; 2]>;

type ClosureBlock<'pr> = (Value, usize, Option<Repr>, Option<&'pr [u8]>);

pub const CLOSURE_FN: u32 = pleon_abi::CLOSURE_FN;
const CLOSURE_SLOTS: u32 = 24;
const RANGE_FIRST: u32 = 16;
const RANGE_LAST: u32 = 24;
const RANGE_MAX: u32 = 32;
const TUPLE_BASE: u32 = 16;

// Not one word for a tuple: laid out flat, each element takes its own.
fn flat_len(repr: Repr) -> u32 {
    match repr {
        Repr::Tuple(t) => t.fields().iter().map(|&r| flat_len(r)).sum(),
        _ => 1,
    }
}

fn flat_words(repr: Repr) -> SmallVec<[Repr; 4]> {
    match repr {
        Repr::Tuple(t) => t.fields().iter().flat_map(|&r| flat_words(r)).collect(),
        r => smallvec![r],
    }
}

fn tuple_offset(i: usize) -> u32 {
    TUPLE_BASE + 8 * i as u32
}

fn range_literal<'pr>(node: &Node<'pr>) -> Option<ruby_prism::RangeNode<'pr>> {
    match node.as_parentheses_node().and_then(|p| front::inner(&p)) {
        Some(inner) => range_literal(&inner),
        None => node.as_range_node(),
    }
}

// Not the receiver's type alone: `Math` in `Math.sqrt` has none.
fn is_range_method(method: MethodId) -> bool {
    matches!(method, MethodId::ARRAY_MAP | MethodId::ARRAY_SELECT)
        || (MethodId::RANGE_INCLUDE.0..=MethodId::RANGE_STEP.0).contains(&method.0)
}

// Not `Blk::Symbol`'s receiver-less lowering: these read the call's own node.
// `None` before the call resolves, when only the receiver's type is known.
pub fn lowers_from_receiver(recv: &Ty, method: Option<MethodId>) -> bool {
    matches!(recv, Ty::Range(_) | Ty::Hash(_) | Ty::Nil)
        || recv.has_nil()
        || method.is_some_and(|m| {
            matches!(
                m,
                MethodId::IS_A
                    | MethodId::NIL_P
                    | MethodId::ARRAY_FIRST
                    | MethodId::ARRAY_LAST
                    | MethodId::ARRAY_POP
                    | MethodId::ARRAY_SHIFT
            )
        })
}

// The locals a loop body assigns; `.1` when it may run a block that
// assigns any of the caller's. `.2` is the method's `&blk` parameter.
#[derive(Default)]
struct Assigned<'pr>(FxHashSet<&'pr [u8]>, bool, Option<&'pr [u8]>);

impl<'pr> Assigned<'pr> {
    fn of(block: &Blk<'pr>, blk: Option<&'pr [u8]>) -> Self {
        let mut assigned = Self(FxHashSet::default(), false, blk);
        match block {
            Blk::Node(b) => {
                if let Some(b) = front::block_body(b) {
                    assigned.visit(&b);
                }
            }
            Blk::Outer => assigned.1 = true,
            Blk::Proc(..) | Blk::Symbol(_) => {}
        }
        assigned
    }
}

impl<'pr> Visit<'pr> for Assigned<'pr> {
    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        let blk = self.2;
        let outer = matches!(front::block_pass(node, blk), Some(front::BlockPass::Outer));
        if outer || blk.is_some_and(|b| front::block_call(node, b)) {
            self.1 = true;
        }
        ruby_prism::visit_call_node(self, node);
    }

    // Not only the names written here: the block that `yield` runs may
    // assign any local of the methods it was passed through.
    fn visit_yield_node(&mut self, node: &ruby_prism::YieldNode<'pr>) {
        self.1 = true;
        ruby_prism::visit_yield_node(self, node);
    }

    fn visit_local_variable_write_node(&mut self, node: &LocalVariableWriteNode<'pr>) {
        self.0.insert(node.name().as_slice());
        ruby_prism::visit_local_variable_write_node(self, node);
    }

    fn visit_local_variable_operator_write_node(
        &mut self,
        node: &LocalVariableOperatorWriteNode<'pr>,
    ) {
        self.0.insert(node.name().as_slice());
        ruby_prism::visit_local_variable_operator_write_node(self, node);
    }

    fn visit_local_variable_target_node(
        &mut self,
        node: &ruby_prism::LocalVariableTargetNode<'pr>,
    ) {
        self.0.insert(node.name().as_slice());
    }
}

struct Exits(bool);

impl<'pr> Visit<'pr> for Exits {
    fn visit_return_node(&mut self, _: &ReturnNode<'pr>) {
        self.0 = true;
    }

    fn visit_break_node(&mut self, _: &ruby_prism::BreakNode<'pr>) {
        self.0 = true;
    }

    fn visit_next_node(&mut self, _: &ruby_prism::NextNode<'pr>) {
        self.0 = true;
    }

    // Not visible here: the block `super` passes on may `break`.
    fn visit_super_node(&mut self, _: &ruby_prism::SuperNode<'pr>) {
        self.0 = true;
    }

    fn visit_forwarding_super_node(&mut self, _: &ruby_prism::ForwardingSuperNode<'pr>) {
        self.0 = true;
    }
}

#[derive(Clone)]
enum Rhs<'t> {
    Val(Option<Value>, Cow<'t, Ty>),
    List(Vec<Rhs<'t>>),
}

type Places = FxHashMap<NodeId, (Value, Option<Value>)>;

fn call_receiver<'pr>(node: &Node<'pr>) -> Node<'pr> {
    if let Some(t) = node.as_index_target_node() {
        return t.receiver();
    }
    if let Some(t) = node.as_call_target_node() {
        return t.receiver();
    }
    let call = node.as_call_node().expect("a method call");
    call.receiver().expect("checked receiver")
}

// What runs where a method yields.
enum Blk<'pr> {
    Node(BlockNode<'pr>),
    // The block of the method that passed it on, run where that method yields.
    Outer,
    // A closure, its parameter count and the repr of its result.
    Proc(Value, usize, Option<Repr>),
    Symbol(Node<'pr>),
}

// An inlined method with a block: its `return`s become arms of a join, and
// its `yield`s run `block` in the caller's scope.
struct Frame<'a, 'pr> {
    block: Option<Blk<'pr>>,
    outer_table: &'a TypeTable,
    // The method's `&blk` parameter.
    blk: Option<&'pr [u8]>,
    outer_ctx: Option<usize>,
    outer_index: FxHashMap<Box<[u8]>, usize>,
    outer_self: Option<Value>,
    outer_self_class: Option<ClassId>,
    outer_scope: Scope,
    base: usize,
    ret: Option<Repr>,
    sink: usize,
    arms: Vec<Arm>,
    handlers: usize,
}

// Where the `next`s of a loop body or block go, and the sink of its `break`s.
struct Jumps {
    nexts: Vec<Arm>,
    value: Option<Repr>,
    sink: usize,
    handlers: usize,
}

// The `break`s that leave one loop or call with a block; `base` is the
// number of locals outside it, and `valued` whether `break` gives its value.
struct Sink {
    arms: Vec<Arm>,
    base: usize,
    valued: bool,
    handlers: usize,
}

type NumericArm = (Arm, Option<Value>, Option<Value>);

struct Arm {
    block: BlockId,
    vars: Vec<Var>,
    value: Option<Value>,
    live: bool,
}

// What a raise knows about its class before it runs.
#[derive(Clone, Copy)]
enum Known {
    Kind(usize),
    Class(u32),
}

enum Route {
    // To a clause of the handler at `.0`, without the runtime.
    Direct(usize, usize),
    // To the handler below this depth, or out of the function at 0.
    Land(usize),
}

struct Clause {
    info: check::RescueInfo,
    binds: bool,
}

impl Clause {
    fn catches(&self, known: Known) -> bool {
        match known {
            Known::Kind(k) => self.info.kinds >> k & 1 == 1,
            Known::Class(id) => self.info.catches(id),
        }
    }
}

enum Ensure<'pr> {
    Node(ruby_prism::EnsureNode<'pr>),
    Close(Value),
}

// A `rescue` or an `ensure` around the code being lowered.
struct Handler<'pr> {
    clauses: Option<SmallVec<[Clause; 2]>>,
    ensure: Option<Ensure<'pr>>,
    // Where the `ensure` is written, for a `return` from a block it yields to.
    scope: Option<HandlerScope>,
    base: usize,
    // Raises that land here to test their class, and those that go straight
    // to a clause.
    arms: Vec<Arm>,
    direct: Vec<Vec<Arm>>,
    // `$!` before a clause or `ensure` set it, to restore on every way out.
    restore: Option<Value>,
}

struct HandlerScope {
    index: FxHashMap<Box<[u8]>, usize>,
    self_val: Option<Value>,
    self_class: Option<ClassId>,
    ctx: Option<usize>,
    scope: Scope,
}

// Where `retry` runs a `begin` again: its header, the locals it carries, and
// the handlers it stays inside.
struct Retry {
    header: BlockId,
    carried: Vec<(usize, Value)>,
    handlers: usize,
}

// Where a unit's code reports itself: the path CRuby would print, the
// label of its top level, and the frames that loaded it.
#[derive(Debug, Clone)]
pub struct Origin {
    pub file: Arc<str>,
    pub top: Arc<str>,
    pub outer: Arc<[SiteFrame]>,
}

impl Origin {
    pub fn main(file: &str) -> Self {
        Origin {
            file: file.into(),
            top: "<main>".into(),
            outer: Arc::from([]),
        }
    }
}

struct Src<'s> {
    file: Arc<str>,
    source: &'s [u8],
    starts: &'s [u32],
    prelude: u32,
}

impl Src<'_> {
    fn line(&self, at: u32) -> u32 {
        self.starts.partition_point(|&s| s <= at) as u32
    }

    fn highlight(&self, start: u32, end: u32) -> Option<Box<str>> {
        let line = self.line(start);
        if self.line(end.saturating_sub(1).max(start)) != line {
            return None;
        }
        let from = self.starts[line as usize - 1] as usize;
        let to = (self.source[from..].iter().position(|&b| b == b'\n'))
            .map_or(self.source.len(), |n| from + n);
        let text = std::str::from_utf8(&self.source[from..to]).ok()?;
        let width = |a: usize, b: usize| text.get(a - from..b - from).map(|t| t.chars().count());
        let pad = width(from, start as usize)?;
        let len = width(start as usize, end as usize)?.max(1);
        Some(format!("\n\n{text}\n{}{}", " ".repeat(pad), "^".repeat(len)).into())
    }
}

// The frame code is lowered in: a method or top level, `depth` blocks
// inside it, under the frames that run it.
#[derive(Clone)]
struct Scope {
    method: Arc<str>,
    depth: u32,
    outer: Arc<[SiteFrame]>,
}

impl Scope {
    fn label(&self) -> Arc<str> {
        match self.depth {
            0 => Arc::clone(&self.method),
            1 => format!("block in {}", self.method).into(),
            n => format!("block ({n} levels) in {}", self.method).into(),
        }
    }

    // Not Object: a top-level method's constants are unqualified in CRuby.
    fn cref(&self) -> Option<&str> {
        let end = self.method.find(['#', '.'])?;
        Some(&self.method[..end]).filter(|c| *c != "Object" && !c.starts_with('<'))
    }

    fn block(&self, outer: Arc<[SiteFrame]>) -> Scope {
        Scope {
            method: Arc::clone(&self.method),
            depth: self.depth + 1,
            outer,
        }
    }
}

#[derive(Clone, Copy, Default)]
enum Labels<'a, 'pr> {
    #[default]
    None,
    // A core method on the receiver's class.
    Op(&'a Ty, &'pr [u8]),
    Fixed(&'static [&'static str]),
}

impl Labels<'_, '_> {
    fn names(self) -> SmallVec<[Arc<str>; 2]> {
        match self {
            Labels::None => SmallVec::new(),
            Labels::Fixed(names) => names.iter().map(|&n| n.into()).collect(),
            Labels::Op(recv, name) => {
                let name = String::from_utf8_lossy(name);
                let class = match (recv, &*name) {
                    (Ty::Int | Ty::Float, "step") => "Numeric",
                    (Ty::Range(_), "sum") => "Enumerable",
                    _ => match core_class(recv) {
                        Some(c) => c,
                        None => return SmallVec::new(),
                    },
                };
                smallvec![format!("{class}#{name}").into()]
            }
        }
    }
}

fn core_class(ty: &Ty) -> Option<&'static str> {
    Some(match ty {
        Ty::Int => "Integer",
        Ty::Float => "Float",
        Ty::String => "String",
        Ty::Symbol | Ty::Symbols(_) => "Symbol",
        Ty::Array(_) => "Array",
        Ty::Hash(_) => "Hash",
        Ty::Range(_) => "Range",
        _ => return None,
    })
}

// Not the node's start for a call: CRuby reports the line of its message,
// which differs in a chain split across lines.
fn message_start(node: &Node<'_>) -> u32 {
    (node.as_call_node().and_then(|c| c.message_loc()))
        .map_or_else(|| node.location().start(), |l| l.start())
}

type UnsetMsg = (usize, Cow<'static, str>);

#[derive(Clone, Copy, Default)]
struct At<'a, 'pr> {
    offset: u32,
    labels: Labels<'a, 'pr>,
}

struct Lower<'a, 'pr> {
    table: &'a TypeTable,
    class_consts: FxHashMap<Value, &'a str>,
    fixnum_flags: FxHashMap<Value, Value>,
    int_flags: FxHashMap<Value, Value>,
    float_raws: FxHashMap<Value, Value>,
    maybe_unset: FxHashMap<Value, (UnsetMsg, At<'a, 'pr>)>,
    unset_seen: FxHashSet<(Value, BlockId)>,
    unset_exempt: FxHashSet<Value>,
    fixnum_tests: FxHashMap<Value, SmallVec<[Value; 2]>>,
    unset_quiet: bool,
    chr_bytes: FxHashMap<Value, Value>,
    tagged_from: FxHashMap<Value, Value>,
    stepped: FxHashSet<Value>,
    fixnum_consts: FxHashMap<Value, i64>,
    shared: &'a UnitTable,
    main: &'a TypeTable,
    defs: &'a [Option<front::Method<'pr>>],
    frames: Vec<Frame<'a, 'pr>>,
    // Defs whose bodies are being lowered in place of a call, outermost first.
    inlining: Vec<usize>,
    // Nodes of inlined bodies so far in this function; u32::MAX in debug
    // builds, which inline no def without a block.
    inlined: u32,
    ctx: Option<usize>,
    jumps: Vec<Jumps>,
    sinks: Vec<Sink>,
    f: Function,
    cur: BlockId,
    clobbers: u32,
    stored: Option<Stored>,
    exc_touches: u32,
    src: &'a Src<'a>,
    scope: Scope,
    at: At<'a, 'pr>,
    site_ids: FxHashMap<Site, SiteId>,
    raises: FxHashMap<(RuntimeFn, SiteId), BlockId>,
    last_site: Option<(BlockId, SiteId)>,
    called_from: Option<Arc<[SiteFrame]>>,
    thunk: bool,
    core_call: Option<Arc<str>>,
    closure_block: Option<ClosureBlock<'pr>>,
    index: FxHashMap<Box<[u8]>, usize>,
    vars: Vec<Var>,
    fact_slots: SmallVec<[usize; 2]>,
    live: bool,
    self_val: Option<Value>,
    self_class: Option<ClassId>,
    range_pointers: Arc<[u32]>,
    rescue: bool,
    handlers: Vec<Handler<'pr>>,
    retries: Vec<Retry>,
    propagate: Option<BlockId>,
    // The class a raise being pushed is known to have.
    raising: Option<Known>,
    preset: FxHashMap<NodeId, Option<Value>>,
    // Not boxed again: a tuple read from a slot keeps its box, which a
    // store reuses, since tuples have no identity.
    boxes: FxHashMap<Value, Value>,
    const_gets: FxHashMap<Box<[u8]>, Value>,
    typed_const_gets: FxHashMap<Box<[u8]>, Value>,
    // Not hoisted to the entry: `<main>` runs the assignment itself, and an
    // inlined method reads the slot only after it.
    unit_main: bool,
    gvar_names: FxHashMap<Box<[u8]>, Arc<str>>,
    outlined: Vec<Function>,
    outline_base: u32,
    unit_name: Arc<str>,
}

enum Narrow {
    Long,
    Char,
    LowWord,
}

impl<'a, 'pr> Lower<'a, 'pr> {
    fn gvar_name(&mut self, raw: &[u8]) -> Arc<str> {
        if let Some(name) = self.gvar_names.get(raw) {
            return Arc::clone(name);
        }
        let name: Arc<str> = Arc::from(String::from_utf8_lossy(raw));
        self.gvar_names.insert(raw.into(), Arc::clone(&name));
        name
    }

    fn new(table: &'a TypeTable, unit: &UnitCx<'a, 'pr>, scope: Scope, mut f: Function) -> Self {
        f.rescue = unit.rescue;
        Lower {
            table,
            class_consts: FxHashMap::default(),
            fixnum_flags: FxHashMap::default(),
            int_flags: FxHashMap::default(),
            float_raws: FxHashMap::default(),
            maybe_unset: FxHashMap::default(),
            unset_seen: FxHashSet::default(),
            unset_exempt: FxHashSet::default(),
            fixnum_tests: FxHashMap::default(),
            unset_quiet: false,
            shared: unit.shared,
            main: unit.main,
            defs: unit.defs,
            frames: Vec::new(),
            inlining: Vec::new(),
            inlined: if unit.inline_small { 0 } else { u32::MAX },
            ctx: None,
            chr_bytes: FxHashMap::default(),
            tagged_from: FxHashMap::default(),
            stepped: FxHashSet::default(),
            fixnum_consts: FxHashMap::default(),
            jumps: Vec::new(),
            sinks: Vec::new(),
            f,
            cur: BlockId(0),
            clobbers: 0,
            stored: None,
            exc_touches: 0,
            src: unit.src,
            scope,
            at: At::default(),
            site_ids: FxHashMap::default(),
            raises: FxHashMap::default(),
            last_site: None,
            called_from: None,
            thunk: false,
            core_call: None,
            closure_block: None,
            index: FxHashMap::default(),
            vars: Vec::new(),
            fact_slots: SmallVec::new(),
            live: true,
            self_val: None,
            self_class: None,
            range_pointers: Arc::from([0, 1, 2]),
            rescue: unit.rescue,
            handlers: Vec::new(),
            retries: Vec::new(),
            propagate: None,
            raising: None,
            preset: FxHashMap::default(),
            boxes: FxHashMap::default(),
            const_gets: FxHashMap::default(),
            typed_const_gets: FxHashMap::default(),
            unit_main: false,
            gvar_names: FxHashMap::default(),
            outlined: Vec::new(),
            outline_base: 0,
            unit_name: Arc::from(""),
        }
    }

    fn fields(mut self, info: &DefInfo, offsets: &[Option<u32>]) -> Function {
        let obj = self.f.param(Repr::Ptr);
        for (ty, &offset) in info.decl.sig.params.iter().zip(offsets) {
            let Some(repr) = ty.value_repr() else {
                continue;
            };
            let val = self.f.param(repr);
            if let Some(offset) = offset {
                let word = self.slot_word(val, ty);
                self.push(Inst::IvarSet {
                    obj,
                    offset,
                    val: word,
                });
            }
        }
        self.finish(None);
        self.f
    }

    fn accessor(mut self, info: &DefInfo, offset: Option<u32>, writer: bool) -> Function {
        let ty = &info.decl.sig.ret;
        self.f.ret = ty.value_repr();
        let obj = self.f.param(Repr::Ptr);
        let v = match (writer, self.f.ret) {
            (_, None) => None,
            (true, Some(repr)) => {
                let val = self.f.param(repr);
                if let Some(offset) = offset {
                    let word = self.slot_word(val, ty);
                    self.push(Inst::IvarSet {
                        obj,
                        offset,
                        val: word,
                    });
                }
                Some(val)
            }
            (false, Some(_)) => {
                let offset = offset.expect("an ivar with a value has a slot");
                let class = info.class.as_ref().map(|c| c.0);
                self.at.offset = info.node.start;
                let v =
                    self.ivar_word(class, obj, offset, ty, || (format!("@{}", info.name), None));
                self.know_ivar(class, offset, v);
                Some(v)
            }
        };
        self.finish(v);
        self.f
    }

    fn compiled_out(&mut self, def: &front::Method<'pr>) {
        let line = self.src.line(NodeId::of(&def.node()).start);
        let msg = format!(
            "pleon: `{}` ({}:{line}) was compiled out because nothing names it, \
             yet it was called; this is a bug in pleon",
            self.scope.method, self.src.file
        );
        let msg = self.const_str(msg.as_bytes());
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::CompiledOut,
            args: smallvec![msg],
        });
        self.live = false;
        self.finish(None);
    }

    fn finish(&mut self, value: Option<Value>) {
        let inst = if self.live {
            Inst::Return {
                value: value.filter(|_| self.f.ret.is_some()),
            }
        } else {
            Inst::Unreachable
        };
        self.push(inst);
    }

    fn return_(&mut self, ret: &ReturnNode<'pr>) {
        let table = self.table;
        let list = ret.arguments();
        let arg = list.as_ref().and_then(|a| a.arguments().first());
        let tuple = list.and_then(|a| table.tuples.get(&NodeId::of(&a.as_node())));
        let ret_repr = match self.ctx {
            Some(i) => self.frames[i].ret,
            None => self.f.ret,
        };
        let v = match (tuple, arg) {
            (Some(ty), _) => {
                let list = ret.arguments().expect("several values");
                let vals: Option<SmallVec<[Value; 4]>> =
                    list.arguments().iter().map(|a| self.expr(&a)).collect();
                vals.map(|vals| self.tuple_new(ty, &vals))
            }
            (None, Some(a)) => self.expr(&a),
            (None, None) => ret_repr.map(|r| self.value(r, |dst| Inst::ConstNil { dst })),
        };
        let depth = self.ctx.map_or(0, |i| self.frames[i].handlers);
        self.run_ensures(depth);
        if !self.live {
            return;
        }
        match self.ctx.map(|i| &self.frames[i]) {
            Some(frame) => {
                let arm = Arm {
                    block: self.cur,
                    vars: self.vars[..frame.base].to_vec(),
                    value: v.filter(|_| frame.ret.is_some()),
                    live: true,
                };
                let i = self.ctx.expect("matched");
                self.frames[i].arms.push(arm);
            }
            None => self.push(Inst::Return {
                value: v.filter(|_| self.f.ret.is_some()),
            }),
        }
        self.cur = self.f.new_block();
        self.live = false;
    }

    // Not outlined with a constant or a nested definition: a local would
    // cross the call. Not outlined when short: inline, LLVM folds the ivar
    // reads that follow the stores.
    fn outlined_body(&mut self, stmt: &Node<'pr>, definition: &front::Definition<'pr>) -> bool {
        let Some((class, size)) = self.table.singletons.get(&NodeId::of(stmt)) else {
            return false;
        };
        let code: Vec<Node<'pr>> = definition.body().filter(front::body_code).collect();
        let plain = definition.body().all(|w| {
            !front::constants_only(&w)
                && (front::body_code(&w)
                    || (!front::is_definition(&w) && w.as_constant_write_node().is_none()))
        });
        if !self.unit_main || !self.live || code.len() < OUTLINE_MIN_STATEMENTS || !plain {
            return false;
        }
        let func = FuncId(self.outline_base + self.outlined.len() as u32);
        let name = format!("_PLEONbody{}${}", self.outlined.len(), self.unit_name);
        let mut f = Function::new(name);
        f.body = true;
        let unit = UnitCx {
            shared: self.shared,
            main: self.main,
            defs: self.defs,
            src: self.src,
            rescue: self.rescue,
            inline_small: self.inlined != u32::MAX,
        };
        let mut sub = Lower::new(self.table, &unit, self.scope.clone(), f);
        sub.open_cells(NodeId::of(stmt));
        sub.self_val = Some(sub.meta(class, *size));
        for w in &code {
            if !sub.live {
                break;
            }
            sub.at = At {
                offset: w.location().start(),
                labels: Labels::None,
            };
            sub.expr(w);
        }
        sub.finish(None);
        self.outlined.push(sub.f);
        let outer = self.at;
        self.at = At {
            offset: code[0].location().start(),
            labels: Labels::None,
        };
        self.push(Inst::CallStatic {
            dst: None,
            func,
            args: smallvec![],
        });
        self.at = outer;
        true
    }

    fn definition(&mut self, stmt: &Node<'pr>, definition: &front::Definition<'pr>) {
        if self.outlined_body(stmt, definition) {
            return;
        }
        let meta = (self.table.singletons.get(&NodeId::of(stmt)))
            .map(|(class, size)| self.meta(class, *size));
        let outer_vars = std::mem::take(&mut self.vars);
        self.open_cells(NodeId::of(stmt));
        for w in definition.body() {
            if let Some(nested) = front::Definition::of(&w).filter(|_| front::is_definition(&w)) {
                self.definition(&w, &nested);
            } else if let Some((name, ty)) = self.table.typed_consts.get(&NodeId::of(&w)) {
                let cw = w.as_constant_write_node().expect("a constant write");
                self.self_val = meta;
                let val = self.expr(&cw.value());
                self.self_val = None;
                self.const_set(name, val, ty);
            } else if let Some(name) = self.table.class_consts.get(&NodeId::of(&w)) {
                let cw = w.as_constant_write_node().expect("a constant write");
                let Some(val) = self.expr(&cw.value()) else {
                    continue;
                };
                self.fill_const_slot(name.as_bytes(), val);
                if self.unit_main {
                    self.const_gets.insert(name.as_bytes().into(), val);
                }
            } else if front::body_code(&w) && self.live {
                let outer = self.at;
                self.at = At {
                    offset: w.location().start(),
                    labels: Labels::None,
                };
                self.self_val = meta;
                self.expr(&w);
                self.self_val = None;
                self.at = outer;
            }
        }
        self.vars = outer_vars;
    }

    fn const_slot_get(&mut self, name: &str, ty: &Ty) -> Option<Value> {
        if ty.has_nil()
            && let Some(&v) = self.typed_const_gets.get(name.as_bytes())
        {
            return Some(v);
        }
        let held = check::const_held(ty);
        let slot = self.gvar_name(name.as_bytes());
        let repr = held.value_repr()?;
        let v = Some(self.typed_const_load(name, slot, repr));
        if ty.has_nil() {
            return v;
        }
        let msg = format!("uninitialized constant {name}");
        let nil = (pleon_abi::exc::KIND_NAME, Cow::Owned(msg));
        self.nil_checked(v, &held, ty, &nil)
    }

    fn typed_const_load(&mut self, name: &str, slot: Arc<str>, repr: Repr) -> Value {
        if let Some(&v) = self.typed_const_gets.get(name.as_bytes()) {
            return v;
        }
        let inst = |dst| Inst::GvarGet {
            dst,
            name: slot,
            constant: true,
        };
        if self.unit_main {
            return self.value(repr, inst);
        }
        let dst = self.f.new_value(repr);
        self.f.block_mut(BlockId(0)).insts.insert(0, inst(dst));
        self.typed_const_gets.insert(name.as_bytes().into(), dst);
        dst
    }

    fn const_set(&mut self, name: &str, val: Option<Value>, ty: &Ty) {
        let val = self.coerce(val, ty, &check::const_held(ty));
        let Some(val) = val else {
            return;
        };
        let slot = self.gvar_name(name.as_bytes());
        self.push(Inst::GvarSet { name: slot, val });
        if self.unit_main {
            self.typed_const_gets.insert(name.as_bytes().into(), val);
        }
    }

    fn fill_const_slot(&mut self, name: &[u8], val: Value) {
        let name = self.gvar_name(name);
        let slot = self.value(Repr::Raw, |dst| Inst::ConstAddr { dst, name });
        self.push(Inst::SlotSet { slot, val });
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::GcRoot,
            args: smallvec![slot],
        });
    }

    fn unset_const_read(&mut self, node: &Node<'_>, name: &[u8], message: String) -> Option<Value> {
        let v = self.const_get(name, true);
        let ty = self.ty(node);
        let nil = (pleon_abi::exc::KIND_NAME, Cow::Owned(message));
        self.nil_checked(Some(v), ty, ty, &nil)
    }

    // Not read again after a call: no code a method runs assigns the slot.
    fn const_get(&mut self, name: &[u8], nullable: bool) -> Value {
        if let Some(&v) = self.const_gets.get(name) {
            return v;
        }
        let name_arc = self.gvar_name(name);
        if self.unit_main {
            return self.value(Repr::Ptr, |dst| Inst::ConstGet {
                dst,
                name: name_arc,
                nullable,
            });
        }
        let dst = self.f.new_value(Repr::Ptr);
        let entry = self.f.block_mut(BlockId(0));
        entry.insts.insert(
            0,
            Inst::ConstGet {
                dst,
                name: name_arc,
                nullable,
            },
        );
        self.const_gets.insert(name.into(), dst);
        dst
    }

    fn push(&mut self, inst: Inst) {
        if !self.maybe_unset.is_empty() {
            self.settle_unset(&inst);
        }
        let ruby_call = match &inst {
            Inst::CallStatic { func, .. } => !self.is_accessor(*func),
            Inst::CallVtable { .. } | Inst::CallIndirect { .. } => true,
            _ => false,
        };
        if ruby_call {
            self.set_site();
        }
        let (raise, check) = match &inst {
            Inst::CallRuntime { func, .. } if self.rescue && func.noreturn() => {
                let known = self.raising.take().or(func.raised().map(Known::Kind));
                (Some(self.route(known)), false)
            }
            Inst::CallRuntime { func, .. } => (None, self.rescue && func.may_raise()),
            _ => (None, self.rescue && ruby_call),
        };
        // Not called: a clause here catches it and binds nothing, so the
        // raise is a jump to that clause.
        if let Some(Route::Direct(h, c)) = raise {
            self.exc_touches += 1;
            return self.direct(h, c);
        }
        let resizes = match &inst {
            Inst::CallRuntime { func, .. } => inst.may_resize() && !func.keeps_arrays(),
            _ => inst.may_resize(),
        };
        self.clobbers += resizes as u32;
        self.exc_touches += (raise.is_some() || check) as u32;
        let cur = self.cur;
        self.f.block_mut(cur).insts.push(inst);
        if let Some(Route::Land(depth)) = raise {
            self.land(depth);
            self.cur = self.f.new_block();
        } else if check {
            self.check_exc();
        }
    }

    fn route(&self, known: Option<Known>) -> Route {
        let mut depth = self.handlers.len();
        while let (Some(k), Some(i)) = (known, depth.checked_sub(1)) {
            let Some(clauses) = &self.handlers[i].clauses else {
                break;
            };
            match clauses.iter().position(|c| c.catches(k)) {
                Some(c) if !clauses[c].binds => return Route::Direct(i, c),
                Some(_) => break,
                None => depth = i,
            }
        }
        Route::Land(depth)
    }

    fn check_exc(&mut self) {
        let p = self.value(Repr::I8, |dst| Inst::ExcPending { dst });
        let (exc, ok) = self.split(p);
        self.cur = exc;
        self.land(self.handlers.len());
        self.cur = ok;
    }

    // Ends the current block by sending the pending exception to the
    // handler below `depth`, or out of the function at 0. Not a new block
    // after: a check continues in its other branch.
    fn land(&mut self, depth: usize) {
        match depth.checked_sub(1) {
            None => {
                let target = self.propagate_block();
                let cur = self.cur;
                self.f.block_mut(cur).insts.push(Inst::Jump {
                    target,
                    args: Args::new(),
                });
            }
            Some(i) => {
                let arm = self.handler_arm(i);
                self.handlers[i].arms.push(arm);
            }
        }
    }

    fn direct(&mut self, h: usize, clause: usize) {
        let arm = self.handler_arm(h);
        self.handlers[h].direct[clause].push(arm);
        self.cur = self.f.new_block();
    }

    fn handler_arm(&self, h: usize) -> Arm {
        let base = self.handlers[h].base.min(self.vars.len());
        Arm {
            block: self.cur,
            vars: self.vars[..base].to_vec(),
            value: None,
            live: true,
        }
    }

    // Not one return per raise: every path out shares a block that returns
    // a dummy, which callers test for the pending exception before using.
    fn propagate_block(&mut self) -> BlockId {
        if let Some(b) = self.propagate {
            return b;
        }
        let b = self.f.new_block();
        let saved = std::mem::replace(&mut self.cur, b);
        let value = (self.f.ret)
            .filter(|&r| r != Repr::None)
            .map(|r| self.dummy(r));
        self.push(Inst::Return { value });
        self.cur = saved;
        self.propagate = Some(b);
        b
    }

    fn dummy(&mut self, repr: Repr) -> Value {
        match repr {
            Repr::I64 => self.value(repr, |dst| Inst::ConstInt { dst, val: 0 }),
            Repr::I8 => self.value(repr, |dst| Inst::ConstBool { dst, val: false }),
            Repr::F64 => self.value(repr, |dst| Inst::ConstFloat { dst, val: 0.0 }),
            Repr::Tuple(t) => {
                let vals: Args = t.fields().iter().map(|&r| self.dummy(r)).collect();
                self.value(repr, |dst| Inst::TupleMake { dst, vals })
            }
            _ => self.value(repr, |dst| Inst::ConstNil { dst }),
        }
    }

    // Runs, innermost first, the `ensure`s that a jump to `depth` leaves.
    fn run_ensures(&mut self, depth: usize) {
        self.exc_touches += 1;
        let mut i = self.handlers.len();
        while i > depth && self.live {
            i -= 1;
            if let Some(prev) = self.handlers[i].restore {
                self.set_errinfo(prev);
                continue;
            }
            let body = match &self.handlers[i].ensure {
                Some(Ensure::Node(e)) => e.statements(),
                Some(Ensure::Close(file)) => {
                    let file = *file;
                    self.io_close(file);
                    continue;
                }
                None => continue,
            };
            let inner = self.handlers.split_off(i);
            let scope = inner[0].scope.as_ref().expect("an ensure keeps its scope");
            let index = std::mem::replace(&mut self.index, scope.index.clone());
            let self_val = std::mem::replace(&mut self.self_val, scope.self_val);
            let self_class = std::mem::replace(&mut self.self_class, scope.self_class);
            let ctx = std::mem::replace(&mut self.ctx, scope.ctx);
            let outer = std::mem::replace(&mut self.scope, scope.scope.clone());
            self.statements(body);
            self.index = index;
            self.self_val = self_val;
            self.self_class = self_class;
            self.ctx = ctx;
            self.scope = outer;
            self.handlers.extend(inner);
        }
    }

    fn set_errinfo(&mut self, val: Value) {
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::ErrinfoSet,
            args: smallvec![val],
        });
    }

    // Sets `$!` to `obj` while the code after runs, and returns what it was.
    fn enter_errinfo(&mut self, obj: Value) -> Value {
        let prev = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ErrinfoGet,
            args: Args::new(),
        });
        self.set_errinfo(obj);
        let mut h = self.handler(None, None);
        h.restore = Some(prev);
        self.handlers.push(h);
        prev
    }

    // Restores `$!` on the ways out that `enter_errinfo` did not take:
    // falling through, and raising.
    fn leave_errinfo(&mut self) {
        let h = self.handlers.pop().expect("pushed on entry");
        let prev = h.restore.expect("an errinfo scope");
        if self.live {
            self.set_errinfo(prev);
        }
        self.restore_raised(h.arms, prev);
    }

    fn restore_raised(&mut self, arms: Vec<Arm>, prev: Value) {
        if arms.is_empty() {
            return;
        }
        let after = (self.cur, std::mem::take(&mut self.vars), self.live);
        self.join(arms, None);
        if self.live {
            self.set_errinfo(prev);
            self.land(self.handlers.len());
        }
        (self.cur, self.vars, self.live) = after;
    }

    fn handler(
        &self,
        clauses: Option<SmallVec<[Clause; 2]>>,
        ensure: Option<Ensure<'pr>>,
    ) -> Handler<'pr> {
        let scope = matches!(ensure, Some(Ensure::Node(_))).then(|| HandlerScope {
            index: self.index.clone(),
            self_val: self.self_val,
            self_class: self.self_class,
            ctx: self.ctx,
            scope: self.scope.clone(),
        });
        let direct = clauses.as_ref().map_or(0, |c| c.len());
        Handler {
            clauses,
            ensure,
            scope,
            base: self.vars.len(),
            arms: Vec::new(),
            direct: (0..direct).map(|_| Vec::new()).collect(),
            restore: None,
        }
    }

    fn nil_lifted(&mut self, node: &Node<'pr>) {
        let table = self.table;
        for (name, ty) in table.lifted.get(&NodeId::of(node)).into_iter().flatten() {
            let repr = ty.value_repr().expect("a nilable local has a value");
            let nil = self.value(repr, |dst| Inst::ConstNil { dst });
            self.set_var(name, Some(nil));
        }
    }

    // Not more than the code inside it needs: a `begin` without `rescue` or
    // `ensure` is its statements.
    fn begin_(&mut self, node: &Node<'pr>, begin: &ruby_prism::BeginNode<'pr>) -> Option<Value> {
        let ensure = begin.ensure_clause();
        if begin.rescue_clause().is_none() && ensure.is_none() {
            return self.statements(begin.statements());
        }
        let repr = self.ty(node).value_repr();
        self.nil_lifted(node);
        let ensured = ensure.is_some();
        let retry = front::retries(begin).then(|| self.retry_header(node, ensured));
        let retries = retry.is_some();
        if let Some(e) = ensure {
            let h = self.handler(None, Some(Ensure::Node(e)));
            self.handlers.push(h);
        }
        let mut clauses: SmallVec<[ruby_prism::RescueNode<'pr>; 2]> = SmallVec::new();
        let mut next = begin.rescue_clause();
        while let Some(r) = next {
            next = r.subsequent();
            clauses.push(r);
        }
        let table = self.table;
        let errinfo: SmallVec<[bool; 2]> = (clauses.iter())
            .map(|r| needs_errinfo(table, r.statements().map(|s| s.as_node())))
            .collect();
        if !clauses.is_empty() {
            let cs = (clauses.iter())
                .zip(&errinfo)
                .map(|(r, &errinfo)| Clause {
                    info: table.rescues[&NodeId::of(&r.as_node())].clone(),
                    binds: r.reference().is_some() || errinfo,
                })
                .collect();
            let h = self.handler(Some(cs), None);
            self.handlers.push(h);
        }
        let mut v = self.statements(begin.statements());
        let caught = (!clauses.is_empty()).then(|| self.handlers.pop().expect("pushed above"));
        if let Some(e) = begin.else_clause() {
            v = self.statements(e.statements());
        }
        let mut exits = vec![Arm {
            block: self.cur,
            vars: self.vars.clone(),
            value: v,
            live: self.live,
        }];
        if let Some(h) = caught {
            let widened: SmallVec<[Option<(&Ty, &Ty)>; 2]> = (clauses.iter())
                .map(|r| {
                    let id = NodeId::of(&r.reference()?);
                    Some((table.node_types.get(&id)?, table.coercions.get(&id)?))
                })
                .collect();
            let names: SmallVec<[Names<'pr>; 2]> = (clauses.iter())
                .zip(&errinfo)
                .map(|(r, &errinfo)| {
                    let named = (r.reference())
                        .and_then(|t| Some(t.as_local_variable_target_node()?.name().as_slice()));
                    let current = errinfo.then_some(CURRENT_EXCEPTION);
                    named.into_iter().chain(current).collect()
                })
                .collect();
            self.retries.extend(retry);
            self.rescue_landing(h, &names, &widened, &mut exits, |cx, i| {
                cx.statements(clauses[i].statements())
            });
            if retries {
                self.retries.pop();
            }
        }
        let v = self.join(exits, repr);
        match begin.ensure_clause() {
            Some(e) => self.ensure_paths(&e, v),
            None => v,
        }
    }

    fn rescue_modifier(
        &mut self,
        node: &Node<'pr>,
        n: &ruby_prism::RescueModifierNode<'pr>,
    ) -> Option<Value> {
        let repr = self.ty(node).value_repr();
        let fallback = n.rescue_expression();
        let errinfo = needs_errinfo(self.table, Some(n.rescue_expression()));
        let clause = Clause {
            info: self.table.rescues[&NodeId::of(node)].clone(),
            binds: errinfo,
        };
        let h = self.handler(Some(smallvec![clause]), None);
        self.handlers.push(h);
        let v = self.expr(&n.expression());
        let h = self.handlers.pop().expect("pushed above");
        let mut exits = vec![Arm {
            block: self.cur,
            vars: self.vars.clone(),
            value: v,
            live: self.live,
        }];
        let names: Names<'pr> = errinfo.then_some(CURRENT_EXCEPTION).into_iter().collect();
        self.rescue_landing(h, &[names], &[None], &mut exits, |cx, _| cx.expr(&fallback));
        self.join(exits, repr)
    }

    fn unbind_current(&mut self, landed: &[Var], names: &Names<'pr>) {
        if !names.contains(&CURRENT_EXCEPTION) {
            return;
        }
        let slot = self.index[CURRENT_EXCEPTION];
        if let Some(v) = self.vars.get_mut(slot) {
            *v = landed.get(slot).copied().unwrap_or(Var::Unset);
        }
    }

    // Tests the class of what landed against each clause in turn, then
    // lowers the clauses that something reaches.
    fn rescue_landing(
        &mut self,
        h: Handler<'pr>,
        names: &[Names<'pr>],
        widened: &[Option<(&Ty, &Ty)>],
        exits: &mut Vec<Arm>,
        mut body: impl FnMut(&mut Self, usize) -> Option<Value>,
    ) {
        let Handler {
            clauses,
            arms,
            direct,
            ..
        } = h;
        let clauses = clauses.expect("a rescue has clauses");
        let mut entries = direct;
        let mut landed = Vec::new();
        if !arms.is_empty() {
            self.join(arms, None);
            landed = self.vars.clone();
            let class = self.value(Repr::I64, |dst| Inst::ExcClass { dst });
            for (i, c) in clauses.iter().enumerate() {
                for &(first, end) in &c.info.ranges {
                    let lo = self.value(Repr::I64, |dst| Inst::ConstInt {
                        dst,
                        val: i64::from(first),
                    });
                    let span = self.value(Repr::I64, |dst| Inst::ConstInt {
                        dst,
                        val: i64::from(end) - i64::from(first),
                    });
                    let off = self.value(Repr::I64, |dst| Inst::ISubWrap {
                        dst,
                        a: class,
                        b: lo,
                    });
                    let hit = self.value(Repr::I8, |dst| Inst::ICmp {
                        dst,
                        op: CmpOp::Ult,
                        a: off,
                        b: span,
                    });
                    let (t, e) = self.split(hit);
                    self.cur = t;
                    if names[i].is_empty() {
                        self.push(Inst::ExcClear);
                    } else {
                        let obj = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                            dst: Some(dst),
                            func: RuntimeFn::ExcTake,
                            args: Args::new(),
                        });
                        for &name in &names[i] {
                            let v = match widened[i] {
                                Some((from, to)) if name != CURRENT_EXCEPTION => {
                                    self.coerce(Some(obj), from, to)
                                }
                                _ => Some(obj),
                            };
                            self.set_var(name, v);
                        }
                    }
                    entries[i].push(Arm {
                        block: self.cur,
                        vars: std::mem::replace(&mut self.vars, landed.clone()),
                        value: None,
                        live: true,
                    });
                    self.cur = e;
                }
            }
            self.land(self.handlers.len());
        }
        for (i, arms) in entries.into_iter().enumerate() {
            if arms.is_empty() {
                continue;
            }
            self.join(arms, None);
            let errinfo = names[i].contains(&CURRENT_EXCEPTION);
            if errinfo {
                let obj = self.current_exception();
                self.enter_errinfo(obj);
            }
            let v = body(self, i);
            if errinfo {
                self.leave_errinfo();
            }
            self.unbind_current(&landed, &names[i]);
            exits.push(Arm {
                block: self.cur,
                vars: self.vars.clone(),
                value: v,
                live: self.live,
            });
        }
    }

    // Not the exception's value: the `begin` gives what its body or a clause
    // gave, and `ensure` runs once on the way out, normally or raising.
    fn ensure_paths(&mut self, e: &ruby_prism::EnsureNode<'pr>, v: Option<Value>) -> Option<Value> {
        let h = self.handlers.pop().expect("pushed for the ensure");
        if self.live {
            self.statements(e.statements());
        }
        if h.arms.is_empty() {
            return v;
        }
        let after = (self.cur, std::mem::take(&mut self.vars), self.live);
        self.join(h.arms, None);
        let saved = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ExcTake,
            args: Args::new(),
        });
        let take_block = self.cur;
        let take_at = self.f.block_mut(take_block).insts.len() - 1;
        let prev = self.enter_errinfo(saved);
        let touches = self.exc_touches;
        self.statements(e.statements());
        let untouched = self.exc_touches == touches;
        let scope = self.handlers.pop().expect("pushed above");
        if untouched {
            // Not kept for `$!` either: nothing in the body reads it or raises.
            self.f
                .block_mut(take_block)
                .insts
                .drain(take_at..take_at + 3);
        }
        if self.live {
            if !untouched {
                self.set_errinfo(prev);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::ExcRestore,
                    args: smallvec![saved],
                });
            }
            self.land(self.handlers.len());
        } else {
            self.push(Inst::Unreachable);
        }
        self.restore_raised(scope.arms, prev);
        (self.cur, self.vars, self.live) = after;
        v
    }

    // A loop header at the `begin`, for `retry` to jump back to.
    fn retry_header(&mut self, node: &Node<'pr>, ensured: bool) -> Retry {
        let mut assigned = Assigned(FxHashSet::default(), false, self.blk());
        assigned.visit(node);
        let header = self.f.new_block();
        let carried = self.carry(&assigned, header);
        let args = carried.iter().map(|&(_, v)| v).collect();
        self.push(Inst::Jump {
            target: header,
            args,
        });
        self.cur = header;
        Retry {
            header,
            carried,
            handlers: self.handlers.len() + usize::from(ensured),
        }
    }

    fn retry(&mut self) {
        let depth = self.retries.last().expect("checked `retry`").handlers;
        self.run_ensures(depth);
        if !self.live {
            return;
        }
        let r = self.retries.last().expect("checked above");
        let header = r.header;
        let args = (r.carried.iter())
            .map(|&(slot, _)| slot)
            .collect::<SmallVec<[usize; 4]>>()
            .into_iter()
            .map(|slot| self.carried(slot))
            .collect();
        self.push(Inst::Jump {
            target: header,
            args,
        });
        self.cur = self.f.new_block();
        self.live = false;
    }

    fn body(&mut self, body: Option<Node<'pr>>) -> Option<Value> {
        match body {
            Some(b) if b.as_begin_node().is_some() => self.expr(&b),
            b => self.statements(b.and_then(|b| b.as_statements_node())),
        }
    }

    fn value(&mut self, repr: Repr, inst: impl FnOnce(Value) -> Inst) -> Value {
        let dst = self.f.new_value(repr);
        self.push(inst(dst));
        dst
    }

    // Not IvarGet for the function pointer: ClosureGet carries
    // !invariant.group, which lets O3 devirtualize and inline the call.
    fn call_closure(
        &mut self,
        obj: Value,
        args: impl IntoIterator<Item = Value>,
        ret: Option<Repr>,
    ) -> Option<Value> {
        let offset = CLOSURE_FN;
        let callee = self.value(Repr::Raw, |dst| Inst::ClosureGet { dst, obj, offset });
        let dst = ret.map(|r| self.f.new_value(r));
        self.push(Inst::CallIndirect {
            dst,
            callee,
            args: args.into_iter().collect(),
        });
        dst
    }

    // Not one block per function: each raise names its own site.
    // Not shared inside a handler: what lands there takes the locals of
    // the raise.
    fn raise_block(&mut self, func: RuntimeFn, note: Option<Box<str>>) -> BlockId {
        let site = self.raise_site(note);
        let shared = !self.rescue || self.handlers.is_empty();
        if let Some(&b) = self.raises.get(&(func, site)).filter(|_| shared) {
            return b;
        }
        let b = self.f.new_block();
        let saved = std::mem::replace(&mut self.cur, b);
        let v = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
        self.push(Inst::CallRuntime {
            dst: None,
            func,
            args: smallvec![v],
        });
        self.push(Inst::Unreachable);
        self.cur = saved;
        self.f.cold.insert(b);
        if shared {
            self.raises.insert((func, site), b);
        }
        b
    }

    fn zero_div_block(&mut self) -> BlockId {
        self.raise_block(RuntimeFn::ZeroDivision, None)
    }

    // The arguments of a runtime call that may raise, then its site.
    fn sited(&mut self, mut args: Args) -> Args {
        let site = self.raise_site(None);
        args.push(self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site }));
        args
    }

    fn intern(&mut self, mut site: Site) -> SiteId {
        if site.frames.iter().any(|f| self.in_prelude(f)) {
            site.frames = self.prelude_frames(&site.frames).into();
        }
        if let Some(&id) = self.site_ids.get(&site) {
            return id;
        }
        let id = SiteId(self.f.sites.len() as u32);
        self.site_ids.insert(site.clone(), id);
        self.f.sites.push(site);
        id
    }

    fn line_of(&self, node: &Node<'pr>) -> u32 {
        self.src.line(message_start(node))
    }

    fn in_prelude(&self, frame: &SiteFrame) -> bool {
        frame.line >= self.src.prelude && *frame.file == *self.src.file
    }

    // Not the prelude's own frames: CRuby runs these Array methods in C, so
    // a backtrace shows one frame for the method, at its caller's line.
    fn prelude_frames(&self, frames: &[SiteFrame]) -> Vec<SiteFrame> {
        let mut out = Vec::with_capacity(frames.len());
        let mut i = 0;
        while i < frames.len() {
            if !self.in_prelude(&frames[i]) {
                out.push(frames[i].clone());
                i += 1;
                continue;
            }
            let end = (i..frames.len())
                .find(|&j| !self.in_prelude(&frames[j]))
                .unwrap_or(frames.len());
            let label = (frames[i..end].iter().rev())
                .find_map(|f| front::prelude_label(&f.label))
                .map_or_else(|| Arc::clone(&frames[end - 1].label), Arc::from);
            // Not a frame of its own when nothing is below it: the call's site
            // holds it, at the line of the call.
            let Some(caller) = frames.get(end) else {
                break;
            };
            let line = caller.line;
            out.push(SiteFrame {
                file: Arc::clone(&self.src.file),
                line,
                label,
            });
            i = end;
        }
        out
    }

    fn frames(&self, line: u32) -> Vec<SiteFrame> {
        let scope = &self.scope;
        let mut v = Vec::with_capacity(scope.outer.len() + 1);
        v.push(SiteFrame {
            file: Arc::clone(&self.src.file),
            line,
            label: scope.label(),
        });
        v.extend(scope.outer.iter().cloned());
        v
    }

    fn call_site(&mut self) -> SiteId {
        let mut frames: Vec<SiteFrame> = match &self.called_from {
            Some(frames) => frames.to_vec(),
            None => self.frames(self.src.line(self.at.offset)),
        };
        if let Some(label) = &self.core_call {
            let line = frames[0].line;
            let file = Arc::clone(&frames[0].file);
            let label = Arc::clone(label);
            frames.insert(0, SiteFrame { file, line, label });
        }
        let frames = frames.into();
        self.intern(Site { frames, note: None })
    }

    // Not only the scope's frames: a raise inside a core method shows that
    // method's frames too, at the same line.
    fn raise_site(&mut self, note: Option<Box<str>>) -> SiteId {
        let line = self.src.line(self.at.offset);
        let note = note.filter(|_| line < self.src.prelude);
        // Not the scope's frames in a thunk: it is no line of the program.
        if self.thunk {
            return self.intern(Site {
                frames: Box::default(),
                note,
            });
        }
        let mut frames: Vec<SiteFrame> = (self.at.labels.names().into_iter())
            .map(|label| SiteFrame {
                file: Arc::clone(&self.src.file),
                line,
                label,
            })
            .collect();
        frames.extend(self.frames(line));
        self.intern(Site {
            frames: frames.into(),
            note,
        })
    }

    // Not repeated within a block: the frame keeps the site until the next call.
    fn set_site(&mut self) {
        let site = self.call_site();
        if self.last_site == Some((self.cur, site)) {
            return;
        }
        self.last_site = Some((self.cur, site));
        self.push(Inst::SetSite { site });
    }

    // The frames between a block and the scope it is written in, when a core
    // iterator at `call` runs it.
    fn iterator_outer(&self, call: &Node<'pr>, labels: &[&str]) -> Arc<[SiteFrame]> {
        let line = self.line_of(call);
        let mut frames: Vec<SiteFrame> = (labels.iter())
            .map(|&label| SiteFrame {
                file: Arc::clone(&self.src.file),
                line,
                label: label.into(),
            })
            .collect();
        frames.extend(self.frames(line));
        frames.into()
    }

    // The scope of a block a core iterator at `call` runs, under the frames
    // CRuby shows for that iterator.
    fn block_scope(&self, call: &Node<'pr>, method: MethodId, range: bool) -> Scope {
        let labels: &[&str] = match (method, range) {
            (MethodId::INTEGER_TIMES, _) => &["Integer#times"],
            (MethodId::INTEGER_UPTO, _) => &["Integer#upto"],
            (MethodId::INTEGER_STEP, _) => &["Numeric#step"],
            (MethodId::ARRAY_EACH, _) => &["Array#each"],
            (MethodId::ARRAY_EACH_WITH_INDEX, _) => &["Array#each", "Enumerable#each_with_index"],
            (MethodId::ARRAY_MAP, false) => &["Array#map"],
            (MethodId::ARRAY_SELECT, false) => &["Array#select"],
            (MethodId::ARRAY_MAP, true) => &["Range#each", "Enumerable#map"],
            (MethodId::ARRAY_SELECT, true) => &["Range#each", "Enumerable#select"],
            (MethodId::HASH_EACH, _) => &["Hash#each"],
            (MethodId::HASH_EACH_KEY, _) => &["Hash#each_key"],
            (MethodId::HASH_EACH_VALUE, _) => &["Hash#each_value"],
            (MethodId::RANGE_EACH, _) => &["Range#each"],
            (MethodId::RANGE_STEP, _) => &["Range#step"],
            (MethodId::ARRAY_NEW, _) => &["Array#initialize", "Array.new"],
            (MethodId::FILE_OPEN_BLOCK, _) => &["IO.open"],
            (MethodId::IO_EACH_LINE, _) => &["IO#each_line"],
            _ => &[],
        };
        self.scope.block(self.iterator_outer(call, labels))
    }

    // Where a raise or call under `node` reports itself, for the nodes that
    // can raise or call; the rest keep the site of the node around them.
    fn at_of(&self, node: &Node<'pr>) -> Option<At<'a, 'pr>> {
        if node.as_yield_node().is_some()
            || node.as_super_node().is_some()
            || node.as_forwarding_super_node().is_some()
            || node.as_case_match_node().is_some()
            || node.as_match_required_node().is_some()
            || node.as_index_or_write_node().is_some()
        {
            return Some(At {
                offset: node.location().start(),
                labels: Labels::None,
            });
        }
        let op = |w: &'pr [u8]| Labels::Op(self.ty(node), w);
        let labels = if let Some(w) = node.as_local_variable_operator_write_node() {
            op(w.binary_operator().as_slice())
        } else if let Some(w) = node.as_instance_variable_operator_write_node() {
            op(w.binary_operator().as_slice())
        } else if let Some(w) = node.as_index_operator_write_node() {
            op(w.binary_operator().as_slice())
        } else if let Some(w) = node.as_call_operator_write_node() {
            op(w.binary_operator().as_slice())
        } else {
            let call = node.as_call_node()?;
            let resolved = self.table.calls.get(&NodeId::of(node));
            match resolved.map(|r| r.method) {
                Some(MethodId::ARRAY_NEW) => Labels::Fixed(&["Array#initialize", "Array.new"]),
                Some(MethodId::FILE_OPEN | MethodId::FILE_OPEN_BLOCK) => {
                    match call.name().as_slice() {
                        b"new" => Labels::Fixed(&["File#initialize", "IO.new"]),
                        _ => Labels::Fixed(&["File#initialize", "IO.open"]),
                    }
                }
                Some(MethodId::FILE_DELETE) => Labels::Fixed(&["File.delete"]),
                Some(MethodId::FIBER_RESUME) => Labels::Fixed(&["Fiber#resume"]),
                Some(MethodId::FIBER_YIELD) => Labels::Fixed(&["Fiber.yield"]),
                Some(MethodId::FIBER_NEW) => Labels::None,
                Some(MethodId::FILE_BINREAD) => Labels::Fixed(&["IO.binread"]),
                Some(MethodId::FILE_EXPAND_PATH) => Labels::Fixed(&["File.expand_path"]),
                Some(MethodId::FILE_BINWRITE) => Labels::Fixed(&["IO.binwrite"]),
                Some(MethodId::FILE_READABLE) => Labels::Fixed(&["File.readable?"]),
                Some(MethodId::FILE_BASENAME) => Labels::Fixed(&["File.basename"]),
                Some(MethodId::IO_WRITE) => match call.name().as_slice() {
                    b"puts" => Labels::Fixed(&["IO#write", "IO#puts"]),
                    _ => Labels::Fixed(&["IO#write", "IO#print"]),
                },
                Some(MethodId::IO_GETS) => Labels::Fixed(&["IO#gets"]),
                Some(MethodId::IO_EACH_LINE) => Labels::Fixed(&["IO#each_line"]),
                Some(MethodId::IO_CLOSE) => Labels::None,
                Some(MethodId::MATH) => {
                    let f = resolved.map_or(0, |r| r.overload >> 2);
                    Labels::Fixed(std::slice::from_ref(&front::MATH_LABELS[f as usize]))
                }
                Some(MethodId::PROCESS_CLOCK_GETTIME | MethodId::PROCESS_CLOCK_GETTIME_UNIT) => {
                    Labels::Fixed(&["Process.clock_gettime"])
                }
                // Not `String#<<`: CRuby runs it as an instruction, with no frame.
                // Not `Array#max` either: `[a, b].max` is `opt_newarray_send`.
                Some(
                    MethodId::ARRAY_SET
                    | MethodId::STREAM_WRITE
                    | MethodId::STRING_APPEND
                    | MethodId::ARRAY_LITERAL_MIN
                    | MethodId::ARRAY_LITERAL_MAX,
                )
                | None => Labels::None,
                Some(m) if self.shared.decl_of(m).is_some() => Labels::None,
                Some(_) => match call.receiver() {
                    Some(r) => Labels::Op(self.used_ty(&r), call.name().as_slice()),
                    None => Labels::None,
                },
            }
        };
        Some(At {
            offset: message_start(node),
            labels,
        })
    }

    // What error_highlight shows under an ArgumentError: the call's
    // arguments, when they sit on one line.
    fn args_note(&self, node: &Node<'pr>) -> Option<Box<str>> {
        let args = node.as_call_node()?.arguments()?.arguments();
        let (first, last) = (args.iter().next()?, args.iter().last()?);
        let (start, end) = (first.location().start(), last.location().end());
        self.src.highlight(start, end)
    }

    fn node_value(&mut self, node: &Node<'pr>, inst: impl FnOnce(Value) -> Inst) -> Value {
        let repr = self.ty(node).repr();
        self.value(repr, inst)
    }

    // Not `value`: a slot holds a tuple boxed, and the value is its registers.
    fn slot_value(&mut self, ty: &Ty, inst: impl FnOnce(Value) -> Inst) -> Value {
        let v = self.value(ty.repr(), inst);
        self.slot_read(v, ty)
    }

    fn ty(&self, node: &Node<'pr>) -> &'a Ty {
        if let Some(paren) = node.as_parentheses_node() {
            return self.ty(&front::last(&paren).expect("validated parentheses"));
        }
        &self.table.node_types[&NodeId::of(node)]
    }

    // Not `ty`: a `T?` checked for nil where it is used is a `T` there.
    fn used_ty(&self, node: &Node<'pr>) -> &'a Ty {
        match self.table.nil_checks.get(&NodeId::of(node)) {
            Some((t, _)) => t,
            None => self.ty(node),
        }
    }

    fn var(&mut self, name: &[u8], ty: &Ty) -> Option<Value> {
        match self.index.get(name).map(|&i| self.vars[i]) {
            Some(Var::Val(v)) => Some(v),
            Some(Var::Nil) => None,
            Some(Var::Cell(obj)) => {
                let repr = ty.value_repr()?;
                Some(self.load_flat(obj, CELL_SLOT, repr))
            }
            _ => unreachable!("checked local is assigned"),
        }
    }

    // Not boxed: a tuple in a cell takes one word per element.
    fn load_flat(&mut self, obj: Value, offset: u32, repr: Repr) -> Value {
        let Repr::Tuple(t) = repr else {
            return self.value(repr, |dst| Inst::IvarGet { dst, obj, offset });
        };
        let mut at = offset;
        let vals: Args = (t.fields().iter())
            .map(|&r| {
                let v = self.load_flat(obj, at, r);
                at += 8 * flat_len(r);
                v
            })
            .collect();
        self.value(repr, |dst| Inst::TupleMake { dst, vals })
    }

    fn store_flat(&mut self, obj: Value, offset: u32, val: Value) {
        let repr = self.f.repr(val);
        let Repr::Tuple(t) = repr else {
            self.push(Inst::IvarSet { obj, offset, val });
            return;
        };
        let mut at = offset;
        for (i, &r) in t.fields().iter().enumerate() {
            let x = self.value(r, |dst| Inst::TupleGet {
                dst,
                tuple: val,
                index: i as u32,
            });
            self.store_flat(obj, at, x);
            at += 8 * flat_len(r);
        }
    }

    // Not left to the first write: a lambda may capture the cell before it.
    fn open_cells(&mut self, scope: NodeId) {
        let table = self.table;
        let Some(cells) = table.cells.get(&scope) else {
            return;
        };
        let traced: Arc<[u32]> = Arc::from([0]);
        let untraced: Arc<[u32]> = Arc::from([]);
        for (name, ty) in cells {
            let (pointers, words) = match ty.value_repr() {
                Some(Repr::Ptr | Repr::Tagged) => (Arc::clone(&traced), 1),
                // Not boxed: a tuple's elements sit in the cell, one word each.
                Some(r @ Repr::Tuple(_)) => {
                    let words = flat_words(r);
                    let pointers = (0..).zip(&words).filter(|(_, w)| w.pointers() > 0);
                    (pointers.map(|(i, _)| i).collect(), words.len() as i64)
                }
                _ => (Arc::clone(&untraced), 1),
            };
            let size = i64::from(CELL_SLOT) + 8 * words;
            let size = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: size });
            let class = i64::from(pleon_abi::CLASS_CELL);
            let class = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: class });
            let class_desc = self.value(Repr::Raw, |dst| Inst::ConstClass { dst, pointers });
            let cell = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::Alloc,
                args: smallvec![size, class, class_desc],
            });
            let i = self.vars.len();
            self.index.insert(name[..].into(), i);
            self.vars.push(Var::Cell(cell));
        }
    }

    fn set_var(&mut self, name: &[u8], v: Option<Value>) {
        if let Some(&Var::Cell(obj)) = self.index.get(name).and_then(|&i| self.vars.get(i)) {
            if let Some(val) = v {
                self.store_flat(obj, CELL_SLOT, val);
            }
            return;
        }
        let i = match self.index.get(name) {
            Some(&i) => i,
            None => {
                // Not `index.len()`: a block's locals leave the index but keep
                // their slots. Not `vars.len()` alone: a join keeps only the
                // slots every arm has, and a local from one arm keeps its own.
                let next = self
                    .index
                    .values()
                    .map(|&i| i + 1)
                    .fold(self.vars.len(), usize::max);
                self.index.insert(name.into(), next);
                next
            }
        };
        if self.vars.len() <= i {
            self.vars.resize(i + 1, Var::Unset);
        }
        self.vars[i] = Var::of(v);
    }

    fn expr(&mut self, node: &Node<'pr>) -> Option<Value> {
        let outer = self.at;
        if let Some(at) = self.at_of(node) {
            self.at = at;
        }
        let mut v = self.expr_inner(node);
        self.at = outer;
        if let Some(raw) = v.filter(|&v| self.f.repr(v) == Repr::I64) {
            if *self.ty(node) == Ty::Int {
                v = Some(self.int_tag(raw));
            }
        }
        let table = self.table;
        let id = NodeId::of(node);
        if let Some((narrow, nil)) = table.nil_checks.get(&id) {
            v = self.nil_checked(v, self.ty(node), narrow, nil);
        }
        match table.coercions.get(&id) {
            Some(to) => self.coerce(v, self.used_ty(node), to),
            None => v,
        }
    }

    fn nil_checked(
        &mut self,
        v: Option<Value>,
        wide: &Ty,
        narrow: &Ty,
        nil: &(usize, Cow<'static, str>),
    ) -> Option<Value> {
        let val = v.expect("a nilable value");
        let is_nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val });
        let (t, e) = self.split(is_nil);
        self.f.cold.insert(t);
        self.cur = t;
        self.raise_message(nil);
        self.push(Inst::Unreachable);
        self.cur = e;
        self.unbox(v, wide, narrow)
    }

    // Widens a value to a union that holds its type.
    fn coerce(&mut self, v: Option<Value>, from: &Ty, to: &Ty) -> Option<Value> {
        let from_repr = from.value_repr();
        if from_repr.is_some() && from_repr == to.value_repr() {
            return v;
        }
        let v = v.map(|v| self.slot_word(v, from));
        self.coerce_slot(v, from, to)
    }

    // Not `coerce`: the value is a slot's word, where a tuple is already boxed.
    fn coerce_slot(&mut self, v: Option<Value>, from: &Ty, to: &Ty) -> Option<Value> {
        let from_repr = from.value_repr();
        if from_repr.is_some() && from_repr == to.value_repr() {
            return v.map(|v| self.slot_read(v, from));
        }
        let repr = to.repr();
        let from = match (v, from_repr.map(|_| from.repr())) {
            (Some(v), Some(r)) if r == repr => return Some(v),
            (Some(v), Some(r)) => (v, r),
            _ => return Some(self.value(repr, |dst| Inst::ConstNil { dst })),
        };
        let (val, repr) = from;
        let from = Boxed::of(repr).expect("`types::union` admits only boxable members");
        Some(self.value(Repr::Tagged, |dst| Inst::Box { dst, val, from }))
    }

    // Narrows a value to a member, or a smaller union, that it is known to hold.
    fn unbox(&mut self, v: Option<Value>, wide: &Ty, narrow: &Ty) -> Option<Value> {
        let value = narrow.value_repr()?;
        let v = v.expect("a union has a run-time value");
        if wide.value_repr() == Some(value) {
            return Some(v);
        }
        let to = narrow.repr();
        if wide.repr() == to {
            return Some(self.slot_read(v, narrow));
        }
        let boxed = Boxed::of(to).expect("`types::union` admits only boxable members");
        let v = self.value(to, |dst| Inst::Unbox {
            dst,
            val: v,
            to: boxed,
        });
        Some(self.slot_read(v, narrow))
    }

    fn narrowed_read(
        &mut self,
        node: &Node<'pr>,
        v: Option<Value>,
        wide: &Ty,
        narrow: &Ty,
    ) -> Option<Value> {
        let table = self.table;
        if let Some(recheck) = table.rechecks.get(&NodeId::of(node)) {
            let val = v.expect("a union has a run-time value");
            self.recheck(node, val, wide, recheck);
        }
        self.unbox(v, wide, narrow)
    }

    fn recheck(&mut self, node: &Node<'pr>, val: Value, wide: &Ty, recheck: &check::Recheck) {
        use check::Accept;
        let called = (node.as_instance_variable_operator_write_node())
            .map(|w| w.binary_operator())
            .or_else(|| {
                let w = node.as_local_variable_operator_write_node()?;
                Some(w.binary_operator())
            })
            .map(|op| String::from_utf8_lossy(op.as_slice()).into_owned())
            .or_else(|| {
                let name = self.table.ivar_receivers.get(&NodeId::of(node))?;
                Some(name.to_string())
            });
        let check::Recheck { name, ty, accepts } = recheck;
        let message = |nil: bool| {
            let (kind, msg) = match (&called, nil) {
                (Some(m), true) => (
                    pleon_abi::exc::KIND_NO_METHOD,
                    format!("undefined method '{m}' for nil"),
                ),
                (Some(m), false) => (
                    pleon_abi::exc::KIND_NO_METHOD,
                    format!("undefined method '{m}' for a value that is not {ty}"),
                ),
                (None, true) => (
                    pleon_abi::exc::KIND_TYPE,
                    format!("`{name}` is nil, not {ty}"),
                ),
                (None, false) => (
                    pleon_abi::exc::KIND_TYPE,
                    format!("`{name}` is no longer {ty}"),
                ),
            };
            (kind, Cow::Owned(msg))
        };
        let nil_passes = accepts.iter().any(|a| matches!(a, Accept::Nil));
        if wide.has_nil() && !nil_passes {
            let (kind, msg) = message(true);
            let raise = self.raise_message_block(kind, msg);
            let is_nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val });
            self.branch_to(is_nil, raise);
        }
        if matches!(accepts[..], [Accept::NotNil]) {
            return;
        }
        // Not a test for Float: only `Integer | Float` and nil hold one.
        if accepts.iter().any(|a| matches!(a, Accept::Float)) {
            if !accepts.iter().any(|a| matches!(a, Accept::Int)) {
                let (kind, msg) = message(false);
                let raise = self.raise_message_block(kind, msg);
                let int = self.passes(val, Test::Int);
                self.branch_to(int, raise);
            }
            return;
        }
        let ok = self.f.new_block();
        for accept in accepts.iter() {
            let passes = match accept {
                Accept::Nil => self.value(Repr::I8, |dst| Inst::IsNil { dst, val }),
                Accept::Symbol(symbol) => self.is_symbol(val, symbol),
                Accept::Int => self.passes(val, Test::Int),
                Accept::Bool => self.passes(val, Test::Bool),
                &Accept::Class(lo, hi) => self.passes(val, Test::Class(lo, hi)),
                Accept::NotNil | Accept::Float => unreachable!("tested above"),
            };
            let next = self.f.new_block();
            self.push(Inst::Branch {
                cond: passes,
                then_: Box::new((ok, smallvec![])),
                else_: Box::new((next, smallvec![])),
            });
            self.cur = next;
        }
        self.f.cold.insert(self.cur);
        self.raise_message(&message(false));
        self.push(Inst::Unreachable);
        self.cur = ok;
    }

    fn passes(&mut self, val: Value, test: Test) -> Value {
        self.value(Repr::I8, |dst| Inst::Test { dst, val, test })
    }

    fn is_symbol(&mut self, val: Value, symbol: &str) -> Value {
        let a = match self.f.repr(val) {
            Repr::Ptr => val,
            // Not a class test first: no other word equals a Symbol's address.
            _ => {
                let to = Boxed::Ptr;
                self.value(Repr::Ptr, |dst| Inst::Unbox { dst, val, to })
            }
        };
        let name = symbol.as_bytes().into();
        let b = self.value(Repr::Ptr, |dst| Inst::ConstSym { dst, name });
        self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Eq,
            a,
            b,
        })
    }

    // A condition as bool: nil and false are false.
    fn cond(&mut self, node: &Node<'pr>) -> Value {
        if let Some(inner) = node.as_parentheses_node().and_then(|p| front::inner(&p)) {
            return self.cond(&inner);
        }
        if let Some(n) = node.as_and_node() {
            return self.logical(&n.left(), &n.right(), true);
        }
        if let Some(n) = node.as_or_node() {
            return self.logical(&n.left(), &n.right(), false);
        }
        if let Some(operand) = front::negated(node) {
            let a = self.cond(&operand);
            return self.value(Repr::I8, |dst| Inst::BNot { dst, a });
        }
        if node.as_defined_node().is_some() {
            let val = self.table.defined_consts.contains(&NodeId::of(node));
            return self.value(Repr::I8, |dst| Inst::ConstBool { dst, val });
        }
        let v = self.expr(node);
        match (self.ty(node), v) {
            (Ty::Bool, Some(v)) => v,
            (_, Some(val)) => self.value(Repr::I8, |dst| Inst::Test {
                dst,
                val,
                test: Test::Truthy,
            }),
            (_, None) => self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
        }
    }

    fn expr_inner(&mut self, node: &Node<'pr>) -> Option<Value> {
        if !self.table.frozen_calls.is_empty()
            && self.table.frozen_calls.contains(&NodeId::of(node))
        {
            let call = node.as_call_node().expect("checked `freeze` call");
            return self.expr(&call.receiver().expect("checked receiver"));
        }
        if let Some((class, size)) = self.table.singletons.get(&NodeId::of(node)) {
            return Some(self.meta(class, *size));
        }
        if let Some((id, name)) = self.table.class_values.get(&NodeId::of(node)) {
            let val = i64::from(*id);
            let v = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
            self.class_consts.insert(v, name);
            return Some(v);
        }
        if let Some(int) = node.as_integer_node() {
            let fits = front::integer_value(&int)
                .filter(|n| (pleon_abi::FIXNUM_MIN..=pleon_abi::FIXNUM_MAX).contains(n));
            if fits.is_none() {
                return Some(self.big_literal(&int));
            }
            let val = front::integer_value(&int).expect("validated literal");
            return Some(self.tagged_int(val));
        }
        if let Some(float) = node.as_float_node() {
            let val = float.value();
            return Some(self.node_value(node, |dst| Inst::ConstFloat { dst, val }));
        }
        if let Some(val) = front::math_const(node) {
            return Some(self.node_value(node, |dst| Inst::ConstFloat { dst, val }));
        }
        if node.as_true_node().is_some() || node.as_false_node().is_some() {
            let val = node.as_true_node().is_some();
            return Some(self.node_value(node, |dst| Inst::ConstBool { dst, val }));
        }
        if node.as_nil_node().is_some() {
            return None;
        }
        if node.as_call_node().is_some()
            && self.table.dir_calls.contains(&NodeId::of(node))
            && let Some(dir) = &self.table.dir
        {
            let val = Box::from(&**dir);
            let lit = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                dst,
                val,
                binary: false,
            });
            return Some(self.str_lit(lit));
        }
        if node.as_defined_node().is_some() {
            if !self.table.defined_consts.contains(&NodeId::of(node)) {
                return None;
            }
            let lit = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                dst,
                val: b"constant"[..].into(),
                binary: false,
            });
            return Some(lit);
        }
        if let Some(string) = node.as_string_node() {
            let val = string.unescaped().into();
            let lit = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                dst,
                val,
                binary: false,
            });
            return Some(match string.is_frozen() {
                true => lit,
                false => self.str_lit(lit),
            });
        }
        if let Some(sym) = node.as_symbol_node() {
            let name = sym.unescaped().into();
            return Some(self.value(Repr::Ptr, |dst| Inst::ConstSym { dst, name }));
        }
        if let Some(string) = node.as_interpolated_string_node() {
            return Some(self.interpolate(&string));
        }
        if let Some(paren) = node.as_parentheses_node() {
            return match front::inner(&paren) {
                Some(inner) => self.expr(&inner),
                None => self.statements(paren.body().and_then(|b| b.as_statements_node())),
            };
        }
        if node.as_constant_read_node().is_some()
            && self.table.argv_reads.contains(&NodeId::of(node))
        {
            return Some(self.node_value(node, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::Argv,
                args: smallvec![],
            }));
        }
        // Not the target's number here: the runtime, built for the target,
        // maps pleon's clock to it, so the MIR is the same on every target.
        if let Some(val) = front::process_clock(node) {
            let clock = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
            return Some(self.value(Repr::I64, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::ClockId,
                args: smallvec![clock],
            }));
        }
        if !self.table.literal_consts.is_empty()
            && (front::is_constant_ref(node) || node.as_call_node().is_some())
            && let Some(&lit) = self.table.literal_consts.get(&NodeId::of(node))
        {
            return Some(match lit {
                check::Literal::Int(val) => self.tagged_int(val),
                check::Literal::Float(val) => {
                    self.node_value(node, |dst| Inst::ConstFloat { dst, val })
                }
                check::Literal::Bool(val) => {
                    self.node_value(node, |dst| Inst::ConstBool { dst, val })
                }
            });
        }
        if front::is_constant_ref(node)
            && let Some((name, ty)) = self.table.typed_consts.get(&NodeId::of(node))
        {
            return self.const_slot_get(name, ty);
        }
        if front::is_constant_ref(node)
            && let Some(name) = self.table.class_consts.get(&NodeId::of(node))
        {
            return Some(self.const_get(name.as_bytes(), false));
        }
        if let Some(r) = node.as_constant_read_node()
            && self.table.global_consts.contains(&NodeId::of(node))
        {
            let name = r.name().as_slice();
            if !self.table.unset_consts.contains(&NodeId::of(node)) {
                return Some(self.const_get(name, false));
            }
            let display = String::from_utf8_lossy(name);
            let msg = match self.scope.cref() {
                Some(cref) => format!("uninitialized constant {cref}::{display}"),
                None => format!("uninitialized constant {display}"),
            };
            return self.unset_const_read(node, name, msg);
        }
        let read = (node.as_local_variable_read_node().map(|r| r.name()))
            .or_else(|| node.as_constant_read_node().map(|r| r.name()));
        if let Some(name) = read {
            let table = self.table;
            let narrowed = table.narrowed.get(&NodeId::of(node));
            let declared = narrowed.map_or_else(|| self.ty(node), |(wide, _)| wide);
            let v = self.var(name.as_slice(), declared);
            return match narrowed {
                Some((wide, narrow)) => self.narrowed_read(node, v, wide, narrow),
                None => v,
            };
        }
        if let Some(w) = node.as_local_variable_write_node() {
            let v = self.expr(&w.value());
            let name = w.name().as_slice();
            self.set_var(name, v);
            if self.table.fact_writes.contains(&NodeId::of(node)) {
                let slot = self.index[name];
                if !self.fact_slots.contains(&slot) {
                    self.fact_slots.push(slot);
                }
            }
            return v;
        }
        if let Some(w) = node.as_multi_write_node() {
            return self.multi_write(&w);
        }
        if let Some(&v) = (!self.preset.is_empty())
            .then(|| self.preset.get(&NodeId::of(node)))
            .flatten()
        {
            return v;
        }
        if let Some(w) = node.as_constant_write_node() {
            let v = self.expr(&w.value());
            self.set_var(w.name().as_slice(), v);
            if let Some(val) = v
                && self.table.global_consts.contains(&NodeId::of(node))
            {
                self.fill_const_slot(w.name().as_slice(), val);
            }
            return v;
        }
        if let Some(w) = node.as_local_variable_operator_write_node() {
            let name = w.name().as_slice();
            let table = self.table;
            let narrowed = table.narrowed.get(&NodeId::of(node));
            let declared = narrowed.map_or_else(|| self.ty(node), |(wide, _)| wide);
            let var = self.var(name, declared);
            let recv = match narrowed {
                Some((wide, narrow)) => self.narrowed_read(node, var, wide, narrow),
                None => var,
            }
            .expect("checked Integer local");
            let arg = self.expr(&w.value());
            let v = self.call_resolved(node, smallvec![recv], &[arg]);
            let stored = match table.widened.get(&NodeId::of(node)) {
                Some(to) => self.coerce(v, self.ty(node), to),
                None => v,
            };
            self.set_var(name, stored);
            return v;
        }
        if let Some(g) = node
            .as_global_variable_read_node()
            .filter(|g| g.name().as_slice() != b"$!")
        {
            let name = self.gvar_name(g.name().as_slice());
            let repr = self.ty(node).value_repr().expect("a global holds a value");
            return Some(self.value(repr, |dst| Inst::GvarGet {
                dst,
                name,
                constant: false,
            }));
        }
        if let Some(w) = node.as_global_variable_write_node() {
            let v = self.expr(&w.value());
            let table = self.table;
            let held = &table.gvar_writes[&NodeId::of(node)];
            let name = Arc::from(String::from_utf8_lossy(w.name().as_slice()));
            let val = self.coerce(v, self.ty(node), held);
            self.push(Inst::GvarSet {
                name,
                val: val.expect("a global holds a value"),
            });
            return v;
        }
        if node.as_global_variable_read_node().is_some() {
            self.exc_touches += 1;
            return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::ErrinfoGet,
                args: Args::new(),
            }));
        }
        if node.as_instance_variable_read_node().is_some() {
            return self.ivar_get(node);
        }
        if let Some(w) = node.as_instance_variable_write_node() {
            let v = self.expr(&w.value());
            self.ivar_set(node, v, self.ty(&w.value()));
            // Not the stored word for the inner write of `@a = @b = nil`: the
            // node is nil itself.
            return v.filter(|_| *self.ty(node) != Ty::Nil);
        }
        if let Some(w) = node.as_index_operator_write_node() {
            return self.index_operator_write(node, &w);
        }
        if let Some(w) = node.as_instance_variable_operator_write_node() {
            let table = self.table;
            let recv = match table.op_write_nils.get(&NodeId::of(node)) {
                Some((wide, nil)) => {
                    let v = self.ivar_get_as(node, wide);
                    self.nil_checked(v, wide, &check::without_nil(wide), nil)
                }
                None => self.ivar_get(node),
            }
            .expect("checked Integer ivar");
            let arg = self.expr(&w.value());
            let v = self.call_resolved(node, smallvec![recv], &[arg]);
            let table = self.table;
            let stored = match table.widened.get(&NodeId::of(node)) {
                Some(to) => self.coerce(v, self.ty(node), to),
                None => v,
            };
            self.ivar_set(node, stored, &Ty::Int);
            return v;
        }
        if let Some(w) = node.as_call_operator_write_node() {
            let recv = w.receiver().expect("checked receiver");
            let obj = self.expr(&recv).expect("an object");
            if let Some(op_write) = self.table.method_op_writes.get(&NodeId::of(node)) {
                let MethodOpWrite {
                    methods: [get, set],
                    slots: [get_slot, set_slot],
                    ref stored,
                } = *op_write;
                let shared = self.shared;
                let decl = |m| shared.decl_of(m).expect("a user method");
                let cur = self.dispatch(&decl(get).sig.ret, get, get_slot, &[obj]);
                let arg = self.expr(&w.value());
                let v = self.call_resolved(node, smallvec![cur.expect("checked value")], &[arg]);
                let val = match stored {
                    Some(to) => self.coerce(v, self.ty(node), to),
                    None => v,
                };
                let val = val.expect("checked value");
                self.dispatch(&decl(set).sig.ret, set, set_slot, &[obj, val]);
                return v;
            }
            let (offset, ref ty) = self.table.attr_op_writes[&NodeId::of(node)];
            let class = match self.ty(&recv) {
                Ty::Instance(c, _) => Some(*c),
                _ => None,
            };
            let cur = self.ivar_word(class, obj, offset, ty, || {
                let name = format!("@{}", String::from_utf8_lossy(w.read_name().as_slice()));
                let op = String::from_utf8_lossy(w.binary_operator().as_slice()).into();
                (name, Some(op))
            });
            let arg = self.expr(&w.value());
            let v = self.call_resolved(node, smallvec![cur], &[arg]);
            let val = self.slot_word(v.expect("checked value"), ty);
            self.push(Inst::IvarSet { obj, offset, val });
            return v;
        }
        if let Some(w) = node.as_instance_variable_or_write_node() {
            let table = self.table;
            let OrWriteTys {
                read: read_ty,
                slot,
            } = &table.or_writes[&NodeId::of(node)];
            let read = self.ivar_get_as(node, read_ty);
            return self.or_write(node, read, (read_ty, slot), &w.value(), |cx, v| {
                cx.ivar_set(node, Some(v), slot);
            });
        }
        if let Some(w) = node.as_index_or_write_node() {
            return self.index_or_write(node, &w);
        }
        if node.as_self_node().is_some() {
            return self.self_val;
        }
        if let Some(n) = node.as_or_node()
            && let Some((wide, joined)) = self.table.or_values.get(&NodeId::of(node))
        {
            return self.or_value(&n, wide, joined);
        }
        if let Some(n) = node.as_and_node()
            && let Some(joined) = self.table.and_values.get(&NodeId::of(node))
        {
            return self.and_value(&n, joined);
        }
        if node.as_and_node().is_some() || node.as_or_node().is_some() {
            return Some(self.cond(node));
        }
        if let Some(n) = node.as_if_node() {
            let otherwise = n.subsequent();
            // Not `expr`: a negated test has no call to lower.
            if self.table.dead_thens.contains(&NodeId::of(node)) {
                self.cond(&n.predicate());
                return self.side(otherwise);
            }
            if self.table.dead_elses.contains(&NodeId::of(node)) {
                self.cond(&n.predicate());
                return self.statements(n.statements());
            }
            let then_ = n.statements().map(|s| s.as_node());
            return self.branches(node, &n.predicate(), then_, otherwise);
        }
        if let Some(n) = node.as_case_match_node() {
            return self.case_in(node, &n);
        }
        if let Some(n) = node.as_match_required_node() {
            return self.match_one(&n.value(), &n.pattern(), true);
        }
        if let Some(n) = node.as_match_predicate_node() {
            return self.match_one(&n.value(), &n.pattern(), false);
        }
        if let Some(n) = node.as_case_node() {
            let subject = n.predicate().map(|p| (self.expr(&p), self.ty(&p)));
            let whens: SmallVec<[WhenNode<'pr>; 4]> = (n.conditions().iter())
                .map(|w| w.as_when_node().expect("validated `when`"))
                .collect();
            let table = self.table;
            let mut nil = None;
            let guard =
                whens
                    .iter()
                    .flat_map(|w| w.conditions().iter())
                    .try_fold(None, |first, c| {
                        table
                            .when_guards
                            .get(&NodeId::of(&c))
                            .map(|(_, inner)| first.or(Some(inner)))
                    });
            let subject = match (subject, guard.flatten()) {
                (Some((Some(a), ty)), Some(inner)) if ty.has_nil() => {
                    // Not a test per `when`: one nil check, whose nil path goes to the `else`.
                    let is_nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: a });
                    let (t, e) = self.split(is_nil);
                    let before = self.vars.clone();
                    self.cur = t;
                    nil = Some(self.arm(None, before));
                    self.cur = e;
                    let a = self.unbox(Some(a), ty, inner);
                    Some((a, inner))
                }
                (subject, _) => subject,
            };
            return self.when_arms(node, subject, &whens, n.else_clause().as_ref(), nil);
        }
        if let Some(n) = node.as_unless_node() {
            let id = NodeId::of(node);
            if self.table.dead_thens.contains(&id) {
                self.cond(&n.predicate());
                return self.statements(n.statements());
            }
            if self.table.dead_elses.contains(&id) {
                self.cond(&n.predicate());
                return self.statements(n.else_clause().and_then(|e| e.statements()));
            }
            let then_ = n.else_clause().map(|e| e.as_node());
            let else_ = n.statements().map(|s| s.as_node());
            return self.branches(node, &n.predicate(), then_, else_);
        }
        if let Some(n) = node.as_while_node() {
            self.nil_lifted(node);
            self.loop_(&n.predicate(), n.statements(), true, n.is_begin_modifier());
            return None;
        }
        if let Some(n) = node.as_until_node() {
            self.nil_lifted(node);
            self.loop_(&n.predicate(), n.statements(), false, n.is_begin_modifier());
            return None;
        }
        if let Some(begin) = node.as_begin_node() {
            return self.begin_(node, &begin);
        }
        if let Some(n) = node.as_rescue_modifier_node() {
            return self.rescue_modifier(node, &n);
        }
        if node.as_retry_node().is_some() {
            self.retry();
            return None;
        }
        if let Some(ret) = node.as_return_node() {
            self.return_(&ret);
            return None;
        }
        if node.as_next_node().is_some() || node.as_break_node().is_some() {
            self.jump(node);
            return None;
        }
        if let Some(y) = node.as_yield_node() {
            let args = y.arguments().map(|a| a.arguments());
            let vals: SmallVec<[Option<Value>; 2]> = args
                .iter()
                .flat_map(|a| a.iter())
                .map(|a| self.expr(&a))
                .collect();
            let repr = self.ty(node).value_repr();
            let v = self.yield_(&vals, repr);
            return v.filter(|_| repr.is_some());
        }
        if let Some(array) = node.as_array_node() {
            return Some(self.array(node, &array));
        }
        if let Some(hash) = node.as_hash_node() {
            return Some(self.hash(node, &hash));
        }
        if node.as_super_node().is_some() || node.as_forwarding_super_node().is_some() {
            return self.super_(node);
        }
        if node.as_range_node().is_some() {
            let parts = self.range_parts(node);
            return Some(self.range_object(parts));
        }
        if node.as_lambda_node().is_some() {
            return Some(self.closure(node));
        }
        let call = node.as_call_node().expect("validated expression");
        if self.blk().is_some_and(|b| front::block_call(&call, b)) {
            let vals: SmallVec<[Option<Value>; 2]> =
                front::arg_values(&call).map(|a| self.expr(&a)).collect();
            let repr = self.ty(node).value_repr();
            let v = self.yield_(&vals, repr);
            return v.filter(|_| repr.is_some());
        }
        let mut operands = Args::new();
        let id = NodeId::of(node);
        if self.table.lambda_index.contains_key(&id) {
            let recv = call.receiver().map(|r| self.expr(&r).expect("an object"));
            return Some(self.closure_on(node, recv));
        }
        let raise = front::is_raise(&call)
            .then(|| self.table.raises.get(&id))
            .flatten();
        if let Some(raise) = raise {
            return self.raise_(node, &call, raise);
        }
        if let Some(exit) = front::exit_call(&call) {
            return self.exit_(&call, exit);
        }
        if self.table.p_inspects.contains(&id) {
            let arg = front::arg_values(&call).next().expect("checked `p x`");
            let x = self.expr(&arg);
            let s = self.call_resolved(node, x.into_iter().collect(), &[]);
            let s = s.expect("checked `inspect` gives a String");
            self.push(Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsStr,
                args: smallvec![s],
            });
            return x;
        }
        let res = self.table.calls.get(&id);
        if res.map(|r| r.method) == Some(MethodId::ARRAY_NEW) {
            return self.array_new(node, &call);
        }
        if res.map(|r| r.method) == Some(MethodId::EXCEPTION_FULL_MESSAGE) {
            return Some(self.full_message(&call));
        }
        if let Some(m @ (MethodId::FIBER_NEW | MethodId::FIBER_RESUME | MethodId::FIBER_YIELD)) =
            res.map(|r| r.method)
        {
            return self.fiber(&call, m);
        }
        let receiver = call.receiver();
        let new = receiver
            .as_ref()
            .filter(|r| front::is_constant_ref(r))
            .and_then(|_| self.table.news.get(&id).cloned());
        if let Some(new) = new {
            let vals: SmallVec<[Option<Value>; 4]> =
                front::arg_values(&call).map(|n| self.expr(&n)).collect();
            self.pass(node, new.init, &vals, &mut operands);
            return Some(self.new_(new, operands));
        }
        let res = res.expect("resolved call");
        if matches!(
            res.method,
            MethodId::ARRAY_LITERAL_MIN | MethodId::ARRAY_LITERAL_MAX
        ) {
            return Some(self.extreme(node, &call, res.method == MethodId::ARRAY_LITERAL_MAX));
        }
        if res.method == MethodId::INTEGER_BIT_RANGE {
            return Some(self.int_bit_range(&call));
        }
        if res.method == MethodId::ARRAY_SET
            && let Some(v) = self.array_update(&call)
        {
            return v;
        }
        if let Some(r) = receiver
            .as_ref()
            .filter(|r| is_range_method(res.method) && matches!(self.ty(r), Ty::Range(_)))
        {
            let parts = self.range_parts(r);
            let args: Args = front::arg_values(&call)
                .map(|n| self.expr(&n).expect("checked Integer argument"))
                .collect();
            return match self.block_of(&call) {
                Some(block) => self.range_iterate(node, res.method, parts, &args, &block),
                None => Some(self.range_call(res.method, parts, &args)),
            };
        }
        if res.method == MethodId::KERNEL_INTEGER
            && receiver.is_none()
            && let Some(arg) = front::arg_values(&call).next()
            && let arg = unparenthesized(arg)
            && let Some(or) = arg.as_or_node()
            && let Some((wide, _)) = self.table.or_values.get(&NodeId::of(&arg))
        {
            return Some(self.integer_of_or(&or, wide));
        }
        if res.method == MethodId::KERNEL_PRINTF {
            self.printf(&call);
            return None;
        }
        if let Some(arms) = self.table.sends.get(&id) {
            return self.send(node, &call, arms);
        }
        let class_method = self.shared.in_class(res.method);
        let mut range_ends = None;
        let recv = match receiver {
            Some(_) if front::math_fn(&call).is_some() => None,
            Some(_)
                if front::is_clock_gettime(&call)
                    || front::stream_write(&call).is_some()
                    || front::file_call(&call).is_some() =>
            {
                None
            }
            Some(r) if self.table.union_iters.contains(&id) => {
                let v = self.expr(&r).expect("a union has a run-time value");
                Some(self.union_to_array(v, self.ty(&r)))
            }
            // Not a Range object: the def takes its first and inclusive last Integer.
            Some(r)
                if self.table.prelude_calls.contains(&id)
                    && matches!(self.ty(&r), Ty::Range(_)) =>
            {
                let parts = self.range_parts(&r);
                range_ends = Some([parts.first, parts.max]);
                None
            }
            Some(r) if let Some(tuple) = self.table.tuple_arrays.get(&id) => {
                let v = self.expr(&r).expect("a tuple has a run-time value");
                let Ty::Array(elem) = self.ty(&r) else {
                    unreachable!("checked as an Array of the tuple's elements")
                };
                let Ty::Tuple(ts) = tuple else {
                    unreachable!("a tuple receiver")
                };
                Some(self.tuple_to_array(v, ts, elem))
            }
            Some(r) => self.expr(&r),
            None if class_method => Some(self.self_val.expect("checked call inside a class")),
            None => None,
        };
        // Not an error on `None`: nil arguments have no run-time value.
        // Not the class of `is_a?`: it is a name, not a value.
        let class_arg = front::is_a_class(&call).is_some();
        let range = self.table.prelude_calls.contains(&id) && call.name().as_slice() == b"[]";
        let mut vals: SmallVec<[Option<Value>; 4]> = front::arg_values(&call)
            .filter(|_| !class_arg)
            .flat_map(|n| match range {
                // Not a Range object: the def takes its endpoints, left then right.
                true => front::range_index_args(n),
                false => smallvec::smallvec![n],
            })
            .map(|n| self.expr(&n))
            .collect();
        // Not a receiver: a prelude def takes the Array as its first argument.
        let recv = match self.table.prelude_calls.contains(&id) {
            true if range_ends.is_some() => {
                let ends = range_ends.expect("checked above");
                vals.insert_many(0, ends.map(Some));
                None
            }
            true => {
                vals.insert(0, recv);
                None
            }
            false => recv,
        };
        if let Some(block) = self.block_of(&call) {
            if let Some(i) = res.method.def_index() {
                return self.inline(node, i, recv, &vals, Some(block));
            }
            if res.method.extern_index().is_some() {
                let obj = match block {
                    Blk::Node(b) => self.closure(&b.as_node()),
                    Blk::Proc(obj, ..) => obj,
                    _ => unreachable!("checked block of another file's method"),
                };
                operands.extend(recv);
                self.pass(node, Some(res.method), &vals, &mut operands);
                operands.push(obj);
                return self.call(node, (res.method, res.overload), &operands);
            }
            operands.extend(recv);
            operands.extend(vals.iter().flatten().copied());
            return self.iterate(node, res.method, &operands, &block);
        }
        if let Some(i) = res.method.def_index()
            && res.arms.is_none()
            && !self.table.virtuals.contains_key(&id)
            && !self.table.prelude_calls.contains(&id)
            && !self.table.arg_misses.contains_key(&id)
            // Not a prelude `==`: it tests identity first, as CRuby's C loops do.
            && !(call.name().as_slice() == b"==" && self.line_of(node) >= self.src.prelude)
            && let Some(size) = self.small_def(i)
        {
            self.inlined += size;
            self.inlining.push(i);
            let v = self.inline(node, i, recv, &vals, None);
            self.inlining.pop();
            return v;
        }
        operands.extend(recv);
        // Not the method alone: CRuby's `include?` and `count` run in C, and
        // match an object with itself without calling its `==`.
        if call.name().as_slice() == b"=="
            && self.line_of(node) >= self.src.prelude
            && self.resolved(node).runs_user_method()
            && *self.ty(node) == Ty::Bool
        {
            return self.identical_or_equal(node, operands, &vals);
        }
        self.call_resolved(node, operands, &vals)
    }

    fn identical_or_equal(
        &mut self,
        node: &Node<'pr>,
        operands: Args,
        vals: &[Option<Value>],
    ) -> Option<Value> {
        let (Some(&a), Some(&Some(b))) = (operands.first(), vals.first()) else {
            return self.call_resolved(node, operands, vals);
        };
        if self.f.repr(a) != self.f.repr(b) {
            return self.call_resolved(node, operands, vals);
        }
        let same = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Eq,
            a,
            b,
        });
        let (t, e) = self.split(same);
        let before = self.vars.clone();
        self.cur = t;
        let yes = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true });
        let identical = self.arm(Some(yes), before.clone());
        self.cur = e;
        let equal = self.call_resolved(node, operands, vals);
        let equal = self.arm(equal, before);
        self.join([identical, equal], Some(Repr::I8))
    }

    // Not every def: a big body copied to each call grows code more than it
    // saves, and a body that yields, calls super, rescues or makes a closure
    // needs the frame of its own method.
    fn small_def(&self, i: usize) -> Option<u32> {
        const MAX_NODES: u32 = 40;
        const MAX_DEPTH: usize = 2;
        // Not unbounded: a dispatch loop calling small methods from hundreds
        // of arms would grow past what LLVM compiles quickly.
        const BUDGET: u32 = 8000;
        if self.inlined > BUDGET || self.inlining.len() > MAX_DEPTH || self.inlining.contains(&i) {
            return None;
        }
        if !matches!(self.shared.defs[i].kind, DefKind::Def) {
            return None;
        }
        let def = self.defs[i].as_ref()?;
        if def.block_param().is_some() {
            return None;
        }
        let Some(body) = def.body() else {
            return Some(0);
        };
        // Not a recursive def: inlining it once only peels one call off.
        struct Size<'a>(u32, bool, &'a [u8]);
        impl<'pr> Visit<'pr> for Size<'_> {
            fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
                self.0 += 1;
                let recursive = node.as_call_node().is_some_and(|c| {
                    c.name().as_slice() == self.2
                        && c.receiver().is_none_or(|r| r.as_self_node().is_some())
                });
                self.1 |= recursive
                    || node.as_yield_node().is_some()
                    || node.as_super_node().is_some()
                    || node.as_forwarding_super_node().is_some()
                    || node.as_rescue_node().is_some()
                    || node.as_ensure_node().is_some()
                    || node.as_block_node().is_some()
                    || node.as_lambda_node().is_some()
                    || node.as_while_node().is_some()
                    || node.as_until_node().is_some()
                    || node.as_def_node().is_some();
            }
            fn visit_leaf_node_enter(&mut self, _node: Node<'pr>) {
                self.0 += 1;
            }
        }
        let mut size = Size(0, false, def.name());
        size.visit(&body);
        let fits = self.inlined.saturating_add(size.0) <= BUDGET;
        (!size.1 && size.0 <= MAX_NODES && fits).then_some(size.0)
    }

    // Not a test on the last member: the checker proved the value is one of
    // them, so whatever the others reject is it.
    fn call_resolved(
        &mut self,
        node: &Node<'pr>,
        operands: Args,
        vals: &[Option<Value>],
    ) -> Option<Value> {
        let res = self.resolved(node);
        let core = self.table.prelude_calls.contains(&NodeId::of(node));
        let core = core.then(|| {
            let call = node.as_call_node().expect("a prelude call");
            let name = String::from_utf8_lossy(call.name().as_slice());
            let class = match call.receiver().map(|r| self.ty(&r)) {
                Some(Ty::String) => "String",
                Some(Ty::Range(_)) => "Range",
                None => "Kernel",
                _ => "Array",
            };
            Arc::<str>::from(format!("{class}#{name}"))
        });
        let outer = std::mem::replace(&mut self.core_call, core);
        let v = self.call_resolved_in(node, res, operands, vals);
        self.core_call = outer;
        v
    }

    fn call_resolved_in(
        &mut self,
        node: &Node<'pr>,
        res: &'a Resolution,
        operands: Args,
        vals: &[Option<Value>],
    ) -> Option<Value> {
        let Some(m) = self.table.arg_misses.get(&NodeId::of(node)) else {
            return self.call_resolved_core(node, res, operands, vals);
        };
        let ty = self.ty(node);
        let arg = vals[m.index];
        let hit = self.type_test(&m.wide, arg, &m.test);
        let (t, e) = self.split(hit);
        let before = self.vars.clone();
        self.cur = e;
        let v = match m.miss {
            Ty::Nil => self.value(Repr::Ptr, |dst| Inst::ConstNil { dst }),
            _ => self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
        };
        let v = self.coerce(Some(v), &m.miss, ty);
        let missed = self.arm(v, before);
        self.cur = t;
        let mut vals: SmallVec<[Option<Value>; 4]> = vals.iter().copied().collect();
        vals[m.index] = self.unbox(arg, &m.wide, &m.test.ty);
        let v = self.call_resolved_core(node, res, operands, &vals);
        let found = self.arm(v, Vec::new());
        self.join([missed, found], ty.value_repr())
    }

    fn call_resolved_core(
        &mut self,
        node: &Node<'pr>,
        res: &'a Resolution,
        mut operands: Args,
        vals: &[Option<Value>],
    ) -> Option<Value> {
        self.pass(node, Some(res.method), vals, &mut operands);
        if let Some((wide, inner)) = self.table.nil_guards.get(&NodeId::of(node)) {
            let recv = operands[0];
            let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: recv });
            let (t, e) = self.split(nil);
            let before = self.vars.clone();
            self.cur = t;
            let call = node.as_call_node().expect("a guarded call");
            let name = call.name();
            let name = name.as_slice();
            let v = match std::str::from_utf8(name)
                .ok()
                .and_then(crate::check::nil_conversion)
            {
                Some(Ty::Int) => self.tagged_int(0),
                Some(Ty::Float) => self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: 0.0 }),
                Some(_) => self.value(Repr::Ptr, |dst| Inst::ConstStr {
                    dst,
                    val: Box::default(),
                    binary: false,
                }),
                None => {
                    let val = name == b"!=";
                    self.value(Repr::I8, |dst| Inst::ConstBool { dst, val })
                }
            };
            let repr = self.f.repr(v);
            let hit = self.arm(Some(v), before);
            self.cur = e;
            operands[0] = self.unbox(Some(recv), wide, inner).expect("a value type");
            let v = self.call(node, (res.method, res.overload), &operands);
            let miss = self.arm(v, Vec::new());
            return self.join([hit, miss], Some(repr));
        }
        if let Some(split) = self.table.arg_splits.get(&NodeId::of(node)) {
            return self.split_arg_call(node, split, &operands);
        }
        if let Some(arms) = res.arms.as_deref() {
            return self.union_call(node, &arms.0, &operands);
        }
        self.call(node, (res.method, res.overload), &operands)
    }

    // Not a Float conversion of both: `Integer + Integer` stays an Integer.
    fn split_arg_call(
        &mut self,
        node: &Node<'pr>,
        split: &'a check::ArgSplit,
        operands: &[Value],
    ) -> Option<Value> {
        let ty = self.ty(node);
        let arg = operands[1];
        let int = self.is_integer(arg);
        let (t, e) = self.split(int);
        let before = self.vars.clone();
        let mut done = SmallVec::<[NumericArm; 2]>::new();
        for (res, block, float) in [(&split.int, t, false), (&split.float, e, true)] {
            self.cur = block;
            let mut ops: Args = operands.iter().copied().collect();
            if float {
                ops[1] = self.float_member(arg);
            }
            let (v, raw, ret) = match res.arms.as_deref() {
                Some(arms) => (self.union_call(node, &arms.0, &ops), None, ty),
                None => {
                    let raw = self.call(node, (res.method, res.overload), &ops);
                    (self.coerce(raw, &res.sig.ret, ty), raw, &res.sig.ret)
                }
            };
            let vars = if block == t {
                before.clone()
            } else {
                Vec::new()
            };
            done.push(self.numeric_arm(v, raw, ret, ty, vars));
        }
        self.numeric_join(done, ty.value_repr())
    }

    fn is_integer(&mut self, v: Value) -> Value {
        match self.int_flags.get(&v) {
            Some(&flag) => flag,
            None => self.passes(v, Test::Int),
        }
    }

    fn float_member(&mut self, v: Value) -> Value {
        match self.float_raws.get(&v) {
            Some(&raw) => raw,
            None => self.value(Repr::F64, |dst| Inst::Unbox {
                dst,
                val: v,
                to: Boxed::Float,
            }),
        }
    }

    fn numeric_arm(
        &mut self,
        v: Option<Value>,
        raw: Option<Value>,
        ret: &Ty,
        ty: &Ty,
        restore: Vec<Var>,
    ) -> NumericArm {
        let tagged_integer = matches!(ty, Ty::Union(members) if members.contains(&Ty::Int))
            && ty.value_repr() == Some(Repr::Tagged);
        let (mut flag, mut float) = (None, None);
        if self.live && tagged_integer {
            flag = Some(match (v, ret) {
                (Some(v), ret) if !matches!(ret, Ty::Int | Ty::Float) => self.is_integer(v),
                _ => {
                    let val = *ret == Ty::Int;
                    self.value(Repr::I8, |dst| Inst::ConstBool { dst, val })
                }
            });
            float = match ret {
                Ty::Float => raw,
                Ty::Int => Some(self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: 0.0 })),
                _ => v.and_then(|v| self.float_raws.get(&v).copied()),
            };
        }
        (self.arm(v, restore), flag, float)
    }

    // Not a re-test or an unbox of a result: each arm knows whether it made an
    // Integer, and a Float arm still holds the unboxed value.
    fn numeric_join(
        &mut self,
        arms: SmallVec<[NumericArm; 2]>,
        repr: Option<Repr>,
    ) -> Option<Value> {
        let facts: SmallVec<[(BlockId, Value, Option<Value>); 2]> = (arms.iter())
            .filter_map(|(arm, flag, float)| Some((arm.block, (*flag)?, *float)))
            .collect();
        let result = self.join(arms.into_iter().map(|(arm, ..)| arm), repr)?;
        if facts.is_empty() {
            return Some(result);
        }
        let block = self.cur;
        let flags = facts.iter().map(|&(from, flag, _)| (from, flag)).collect();
        let flag = self.join_fact(block, Repr::I8, flags);
        self.int_flags.insert(result, flag);
        let floats: Option<SmallVec<_>> = (facts.iter())
            .map(|&(from, _, float)| Some((from, float?)))
            .collect();
        if let Some(floats) = floats {
            let float = self.join_fact(block, Repr::F64, floats);
            self.float_raws.insert(result, float);
        }
        Some(result)
    }

    fn join_fact(
        &mut self,
        join: BlockId,
        repr: Repr,
        incoming: SmallVec<[(BlockId, Value); 2]>,
    ) -> Value {
        let param = self.f.new_value(repr);
        self.f.push_param(join, param);
        for (from, val) in incoming {
            let Some(Inst::Jump { args, .. }) = self.f.block_mut(from).insts.last_mut() else {
                unreachable!("a live arm jumps to the join")
            };
            args.push(val);
        }
        param
    }

    // Not a lookup at run time: the checker listed each method the Symbol
    // may name, and the last needs no test.
    fn send(
        &mut self,
        node: &Node<'pr>,
        call: &ruby_prism::CallNode<'pr>,
        arms: &'a [check::SendArm],
    ) -> Option<Value> {
        let method = self.table.calls[&NodeId::of(node)].method;
        let recv = match call.receiver() {
            Some(r) => self.expr(&r),
            None if self.shared.in_class(method) => {
                Some(self.self_val.expect("checked call inside a class"))
            }
            None => None,
        };
        let mut values = front::arg_values(call);
        let selector = values.next().expect("checked method name");
        let selector = self.expr(&selector);
        let vals: SmallVec<[Option<Value>; 4]> = values.map(|n| self.expr(&n)).collect();
        let mut operands = Args::new();
        operands.extend(recv);
        self.pass(node, Some(method), &vals, &mut operands);
        let ty = self.ty(node);
        let (last, tested) = arms.split_last().expect("`send` names a method");
        if tested.is_empty() {
            return self.send_arm(last, ty, &operands);
        }
        let selector = selector.expect("a Symbol has a value");
        let before = self.vars.clone();
        let mut done = SmallVec::<[Arm; 4]>::new();
        for arm in tested {
            let name = arm.name.as_bytes().into();
            let b = self.value(Repr::Ptr, |dst| Inst::ConstSym { dst, name });
            let op = CmpOp::Eq;
            let c = self.value(Repr::I8, |dst| Inst::ICmp {
                dst,
                op,
                a: selector,
                b,
            });
            let (t, e) = self.split(c);
            self.cur = t;
            let v = self.send_arm(arm, ty, &operands);
            done.push(self.arm(v, before.clone()));
            self.cur = e;
        }
        let v = self.send_arm(last, ty, &operands);
        done.push(self.arm(v, Vec::new()));
        self.join(done, ty.value_repr())
    }

    fn send_arm(&mut self, arm: &check::SendArm, ty: &Ty, operands: &Args) -> Option<Value> {
        let dst = self.dispatch(&arm.ret, arm.method, arm.slot, operands);
        ty.value_repr()?;
        self.coerce(dst, &arm.ret, ty)
    }

    fn union_call(
        &mut self,
        node: &Node<'pr>,
        arms: &'a [check::UnionArm],
        operands: &[Value],
    ) -> Option<Value> {
        let mut operands: Args = operands.iter().copied().collect();
        let ty = self.ty(node);
        let repr = ty.value_repr();
        let recv = operands[0];
        if arms[0].method == MethodId::ARRAY_FETCH {
            return self.table_call(node, arms, operands);
        }
        if arms[0].class.0 < pleon_abi::FIRST_USER_CLASS {
            return self.numeric_call(node, arms, operands);
        }
        let to = Boxed::Ptr;
        operands[0] = self.value(Repr::Ptr, |dst| Inst::Unbox { dst, val: recv, to });
        let (last, tested) = arms.split_last().expect("a union has members");
        let mut done = SmallVec::<[Arm; 4]>::new();
        let before = self.vars.clone();
        for arm in tested {
            let (lo, hi) = arm.class;
            let test = Test::Class(lo, hi);
            let c = self.value(Repr::I8, |dst| Inst::Test {
                dst,
                val: recv,
                test,
            });
            let (t, e) = self.split(c);
            self.cur = t;
            let v = self.union_arm(arm, ty, &operands);
            done.push(self.arm(v, before.clone()));
            self.cur = e;
        }
        let v = self.union_arm(last, ty, &operands);
        done.push(self.arm(v, Vec::new()));
        self.join(done, repr)
    }

    // Not a class test: an `Integer | Float` or `Integer | String` word is an
    // Integer exactly when it is not the other member, and the Integer test is
    // the cheaper one.
    fn numeric_call(
        &mut self,
        node: &Node<'pr>,
        arms: &'a [check::UnionArm],
        mut operands: Args,
    ) -> Option<Value> {
        let ty = self.ty(node);
        let recv = operands[0];
        let int = self.is_integer(recv);
        let (t, e) = self.split(int);
        let before = self.vars.clone();
        let mut done = SmallVec::<[NumericArm; 2]>::new();
        for (arm, block) in arms.iter().zip([t, e]) {
            self.cur = block;
            let (to, repr) = match arm.class.0 {
                pleon_abi::CLASS_INTEGER => (Boxed::Int, Repr::I64),
                pleon_abi::CLASS_STRING => (Boxed::Ptr, Repr::Ptr),
                _ => (Boxed::Float, Repr::F64),
            };
            let promoted = to == Boxed::Int;
            operands[0] = match promoted {
                true => recv,
                false if to == Boxed::Float => self.float_member(recv),
                false => self.value(repr, |dst| Inst::Unbox { dst, val: recv, to }),
            };
            let raw = self.call(node, (arm.method, arm.overload), &operands);
            let v = self.coerce(raw, &arm.ret, ty);
            let vars = if block == t {
                before.clone()
            } else {
                Vec::new()
            };
            done.push(self.numeric_arm(v, raw, &arm.ret, ty, vars));
        }
        self.numeric_join(done, ty.value_repr())
    }

    // Not a class test on both: a word of `Array | Proc` that is no Array
    // is the Proc.
    fn table_call(
        &mut self,
        node: &Node<'pr>,
        arms: &'a [check::UnionArm],
        mut operands: Args,
    ) -> Option<Value> {
        let ty = self.ty(node);
        let recv = operands[0];
        let (lo, hi) = arms[0].class;
        // Not a class test on the word: a table element is a Proc or an Array,
        // never a tagged immediate or the hole, so it is a pointer.
        let to = Boxed::Ptr;
        let obj = self.value(Repr::Ptr, |dst| Inst::Unbox { dst, val: recv, to });
        let test = Test::ObjClass(lo, hi);
        let c = self.value(Repr::I8, |dst| Inst::Test {
            dst,
            val: obj,
            test,
        });
        let (t, e) = self.split(c);
        let before = self.vars.clone();
        self.cur = t;
        operands[0] = obj;
        let v = self.call(node, (MethodId::ARRAY_FETCH, 0), &operands);
        let v = self.coerce(v, &arms[0].ret, ty);
        let hit = self.arm(v, before);
        self.cur = e;
        let v = self.call_closure(
            operands[0],
            operands.iter().copied(),
            arms[1].ret.value_repr(),
        );
        let v = self.coerce(v, &arms[1].ret, ty);
        let miss = self.arm(v, Vec::new());
        self.join([hit, miss], ty.value_repr())
    }

    fn union_arm(&mut self, arm: &check::UnionArm, ty: &Ty, operands: &Args) -> Option<Value> {
        let dst = self.dispatch(&arm.ret, arm.method, arm.slot, operands);
        ty.value_repr()?;
        self.coerce(dst, &arm.ret, ty)
    }

    // Not through the vtable: `super` names the superclass's method.
    fn super_(&mut self, node: &Node<'pr>) -> Option<Value> {
        // Not a call: `super` to Object#initialize has nothing to run.
        let call = self.table.calls.get(&NodeId::of(node))?;
        let res = (call.method, call.overload);
        let mut operands = Args::new();
        operands.push(self.self_val.expect("checked `super` is in a class"));
        match front::super_args(node) {
            Some(args) => {
                let vals: SmallVec<[Option<Value>; 4]> =
                    front::flatten_args(args).map(|n| self.expr(&n)).collect();
                self.pass(node, Some(res.0), &vals, &mut operands);
            }
            None => {
                let table = self.table;
                for p in table.zsupers[&NodeId::of(node)].iter() {
                    let mut v = self.var(&p.name, &p.held);
                    if p.current != p.held {
                        v = self.unbox(v, &p.held, &p.current);
                    }
                    if p.current != p.want {
                        v = self.coerce(v, &p.current, &p.want);
                    }
                    operands.extend(v);
                }
            }
        }
        if let Some(&core) = self.table.core_supers.get(&NodeId::of(node)) {
            let obj = operands[0];
            self.core_init(core, obj, &operands[1..]);
            return None;
        }
        self.call(node, res, &operands)
    }

    // Puts each value in its parameter's place, with a zero for one left to
    // its default, then the mask of which optional parameters were passed.
    fn pass(
        &mut self,
        call: &Node<'pr>,
        method: Option<MethodId>,
        vals: &[Option<Value>],
        out: &mut Args,
    ) {
        let table = self.table;
        let decl = method.and_then(|m| self.callee_decl(call, m));
        let (Some(decl), Some(slots)) = (decl, table.bindings.get(&NodeId::of(call))) else {
            out.extend(vals.iter().flatten().copied());
            return;
        };
        for (ty, slot) in decl.sig.params.iter().zip(slots) {
            match slot {
                Fill::Arg(k) => out.extend(vals[*k as usize]),
                Fill::Default => out.extend(self.zero(ty)),
            }
        }
        if decl.params.flags() > 0 {
            let passed = (slots.iter().zip(decl.params.flag_slots()))
                .filter(|(s, _)| matches!(s, Fill::Arg(_)))
                .filter_map(|(_, bit)| bit);
            let mask = passed.fold(0u64, |mask, bit| mask | 1 << bit) as i64;
            out.push(self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: mask }));
        }
    }

    // Not read by the callee: it evaluates the default instead.
    fn zero(&mut self, ty: &Ty) -> Option<Value> {
        let repr = ty.value_repr()?;
        Some(self.zero_of(repr))
    }

    fn zero_of(&mut self, repr: Repr) -> Value {
        self.value(repr, |dst| match repr {
            Repr::I64 => Inst::ConstInt { dst, val: 0 },
            Repr::F64 => Inst::ConstFloat { dst, val: 0.0 },
            Repr::I8 => Inst::ConstBool { dst, val: false },
            _ => Inst::ConstNil { dst },
        })
    }

    fn bind_params(&mut self, def: &front::Method<'pr>, shape: &Params, given: &[Given]) {
        self.open_cells(NodeId::of(&def.node()));
        let mut positional = 0;
        for p in def.params() {
            let i = match p.kind {
                front::ParamKind::Keyword => shape.keyword(p.name).expect("checked keyword"),
                _ => {
                    positional += 1;
                    positional - 1
                }
            };
            let scope = NodeId::of(&def.node());
            match given[i] {
                Given::Arg(v) => self.bind_param(scope, p.name, v),
                Given::Default => {
                    let v = self.expr(&p.default.expect("an optional parameter"));
                    self.bind_param(scope, p.name, v);
                }
                Given::Flag(mask, bit, v) => {
                    let passed = self.value(Repr::I8, |dst| Inst::HasBit { dst, mask, bit });
                    let (t, e) = self.split(passed);
                    let (before, live) = (self.vars.clone(), self.live);
                    self.cur = t;
                    self.bind_param(scope, p.name, v);
                    let given = self.arm(None, before);
                    self.cur = e;
                    self.live = live;
                    let v = self.expr(&p.default.expect("an optional parameter"));
                    self.bind_param(scope, p.name, v);
                    let missing = self.arm(None, Vec::new());
                    self.join([given, missing], None);
                }
            }
        }
    }

    // Not `set_var` alone: the local is wider than the parameter's declared
    // type when the body assigns other values.
    fn bind_param(&mut self, scope: NodeId, name: &[u8], v: Option<Value>) {
        let table = self.table;
        let widen = (!table.param_widen.is_empty())
            .then(|| table.param_widen.get(&(scope, name.into())))
            .flatten();
        let v = match widen {
            Some((from, to)) => self.coerce(v, from, to),
            None => v,
        };
        self.set_var(name, v);
    }

    // Not a call: the callee's body runs here with its own locals, so that
    // `yield` can run the block on the caller's locals.
    fn inline(
        &mut self,
        call: &Node<'pr>,
        def: usize,
        recv: Option<Value>,
        args: &[Option<Value>],
        block: Option<Blk<'pr>>,
    ) -> Option<Value> {
        let node = self.defs[def]
            .as_ref()
            .expect("an inlined def has its node");
        let info = &self.shared.defs[def];
        // Not the def's own types: a generic method's body is typed per instance.
        let (decl, table) = match self.table.instance_calls.get(&NodeId::of(call)) {
            Some(&k) => {
                let inst = &self.shared.instances[k as usize];
                let (_, table) = inst.body.as_ref().expect("an instance's body is checked");
                (&inst.decl, &**table)
            }
            None => (&info.decl, self.main),
        };
        let callee_self = if info.class.is_some() { recv } else { None };
        let sink = self.push_sink(call);
        let callee_scope = Scope {
            method: method_label(info.class.as_ref().map(|c| &*c.1), &info.name),
            depth: 0,
            outer: self.frames(self.line_of(call)).into(),
        };
        let outer_scope = std::mem::replace(&mut self.scope, callee_scope);
        let frame = Frame {
            handlers: self.handlers.len(),
            block,
            outer_table: self.table,
            blk: node.block_param(),
            outer_ctx: self.ctx,
            outer_index: std::mem::take(&mut self.index),
            outer_self: std::mem::replace(&mut self.self_val, callee_self),
            outer_self_class: std::mem::replace(
                &mut self.self_class,
                info.class.as_ref().map(|c| c.0),
            ),
            outer_scope,
            base: self.vars.len(),
            ret: decl.sig.ret.value_repr(),
            sink,
            arms: Vec::new(),
        };
        let given: SmallVec<[Given; 4]> = match self.table.bindings.get(&NodeId::of(call)) {
            Some(slots) => (slots.iter())
                .map(|s| match s {
                    Fill::Arg(k) => Given::Arg(args[*k as usize]),
                    Fill::Default => Given::Default,
                })
                .collect(),
            None => args.iter().map(|&v| Given::Arg(v)).collect(),
        };
        self.table = table;
        self.bind_params(node, &decl.params, &given);
        self.ctx = Some(self.frames.len());
        self.frames.push(frame);
        let v = self.body(node.body());
        let mut frame = self.frames.pop().expect("pushed above");
        self.table = frame.outer_table;
        self.ctx = frame.outer_ctx;
        if self.live {
            frame.arms.push(Arm {
                block: self.cur,
                vars: self.vars[..frame.base].to_vec(),
                value: v.filter(|_| frame.ret.is_some()),
                live: true,
            });
        } else {
            frame.arms.push(Arm {
                block: self.cur,
                vars: Vec::new(),
                value: None,
                live: false,
            });
        }
        self.index = frame.outer_index;
        // Not kept: the callee's slots are free for other locals now.
        self.fact_slots.retain(|&mut i| i < frame.base);
        self.self_val = frame.outer_self;
        self.self_class = frame.outer_self_class;
        self.scope = frame.outer_scope;
        let sink = self.sinks.pop().expect("pushed above");
        let (decl, ty) = (&decl.sig.ret, self.ty(call));
        let mut ret = frame.ret.filter(|_| sink.arms.is_empty() || sink.valued);
        if sink.valued && decl != ty {
            for arm in frame.arms.iter_mut().filter(|a| a.live) {
                let cur = std::mem::replace(&mut self.cur, arm.block);
                arm.value = self.coerce(arm.value, decl, ty);
                self.cur = cur;
            }
            ret = ty.value_repr();
        }
        let arms = frame.arms.into_iter().chain(sink.arms);
        self.join(arms, ret)
    }

    // Not before the arguments: like Ruby, `&f` is evaluated after them.
    fn block_of(&mut self, call: &ruby_prism::CallNode<'pr>) -> Option<Blk<'pr>> {
        Some(match front::block_pass(call, self.blk())? {
            front::BlockPass::Literal(b) => Blk::Node(b),
            front::BlockPass::Outer => Blk::Outer,
            front::BlockPass::Symbol(sym) => Blk::Symbol(sym),
            front::BlockPass::Proc(e) => {
                let Ty::Proc(sig) = self.ty(&e) else {
                    unreachable!("checked `&` on a lambda")
                };
                let (arity, ret) = (sig.params.len(), sig.ret.value_repr());
                Blk::Proc(self.expr(&e).expect("a lambda has a value"), arity, ret)
            }
        })
    }

    fn widen_ret(&mut self, v: Option<Value>, ret: &Ty, call: &Node<'pr>) -> Option<Value> {
        let ty = self.ty(call);
        if !self.live || ret == ty {
            return v;
        }
        self.coerce(v, ret, ty)
    }

    // Not valued when the call's value is unused: then `break` may give any type.
    fn push_sink(&mut self, call: &Node<'pr>) -> usize {
        let valued = self.table.breaks.get(&NodeId::of(call)) == Some(&true);
        self.sinks.push(Sink {
            handlers: self.handlers.len(),
            arms: Vec::new(),
            base: self.vars.len(),
            valued,
        });
        self.sinks.len() - 1
    }

    // Joins the path that leaves normally with the `break`s into the sink.
    fn close_sink(&mut self, value: Option<Value>, repr: Option<Repr>) -> Option<Value> {
        let sink = self.sinks.pop().expect("a sink per loop and block call");
        if sink.arms.is_empty() {
            return value;
        }
        let repr = repr.filter(|_| sink.valued);
        let mut arms = sink.arms;
        arms.push(Arm {
            block: self.cur,
            vars: self.vars.clone(),
            value: value.filter(|_| repr.is_some()),
            live: self.live,
        });
        self.join(arms, repr)
    }

    fn jump(&mut self, node: &Node<'pr>) {
        let v = front::jump_value(node).and_then(|a| self.expr(&a));
        let jumps = self.jumps.last().expect("checked loop or block");
        let depth = match node.as_next_node() {
            Some(_) => jumps.handlers,
            None => self.sinks[jumps.sink].handlers,
        };
        self.run_ensures(depth);
        if !self.live {
            return;
        }
        let jumps = self.jumps.last().expect("checked loop or block");
        if node.as_next_node().is_some() {
            let arm = Arm {
                block: self.cur,
                vars: self.vars.clone(),
                value: v.filter(|_| jumps.value.is_some()),
                live: true,
            };
            self.jumps.last_mut().expect("matched").nexts.push(arm);
        } else {
            let sink = &self.sinks[jumps.sink];
            let arm = Arm {
                block: self.cur,
                vars: self.vars[..sink.base].to_vec(),
                value: v.filter(|_| sink.valued),
                live: true,
            };
            self.sinks[jumps.sink].arms.push(arm);
        }
        self.cur = self.f.new_block();
        self.live = false;
    }

    // Joins the end of a loop body or block with its `next`s.
    fn close_body(&mut self, v: Option<Value>) -> Option<Value> {
        let jumps = self.jumps.pop().expect("a body per loop and block");
        if jumps.nexts.is_empty() {
            return v;
        }
        let mut arms = jumps.nexts;
        arms.push(Arm {
            block: self.cur,
            vars: self.vars.clone(),
            value: v.filter(|_| jumps.value.is_some()),
            live: self.live,
        });
        self.join(arms, jumps.value)
    }

    fn yield_(&mut self, args: &[Option<Value>], value: Option<Repr>) -> Option<Value> {
        if self.ctx.is_none() {
            let (obj, arity, ret, _) = self.closure_block.expect("checked `yield` in a method");
            let args = std::iter::once(obj).chain(args[..arity].iter().flatten().copied());
            let v = self.call_closure(obj, args, ret);
            return v.filter(|_| value.is_some());
        }
        let callee_ctx = self.ctx;
        let i = callee_ctx.expect("checked `yield` in an inlined method");
        let frame = &mut self.frames[i];
        let block = frame
            .block
            .take()
            .expect("a frame's block is out only while it runs");
        let outer_ctx = frame.outer_ctx;
        let sink = frame.sink;
        let base = frame.outer_scope.clone();
        let outer_index = std::mem::take(&mut frame.outer_index);
        let outer_self = frame.outer_self;
        let outer_self_class = frame.outer_self_class;
        let callee_index = std::mem::replace(&mut self.index, outer_index);
        let callee_self = std::mem::replace(&mut self.self_val, outer_self);
        let callee_self_class = std::mem::replace(&mut self.self_class, outer_self_class);
        let callee_table = std::mem::replace(&mut self.table, frame.outer_table);
        self.ctx = outer_ctx;
        let scope = base.block(self.frames(self.src.line(self.at.offset)).into());
        let v = self.run_block(&block, args, value, sink, &scope);
        self.table = callee_table;
        let frame = &mut self.frames[i];
        frame.block = Some(block);
        frame.outer_index = std::mem::replace(&mut self.index, callee_index);
        frame.outer_self = std::mem::replace(&mut self.self_val, callee_self);
        frame.outer_self_class = std::mem::replace(&mut self.self_class, callee_self_class);
        self.ctx = callee_ctx;
        v
    }

    // Not a call with a closure: the block body is inlined into a loop, so
    // it reads and writes the caller's locals directly.
    fn iterate(
        &mut self,
        node: &Node<'pr>,
        method: MethodId,
        operands: &[Value],
        block: &Blk<'pr>,
    ) -> Option<Value> {
        let recv = operands[0];
        let table = self.table;
        let repr = self.ty(node).value_repr();
        let ret = &table.calls[&NodeId::of(node)].sig.ret;
        let out_elem = match ret {
            Ty::Array(e) => Some((e.value_repr().unwrap_or(Repr::None), e.array_elem_kind())),
            _ => None,
        };
        let out_ty = match ret {
            Ty::Array(e) => Some(&**e),
            _ => None,
        };
        let sink = self.push_sink(node);
        let scope = self.block_scope(node, method, false);
        if method == MethodId::FILE_OPEN_BLOCK {
            let class_id = table.calls[&NodeId::of(node)].overload;
            let file = self.file_open(class_id, operands);
            let h = self.handler(None, Some(Ensure::Close(file)));
            self.handlers.push(h);
            let v = self.run_block(block, &[Some(file)], ret.value_repr(), sink, &scope);
            let h = self.handlers.pop().expect("pushed above");
            if self.live {
                self.io_close(file);
            }
            if !h.arms.is_empty() {
                let after = (self.cur, std::mem::take(&mut self.vars), self.live);
                self.join(h.arms, None);
                self.io_close(file);
                self.land(self.handlers.len());
                (self.cur, self.vars, self.live) = after;
            }
            let v = self.widen_ret(v, ret, node);
            return self.close_sink(v, repr);
        }
        if method == MethodId::IO_EACH_LINE {
            let line = std::cell::Cell::new(None);
            self.looped(
                &Assigned::of(block, self.blk()),
                None,
                |cx, _| {
                    let l = cx.io_gets(recv);
                    line.set(Some(l));
                    let nil = cx.value(Repr::I8, |dst| Inst::IsNil { dst, val: l });
                    let (done, body) = cx.split(nil);
                    (body, done)
                },
                |cx, _| {
                    cx.run_block(block, &[line.get()], None, sink, &scope);
                    (None, None)
                },
            );
            let v = self.widen_ret(Some(recv), ret, node);
            return self.close_sink(v, repr);
        }
        if method == MethodId::INTEGER_STEP {
            let (end, step) = (operands[1], operands[2]);
            let zero = self.tagged_int(0);
            let is_zero = self.promote_integer(Promote::Cmp(CmpOp::Eq), &[step, zero]);
            let (t, e) = self.split(is_zero);
            self.cur = t;
            self.f.cold.insert(t);
            let why = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
            let note = self.args_note(node);
            let site = self.raise_site(note);
            let site = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
            self.push(Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::StepError,
                args: smallvec![why, site],
            });
            self.push(Inst::Unreachable);
            self.cur = e;
            // Not a select when the sign is known: ranges prove the counter a
            // fixnum only through a plain compare with `end`.
            let towards = match self.fixnum_consts.get(&step) {
                Some(&n) if n > 0 => Ok(CmpOp::Le),
                Some(_) => Ok(CmpOp::Ge),
                None => Err(self.promote_integer(Promote::Cmp(CmpOp::Gt), &[step, zero])),
            };
            self.tagged_loop(
                &Assigned::of(block, self.blk()),
                recv,
                Some(step),
                |cx, v| match towards {
                    Ok(cmp) => cx.promote_integer(Promote::Cmp(cmp), &[v, end]),
                    Err(up) => {
                        let le = cx.promote_integer(Promote::Cmp(CmpOp::Le), &[v, end]);
                        let ge = cx.promote_integer(Promote::Cmp(CmpOp::Ge), &[v, end]);
                        cx.value(Repr::I8, |dst| Inst::Select {
                            dst,
                            cond: up,
                            a: le,
                            b: ge,
                        })
                    }
                },
                |cx, v| {
                    cx.run_block(block, &[Some(v)], None, sink, &scope);
                },
            );
            let v = self.widen_ret(Some(recv), ret, node);
            return self.close_sink(v, repr);
        }
        if matches!(method, MethodId::INTEGER_TIMES | MethodId::INTEGER_UPTO) {
            let (start, end, cmp) = if method == MethodId::INTEGER_TIMES {
                (self.tagged_int(0), recv, CmpOp::Lt)
            } else {
                (recv, operands[1], CmpOp::Le)
            };
            self.tagged_loop(
                &Assigned::of(block, self.blk()),
                start,
                None,
                |cx, v| cx.promote_integer(Promote::Cmp(cmp), &[v, end]),
                |cx, v| {
                    cx.run_block(block, &[Some(v)], None, sink, &scope);
                },
            );
            let v = self.widen_ret(Some(recv), ret, node);
            return self.close_sink(v, repr);
        }
        if let Ty::Hash(kv) = self.ty(&node
            .as_call_node()
            .and_then(|c| c.receiver())
            .expect("an iterator has a receiver"))
        {
            let (key_ty, value_ty) = (&kv.0, &kv.1);
            let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
            self.counted_loop(
                &Assigned::of(block, self.blk()),
                zero,
                None,
                |cx, i| {
                    let len = cx.value(Repr::I64, |dst| Inst::HashLen { dst, hash: recv });
                    cx.value(Repr::I8, |dst| Inst::ICmp {
                        dst,
                        op: CmpOp::Lt,
                        a: i,
                        b: len,
                    })
                },
                |cx, i| {
                    let entry = cx.value(Repr::Raw, |dst| Inst::HashEntry {
                        dst,
                        hash: recv,
                        index: i,
                    });
                    let word = |cx: &mut Self, word, ty: &Ty| {
                        cx.slot_value(ty, |dst| Inst::EntryGet { dst, entry, word })
                    };
                    let yielded: SmallVec<[Option<Value>; 2]> = match method {
                        MethodId::HASH_EACH => {
                            smallvec![Some(word(cx, 0, key_ty)), Some(word(cx, 1, value_ty))]
                        }
                        MethodId::HASH_EACH_KEY => smallvec![Some(word(cx, 0, key_ty))],
                        _ => smallvec![Some(word(cx, 1, value_ty))],
                    };
                    cx.run_block(block, &yielded, None, sink, &scope);
                },
            );
            let v = self.widen_ret(Some(recv), ret, node);
            return self.close_sink(v, repr);
        }
        let result = matches!(method, MethodId::ARRAY_MAP | MethodId::ARRAY_SELECT).then(|| {
            let (_, kind) = out_elem.expect("checked map or select returns an Array");
            let kind = i64::from(kind.expect("checked storable element"));
            // Not the receiver length for select: it may keep few elements.
            let (func, cap) = if method == MethodId::ARRAY_MAP {
                let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr: recv });
                (RuntimeFn::ArrayWithCapacity, len)
            } else {
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                (RuntimeFn::ArrayNew, zero)
            };
            let kind = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: kind });
            self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func,
                args: smallvec![cap, kind],
            })
        });
        let call = node.as_call_node().expect("an iterator is a call");
        static INTS: std::sync::LazyLock<Ty> =
            std::sync::LazyLock::new(|| Ty::Array(Box::new(Ty::Int)));
        let recv_ty = match self.table.union_iters.contains(&NodeId::of(node)) {
            true => &*INTS,
            false => self.used_ty(&call.receiver().expect("an iterator has a receiver")),
        };
        let Ty::Array(elem) = recv_ty else {
            unreachable!("checked Array receiver")
        };
        let elem_repr = elem.repr();
        let elem_ty = &**elem;
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        // Not the length on entry: like Ruby, the block may grow the array,
        // and the loop runs to its current end.
        self.counted_loop(
            &Assigned::of(block, self.blk()),
            zero,
            None,
            |cx, i| {
                let len = cx.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr: recv });
                cx.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Lt,
                    a: i,
                    b: len,
                })
            },
            |cx, i| {
                let raw = cx.value(elem_repr, |dst| Inst::ArrayGet {
                    dst,
                    arr: recv,
                    index: i,
                    data: None,
                });
                if !elem_ty.has_nil() {
                    cx.raise_on_hole(raw, i, None);
                }
                let x = cx.slot_read(raw, elem_ty);
                let value = match method {
                    MethodId::ARRAY_MAP => out_elem.map(|(r, _)| r),
                    MethodId::ARRAY_SELECT => Some(Repr::I8),
                    _ => None,
                };
                let index = match method {
                    MethodId::ARRAY_EACH_WITH_INDEX => cx.int_tag(i),
                    _ => i,
                };
                let v = cx.run_block(block, &[Some(x), Some(index)], value, sink, &scope);
                if !cx.live {
                    return;
                }
                match (method, result) {
                    (MethodId::ARRAY_MAP, Some(arr)) => {
                        let val = v.expect("checked storable block value");
                        let val = cx.slot_word(val, out_ty.expect("checked map returns an Array"));
                        cx.push(Inst::ArrayPush { arr, val });
                    }
                    (MethodId::ARRAY_SELECT, Some(arr)) => {
                        let (keep, cont) = cx.split(v.expect("checked bool block value"));
                        cx.cur = keep;
                        cx.push(Inst::ArrayPush { arr, val: raw });
                        cx.push(Inst::Jump {
                            target: cont,
                            args: smallvec![],
                        });
                        cx.cur = cont;
                    }
                    _ => {}
                }
            },
        );
        let value = self.widen_ret(Some(result.unwrap_or(recv)), ret, node);
        self.close_sink(value, repr)
    }

    fn tuple_to_array(&mut self, tuple: Value, ts: &[Ty], elem: &Ty) -> Value {
        let parts = self.tuple_parts(tuple, ts);
        let vals: SmallVec<[Value; 4]> = (parts.into_iter().zip(ts))
            .map(|(v, t)| {
                let v = self.coerce(v, t, elem).expect("an element has a value");
                self.slot_word(v, elem)
            })
            .collect();
        let kind = elem.array_elem_kind().expect("checked storable");
        let len = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: vals.len() as i64,
        });
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(kind),
        });
        let arr = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ArrayNew,
            args: smallvec![len, kind],
        });
        for (index, &val) in vals.iter().enumerate() {
            let index = index as u32;
            self.push(Inst::ArrayInit { arr, index, val });
        }
        arr
    }

    // Not `to_a` on the Array arm: only the Range arm needs the conversion.
    fn union_to_array(&mut self, v: Value, wide: &'a Ty) -> Value {
        let array = Ty::Array(Box::new(Ty::Int));
        let class = (pleon_abi::CLASS_ARRAY, pleon_abi::CLASS_ARRAY + 1, false);
        let test = check::IsA {
            ty: array.clone(),
            always: false,
            class: Some(class),
        };
        let is_array = self.type_test(wide, Some(v), &test);
        let (t, e) = self.split(is_array);
        let before = self.vars.clone();
        self.cur = t;
        let arr = self.unbox(Some(v), wide, &array);
        let arr = self.arm(arr, before);
        self.cur = e;
        let obj = self
            .unbox(Some(v), wide, &Ty::Range(Box::new(Ty::Int)))
            .expect("a Range");
        let repr = Ty::Int.repr();
        let mut field = |offset| self.value(repr, |dst| Inst::IvarGet { dst, obj, offset });
        let parts = RangeParts {
            first: field(RANGE_FIRST),
            last: field(RANGE_LAST),
            max: field(RANGE_MAX),
            obj: Some(obj),
        };
        let made = self.range_call(MethodId::RANGE_TO_A, parts, &[]);
        let made = self.arm(Some(made), Vec::new());
        self.join([arr, made], Some(Repr::Ptr)).expect("an Array")
    }

    // Not an object for a literal receiver: `(1..n).each` needs only its ends.
    fn range_parts(&mut self, node: &Node<'pr>) -> RangeParts {
        if let Some(r) = range_literal(node) {
            let mut end = |e: Option<Node<'pr>>| {
                self.expr(&e.expect("validated range end"))
                    .expect("checked Integer end")
            };
            let (first, last) = (end(r.left()), end(r.right()));
            let max = match r.is_exclude_end() {
                true => {
                    let one = self.tagged_int(1);
                    self.promote_integer(Promote::Arith(RuntimeFn::IntSub), &[last, one])
                }
                false => last,
            };
            return RangeParts {
                first,
                last,
                max,
                obj: None,
            };
        }
        let obj = self.expr(node).expect("checked range value");
        let repr = Ty::Int.repr();
        let mut field = |offset| self.value(repr, |dst| Inst::IvarGet { dst, obj, offset });
        RangeParts {
            first: field(RANGE_FIRST),
            last: field(RANGE_LAST),
            max: field(RANGE_MAX),
            obj: Some(obj),
        }
    }

    fn file_open(&mut self, class_id: u32, operands: &[Value]) -> Value {
        let mode = match operands.get(1) {
            Some(&m) => m,
            None => self.value(Repr::Ptr, |dst| Inst::ConstStr {
                dst,
                val: b"r".as_slice().into(),
                binary: false,
            }),
        };
        let size = i64::from(pleon_abi::IO_STATE_OFFSET) + 8;
        let size = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: size });
        let class = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(class_id),
        });
        let pointers: Arc<[u32]> = Arc::from([]);
        let class_desc = self.value(Repr::Raw, |dst| Inst::ConstClass { dst, pointers });
        let file = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::Alloc,
            args: smallvec![size, class, class_desc],
        });
        let args = self.sited(smallvec![file, operands[0], mode]);
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::FileOpen,
            args,
        });
        file
    }

    fn io_close(&mut self, io: Value) {
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::IoClose,
            args: smallvec![io],
        });
    }

    fn io_gets(&mut self, io: Value) -> Value {
        let args = self.sited(smallvec![io]);
        self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::IoGets,
            args,
        })
    }

    fn closure(&mut self, node: &Node<'pr>) -> Value {
        self.closure_on(node, None)
    }

    // Not `self` for a Method: its receiver sits in that slot.
    fn closure_on(&mut self, node: &Node<'pr>, recv: Option<Value>) -> Value {
        let table = self.table;
        let i = table.lambda_index[&NodeId::of(node)];
        let info = &self.shared.lambdas[i];
        let mut slots: SmallVec<[Value; 4]> = SmallVec::new();
        if info.uses_self {
            slots.push(
                recv.unwrap_or_else(|| self.self_val.expect("a lambda in a method has `self`")),
            );
        }
        for name in &info.captures {
            match self.index.get(&name[..]).map(|&j| self.vars[j]) {
                Some(Var::Cell(cell)) => slots.push(cell),
                _ => unreachable!("a captured local lives in a cell"),
            }
        }
        let size = i64::from(CLOSURE_SLOTS) + 8 * slots.len() as i64;
        let size = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: size });
        let class = i64::from(pleon_abi::CLASS_PROC);
        let class = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: class });
        let pointers: Arc<[u32]> = (1..=slots.len() as u32).collect();
        let class_desc = self.value(Repr::Raw, |dst| Inst::ConstClass { dst, pointers });
        let obj = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::Alloc,
            args: smallvec![size, class, class_desc],
        });
        let func = FuncId((1 + self.shared.defs.len() + self.shared.externs.len() + i) as u32);
        let val = self.value(Repr::Raw, |dst| Inst::ConstFn { dst, func });
        let offset = CLOSURE_FN;
        self.push(Inst::ClosureSet { obj, offset, val });
        if info.target.is_some() {
            self.mark_method(obj);
        }
        for (k, &val) in slots.iter().enumerate() {
            let offset = CLOSURE_SLOTS + 8 * k as u32;
            self.push(Inst::ClosureSet { obj, offset, val });
        }
        obj
    }

    // Not a runtime call: the flag is one header bit, set before anything
    // else can see the object.
    fn mark_method(&mut self, obj: Value) {
        let header = self.value(Repr::I64, |dst| Inst::IvarGet {
            dst,
            obj,
            offset: 0,
        });
        let bit = i64::from(pleon_abi::FLAG_METHOD) << 32;
        let bit = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: bit });
        let val = self.value(Repr::I64, |dst| Inst::IBit {
            dst,
            op: BitOp::Or,
            a: header,
            b: bit,
        });
        self.push(Inst::IvarSet {
            obj,
            offset: 0,
            val,
        });
    }

    fn range_object(&mut self, parts: RangeParts) -> Value {
        if let Some(obj) = parts.obj {
            return obj;
        }
        let size = i64::from(pleon_abi::RANGE_SIZE);
        let size = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: size });
        let class = i64::from(pleon_abi::CLASS_RANGE);
        let class = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: class });
        // Not an empty pointer map: the ends are tagged words the collector must
        // trace, and the descriptor is what tells inspect so.
        let pointers = self.range_pointers.clone();
        let class_desc = self.value(Repr::Raw, |dst| Inst::ConstClass { dst, pointers });
        let obj = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::Alloc,
            args: smallvec![size, class, class_desc],
        });
        for (offset, val) in [
            (RANGE_FIRST, parts.first),
            (RANGE_LAST, parts.last),
            (RANGE_MAX, parts.max),
        ] {
            self.push(Inst::IvarSet { obj, offset, val });
        }
        obj
    }

    // Not a branch-free `&&`: MIR has no bitwise ops on bools, and LLVM
    // turns this diamond into a `select` anyway.
    fn range_include(&mut self, parts: RangeParts, x: Value) -> Value {
        let lit = |cx: &Self, v: Value| cx.fixnum_consts.contains_key(&v);
        if lit(self, parts.first) && lit(self, parts.max) && self.f.repr(x) == Repr::Tagged {
            // Not the runtime compares on the bignum path: a bignum is outside every fixnum range.
            let fixnums = self.int_fixnums(&[x]);
            return self.int_paths(
                fixnums,
                Repr::I8,
                |cx, _| {
                    let le = |cx: &mut Self, a, b| {
                        let (a, b) = (cx.int_word(a), cx.int_word(b));
                        cx.value(Repr::I8, |dst| Inst::ICmp {
                            dst,
                            op: CmpOp::Le,
                            a,
                            b,
                        })
                    };
                    let above = le(cx, parts.first, x);
                    cx.choose(
                        above,
                        Repr::I8,
                        |cx| le(cx, x, parts.max),
                        |cx| cx.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
                    )
                },
                |cx| cx.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
            );
        }
        let le = |cx: &mut Self, a, b| cx.promote_integer(Promote::Cmp(CmpOp::Le), &[a, b]);
        let above = le(self, parts.first, x);
        self.choose(
            above,
            Repr::I8,
            |cx| le(cx, x, parts.max),
            |cx| cx.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
        )
    }

    fn choose(
        &mut self,
        cond: Value,
        repr: Repr,
        then_: impl FnOnce(&mut Self) -> Value,
        else_: impl FnOnce(&mut Self) -> Value,
    ) -> Value {
        let (t, e) = self.split(cond);
        let before = self.vars.clone();
        self.cur = t;
        let v = then_(self);
        let t = self.arm(Some(v), before);
        self.cur = e;
        let v = else_(self);
        let e = self.arm(Some(v), Vec::new());
        self.join([t, e], Some(repr)).expect("both arms are live")
    }

    fn range_size(&mut self, parts: RangeParts) -> Value {
        let (max, first) = (parts.max, parts.first);
        let op = |cx: &mut Self, m, a, b| cx.promote_integer(m, &[a, b]);
        let empty = op(self, Promote::Cmp(CmpOp::Lt), max, first);
        self.choose(
            empty,
            Repr::Tagged,
            |cx| cx.tagged_int(0),
            |cx| {
                let d = op(cx, Promote::Arith(RuntimeFn::IntSub), max, first);
                let one = cx.tagged_int(1);
                op(cx, Promote::Arith(RuntimeFn::IntAdd), d, one)
            },
        )
    }

    fn range_call(&mut self, method: MethodId, parts: RangeParts, args: &[Value]) -> Value {
        let ends = smallvec![parts.first, parts.max];
        match method {
            MethodId::RANGE_INCLUDE => self.range_include(parts, args[0]),
            MethodId::RANGE_FIRST => parts.first,
            MethodId::RANGE_LAST => parts.last,
            MethodId::RANGE_SIZE => self.range_size(parts),
            MethodId::RANGE_EXCLUDE_END => {
                let (a, b) = (self.int_word(parts.last), self.int_word(parts.max));
                let op = CmpOp::Ne;
                self.value(Repr::I8, |dst| Inst::ICmp { dst, op, a, b })
            }
            MethodId::RANGE_TO_A => {
                let args = self.sited(ends);
                self.int_runtime(RuntimeFn::RangeToATagged, &args)
            }
            MethodId::RANGE_SUM => self.int_runtime(RuntimeFn::RangeSumTagged, &ends),
            _ => unreachable!("checked Range method {method:?}"),
        }
    }

    fn range_iterate(
        &mut self,
        node: &Node<'pr>,
        method: MethodId,
        parts: RangeParts,
        args: &[Value],
        block: &Blk<'pr>,
    ) -> Option<Value> {
        let table = self.table;
        let repr = self.ty(node).value_repr();
        let ret = &table.calls[&NodeId::of(node)].sig.ret;
        let sink = self.push_sink(node);
        let scope = self.block_scope(node, method, true);
        let result = match (method, ret) {
            (MethodId::ARRAY_MAP | MethodId::ARRAY_SELECT, Ty::Array(e)) => {
                let kind = i64::from(e.array_elem_kind().expect("checked storable element"));
                let (func, cap) = if method == MethodId::ARRAY_MAP {
                    let mut cap = self.range_size(parts);
                    if self.f.repr(cap) == Repr::Tagged {
                        cap = self.int_raw(cap);
                    }
                    (RuntimeFn::ArrayWithCapacity, cap)
                } else {
                    let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                    (RuntimeFn::ArrayNew, zero)
                };
                let kind = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: kind });
                Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func,
                    args: smallvec![cap, kind],
                }))
            }
            _ => None,
        };
        let max = parts.max;
        if method == MethodId::RANGE_STEP {
            let step = args[0];
            let zero = self.tagged_int(0);
            let bad = self.promote_integer(Promote::Cmp(CmpOp::Le), &[step, zero]);
            let (t, e) = self.split(bad);
            self.cur = t;
            let is_zero = self.promote_integer(Promote::Cmp(CmpOp::Eq), &[step, zero]);
            let (zero, minus) = (
                self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 }),
                self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: -1 }),
            );
            let why = self.value(Repr::I64, |dst| Inst::Select {
                dst,
                cond: is_zero,
                a: zero,
                b: minus,
            });
            let note = self.args_note(node);
            let site = self.raise_site(note);
            let site = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
            self.push(Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::StepError,
                args: smallvec![why, site],
            });
            self.push(Inst::Unreachable);
            self.cur = e;
        }
        let step = match method {
            MethodId::RANGE_STEP => args.first().copied(),
            _ => None,
        };
        self.tagged_loop(
            &Assigned::of(block, self.blk()),
            parts.first,
            step,
            |cx, v| cx.promote_integer(Promote::Cmp(CmpOp::Le), &[v, max]),
            |cx, i| {
                let value = match method {
                    MethodId::ARRAY_MAP => match ret {
                        Ty::Array(e) => e.value_repr(),
                        _ => None,
                    },
                    MethodId::ARRAY_SELECT => Some(Repr::I8),
                    _ => None,
                };
                let v = cx.run_block(block, &[Some(i)], value, sink, &scope);
                if !cx.live {
                    return;
                }
                match (method, result) {
                    (MethodId::ARRAY_MAP, Some(arr)) => {
                        let val = v.expect("checked storable block value");
                        let val = match ret {
                            Ty::Array(e) => cx.slot_word(val, e),
                            _ => val,
                        };
                        cx.push(Inst::ArrayPush { arr, val });
                    }
                    (MethodId::ARRAY_SELECT, Some(arr)) => {
                        let (keep, cont) = cx.split(v.expect("checked bool block value"));
                        cx.cur = keep;
                        cx.push(Inst::ArrayPush { arr, val: i });
                        cx.push(Inst::Jump {
                            target: cont,
                            args: smallvec![],
                        });
                        cx.cur = cont;
                    }
                    _ => {}
                }
            },
        );
        let value = match result {
            Some(arr) => Some(arr),
            None if self.live && table.kept_ranges.contains(&NodeId::of(node)) => {
                Some(self.range_object(parts))
            }
            None => None,
        };
        let value = self.widen_ret(value, ret, node);
        self.close_sink(value, repr)
    }

    fn hash(&mut self, node: &Node<'pr>, hash: &ruby_prism::HashNode<'pr>) -> Value {
        if let Some((new, offsets)) = self.table.hash_records.get(&NodeId::of(node)) {
            let mut vals: SmallVec<[Value; 4]> = SmallVec::new();
            for e in &hash.elements() {
                let assoc = e.as_assoc_node().expect("validated hash element");
                let v = self
                    .expr(&front::assoc_value(&assoc))
                    .expect("a value has a value");
                vals.push(v);
            }
            let obj = self.alloc_zeroed(new);
            for ((offset, ty), val) in offsets.iter().zip(vals) {
                let offset = *offset;
                let val = self.slot_word(val, ty);
                self.push(Inst::IvarSet { obj, offset, val });
            }
            return obj;
        }
        let Ty::Hash(kv) = self.ty(node) else {
            unreachable!("checked Hash literal")
        };
        let (k, v) = (&kv.0, &kv.1);
        let elem = v.array_elem_kind().expect("checked storable value");
        let flags = i64::from(k.key_kind() << pleon_abi::KEY_SHIFT | elem << pleon_abi::ELEM_SHIFT);
        let n = hash.elements().len() as i64;
        let cap = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: n });
        let flags = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: flags });
        let h = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::HashNew,
            args: smallvec![cap, flags],
        });
        for e in &hash.elements() {
            let assoc = e.as_assoc_node().expect("validated hash element");
            let key = self.expr(&assoc.key()).expect("a key has a value");
            let val = self
                .expr(&front::assoc_value(&assoc))
                .expect("a value has a value");
            self.hash_store(h, (k, v), key, val);
        }
        h
    }

    fn hash_store(&mut self, hash: Value, (key_ty, val_ty): (&Ty, &Ty), key: Value, val: Value) {
        let key = self.key_word(key, key_ty);
        let val = self.slot_word(val, val_ty);
        let func = match key_ty.repr() {
            Repr::Ptr if *key_ty == Ty::String => RuntimeFn::HashInsertStr,
            Repr::Ptr => RuntimeFn::HashInsertObj,
            _ => RuntimeFn::HashInsert,
        };
        let index = self.value(Repr::I64, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func,
            args: smallvec![hash, key],
        });
        let entry = self.value(Repr::Raw, |dst| Inst::HashEntry { dst, hash, index });
        self.push(Inst::EntrySet {
            entry,
            word: 1,
            val,
        });
    }

    fn hash_call(
        &mut self,
        node: &Node<'pr>,
        method: MethodId,
        overload: u32,
        operands: &[Value],
    ) -> Option<Value> {
        let Ty::Hash(kv) = self.ty(&call_receiver(node)) else {
            unreachable!("checked Hash receiver")
        };
        if method == MethodId::HASH_MERGE {
            return Some(self.hash_merge(node, (&kv.0, &kv.1), operands));
        }
        let out = self.ty(node);
        let nil = self.table.nil_uses.get(&NodeId::of(node));
        self.hash_op(kv, out, method, overload, operands, nil)
    }

    fn hash_merge(&mut self, node: &Node<'pr>, (k, v): (&Ty, &Ty), operands: &[Value]) -> Value {
        let call = node.as_call_node().expect("`merge` is a call");
        let first = (call.arguments()).and_then(|a| a.arguments().iter().next());
        let keywords = first.and_then(|a| a.as_keyword_hash_node());
        let hash = operands[0];
        let extra = match &keywords {
            Some(kw) => {
                let val = kw.elements().len() as i64;
                self.value(Repr::I64, |dst| Inst::ConstInt { dst, val })
            }
            None => self.value(Repr::I64, |dst| Inst::HashLen {
                dst,
                hash: operands[1],
            }),
        };
        let out = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::HashDup,
            args: smallvec![hash, extra],
        });
        let Some(kw) = keywords else {
            self.hash_copy(out, operands[1], (k, v));
            return out;
        };
        // A symbol key has no effects, so it may run after the values.
        for (element, &val) in kw.elements().iter().zip(&operands[1..]) {
            let key = element.as_assoc_node().expect("validated keyword").key();
            let key = self.expr(&key).expect("a symbol key");
            self.hash_store(out, (k, v), key, val);
        }
        out
    }

    fn hash_find(&mut self, k: &Ty, hash: Value, key: Value) -> (Value, Value, Value, RuntimeFn) {
        let key = self.key_word(key, k);
        let (find, error) = match k.repr() {
            Repr::Ptr if *k == Ty::String => (RuntimeFn::HashFindStr, RuntimeFn::KeyErrorObj),
            Repr::Ptr => (RuntimeFn::HashFindObj, RuntimeFn::KeyErrorObj),
            _ => (RuntimeFn::HashFind, RuntimeFn::KeyError),
        };
        let index = self.value(Repr::I64, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: find,
            args: smallvec![hash, key],
        });
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        let found = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Ge,
            a: index,
            b: zero,
        });
        (index, found, key, error)
    }

    // Not a runtime call per store: the frozen flag is one header bit, and
    // only a cold arm raises. `label` is empty for `[]=`: CRuby shows no frame
    // for an index write.
    fn hash_unfrozen(&mut self, hash: Value, label: &'static [&'static str]) {
        let frozen = self.value(Repr::I8, |dst| Inst::Frozen { dst, obj: hash });
        let (bad, ok) = self.split(frozen);
        self.f.cold.insert(bad);
        self.cur = bad;
        let labels = std::mem::replace(&mut self.at.labels, Labels::Fixed(label));
        let args = self.sited(smallvec![hash]);
        self.at.labels = labels;
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::HashFrozenError,
            args,
        });
        self.push(Inst::Unreachable);
        self.cur = ok;
    }

    // Not in place: `merge` leaves both operands as they were.
    fn hash_copy(&mut self, dst: Value, src: Value, (k, v): (&Ty, &Ty)) {
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        self.counted_loop(
            &Assigned(FxHashSet::default(), false, None),
            zero,
            None,
            |cx, i| {
                let len = cx.value(Repr::I64, |d| Inst::HashLen { dst: d, hash: src });
                cx.value(Repr::I8, |d| Inst::ICmp {
                    dst: d,
                    op: CmpOp::Lt,
                    a: i,
                    b: len,
                })
            },
            |cx, i| {
                let entry = cx.value(Repr::Raw, |d| Inst::HashEntry {
                    dst: d,
                    hash: src,
                    index: i,
                });
                let key = cx.slot_value(k, |d| Inst::EntryGet {
                    dst: d,
                    entry,
                    word: 0,
                });
                let val = cx.slot_value(v, |d| Inst::EntryGet {
                    dst: d,
                    entry,
                    word: 1,
                });
                cx.hash_store(dst, (k, v), key, val);
            },
        );
    }

    fn hash_value_at(&mut self, hash: Value, index: Value, v: &Ty) -> Value {
        let entry = self.value(Repr::Raw, |dst| Inst::HashEntry { dst, hash, index });
        self.value(v.repr(), |dst| Inst::EntryGet {
            dst,
            entry,
            word: 1,
        })
    }

    fn hash_op(
        &mut self,
        (k, v): &(Ty, Ty),
        out: &Ty,
        method: MethodId,
        overload: u32,
        operands: &[Value],
        nil: Option<&'a (usize, Cow<'static, str>)>,
    ) -> Option<Value> {
        let hash = operands[0];
        match method {
            MethodId::HASH_SIZE => {
                return Some(self.value(Repr::I64, |dst| Inst::HashLen { dst, hash }));
            }
            MethodId::HASH_EMPTY => {
                let len = self.value(Repr::I64, |dst| Inst::HashLen { dst, hash });
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                return Some(self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Eq,
                    a: len,
                    b: zero,
                }));
            }
            MethodId::HASH_KEYS | MethodId::HASH_VALUES => {
                let (func, of) = match method {
                    MethodId::HASH_KEYS => (RuntimeFn::HashKeys, k),
                    _ => (RuntimeFn::HashValues, v),
                };
                let kind = i64::from(of.array_elem_kind().expect("checked storable"));
                let kind = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: kind });
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func,
                    args: smallvec![hash, kind],
                }));
            }
            MethodId::HASH_SET => {
                let (key, val) = (operands[1], operands[2]);
                self.hash_unfrozen(hash, &[]);
                self.hash_store(hash, (k, v), key, val);
                return Some(val);
            }
            MethodId::HASH_FREEZE => {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::StrFreeze,
                    args: smallvec![hash],
                });
                return Some(hash);
            }
            MethodId::HASH_FROZEN => {
                return Some(self.value(Repr::I8, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrFrozen,
                    args: smallvec![hash],
                }));
            }
            _ => {}
        }
        if method == MethodId::HASH_DELETE {
            self.hash_unfrozen(hash, &["Hash#delete"]);
        }
        let (index, found, key, error) = self.hash_find(k, hash, operands[1]);
        if method == MethodId::HASH_KEY_P {
            return Some(found);
        }
        let (t, e) = self.split(found);
        let before = self.vars.clone();
        self.cur = t;
        let x = self.hash_value_at(hash, index, v);
        if method == MethodId::HASH_DELETE {
            self.push(Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::HashRemoveAt,
                args: smallvec![hash, index],
            });
        }
        let x = self.coerce_slot(Some(x), v, out);
        let hit = self.arm(x, before);
        self.cur = e;
        let miss = match (method, overload) {
            (MethodId::HASH_FETCH, 1) => Some(operands[2]),
            (MethodId::HASH_FETCH, _) if let Some(nil) = nil => {
                self.raise_message(nil);
                self.live = false;
                None
            }
            (MethodId::HASH_FETCH, _) => {
                let args = self.sited(smallvec![hash, key]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: error,
                    args,
                });
                self.live = false;
                None
            }
            _ if out.has_nil() => self.coerce(None, &Ty::Nil, out),
            _ => {
                let args = self.sited(smallvec![hash, key]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: error,
                    args,
                });
                self.live = false;
                None
            }
        };
        let miss = self.arm(miss, Vec::new());
        self.join([hit, miss], out.value_repr())
    }

    fn array_new(&mut self, node: &Node<'pr>, call: &ruby_prism::CallNode<'pr>) -> Option<Value> {
        let Ty::Array(elem) = self.ty(node) else {
            unreachable!("checked `Array.new` builds an Array")
        };
        let kind = i64::from(elem.array_elem_kind().expect("checked storable element"));
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: kind });
        let args: SmallVec<[Option<Value>; 2]> =
            front::arg_values(call).map(|a| self.expr(&a)).collect();
        let Some(&Some(mut n)) = args.first() else {
            let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
            return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::ArrayNew,
                args: smallvec![zero, kind],
            }));
        };
        if self.f.repr(n) == Repr::Tagged {
            n = self.int_raw(n);
        }
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        let negative = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Lt,
            a: n,
            b: zero,
        });
        let note = self.args_note(node);
        let raise = self.raise_block(RuntimeFn::NegativeSize, note);
        self.branch_to(negative, raise);
        let block = self.block_of(call);
        // Not `ArrayNew` for a block: the length must stay below what is stored,
        // since the block can collect.
        let func = if block.is_some() {
            RuntimeFn::ArrayWithCapacity
        } else {
            RuntimeFn::ArrayNew
        };
        let arr = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func,
            args: smallvec![n, kind],
        });
        let sink = block.as_ref().map(|_| self.push_sink(node));
        let scope = self.block_scope(node, MethodId::ARRAY_NEW, false);
        let assigned = match &block {
            Some(b) => Assigned::of(b, self.blk()),
            None => Assigned(FxHashSet::default(), false, None),
        };
        let fill = (args.get(1).copied().flatten()).map(|v| self.slot_word(v, elem));
        let elem_repr = elem.value_repr();
        let data = block
            .is_none()
            .then(|| self.value(Repr::Raw, |dst| Inst::ArrayData { dst, arr }));
        self.counted_loop(
            &assigned,
            zero,
            None,
            |cx, i| {
                cx.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Lt,
                    a: i,
                    b: n,
                })
            },
            |cx, i| match (&block, sink, data) {
                (Some(b), Some(sink), _) => {
                    let index = cx.int_tag(i);
                    let val = cx.run_block(b, &[Some(index)], elem_repr, sink, &scope);
                    if cx.live {
                        let val = val.expect("checked element with a value");
                        let val = cx.slot_word(val, elem);
                        cx.push(Inst::ArraySet {
                            arr,
                            index: i,
                            val,
                            data: None,
                        });
                        let one = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
                        let len = cx.value(Repr::I64, |dst| Inst::IAddNsw { dst, a: i, b: one });
                        cx.push(Inst::ArraySetLen { arr, len });
                    }
                }
                (_, _, Some(data)) => {
                    let val = fill.expect("checked element with a value");
                    cx.push(Inst::DataSet {
                        data,
                        index: i,
                        val,
                    });
                }
                _ => unreachable!("a fill loop has no block"),
            },
        );
        match sink {
            Some(_) => {
                let repr = self.ty(node).value_repr();
                let ret = &self.table.calls[&NodeId::of(node)].sig.ret;
                let v = self.widen_ret(Some(arr), ret, node);
                self.close_sink(v, repr)
            }
            None => Some(arr),
        }
    }

    fn array_copy(&mut self, node: &Node<'pr>, arr: Value) -> Value {
        let Ty::Array(elem) = self.ty(node) else {
            unreachable!("checked Array copy")
        };
        let kind = elem.array_elem_kind().expect("checked storable");
        let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(kind),
        });
        self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ArraySlice,
            args: smallvec![arr, zero, len, kind],
        })
    }

    // Not a `to_a` call: no member but the Array answers it.
    fn splat_union(&mut self, node: &Node<'pr>, source: &Node<'pr>, val: Value) -> Value {
        let wide = self.used_ty(source).clone();
        let Ty::Array(elem) = self.ty(node) else {
            unreachable!("checked Array copy")
        };
        let Ty::Union(m) = &wide else {
            unreachable!("checked union splat")
        };
        let (arrays, rest): (Vec<Ty>, Vec<Ty>) =
            m.iter().cloned().partition(|t| matches!(t, Ty::Array(_)));
        let array_ty = arrays.into_iter().next().expect("checked Array member");
        let array = (pleon_abi::CLASS_ARRAY, pleon_abi::CLASS_ARRAY + 1, false);
        let test = check::IsA {
            ty: array_ty.clone(),
            always: false,
            class: Some(array),
        };
        let is_array = self.type_test(&wide, Some(val), &test);
        let (t, e) = self.split(is_array);
        let before = self.vars.clone();
        self.cur = t;
        let arr = self.unbox(Some(val), &wide, &array_ty).expect("an Array");
        let copied = self.array_copy(node, arr);
        let copied = self.arm(Some(copied), before);
        self.cur = e;
        let other = Ty::union(rest);
        let v = self.unbox(Some(val), &wide, &other);
        let v = self.coerce(v, &other, elem).expect("checked element");
        let word = self.slot_word(v, elem);
        let kind = elem.array_elem_kind().expect("checked storable");
        let one = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(kind),
        });
        let arr = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ArrayNew,
            args: smallvec![one, kind],
        });
        self.push(Inst::ArrayInit {
            arr,
            index: 0,
            val: word,
        });
        let made = self.arm(Some(arr), Vec::new());
        self.join([copied, made], Some(Repr::Ptr))
            .expect("an Array")
    }

    fn array(&mut self, node: &Node<'pr>, array: &ruby_prism::ArrayNode<'pr>) -> Value {
        if let Some(splat) = array
            .elements()
            .iter()
            .next()
            .and_then(|e| e.as_splat_node())
        {
            let source = splat.expression().expect("checked splat operand");
            if matches!(self.used_ty(&source), Ty::Range(_)) {
                let parts = self.range_parts(&source);
                return self.range_call(MethodId::RANGE_TO_A, parts, &[]);
            }
            let arr = self.expr(&source).expect("checked Array");
            if self.table.splat_unions.contains(&NodeId::of(node)) {
                return self.splat_union(node, &source, arr);
            }
            return self.array_copy(node, arr);
        }
        let elem = match self.ty(node) {
            Ty::Array(elem) => elem,
            ty @ Ty::Tuple(_) => {
                let vals: SmallVec<[Value; 4]> = (array.elements().iter())
                    .map(|e| self.expr(&e).expect("checked element with a value"))
                    .collect();
                return self.tuple_new(ty, &vals);
            }
            _ => unreachable!("checked array literal"),
        };
        let kind = elem
            .array_elem_kind()
            .expect("the checker admits only storable elements");
        if self.table.hole_fills.contains(&NodeId::of(node)) {
            return self.hole_array(kind, elem);
        }
        let elements = array.elements();
        let vals: SmallVec<[Value; 8]> = elements
            .iter()
            .map(|e| {
                let v = self.expr(&e).expect("checked element with a value");
                self.slot_word(v, elem)
            })
            .collect();
        let len = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: vals.len() as i64,
        });
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(kind),
        });
        let arr = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ArrayNew,
            args: smallvec![len, kind],
        });
        for (index, &val) in vals.iter().enumerate() {
            let index = index as u32;
            self.push(Inst::ArrayInit { arr, index, val });
        }
        arr
    }

    // Not padding through ArraySlot: that reallocates and calls the runtime
    // for a word known at compile time.
    fn hole_array(&mut self, kind: u32, elem: &Ty) -> Value {
        let one = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(kind),
        });
        let arr = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ArrayNew,
            args: smallvec![one, kind],
        });
        let repr = elem.value_repr().expect("a holed element has a slot");
        let val = self.value(repr, |dst| Inst::ConstNil { dst });
        self.push(Inst::ArrayInit { arr, index: 0, val });
        self.push(Inst::HolesMark);
        arr
    }

    // Not a return: the exception ends the program until `rescue` lands.
    fn raise_(
        &mut self,
        node: &Node<'pr>,
        call: &ruby_prism::CallNode<'pr>,
        raise: &check::RaiseInfo,
    ) -> Option<Value> {
        let obj = match raise.source {
            // Not the clause's object: `$!` also reaches code a clause calls.
            check::RaiseSource::Current => {
                let site = self.raise_site(None);
                let site = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::Reraise,
                    args: smallvec![site],
                });
                self.push(Inst::Unreachable);
                self.cur = self.f.new_block();
                self.live = false;
                return None;
            }
            check::RaiseSource::Object => {
                let arg = front::arg_values(call).next().expect("checked argument");
                self.expr(&arg).expect("an object has a value")
            }
            check::RaiseSource::Copy => {
                let mut vals = front::arg_values(call).map(|a| self.expr(&a));
                let obj = vals.next().flatten().expect("an object has a value");
                let msg = vals.next().flatten().expect("a String has a value");
                self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ExcWithMessage,
                    args: smallvec![obj, msg],
                })
            }
            check::RaiseSource::Built { skip, message } => {
                let new = self.table.news[&NodeId::of(node)].clone();
                let vals: SmallVec<[Option<Value>; 2]> = front::arg_values(call)
                    .skip(skip)
                    .map(|n| self.expr(&n))
                    .collect();
                // Not before the arguments: a call in one may raise first.
                let mut operands = Args::new();
                self.pass(node, new.init, &vals, &mut operands);
                // Not allocated: the clause binds nothing, so no one sees the object.
                if let (Some(_), true) = (message, self.rescue) {
                    if let Route::Direct(h, c) = self.route(raise.exact.map(Known::Class)) {
                        self.exc_touches += 1;
                        self.direct(h, c);
                        self.push(Inst::Unreachable);
                        self.cur = self.f.new_block();
                        self.live = false;
                        return None;
                    }
                }
                match message {
                    // Not a call: nothing may collect between the allocation and the raise.
                    Some(offset) => {
                        // Not a new String for a literal message: it would need a root
                        // here, and so a frame in every function that raises;
                        // `Exception#message` copies it on first read.
                        let val = self.static_literal(operands[0]);
                        let obj = self.alloc(&new);
                        self.push(Inst::IvarSet { obj, offset, val });
                        obj
                    }
                    None => self.new_(new, operands),
                }
            }
        };
        let note = self.args_note(node).filter(|_| raise.highlight);
        let site = self.raise_site(note);
        let site = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
        self.raising = raise.exact.map(Known::Class);
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::RaiseObject,
            args: smallvec![obj, site],
        });
        self.raising = None;
        self.push(Inst::Unreachable);
        self.cur = self.f.new_block();
        self.live = false;
        None
    }

    // Not a heap object unless boxed: a tuple value is otherwise its
    // elements, one register each.
    fn tuple_new(&mut self, ty: &Ty, vals: &[Value]) -> Value {
        let repr = ty.value_repr().expect("a tuple has a value");
        if repr == Repr::Ptr {
            return self.tuple_box(ty, vals.iter().map(|&v| Some(v)).collect());
        }
        self.value(repr, |dst| Inst::TupleMake {
            dst,
            vals: vals.iter().copied().collect(),
        })
    }

    // Not an Array: a tuple's shape is static, so it needs no length or
    // capacity. Only a slot that holds one word gets one: an element, a
    // hash entry, an ivar, a union or a runtime argument.
    fn box_tuple(&mut self, t: Value, ty: &Ty) -> Value {
        if let Some(&obj) = self.boxes.get(&t) {
            return obj;
        }
        if self.f.repr(t) == Repr::Ptr {
            return t;
        }
        let Ty::Tuple(ts) = ty else {
            unreachable!("a tuple type")
        };
        let vals = (ts.iter().enumerate())
            .map(|(i, e)| self.tuple_get(t, i, e))
            .collect();
        self.tuple_box(ty, vals)
    }

    fn tuple_box(&mut self, ty: &Ty, vals: SmallVec<[Option<Value>; 4]>) -> Value {
        let Ty::Tuple(ts) = ty else {
            unreachable!("a tuple type")
        };
        let kinds: Arc<[u32]> = (ts.iter())
            .map(|t| t.array_elem_kind().expect("checked storable"))
            .collect();
        let parts: SmallVec<[Value; 4]> = (ts.iter().zip(vals))
            .map(|(e, x)| self.slot_word(x.expect("checked storable"), e))
            .collect();
        let size = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: tuple_offset(ts.len()).into(),
        });
        let class = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(pleon_abi::CLASS_TUPLE),
        });
        let shape = self.value(Repr::Raw, |dst| Inst::ConstShape { dst, kinds });
        let obj = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::Alloc,
            args: smallvec![size, class, shape],
        });
        for (i, val) in parts.into_iter().enumerate() {
            let offset = tuple_offset(i);
            self.push(Inst::TupleSlotSet { obj, offset, val });
        }
        obj
    }

    fn unbox_tuple(&mut self, obj: Value, ty: &Ty) -> Value {
        let Ty::Tuple(ts) = ty else {
            unreachable!("a tuple type")
        };
        if ty.value_repr() == Some(Repr::Ptr) {
            return obj;
        }
        let vals: SmallVec<[Value; 4]> = (ts.iter().enumerate())
            .map(|(i, e)| {
                let offset = tuple_offset(i);
                let x = self.value(e.repr(), |dst| Inst::TupleSlotGet { dst, obj, offset });
                self.slot_read(x, e)
            })
            .collect();
        let t = self.tuple_new(ty, &vals);
        self.boxes.insert(t, obj);
        t
    }

    // Not boxed twice: a value that is already a slot's word stays as it is.
    // Not a Tagged operand: the hash runtime takes every non-object key as a
    // word, and the hash's key kind tells it how to read it.
    fn key_word(&mut self, v: Value, ty: &Ty) -> Value {
        let v = self.slot_word(v, ty);
        match self.f.repr(v) {
            Repr::Tagged => self.int_word(v),
            _ => v,
        }
    }

    // Not by the value's checked type: a nil guard leaves a `bool?` unboxed.
    fn tagged_word(&mut self, v: Value) -> Value {
        match self.f.repr(v) {
            Repr::Tagged => v,
            r => {
                let from = Boxed::of(r).expect("checked boxable");
                self.value(Repr::Tagged, |dst| Inst::Box { dst, val: v, from })
            }
        }
    }

    fn slot_word(&mut self, v: Value, ty: &Ty) -> Value {
        match (ty, self.f.repr(v)) {
            (Ty::Tuple(_), Repr::Tuple(_)) => self.box_tuple(v, ty),
            _ => v,
        }
    }

    // Not loaded twice: a value that is already a tuple stays as it is.
    fn slot_read(&mut self, v: Value, ty: &Ty) -> Value {
        match (ty, self.f.repr(v)) {
            (Ty::Tuple(_), Repr::Ptr) => self.unbox_tuple(v, ty),
            _ => v,
        }
    }

    // Not one runtime call: like CRuby, `puts` flattens the tuple into a line per slot.
    fn puts_tuple(&mut self, t: Value, ty: &Ty) {
        let Ty::Tuple(ts) = ty else {
            unreachable!("a tuple type")
        };
        for (v, ty) in self.tuple_parts(t, ts).into_iter().zip(ts) {
            let v = v.expect("checked printable");
            let func = match ty {
                Ty::Tuple(_) => {
                    self.puts_tuple(v, ty);
                    continue;
                }
                Ty::Int => RuntimeFn::PutsIntTagged,
                Ty::Bool => RuntimeFn::PutsBool,
                Ty::Float => RuntimeFn::PutsF64,
                Ty::String | Ty::Symbol | Ty::Symbols(_) => RuntimeFn::PutsStr,
                Ty::Array(_) => RuntimeFn::PutsArray,
                t => unreachable!("checked printable, got {t:?}"),
            };
            self.push(Inst::CallRuntime {
                dst: None,
                func,
                args: smallvec![v],
            });
        }
    }

    fn tuple_parts(&mut self, obj: Value, ts: &[Ty]) -> SmallVec<[Option<Value>; 4]> {
        (ts.iter().enumerate())
            .map(|(i, t)| self.tuple_get(obj, i, t))
            .collect()
    }

    fn tuple_get(&mut self, tuple: Value, i: usize, ty: &Ty) -> Option<Value> {
        let repr = ty.value_repr()?;
        if self.f.repr(tuple) == Repr::Ptr {
            let (obj, offset) = (tuple, tuple_offset(i));
            let x = self.value(ty.repr(), |dst| Inst::TupleSlotGet { dst, obj, offset });
            return Some(self.slot_read(x, ty));
        }
        Some(self.value(repr, |dst| Inst::TupleGet {
            dst,
            tuple,
            index: i as u32,
        }))
    }

    // Not `==` through the runtime: the shape is static, so each slot
    // compares with its own type's test and the first difference stops it.
    fn tuple_eq(&mut self, a: Value, b: Value, ts: &[Ty]) -> Value {
        let mut arms: SmallVec<[Arm; 4]> = SmallVec::new();
        for (i, t) in ts.iter().enumerate() {
            let x = self.tuple_get(a, i, t).expect("checked comparable");
            let y = self.tuple_get(b, i, t).expect("checked comparable");
            let c = self.value_eq(x, y, t);
            if i + 1 == ts.len() {
                arms.push(self.arm(Some(c), Vec::new()));
                break;
            }
            let (same, differ) = self.split(c);
            let before = self.vars.clone();
            self.cur = differ;
            let no = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false });
            arms.push(self.arm(Some(no), before));
            self.cur = same;
        }
        if arms.is_empty() {
            return self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true });
        }
        self.join(arms, Some(Repr::I8))
            .expect("bool has a run-time value")
    }

    // Not a null test in the runtime, which takes only live Arrays: here LLVM
    // can fold it away.
    fn array_eq(&mut self, node: &Node<'pr>, a: Value, b: Value) -> Value {
        let call = node.as_call_node().expect("only a call compares Arrays");
        let recv = call.receiver().expect("checked receiver");
        let arg = front::arg_values(&call).next().expect("checked operand");
        let nilable = [recv, arg].map(|n| self.used_ty(&n).has_nil());
        let call = |cx: &mut Self| {
            cx.value(Repr::I8, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::ArrayEq,
                args: smallvec![a, b],
            })
        };
        if nilable == [false; 2] {
            return call(self);
        }
        let op = CmpOp::Eq;
        let same = self.value(Repr::I8, |dst| Inst::ICmp { dst, op, a, b });
        let (t, e) = self.split(same);
        let before = self.vars.clone();
        self.cur = t;
        let yes = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true });
        let mut arms: SmallVec<[Arm; 4]> = smallvec![self.arm(Some(yes), before.clone())];
        self.cur = e;
        // Equal pointers are gone, so a nil side makes the two differ.
        for (val, _) in [a, b].into_iter().zip(nilable).filter(|&(_, n)| n) {
            let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val });
            let (t, e) = self.split(nil);
            self.cur = t;
            let no = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false });
            arms.push(self.arm(Some(no), before.clone()));
            self.cur = e;
        }
        let eq = call(self);
        arms.push(self.arm(Some(eq), Vec::new()));
        self.join(arms, Some(Repr::I8))
            .expect("bool has a run-time value")
    }

    fn value_eq(&mut self, a: Value, b: Value, ty: &Ty) -> Value {
        match ty {
            Ty::Int => self.promote_integer(Promote::Cmp(CmpOp::Eq), &[a, b]),
            Ty::Symbol | Ty::Symbols(_) => self.value(Repr::I8, |dst| Inst::ICmp {
                dst,
                op: CmpOp::Eq,
                a,
                b,
            }),
            Ty::Float => self.value(Repr::I8, |dst| Inst::FCmp {
                dst,
                op: CmpOp::Eq,
                a,
                b,
            }),
            Ty::String => self.value(Repr::I8, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::StrEq,
                args: smallvec![a, b],
            }),
            // Not an xor: integer ops take only I64, so `a == b` is `a ? b : !b`.
            Ty::Bool => {
                let (t, e) = self.split(a);
                let before = self.vars.clone();
                self.cur = t;
                let yes = self.arm(Some(b), before);
                self.cur = e;
                let not_b = self.value(Repr::I8, |dst| Inst::BNot { dst, a: b });
                let no = self.arm(Some(not_b), Vec::new());
                self.join([yes, no], Some(Repr::I8))
                    .expect("bool has a run-time value")
            }
            Ty::Tuple(ts) => self.tuple_eq(a, b, ts),
            t => unreachable!("checked comparable, got {t:?}"),
        }
    }

    // Not per member: the run-time tag tells them apart.
    fn value_string(&mut self, v: Option<Value>) -> Value {
        let Some(v) = v else {
            let empty = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                dst,
                val: Box::default(),
                binary: false,
            });
            return self.str_lit(empty);
        };
        // Not by the value's checked type: a nil guard leaves a `bool?` unboxed.
        if self.f.repr(v) == Repr::I8 {
            let s = self.inspect(Some(v), &Ty::Bool);
            return self.str_lit(s);
        }
        let val = self.tagged_word(v);
        self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ToSTagged,
            args: smallvec![val],
        })
    }

    fn value_to_i(&mut self, v: Value) -> Value {
        let val = self.tagged_word(v);
        let int = self.value(Repr::I8, |dst| Inst::Test {
            dst,
            val,
            test: Test::Int,
        });
        let (t, e) = self.split(int);
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = t;
        let same = self.arm(Some(val), before);
        self.cur = e;
        self.live = live;
        let args = self.sited(smallvec![val]);
        let n = self.int_runtime(RuntimeFn::ToITagged, &args);
        let converted = self.arm(Some(n), Vec::new());
        self.join([same, converted], Some(Repr::Tagged))
            .expect("an Integer word")
    }

    fn inspect(&mut self, v: Option<Value>, ty: &Ty) -> Value {
        let call = |cx: &mut Self, func, val| {
            cx.value(Repr::Ptr, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func,
                args: smallvec![val],
            })
        };
        let Some(v) = v else {
            let val: Box<[u8]> = b"nil"[..].into();
            return self.value(Repr::Ptr, |dst| Inst::ConstStr {
                dst,
                val,
                binary: false,
            });
        };
        match ty {
            Ty::Int => call(self, RuntimeFn::IntToSTagged, v),
            Ty::Float => call(self, RuntimeFn::FloatToS, v),
            Ty::Class(_) => self.class_name(v),
            Ty::Bool => {
                let (t, e) = self.split(v);
                let before = self.vars.clone();
                let word = |cx: &mut Self, block, text: &[u8], restore| {
                    cx.cur = block;
                    let val: Box<[u8]> = text.into();
                    let s = cx.value(Repr::Ptr, |dst| Inst::ConstStr {
                        dst,
                        val,
                        binary: false,
                    });
                    cx.arm(Some(s), restore)
                };
                let yes = word(self, t, b"true", before);
                let no = word(self, e, b"false", Vec::new());
                self.join([yes, no], Some(Repr::Ptr))
                    .expect("both arms are live")
            }
            t if t.repr() == Repr::Tagged => call(self, RuntimeFn::InspectTagged, v),
            Ty::Tuple(_) => {
                let obj = self.box_tuple(v, ty);
                call(self, RuntimeFn::InspectObj, obj)
            }
            _ => call(self, RuntimeFn::InspectObj, v),
        }
    }

    fn class_name(&mut self, id: Value) -> Value {
        // Not a runtime call: a class named by a constant needs no allocation.
        if let Some(name) = self.class_consts.get(&id) {
            let val = name.as_bytes().into();
            return self.value(Repr::Ptr, |dst| Inst::ConstStr {
                dst,
                val,
                binary: false,
            });
        }
        self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ClassName,
            args: smallvec![id],
        })
    }

    // Not a keyword parameter: `highlight:` defaults to whether stderr is a
    // terminal, which only the runtime knows, so -1 asks it.
    fn full_message(&mut self, call: &ruby_prism::CallNode<'pr>) -> Value {
        let recv = call.receiver().expect("a call on an exception");
        let obj = self.expr(&recv).expect("an exception has a value");
        let arg = front::arg_values(call).next();
        let highlight = match arg.as_ref().and_then(front::highlight_arg) {
            Some(v) => {
                let cond = self.expr(&v).expect("a bool has a value");
                let on = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
                let off = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                self.value(Repr::I64, |dst| Inst::Select {
                    dst,
                    cond,
                    a: on,
                    b: off,
                })
            }
            None => self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: -1 }),
        };
        let args = self.sited(smallvec![obj, highlight]);
        self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ExcFullMessage,
            args,
        })
    }

    fn fiber(&mut self, call: &ruby_prism::CallNode<'pr>, method: MethodId) -> Option<Value> {
        match method {
            MethodId::FIBER_NEW => {
                let block = call.block().expect("checked `Fiber.new` block");
                let proc_ = self.closure(&block);
                Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::FiberNew,
                    args: smallvec![proc_],
                }))
            }
            MethodId::FIBER_RESUME => {
                let recv = call.receiver().expect("a call on a fiber");
                let fiber = self.expr(&recv).expect("a fiber has a value");
                let args = self.sited(smallvec![fiber]);
                Some(self.value(Repr::Tagged, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::FiberResume,
                    args,
                }))
            }
            _ => {
                let value = match front::arg_values(call).next() {
                    Some(a) => self.expr(&a),
                    None => None,
                };
                let value =
                    value.unwrap_or_else(|| self.value(Repr::Tagged, |dst| Inst::ConstNil { dst }));
                let args = self.sited(smallvec![value]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::FiberYield,
                    args,
                });
                None
            }
        }
    }

    fn exit_(&mut self, call: &ruby_prism::CallNode<'pr>, exit: front::Exit) -> Option<Value> {
        let arg = front::arg_values(call).next();
        let arg = arg.map(|a| (self.expr(&a), self.used_ty(&a)));
        let (func, val) = match (exit, arg) {
            (front::Exit::Abort, a) => {
                let msg = a.and_then(|(v, _)| v);
                let msg =
                    msg.unwrap_or_else(|| self.value(Repr::Ptr, |dst| Inst::ConstNil { dst }));
                (RuntimeFn::Abort, msg)
            }
            (_, Some((Some(v), Ty::Bool))) => {
                let ok = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                let failed = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
                let status = self.value(Repr::I64, |dst| Inst::Select {
                    dst,
                    cond: v,
                    a: ok,
                    b: failed,
                });
                (exit_fn(exit), status)
            }
            (_, Some((Some(v), _))) if self.f.repr(v) == Repr::Tagged => {
                (exit_fn(exit), self.int_raw(v))
            }
            (_, Some((Some(v), _))) => (exit_fn(exit), v),
            (_, _) => {
                let val = i64::from(exit == front::Exit::Now);
                let status = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
                (exit_fn(exit), status)
            }
        };
        let mut args: Args = smallvec![val];
        if func.takes_site() {
            let site = self.raise_site(None);
            args.push(self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site }));
        }
        self.push(Inst::CallRuntime {
            dst: None,
            func,
            args,
        });
        self.push(Inst::Unreachable);
        self.cur = self.f.new_block();
        self.live = false;
        None
    }

    fn current_exception(&self) -> Value {
        match self.index.get(CURRENT_EXCEPTION).map(|&i| self.vars[i]) {
            Some(Var::Val(v)) => v,
            _ => unreachable!("a clause that reads the exception binds it"),
        }
    }

    fn new_(&mut self, new: check::NewInfo, args: Args) -> Value {
        let obj = self.alloc(&new);
        if let Some(core) = new.core_init {
            self.core_init(core, obj, &args);
        } else if let Some(init) = new.init {
            let mut operands = Args::with_capacity(args.len() + 1);
            operands.push(obj);
            operands.extend(args);
            self.push(Inst::CallStatic {
                dst: None,
                func: self.func_id(init),
                args: operands,
            });
        }
        obj
    }

    fn core_init(&mut self, core: check::CoreInit, obj: Value, args: &[Value]) {
        let val = match args.first() {
            Some(&v) => v,
            None => self.value(Repr::Ptr, |dst| Inst::ConstNil { dst }),
        };
        self.push(Inst::IvarSet {
            obj,
            offset: core.message,
            val,
        });
        if let Some(offset) = core.status {
            let val = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
            self.push(Inst::IvarSet { obj, offset, val });
        }
    }

    fn alloc(&mut self, new: &check::NewInfo) -> Value {
        let obj = self.alloc_zeroed(new);
        let late: SmallVec<[(u32, i64); 2]> = (new.holes.iter())
            .filter(|h| self.late(Some(new.class), h.0))
            .copied()
            .collect();
        for (offset, word) in late {
            let val = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: word });
            self.push(Inst::IvarSet { obj, offset, val });
        }
        obj
    }

    fn alloc_zeroed(&mut self, new: &check::NewInfo) -> Value {
        let size = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(new.size),
        });
        let class = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(new.class_id),
        });
        let class_desc = self.value(Repr::Raw, |dst| Inst::ConstClass {
            dst,
            pointers: new.pointers.clone(),
        });
        self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::Alloc,
            args: smallvec![size, class, class_desc],
        })
    }

    fn meta(&mut self, class: &str, size: u32) -> Value {
        let class = Arc::from(class);
        self.value(Repr::Ptr, |dst| Inst::ConstMeta { dst, class, size })
    }

    fn ivar_name(node: &Node<'_>) -> String {
        let name = if let Some(r) = node.as_instance_variable_read_node() {
            r.name()
        } else if let Some(w) = node.as_instance_variable_operator_write_node() {
            w.name()
        } else if let Some(w) = node.as_instance_variable_or_write_node() {
            w.name()
        } else {
            unreachable!("an ivar read")
        };
        String::from_utf8_lossy(name.as_slice()).into_owned()
    }

    fn ivar_get(&mut self, node: &Node<'pr>) -> Option<Value> {
        let table = self.table;
        let id = NodeId::of(node);
        match table.narrowed.get(&id) {
            // Not read as the narrow type: the slot holds the wide one, and a
            // test needs the word as the slot types it.
            Some((wide, narrow))
                if wide.repr() != narrow.repr() || table.rechecks.contains_key(&id) =>
            {
                let v = self.ivar_get_as(node, wide);
                self.narrowed_read(node, v, wide, narrow)
            }
            // Not `ty`: on an operator write it is the result, not what is read.
            Some((_, narrow)) => self.ivar_get_as(node, narrow),
            // Not `ty` on an operator write that widens its result back.
            None => {
                let held = table.widened.get(&id);
                self.ivar_get_as(node, held.unwrap_or_else(|| self.ty(node)))
            }
        }
    }

    fn ivar_get_as(&mut self, node: &Node<'pr>, ty: &Ty) -> Option<Value> {
        let offset = *self.table.ivars.get(&NodeId::of(node))?;
        let obj = self.self_val.expect("checked ivar inside a class");
        let table = self.table;
        let v = self.ivar_word(self.self_class, obj, offset, ty, || {
            let called: Option<std::rc::Rc<str>> =
                match node.as_instance_variable_operator_write_node() {
                    Some(w) => Some(String::from_utf8_lossy(w.binary_operator().as_slice()).into()),
                    None => table.ivar_receivers.get(&NodeId::of(node)).cloned(),
                };
            (Self::ivar_name(node), called)
        });
        self.know_ivar(self.self_class, offset, v);
        if table.sealed_ivar_reads.contains(&NodeId::of(node)) {
            self.f.sealed_arrays.insert(v);
        }
        Some(v)
    }

    fn late(&self, class: Option<ClassId>, offset: u32) -> bool {
        class.is_some_and(|c| self.shared.late_ivars.contains(&(c, offset)))
    }

    // Not `slot_value` for a late ivar: the hole test reads the slot word
    // before a tuple is unboxed.
    fn ivar_word(
        &mut self,
        class: Option<ClassId>,
        obj: Value,
        offset: u32,
        ty: &Ty,
        describe: impl FnOnce() -> (String, Option<std::rc::Rc<str>>),
    ) -> Value {
        if !self.late(class, offset) {
            return self.slot_value(ty, |dst| Inst::IvarGet { dst, obj, offset });
        }
        let (name, called) = describe();
        let called = called.as_deref();
        let word = self.value(ty.repr(), |dst| Inst::IvarGet { dst, obj, offset });
        // Not TypeError when a method is called on it: Ruby reads nil there,
        // and calling the method on nil raises NoMethodError.
        let msg = match called {
            Some(m) => (
                pleon_abi::exc::KIND_NO_METHOD,
                Cow::Owned(format!("undefined method '{m}' for nil")),
            ),
            None => (
                pleon_abi::exc::KIND_TYPE,
                Cow::Owned(format!("`{name}` is nil, which its type cannot hold")),
            ),
        };
        let ranged = class.is_some_and(|c| self.shared.fixnum_ivars.contains_key(&(c, offset)));
        if ranged && ty.repr() == Repr::Tagged {
            self.f.holey.insert(word);
        }
        // Not tested here: a hole is not a fixnum, so an Integer op's slow
        // path tests it, and any other use tests it first.
        let arith = matches!(called, Some("+" | "-" | "*" | "<" | "<=" | ">" | ">="));
        if arith && !ranged && matches!(ty, Ty::Int) {
            self.maybe_unset.insert(word, (msg, self.at));
            return word;
        }
        let at = self.at;
        self.unset_check(word, &msg, at);
        self.slot_read(word, ty)
    }

    fn unset_check(&mut self, word: Value, msg: &UnsetMsg, at: At<'a, 'pr>) {
        let quiet = std::mem::replace(&mut self.unset_quiet, true);
        let hole = self.value(Repr::I8, |dst| Inst::IsUnset { dst, val: word });
        let b = self.f.new_block();
        let saved = std::mem::replace(&mut self.cur, b);
        let outer = std::mem::replace(
            &mut self.at,
            At {
                labels: Labels::None,
                ..at
            },
        );
        self.raise_message(msg);
        self.at = outer;
        self.push(Inst::Unreachable);
        self.cur = saved;
        self.f.cold.insert(b);
        self.branch_to(hole, b);
        self.unset_seen.insert((word, self.cur));
        self.unset_quiet = quiet;
    }

    // Not at the load: the words an Integer op's fast path takes were tested
    // as fixnums, which the hole is not, and every other use comes here first.
    fn settle_unset(&mut self, inst: &Inst) {
        if self.unset_quiet {
            return;
        }
        let pending: SmallVec<[Value; 2]> = inst
            .uses()
            .filter(|v| {
                self.maybe_unset.contains_key(v)
                    && !self.unset_exempt.contains(v)
                    && !self.unset_seen.contains(&(*v, self.cur))
            })
            .collect();
        for v in pending {
            if self.unset_seen.contains(&(v, self.cur)) {
                continue;
            }
            let (msg, at) = self.maybe_unset[&v].clone();
            self.unset_check(v, &msg, at);
        }
    }

    fn know_ivar(&mut self, class: Option<ClassId>, offset: u32, v: Value) {
        if let Some(c) = class
            && let Some(&range) = self.shared.fixnum_ivars.get(&(c, offset))
            && self.f.repr(v) == Repr::Tagged
        {
            self.f.known.insert(v, range);
        }
    }

    // Not the ivar's type: `ty` is the value's, so a tuple value is boxed.
    fn ivar_set(&mut self, node: &Node<'pr>, val: Option<Value>, ty: &Ty) {
        let Some(&offset) = self.table.ivars.get(&NodeId::of(node)) else {
            return;
        };
        let obj = self.self_val.expect("checked ivar inside a class");
        let mut val = val.expect("checked ivar value");
        if self.table.static_ivar_writes.contains(&NodeId::of(node)) {
            val = self.static_literal(val);
        }
        if let Repr::Tuple(_) = self.f.repr(val) {
            val = self.slot_word(val, ty);
        }
        self.push(Inst::IvarSet { obj, offset, val });
    }

    // Not given a site: an accessor neither calls nor raises.
    // Not an accessor when it reads a late ivar: its hole test raises.
    fn is_accessor(&self, func: FuncId) -> bool {
        let i = func.0 as usize;
        if !(1..=self.shared.defs.len()).contains(&i) {
            return false;
        }
        let info = &self.shared.defs[i - 1];
        match info.kind {
            DefKind::Def => false,
            DefKind::Reader(Some(offset)) => !self.late(info.class.as_ref().map(|c| c.0), offset),
            _ => true,
        }
    }

    // Not by name: f0 is the unit's top level, then its defs, then the
    // declarations of methods other units define.
    fn func_id(&self, method: MethodId) -> FuncId {
        let index = match (method.def_index(), method.extern_index()) {
            (Some(i), _) => i,
            (_, Some(i)) => self.shared.defs.len() + i,
            _ => unreachable!("only user methods are called by FuncId"),
        };
        FuncId(index as u32 + 1)
    }

    fn callee_decl(&self, node: &Node<'pr>, method: MethodId) -> Option<&'a MethodDecl> {
        let table = self.table;
        match table.instance_calls.get(&NodeId::of(node)) {
            Some(&i) => Some(&self.shared.instances[i as usize].decl),
            None => self.shared.decl_of(method),
        }
    }

    fn resolved(&self, node: &Node<'pr>) -> &'a Resolution {
        &self.table.calls[&NodeId::of(node)]
    }

    fn dispatch(
        &mut self,
        ret: &Ty,
        method: MethodId,
        slot: Option<u32>,
        operands: &[Value],
    ) -> Option<Value> {
        let dst = ret.value_repr().map(|r| self.f.new_value(r));
        if let (None, Some(d), Some(i)) = (slot, dst, method.def_index())
            && let DefKind::Reader(Some(offset)) = self.shared.defs[i].kind
        {
            self.know_ivar(self.shared.defs[i].class.as_ref().map(|c| c.0), offset, d);
        }
        let args = operands.iter().copied().collect();
        self.push(match slot {
            Some(slot) => Inst::CallVtable { dst, slot, args },
            None => Inst::CallStatic {
                dst,
                func: self.func_id(method),
                args,
            },
        });
        dst
    }

    fn call(
        &mut self,
        node: &Node<'pr>,
        (method, overload): (MethodId, u32),
        operands: &[Value],
    ) -> Option<Value> {
        let table = self.table;
        if let Some(&i) = table.instance_calls.get(&NodeId::of(node)) {
            let ret = &self.shared.instances[i as usize].decl.sig.ret;
            let dst = ret.value_repr().map(|r| self.f.new_value(r));
            let shared = self.shared;
            let base = 1 + shared.defs.len() + shared.externs.len() + shared.lambdas.len();
            self.push(Inst::CallStatic {
                dst,
                func: FuncId((base + i as usize) as u32),
                args: operands.iter().copied().collect(),
            });
            return dst;
        }
        if let Some(decl) = self.shared.decl_of(method) {
            let slot = table.virtuals.get(&NodeId::of(node)).copied();
            return self.dispatch(&decl.sig.ret, method, slot, operands);
        }
        if matches!(method, MethodId::ARRAY_AT | MethodId::ARRAY_FETCH)
            && let Some(v) = self.reread(node, operands)
        {
            return v;
        }
        let given = operands;
        let kind = check::promote_kind(method, overload);
        if let Some(v) = self.promote_call(node, method, overload, kind, operands) {
            return v;
        }
        let raw_ops = self.raw_indices(method, overload, operands);
        let operands = &raw_ops[..];
        let chr_byte = operands
            .first()
            .and_then(|v| self.chr_bytes.get(v))
            .copied();
        match method {
            MethodId::ARRAY_FETCH => {
                let (arr, index) = (operands[0], operands[1]);
                let site = self.raise_site(None);
                let nil = table.nil_uses.get(&NodeId::of(node));
                if self.rescue || nil.is_some() {
                    let at = self.checked_index_or(arr, index, site, nil);
                    return Some(self.element_or_raise(self.ty(node), [arr, at], nil));
                }
                let ty = self.ty(node);
                let x = self.value(ty.repr(), |dst| Inst::ArrayFetch {
                    dst,
                    arr,
                    index,
                    site,
                    len: None,
                    data: None,
                });
                if !ty.has_nil() {
                    self.raise_on_hole(x, index, None);
                }
                return Some(self.slot_read(x, ty));
            }
            MethodId::SYSTEM_EXIT_STATUS | MethodId::SYSTEM_EXIT_SUCCESS => {
                let obj = operands[0];
                let offset = pleon_abi::exc::STATUS_OFFSET;
                let status = self.value(Repr::I64, |dst| Inst::IvarGet { dst, obj, offset });
                if method == MethodId::SYSTEM_EXIT_STATUS {
                    return Some(status);
                }
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                return Some(self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Eq,
                    a: status,
                    b: zero,
                }));
            }
            MethodId::EXCEPTION_MESSAGE => {
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ExcMessage,
                    args: smallvec![operands[0]],
                }));
            }
            MethodId::OBJECT_CLASS => {
                let recv = operands[0];
                let obj = match self.f.repr(recv) {
                    Repr::Tagged => self.value(Repr::Ptr, |dst| Inst::Unbox {
                        dst,
                        val: recv,
                        to: Boxed::Ptr,
                    }),
                    _ => recv,
                };
                return Some(self.value(Repr::I64, |dst| Inst::ClassOf { dst, obj }));
            }
            MethodId::CLASS_NAME => return Some(self.class_name(operands[0])),
            MethodId::INSPECT => {
                let recv = call_receiver(node);
                let ty = self.used_ty(&recv);
                return Some(self.inspect(operands.first().copied(), ty));
            }
            MethodId::OBJECT_ID => {
                let val = match operands.first() {
                    Some(&v) => self.tagged_word(v),
                    None => self.value(Repr::Tagged, |dst| Inst::ConstNil { dst }),
                };
                // Not the runtime call: it is opaque to LLVM, which could neither fold
                // equal ids nor see a fixnum. Only words that are never nil/true/false.
                if operands.first().is_some_and(|_| {
                    let recv = call_receiver(node);
                    object_id_is_word(self.used_ty(&recv))
                }) {
                    let word = self.value(Repr::I64, |dst| Inst::Retag { dst, val });
                    let id = self.value(Repr::Tagged, |dst| Inst::Box {
                        dst,
                        val: word,
                        from: Boxed::Int,
                    });
                    // Not for Integer: its word spans all 64 bits, but an address is far below 2^62.
                    if !object_id_has_int(self.used_ty(&call_receiver(node))) {
                        self.f.fixnums.insert(id);
                    }
                    return Some(id);
                }
                return Some(self.value(Repr::Tagged, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ObjectId,
                    args: smallvec![val],
                }));
            }
            MethodId::VALUE_TO_S => {
                return Some(self.value_string(operands.first().copied()));
            }
            MethodId::VALUE_NOT => {
                let val = self.tagged_word(operands[0]);
                let a = self.value(Repr::I8, |dst| Inst::Test {
                    dst,
                    val,
                    test: Test::Truthy,
                });
                return Some(self.value(Repr::I8, |dst| Inst::BNot { dst, a }));
            }
            MethodId::VALUE_TO_I => return Some(self.value_to_i(operands[0])),
            MethodId::KERNEL_P => {
                // Not `p nil` without an argument: bare `p` prints nothing.
                let list = node.as_call_node().and_then(|c| c.arguments())?;
                if let Some(ty) = table.tuples.get(&NodeId::of(&list.as_node())) {
                    let Ty::Tuple(ts) = ty else {
                        unreachable!("a tuple type")
                    };
                    for (&x, t) in operands.iter().zip(ts) {
                        let s = self.inspect(Some(x), t);
                        self.push(Inst::CallRuntime {
                            dst: None,
                            func: RuntimeFn::PutsStr,
                            args: smallvec![s],
                        });
                    }
                    return Some(self.tuple_new(ty, operands));
                }
                let x = operands.first().copied();
                let (func, arg) = (RuntimeFn::PutsStr, self.inspect(x, self.ty(node)));
                self.push(Inst::CallRuntime {
                    dst: None,
                    func,
                    args: smallvec![arg],
                });
                return x;
            }
            MethodId::RECORD_GET => {
                let offset = table.record_fields[&NodeId::of(node)];
                let obj = operands[0];
                return Some(self.slot_value(self.ty(node), |dst| Inst::IvarGet {
                    dst,
                    obj,
                    offset,
                }));
            }
            MethodId::RECORD_SET => {
                let offset = table.record_fields[&NodeId::of(node)];
                let (obj, val) = (operands[0], operands[2]);
                let word = self.slot_word(val, self.ty(node));
                self.push(Inst::IvarSet {
                    obj,
                    offset,
                    val: word,
                });
                return Some(val);
            }
            MethodId::TUPLE_AT => {
                let at = table.tuple_slots[&NodeId::of(node)] as usize;
                return self.tuple_get(operands[0], at, self.ty(node));
            }
            MethodId::TUPLE_SET => {
                let at = table.tuple_slots[&NodeId::of(node)] as usize;
                let (obj, val) = (operands[0], operands[2]);
                let word = self.slot_word(val, self.ty(node));
                let offset = tuple_offset(at);
                self.push(Inst::TupleSlotSet {
                    obj,
                    offset,
                    val: word,
                });
                return Some(val);
            }
            MethodId::TUPLE_SIZE => {
                let recv = call_receiver(node);
                let Ty::Tuple(ts) = self.used_ty(&recv) else {
                    unreachable!("a tuple receiver")
                };
                let val = ts.len() as i64;
                return Some(self.value(Repr::I64, |dst| Inst::ConstInt { dst, val }));
            }
            MethodId::TUPLE_EQ => {
                let recv = call_receiver(node);
                let Ty::Tuple(ts) = self.used_ty(&recv) else {
                    unreachable!("a tuple receiver")
                };
                let eq = self.tuple_eq(operands[0], operands[1], ts);
                if overload == 0 {
                    return Some(eq);
                }
                return Some(self.value(Repr::I8, |dst| Inst::BNot { dst, a: eq }));
            }
            MethodId::TUPLE_TO_A => {
                let recv = call_receiver(node);
                let (Ty::Tuple(ts), Ty::Array(elem)) = (self.used_ty(&recv), self.ty(node)) else {
                    unreachable!("a tuple receiver")
                };
                return Some(self.tuple_to_array(operands[0], ts, elem));
            }
            MethodId::CLASS_EQ => {
                let op = if overload == 0 { CmpOp::Eq } else { CmpOp::Ne };
                let (a, b) = (operands[0], operands[1]);
                return Some(self.value(Repr::I8, |dst| Inst::ICmp { dst, op, a, b }));
            }
            MethodId::KERNEL_PUTS if overload == check::PUTS_CLASS => {
                let id = operands[0];
                let (func, arg) = if self.class_consts.contains_key(&id) {
                    (RuntimeFn::PutsStr, self.class_name(id))
                } else {
                    (RuntimeFn::PutsClass, id)
                };
                self.push(Inst::CallRuntime {
                    dst: None,
                    func,
                    args: smallvec![arg],
                });
                return None;
            }
            MethodId::EXCEPTION_BACKTRACE => {
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ExcBacktrace,
                    args: smallvec![operands[0]],
                }));
            }
            MethodId::EXCEPTION_CAUSE => {
                let (obj, offset) = (operands[0], pleon_abi::exc::CAUSE_OFFSET);
                return Some(self.value(Repr::Ptr, |dst| Inst::IvarGet { dst, obj, offset }));
            }
            MethodId::ARRAY_PUSH => {
                let (arr, val) = (operands[0], operands[1]);
                let Ty::Array(elem) = self.used_ty(&call_receiver(node)) else {
                    unreachable!("checked Array receiver")
                };
                let val = self.slot_word(val, elem);
                self.push(Inst::ArrayPush { arr, val });
                return Some(arr);
            }
            MethodId::ARRAY_SET => return Some(self.array_set(node, operands)),
            MethodId::PROC_CALL => {
                let ret = self.table.calls[&NodeId::of(node)].sig.ret.value_repr();
                return self.call_closure(operands[0], operands.iter().copied(), ret);
            }
            MethodId::ARRAY_AT
            | MethodId::ARRAY_FIRST
            | MethodId::ARRAY_LAST
            | MethodId::ARRAY_POP
            | MethodId::ARRAY_SHIFT => return self.elem_or_nil(node, method, operands),
            MethodId::ARRAY_EQ | MethodId::ARRAY_NE => {
                let eq = self.array_eq(node, operands[0], operands[1]);
                if method == MethodId::ARRAY_EQ {
                    return Some(eq);
                }
                return Some(self.value(Repr::I8, |dst| Inst::BNot { dst, a: eq }));
            }
            MethodId::ARRAY_REVERSE_BANG => {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::ArrayReverse,
                    args: smallvec![operands[0]],
                });
                return Some(operands[0]);
            }
            MethodId::ARRAY_DUP => return Some(self.array_copy(node, operands[0])),
            MethodId::ARRAY_CLEAR => {
                let arr = operands[0];
                let len = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                self.push(Inst::ArraySetLen { arr, len });
                return Some(arr);
            }
            MethodId::ARRAY_SIZE | MethodId::ARRAY_EMPTY => {
                let arr = operands[0];
                let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
                if method == MethodId::ARRAY_SIZE {
                    return Some(len);
                }
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                return Some(self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Eq,
                    a: len,
                    b: zero,
                }));
            }
            MethodId::NIL_P => {
                let call = node.as_call_node().expect("`nil?` is a call");
                let recv = call.receiver().expect("checked `nil?` has a receiver");
                let v = match self.used_ty(&recv) {
                    Ty::Nil => self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true }),
                    t if t.has_nil() => {
                        let val = operands[0];
                        self.value(Repr::I8, |dst| Inst::IsNil { dst, val })
                    }
                    _ => self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
                };
                if overload == 1 {
                    return Some(self.value(Repr::I8, |dst| Inst::BNot { dst, a: v }));
                }
                return Some(v);
            }
            MethodId::IS_A => return Some(self.is_a(node, operands.first().copied())),
            MethodId::HASH_AT
            | MethodId::HASH_SET
            | MethodId::HASH_FETCH
            | MethodId::HASH_KEY_P
            | MethodId::HASH_SIZE
            | MethodId::HASH_EMPTY
            | MethodId::HASH_DELETE
            | MethodId::HASH_KEYS
            | MethodId::HASH_VALUES
            | MethodId::HASH_MERGE
            | MethodId::HASH_FREEZE
            | MethodId::HASH_FROZEN => return self.hash_call(node, method, overload, operands),
            MethodId::KERNEL_INTEGER if overload == check::INTEGER_OF_INT => {
                return Some(operands[0]);
            }
            MethodId::KERNEL_INTEGER if overload == check::INTEGER_OF_STRING => {
                let literal = node
                    .as_call_node()
                    .and_then(|call| front::arg_values(&call).next())
                    .and_then(|arg| literal_integer(&arg));
                return Some(match literal {
                    Some(val) => self.value(Repr::I64, |dst| Inst::ConstInt { dst, val }),
                    None => self.integer_of_str(operands[0]),
                });
            }
            MethodId::KERNEL_INTEGER => return Some(self.integer_of_tagged(operands[0])),
            MethodId::KERNEL_PUTC => {
                let (func, arg) = match (overload, chr_byte) {
                    (check::PUTC_INT, _) => (RuntimeFn::PutcI64, operands[0]),
                    (_, Some(byte)) => (RuntimeFn::PutcI64, byte),
                    _ => (RuntimeFn::PutcStr, operands[0]),
                };
                self.push(Inst::CallRuntime {
                    dst: None,
                    func,
                    args: smallvec![arg],
                });
                return Some(operands[0]);
            }
            MethodId::STRING_AT => {
                let ch = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrAt,
                    args: smallvec![operands[0], operands[1]],
                });
                return Some(self.str_lit(ch));
            }
            MethodId::STRING_APPEND => {
                let args = self.sited(smallvec![operands[0], operands[1]]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: match overload {
                        check::APPEND_CODEPOINT => RuntimeFn::StrAppendCp,
                        _ => RuntimeFn::StrAppend,
                    },
                    args,
                });
                return Some(operands[0]);
            }
            MethodId::STRING_BYTESIZE | MethodId::STRING_BYTES | MethodId::STRING_GETBYTE => {
                let (func, repr) = match method {
                    MethodId::STRING_BYTESIZE => (RuntimeFn::StrBytesize, Repr::I64),
                    MethodId::STRING_BYTES => (RuntimeFn::StrBytesTagged, Repr::Ptr),
                    _ => (RuntimeFn::StrGetbyte, Repr::Tagged),
                };
                let args: Args = operands.iter().copied().collect();
                return Some(self.value(repr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func,
                    args,
                }));
            }
            MethodId::STRING_GETBYTE_FETCH => {
                let args: Args = smallvec![operands[0], operands[1]];
                if let Some(nil) = table.nil_uses.get(&NodeId::of(node)) {
                    let byte = self.value(Repr::Tagged, |dst| Inst::CallRuntime {
                        dst: Some(dst),
                        func: RuntimeFn::StrGetbyte,
                        args,
                    });
                    let wide = Ty::union([Ty::Int, Ty::Nil]);
                    return self.nil_checked(Some(byte), &wide, &Ty::Int, nil);
                }
                let args = self.sited(args);
                return Some(self.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrGetbyteFetch,
                    args,
                }));
            }
            MethodId::STRING_SETBYTE => {
                let args = self.sited(smallvec![operands[0], operands[1], operands[2]]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::StrSetbyte,
                    args,
                });
                return Some(given[2]);
            }
            MethodId::STRING_SLICE => {
                let part = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrSlice,
                    args: smallvec![operands[0], operands[1], operands[2]],
                });
                return Some(self.str_lit(part));
            }
            MethodId::STRING_INDEX => {
                let start = match operands.get(2) {
                    Some(&v) => v,
                    None => self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 }),
                };
                return Some(self.value(Repr::Tagged, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrIndex,
                    args: smallvec![operands[0], operands[1], start],
                }));
            }
            MethodId::STRING_SPLIT => {
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrSplit,
                    args: smallvec![operands[0], operands[1]],
                }));
            }
            MethodId::STRING_STRIP | MethodId::STRING_LSTRIP | MethodId::STRING_RSTRIP => {
                let val = match method {
                    MethodId::STRING_LSTRIP => pleon_abi::STRIP_LEFT,
                    MethodId::STRING_RSTRIP => pleon_abi::STRIP_RIGHT,
                    _ => pleon_abi::STRIP_BOTH,
                };
                let side = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
                let part = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrStrip,
                    args: smallvec![operands[0], side],
                });
                return Some(self.str_lit(part));
            }
            MethodId::STRING_TO_I => {
                let args: Args = smallvec![operands[0]];
                return Some(self.int_runtime(RuntimeFn::StrToITagged, &args));
            }
            MethodId::STRING_START_WITH | MethodId::STRING_END_WITH => {
                let val = i64::from(method == MethodId::STRING_END_WITH);
                let end = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
                return Some(self.value(Repr::I8, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrAffix,
                    args: smallvec![operands[0], operands[1], end],
                }));
            }
            MethodId::STRING_INCLUDE => {
                return Some(self.value(Repr::I8, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrInclude,
                    args: smallvec![operands[0], operands[1]],
                }));
            }
            MethodId::STRING_GSUB | MethodId::STRING_SUB | MethodId::STRING_TR => {
                let func = match method {
                    MethodId::STRING_GSUB => RuntimeFn::StrGsub,
                    MethodId::STRING_SUB => RuntimeFn::StrSub,
                    _ => RuntimeFn::StrTr,
                };
                let args = self.sited(smallvec![operands[0], operands[1], operands[2]]);
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func,
                    args,
                }));
            }
            MethodId::STRING_FORMAT => {
                let call = node.as_call_node().expect("a call");
                let first = call.arguments().and_then(|a| a.arguments().iter().next());
                let arg = self.used_ty(&first.expect("checked one argument"));
                if let (Some(&t), Ty::Tuple(ts)) = (operands.get(1), arg)
                    && ts.len() <= 4
                    && matches!(self.f.repr(t), Repr::Tuple(_))
                    && ts.iter().all(|e| {
                        e.value_repr()
                            .is_none_or(|r| Boxed::of(r).is_some() || r == Repr::Tagged)
                    })
                {
                    let mut args: Args = smallvec![operands[0]];
                    args.push(self.value(Repr::I64, |dst| Inst::ConstInt {
                        dst,
                        val: ts.len() as i64,
                    }));
                    for i in 0..4 {
                        let word = match ts.get(i).and_then(|e| self.tuple_get(t, i, e)) {
                            Some(v) => self.tagged_word(v),
                            None => self.value(Repr::Tagged, |dst| Inst::ConstNil { dst }),
                        };
                        args.push(word);
                    }
                    let args = self.sited(args);
                    return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                        dst: Some(dst),
                        func: RuntimeFn::StrFormatN,
                        args,
                    }));
                }
                let word = match operands.get(1).copied() {
                    None => self.value(Repr::Tagged, |dst| Inst::ConstNil { dst }),
                    Some(v) => {
                        let v = self.slot_word(v, arg);
                        self.tagged_word(v)
                    }
                };
                let args = self.sited(smallvec![operands[0], word]);
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrFormat,
                    args,
                }));
            }
            MethodId::STRING_MUL => {
                let args = self.sited(smallvec![operands[0], operands[1]]);
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrMul,
                    args,
                }));
            }
            MethodId::STRING_CMP
            | MethodId::STRING_LT
            | MethodId::STRING_LE
            | MethodId::STRING_GT
            | MethodId::STRING_GE => {
                let cmp = self.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrCmp,
                    args: smallvec![operands[0], operands[1]],
                });
                let op = match method {
                    MethodId::STRING_LT => CmpOp::Lt,
                    MethodId::STRING_LE => CmpOp::Le,
                    MethodId::STRING_GT => CmpOp::Gt,
                    MethodId::STRING_GE => CmpOp::Ge,
                    _ => return Some(cmp),
                };
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                return Some(self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op,
                    a: cmp,
                    b: zero,
                }));
            }
            MethodId::STRING_TO_S => return Some(operands[0]),
            MethodId::STRING_FREEZE => {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::StrFreeze,
                    args: smallvec![operands[0]],
                });
                return Some(operands[0]);
            }
            MethodId::INTEGER_CHR => {
                let x = operands[0];
                let limit = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 256 });
                let ok = self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Ult,
                    a: x,
                    b: limit,
                });
                let (go, bad) = self.split(ok);
                self.f.cold.insert(bad);
                self.cur = bad;
                let note = self.args_note(node);
                let site = self.raise_site(note);
                let site = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::ChrError,
                    args: smallvec![x, site],
                });
                self.push(Inst::Unreachable);
                self.cur = go;
                let chr = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::IntChr,
                    args: smallvec![x],
                });
                let chr = self.str_lit(chr);
                self.chr_bytes.insert(chr, x);
                return Some(chr);
            }
            MethodId::INTEGER_TO_S_RADIX => {
                let note = self.args_note(node);
                let site = self.raise_site(note);
                let site = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::IntToSRadix,
                    args: smallvec![operands[0], operands[1], site],
                }));
            }
            MethodId::KERNEL_PRINT if let Some(byte) = chr_byte => {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::PutcI64,
                    args: smallvec![byte],
                });
                return None;
            }
            MethodId::FILE_OPEN => return Some(self.file_open(overload, operands)),
            MethodId::FILE_BINREAD | MethodId::FILE_BASENAME => {
                let (func, args) = match method {
                    MethodId::FILE_BINREAD => {
                        (RuntimeFn::FileBinread, self.sited(smallvec![operands[0]]))
                    }
                    _ => (RuntimeFn::FileBasename, smallvec![operands[0]]),
                };
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func,
                    args,
                }));
            }
            MethodId::FILE_EXPAND_PATH => {
                let dir = match operands.get(1) {
                    Some(&d) => d,
                    // Not a null: "." expands to the working directory.
                    None => self.value(Repr::Ptr, |dst| Inst::ConstStr {
                        dst,
                        val: Box::from(&b"."[..]),
                        binary: false,
                    }),
                };
                let args = self.sited(smallvec![operands[0], dir]);
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::FileExpandPath,
                    args,
                }));
            }
            MethodId::FILE_BINWRITE => {
                let args = self.sited(smallvec![operands[0], operands[1]]);
                return Some(self.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::FileBinwrite,
                    args,
                }));
            }
            MethodId::FILE_READABLE => {
                let args = self.sited(smallvec![operands[0]]);
                return Some(self.value(Repr::I8, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::FileReadable,
                    args,
                }));
            }
            MethodId::FILE_DELETE => {
                let args = self.sited(smallvec![operands[0]]);
                return Some(self.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::FileDelete,
                    args,
                }));
            }
            MethodId::IO_WRITE => {
                let line = overload & 1 == 1;
                let line = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: line });
                let args = self.sited(smallvec![operands[0], operands[1], line]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::IoWrite,
                    args,
                });
                return None;
            }
            MethodId::IO_GETS => return Some(self.io_gets(operands[0])),
            MethodId::IO_CLOSE => {
                self.io_close(operands[0]);
                return None;
            }
            MethodId::STREAM_WRITE => {
                let fd = i64::from(overload >> 1);
                let fd = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: fd });
                let line = overload & 1 == 1;
                let line = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: line });
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::WriteStr,
                    args: smallvec![fd, operands[0], line],
                });
                return None;
            }
            MethodId::PROCESS_CLOCK_GETTIME_UNIT => {
                let div = self.value(Repr::I64, |dst| Inst::ConstInt {
                    dst,
                    val: check::CLOCK_DIVISORS[overload as usize],
                });
                let args = self.sited(smallvec![operands[0], div]);
                let raw = self.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ClockGettimeInt,
                    args,
                });
                return Some(self.int_tag(raw));
            }
            MethodId::PROCESS_CLOCK_GETTIME => {
                let args = self.sited(smallvec![operands[0]]);
                return Some(self.value(Repr::F64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ClockGettime,
                    args,
                }));
            }
            MethodId::ARRAY_SLICE_RAW => {
                let Ty::Array(elem) = self.ty(node) else {
                    unreachable!("checked Array slice")
                };
                let kind = elem.array_elem_kind().expect("checked storable");
                let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
                    dst,
                    val: i64::from(kind),
                });
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ArraySlice,
                    args: smallvec![operands[0], operands[1], operands[2], kind],
                }));
            }
            MethodId::ARRAY_ROTATE_RAW => {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::ArrayRotate,
                    args: smallvec![operands[0], operands[1]],
                });
                return Some(operands[0]);
            }
            MethodId::ARRAY_FILL_RAW => {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::ArrayFillFirst,
                    args: smallvec![operands[0]],
                });
                return Some(operands[0]);
            }
            MethodId::ARRAY_SPLICE_RAW => {
                let [arr, start, stop, other] = operands[..] else {
                    unreachable!("checked Array splice")
                };
                // Not `stop - start` as the size: `other.size` is what the
                // prelude's `m == len` branch fixes, so LLVM sees the constant.
                let m = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr: other });
                let d = self.value(Repr::I64, |dst| Inst::ISubNsw {
                    dst,
                    a: stop,
                    b: start,
                });
                let same = self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Eq,
                    a: m,
                    b: d,
                });
                let (copy, resize) = self.split(same);
                let done = self.f.new_block();
                self.cur = copy;
                self.push(Inst::ArrayCopy {
                    arr,
                    at: start,
                    src: other,
                    len: m,
                });
                self.push(Inst::Jump {
                    target: done,
                    args: smallvec![],
                });
                self.cur = resize;
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::ArraySplice,
                    args: smallvec![arr, start, stop, other],
                });
                self.push(Inst::Jump {
                    target: done,
                    args: smallvec![],
                });
                self.cur = done;
                return Some(operands[0]);
            }
            MethodId::ARRAY_TIMES_RAW | MethodId::ARRAY_CAPACITY_RAW => {
                let Ty::Array(elem) = self.ty(node) else {
                    unreachable!("checked Array primitive")
                };
                let kind = elem.array_elem_kind().expect("checked storable");
                let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
                    dst,
                    val: i64::from(kind),
                });
                let (func, args) = if method == MethodId::ARRAY_TIMES_RAW {
                    (
                        RuntimeFn::ArrayTimes,
                        smallvec![operands[0], operands[1], kind],
                    )
                } else {
                    (RuntimeFn::ArrayWithCapacity, smallvec![operands[1], kind])
                };
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func,
                    args,
                }));
            }
            MethodId::ARRAY_PACK_BYTES => {
                // Not the format: the checker takes only the byte formats.
                let args = self.sited(smallvec![operands[0]]);
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ArrayPackBytes,
                    args,
                }));
            }
            MethodId::ARRAY_TRANSPOSE_RAW => {
                let Ty::Array(row) = self.ty(node) else {
                    unreachable!("checked Array primitive")
                };
                let Ty::Array(elem) = &**row else {
                    unreachable!("checked Array of Arrays")
                };
                let kind = elem.array_elem_kind().expect("checked storable");
                let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
                    dst,
                    val: i64::from(kind),
                });
                let args = self.sited(smallvec![operands[0], kind]);
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ArrayTranspose,
                    args,
                }));
            }
            MethodId::ARRAY_SORT_BY => {
                let args = self.sited(smallvec![operands[0], operands[1]]);
                return Some(self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::ArraySortBy,
                    args,
                }));
            }
            MethodId::FLOAT_ROUND_DIGITS => {
                return Some(self.value(Repr::F64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::FloatRound,
                    args: smallvec![operands[0], operands[1]],
                }));
            }
            MethodId::KERNEL_PUTS if overload == check::PUTS_UNION => {
                let mut val = operands[0];
                if self.f.repr(val) == Repr::Ptr {
                    let from = Boxed::Ptr;
                    val = self.value(Repr::Tagged, |dst| Inst::Box { dst, val, from });
                }
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::PutsTagged,
                    args: smallvec![val],
                });
                return None;
            }
            MethodId::KERNEL_PUTS if overload == check::PUTS_TUPLE => {
                let recv = front::arg_values(&node.as_call_node().expect("`puts` is a call"))
                    .next()
                    .expect("checked argument");
                self.puts_tuple(operands[0], self.used_ty(&recv));
                return None;
            }
            MethodId::KERNEL_PUTS if overload == check::PUTS_ARRAY => {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::PutsArray,
                    args: smallvec![operands[0]],
                });
                return None;
            }
            _ => {}
        }
        if method == MethodId::STRING_B {
            if let Some(val) = self.literal_bytes(operands[0]) {
                let lit = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                    dst,
                    val,
                    binary: true,
                });
                return Some(self.str_lit(lit));
            }
        }
        if let Some(func) = check::builtin_for(method, overload).and_then(|b| b.runtime) {
            let args: Args = operands.iter().copied().collect();
            let Some(repr) = func.ret() else {
                self.push(Inst::CallRuntime {
                    dst: None,
                    func,
                    args,
                });
                return None;
            };
            let v = self.value(repr, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func,
                args,
            });
            if method == MethodId::STRING_NE {
                return Some(self.value(Repr::I8, |dst| Inst::BNot { dst, a: v }));
            }
            return Some(v);
        }
        if method == MethodId::BOOL_NOT {
            let a = operands[0];
            return Some(self.node_value(node, |dst| Inst::BNot { dst, a }));
        }
        if let Some(v) = self.numeric(method, overload, operands) {
            self.contract_mul_add(node, v, operands);
            return Some(v);
        }
        let (a, b) = (operands[0], operands[1]);
        // Not short-circuit: `&` and `|` are calls, so both operands ran.
        if matches!(method, MethodId::BOOL_AND | MethodId::BOOL_OR) {
            let and = method == MethodId::BOOL_AND;
            let k = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: !and });
            let (a, b) = if and { (b, k) } else { (k, b) };
            let cond = operands[0];
            return Some(self.value(Repr::I8, |dst| Inst::Select { dst, cond, a, b }));
        }
        let op = match method {
            MethodId::SYMBOL_EQ | MethodId::BOOL_EQ => CmpOp::Eq,
            MethodId::SYMBOL_NE | MethodId::BOOL_NE | MethodId::BOOL_XOR => CmpOp::Ne,
            m => unreachable!("no lowering for {m:?}"),
        };
        // Not a Tagged compare: a Symbol or a Bool in a union is one word.
        let (a, b) = match (self.f.repr(a), self.f.repr(b)) {
            (Repr::Tagged, r @ (Repr::Ptr | Repr::I8)) => {
                let from = Boxed::of(r).expect("a Symbol or a Bool boxes");
                let b = self.value(Repr::Tagged, |dst| Inst::Box { dst, val: b, from });
                (self.int_word(a), self.int_word(b))
            }
            _ => (a, b),
        };
        Some(self.value(Repr::I8, |dst| Inst::ICmp { dst, op, a, b }))
    }

    fn is_a(&mut self, node: &Node<'pr>, recv: Option<Value>) -> Value {
        let call = node.as_call_node().expect("`is_a?` is a call");
        let recv_ty = self.ty(&call.receiver().expect("checked `is_a?` has a receiver"));
        let table = self.table;
        match table.tests.get(&NodeId::of(node)) {
            None => self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
            Some(m) => self.type_test(recv_ty, recv, m),
        }
    }

    fn type_test(&mut self, recv_ty: &Ty, recv: Option<Value>, m: &check::IsA) -> Value {
        if m.always {
            return self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true });
        }
        let val = recv.expect("a union has a run-time value");
        let test = match (&m.ty, m.class) {
            (Ty::Nil, _) => return self.value(Repr::I8, |dst| Inst::IsNil { dst, val }),
            // Not a class check: a nullable pointer holds one class or nil.
            (_, None | Some((_, _, true))) if recv_ty.repr() == Repr::Ptr => Test::Truthy,
            (_, Some((lo, hi, _))) => Test::Class(lo, hi),
            (Ty::Int, _) => Test::Int,
            (Ty::Bool, _) => Test::Bool,
            (Ty::Float, _) => Test::Float,
            (Ty::String, _) => Test::Class(pleon_abi::CLASS_STRING, pleon_abi::CLASS_STRING + 1),
            (Ty::Symbol | Ty::Symbols(_), _) => {
                Test::Class(pleon_abi::CLASS_SYMBOL, pleon_abi::CLASS_SYMBOL + 1)
            }
            (Ty::Array(_), _) => Test::Class(pleon_abi::CLASS_ARRAY, pleon_abi::CLASS_ARRAY + 1),
            (Ty::Hash(_), _) => Test::Class(pleon_abi::CLASS_HASH, pleon_abi::CLASS_HASH + 1),
            (Ty::Tuple(_), _) => Test::Class(pleon_abi::CLASS_TUPLE, pleon_abi::CLASS_TUPLE + 1),
            (t, _) => unreachable!("no test for {t:?}"),
        };
        self.value(Repr::I8, |dst| Inst::Test { dst, val, test })
    }

    fn push_part(&mut self, buf: Value, v: Value, part: Interp) {
        let (func, v) = match part {
            Interp::Str => (RuntimeFn::StrBufPushStr, v),
            Interp::Int => (RuntimeFn::StrBufPushIntTagged, v),
            Interp::Float => (RuntimeFn::StrBufPushFloat, v),
            Interp::Class => (RuntimeFn::StrBufPushStr, self.class_name(v)),
            Interp::Nothing => unreachable!("nil writes nothing"),
            Interp::Tagged => (RuntimeFn::StrBufPushTagged, self.tagged_word(v)),
        };
        self.push(Inst::CallRuntime {
            dst: None,
            func,
            args: smallvec![buf, v],
        });
    }

    // Not pairwise `StrConcat`: k parts would allocate k-1 times and recopy
    // the prefix each time.
    fn interpolate(&mut self, string: &InterpolatedStringNode<'pr>) -> Value {
        let mut parts: SmallVec<[(Value, Interp, Option<&Ty>); 4]> = SmallVec::new();
        let mut literal_len = 0;
        let mut embedded_only = true;
        let last_code = (string.parts().iter().enumerate())
            .filter(|(_, p)| p.as_string_node().is_none())
            .last()
            .map(|(i, _)| i);
        for (i, part) in string.parts().iter().enumerate() {
            if let Some(literal) = part.as_string_node() {
                literal_len += literal.unescaped().len();
                embedded_only = false;
            }
            let Some(embedded) = part.as_embedded_statements_node() else {
                let v = self.expr(&part).expect("string literal part");
                parts.push((v, Interp::Str, None));
                continue;
            };
            // `#{}` is `nil.to_s`.
            let Some(e) = embedded.statements().and_then(|s| s.body().first()) else {
                continue;
            };
            let v = self.expr(&e);
            let ty = self.ty(&e);
            let part = check::interpolable(ty).expect("checked interpolable");
            if part == Interp::Nothing {
                continue;
            }
            let v = v.expect("an interpolated value");
            match part {
                Interp::Tagged if self.f.repr(v) == Repr::I8 => {
                    let s = self.inspect(Some(v), &Ty::Bool);
                    parts.push((s, Interp::Str, None));
                }
                // Not written later: CRuby converts an Array before the next
                // part runs, which may change it.
                Interp::Tagged if Some(i) < last_code && holds_array(ty) => {
                    let s = self.value_string(Some(v));
                    parts.push((s, Interp::Str, None));
                }
                // Not unboxed on nil first: the runtime writes nothing for it.
                Interp::Tagged => parts.push((v, part, None)),
                _ if ty.has_nil() => parts.push((v, part, Some(ty))),
                Interp::Class => {
                    let name = self.class_name(v);
                    parts.push((name, Interp::Str, None));
                }
                part => parts.push((v, part, None)),
            }
        }
        match parts[..] {
            [] => {
                let lit = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                    dst,
                    val: Box::default(),
                    binary: false,
                });
                self.str_lit(lit)
            }
            [(v, Interp::Str, None)] if embedded_only => {
                self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrDup,
                    args: smallvec![v],
                })
            }
            [(v, Interp::Str, None)] => v,
            // Split on nil rather than a buffer: nil is a fresh empty string.
            [(v, Interp::Str, Some(wide))] if embedded_only => {
                let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: v });
                let (t, e) = self.split(nil);
                let (before, live) = (self.vars.clone(), self.live);
                self.cur = t;
                let empty = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                    dst,
                    val: Box::default(),
                    binary: false,
                });
                let empty = self.str_lit(empty);
                let skip = self.arm(Some(empty), before);
                self.cur = e;
                self.live = live;
                let s = self.unbox(Some(v), wide, &check::without_nil(wide));
                let dup = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrDup,
                    args: smallvec![s.expect("a string to copy")],
                });
                let copy = self.arm(Some(dup), Vec::new());
                self.join([skip, copy], Some(Repr::Ptr))
                    .expect("a joined string")
            }
            [(v, part @ (Interp::Int | Interp::Float), None)] => {
                self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: if part == Interp::Int {
                        RuntimeFn::IntToSTagged
                    } else {
                        RuntimeFn::FloatToS
                    },
                    args: smallvec![v],
                })
            }
            _ => {
                let cap = self.value(Repr::I64, |dst| Inst::ConstInt {
                    dst,
                    val: literal_len as i64,
                });
                let buf = self.value(Repr::Raw, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrBufNew,
                    args: smallvec![cap],
                });
                for (v, part, nilable) in parts {
                    let Some(wide) = nilable else {
                        self.push_part(buf, v, part);
                        continue;
                    };
                    let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: v });
                    let (t, e) = self.split(nil);
                    let (before, live) = (self.vars.clone(), self.live);
                    self.cur = t;
                    let skip = self.arm(None, before);
                    self.cur = e;
                    self.live = live;
                    let v = self.unbox(Some(v), wide, &check::without_nil(wide));
                    self.push_part(buf, v.expect("a value to write"), part);
                    let write = self.arm(None, Vec::new());
                    self.join([skip, write], None);
                }
                self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrBufFinish,
                    args: smallvec![buf],
                })
            }
        }
    }

    // Not across statements or locals: like clang's `-ffp-contract=on`, only a
    // multiply written as an operand of this add or subtract fuses with it.
    fn contract_mul_add(&mut self, node: &Node<'pr>, v: Value, operands: &[Value]) {
        if self.f.repr(v) != Repr::F64 {
            return;
        }
        let Some(written) = Self::added_operands(node) else {
            return;
        };
        if !matches!(self.fbin_mut(v), Some((FOp::Add | FOp::Sub, _))) {
            return;
        }
        let mut fused = false;
        for (n, &x) in written.into_iter().zip(operands) {
            let written_mul = n.is_some_and(|n| {
                strip_parens(n)
                    .as_call_node()
                    .is_some_and(|c| c.name().as_slice() == b"*")
            });
            if !written_mul {
                continue;
            }
            if let Some((FOp::Mul, contract)) = self.fbin_mut(x) {
                *contract = true;
                fused = true;
            }
        }
        if let Some((_, contract)) = self.fbin_mut(v).filter(|_| fused) {
            *contract = true;
        }
    }

    // Not a read of the variable `x += y` updates: it is never a written multiply.
    fn added_operands(node: &Node<'pr>) -> Option<SmallVec<[Option<Node<'pr>>; 2]>> {
        let add_or_sub = |op: &[u8]| matches!(op, b"+" | b"-");
        if let Some(call) = node.as_call_node() {
            return add_or_sub(call.name().as_slice()).then(|| {
                call.receiver()
                    .into_iter()
                    .chain(front::arg_values(&call))
                    .map(Some)
                    .collect()
            });
        }
        let (op, value) = if let Some(w) = node.as_local_variable_operator_write_node() {
            (w.binary_operator(), w.value())
        } else {
            let w = node.as_instance_variable_operator_write_node()?;
            (w.binary_operator(), w.value())
        };
        add_or_sub(op.as_slice()).then(|| smallvec![None, Some(value)])
    }

    fn fbin_mut(&mut self, v: Value) -> Option<(FOp, &mut bool)> {
        self.f.blocks[self.cur.0 as usize]
            .insts
            .iter_mut()
            .rev()
            .find_map(|i| match i {
                Inst::FBin {
                    dst, op, contract, ..
                } if *dst == v => Some((*op, contract)),
                _ => None,
            })
    }

    // Not part of `call`'s Integer path: Float operands mix in by overload,
    // and Integer ones convert first, as Ruby's coercion does.
    fn numeric(&mut self, method: MethodId, overload: u32, ops: &[Value]) -> Option<Value> {
        let (un, to_int) = match method {
            MethodId::FLOAT_NEG => (FUn::Neg, false),
            MethodId::FLOAT_ABS => (FUn::Abs, false),
            MethodId::FLOAT_FLOOR => (FUn::Floor, true),
            MethodId::FLOAT_CEIL => (FUn::Ceil, true),
            MethodId::FLOAT_ROUND => (FUn::Round, true),
            MethodId::FLOAT_TO_I => return Some(self.float_to_int(ops[0])),
            MethodId::FLOAT_TO_F => return Some(ops[0]),
            MethodId::MATH => return Some(self.math(ops, overload)),
            _ => return self.numeric_binary(method, overload, ops),
        };
        let a = ops[0];
        let v = self.value(Repr::F64, |dst| Inst::FUnary { dst, op: un, a });
        if !to_int {
            return Some(v);
        }
        Some(self.float_to_int(v))
    }

    // Not every builtin: `check::promote_kind` admits only these with
    // an Integer operand or result.
    fn promote_call(
        &mut self,
        node: &Node<'pr>,
        method: MethodId,
        overload: u32,
        kind: Option<Promote>,
        operands: &[Value],
    ) -> Option<Option<Value>> {
        let puts = |cx: &mut Self, func, v| {
            cx.push(Inst::CallRuntime {
                dst: None,
                func,
                args: smallvec![v],
            });
        };
        match method {
            MethodId::INTEGER_DIVMOD if overload == check::WITH_SAME => {
                let (a, b) = (operands[0], operands[1]);
                let q = self.int_div_mod(Promote::Div, a, b);
                let m = self.int_div_mod(Promote::Mod, a, b);
                Some(Some(self.tuple_new(self.ty(node), &[q, m])))
            }
            MethodId::KERNEL_P if operands.len() == 1 && matches!(self.ty(node), Ty::Int) => {
                puts(self, RuntimeFn::PutsIntTagged, operands[0]);
                Some(Some(operands[0]))
            }
            _ => match kind {
                Some(Promote::Pass) | None => None,
                Some(kind) => Some(Some(self.promote_integer(kind, operands))),
            },
        }
    }

    fn raw_indices(
        &mut self,
        method: MethodId,
        overload: u32,
        operands: &[Value],
    ) -> SmallVec<[Value; 4]> {
        use MethodId as M;
        let mut ops: SmallVec<[Value; 4]> = operands.iter().copied().collect();
        let (longs, chars, words): (&[usize], &[usize], &[usize]) = match method {
            M::ARRAY_FETCH | M::ARRAY_SET | M::ARRAY_AT | M::ARRAY_FIRST | M::ARRAY_LAST => {
                (&[1], &[], &[])
            }
            M::STRING_AT | M::STRING_GETBYTE | M::STRING_GETBYTE_FETCH | M::STRING_MUL => {
                (&[1], &[], &[])
            }
            M::STRING_SLICE | M::ARRAY_SLICE_RAW | M::ARRAY_SPLICE_RAW => (&[1, 2], &[], &[]),
            M::ARRAY_ROTATE_RAW | M::ARRAY_TIMES_RAW | M::ARRAY_CAPACITY_RAW => (&[1], &[], &[]),
            M::STRING_INDEX => (&[2], &[], &[]),
            M::STRING_SETBYTE => (&[1], &[], &[2]),
            M::FLOAT_ROUND_DIGITS => (&[1], &[], &[]),
            M::PROCESS_CLOCK_GETTIME | M::PROCESS_CLOCK_GETTIME_UNIT => (&[0], &[], &[]),
            M::KERNEL_PUTC if overload == check::PUTC_INT => (&[0], &[], &[]),
            M::STRING_APPEND if overload == check::APPEND_CODEPOINT => (&[], &[1], &[]),
            M::INTEGER_CHR => (&[], &[0], &[]),
            M::INTEGER_TO_S_RADIX => (&[1], &[], &[]),
            _ => (&[], &[], &[]),
        };
        for (positions, narrow) in [
            (longs, Narrow::Long),
            (chars, Narrow::Char),
            (words, Narrow::LowWord),
        ] {
            for &i in positions {
                let Some(v) = ops.get_mut(i).filter(|v| self.f.repr(**v) == Repr::Tagged) else {
                    continue;
                };
                let x = *v;
                *v = match narrow {
                    Narrow::Long => self.int_raw(x),
                    Narrow::Char => self.int_char(x),
                    Narrow::LowWord => self.int_low_word(x),
                };
            }
        }
        ops
    }

    // Not NUM2LONG's message: CRuby checks a codepoint's range first.
    fn int_char(&mut self, v: Value) -> Value {
        if let Some(raw) = self.fixnum_literal(v) {
            return raw;
        }
        let fixnum = self.int_fixnums(&[v]);
        self.int_paths(
            fixnum,
            Repr::I64,
            |cx, _| cx.fixnum_value(v),
            |cx| {
                let msg = Cow::Borrowed("bignum out of char range");
                cx.raise_message(&(pleon_abi::exc::KIND_RANGE, msg));
                cx.push(Inst::Unreachable);
                cx.cur = cx.f.new_block();
                cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 })
            },
        )
    }

    // Not NUM2LONG: `setbyte` keeps the low byte of any Integer.
    fn int_low_word(&mut self, v: Value) -> Value {
        if let Some(&raw) = self.tagged_from.get(&v) {
            return raw;
        }
        if let Some(raw) = self.fixnum_literal(v) {
            return raw;
        }
        let fixnum = self.int_fixnums(&[v]);
        self.int_paths(
            fixnum,
            Repr::I64,
            |cx, _| cx.fixnum_value(v),
            |cx| cx.int_runtime(RuntimeFn::IntLowWord, &[v]),
        )
    }

    // Not a static object: a Bignum keeps its digits in the runtime's own
    // layout, so the literal is parsed where it runs.
    fn big_literal(&mut self, int: &ruby_prism::IntegerNode<'pr>) -> Value {
        let val = front::integer_decimal(int).into_bytes().into_boxed_slice();
        let s = self.value(Repr::Ptr, |dst| Inst::ConstStr {
            dst,
            val,
            binary: false,
        });
        self.int_runtime(RuntimeFn::IntFromDecimal, &[s])
    }

    fn tagged_int(&mut self, n: i64) -> Value {
        if !(pleon_abi::FIXNUM_MIN..=pleon_abi::FIXNUM_MAX).contains(&n) {
            let word = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: n });
            return self.int_tag(word);
        }
        let val = (n << 1) | 1;
        let word = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
        let tagged = self.value(Repr::Tagged, |dst| Inst::Retag { dst, val: word });
        self.fixnum_consts.insert(tagged, n);
        tagged
    }

    fn fixnum_literal(&mut self, v: Value) -> Option<Value> {
        let val = *self.fixnum_consts.get(&v)?;
        Some(self.value(Repr::I64, |dst| Inst::ConstInt { dst, val }))
    }

    fn int_word(&mut self, v: Value) -> Value {
        self.value(Repr::I64, |dst| Inst::Retag { dst, val: v })
    }

    // Not a re-test of a result: an op's join carries whether its result is a
    // fixnum, so the next op reads that flag and LLVM threads the inline path.
    fn int_fixnums(&mut self, vals: &[Value]) -> Value {
        let quiet = std::mem::replace(&mut self.unset_quiet, true);
        let cond = self.int_fixnums_of(vals);
        self.unset_quiet = quiet;
        let words: SmallVec<[Value; 2]> = (vals.iter().copied())
            .filter(|v| self.maybe_unset.contains_key(v))
            .collect();
        if !words.is_empty() {
            self.fixnum_tests.insert(cond, words);
        }
        cond
    }

    fn int_fixnums_of(&mut self, vals: &[Value]) -> Value {
        let (known, unknown): (SmallVec<[Value; 2]>, SmallVec<[Value; 2]>) = vals
            .iter()
            .copied()
            .partition(|v| self.fixnum_flags.contains_key(v));
        let mut acc = None;
        if !unknown.is_empty() || known.is_empty() {
            let one = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
            let mut low = one;
            for &v in &unknown {
                let a = self.int_word(v);
                low = self.value(Repr::I64, |dst| Inst::IBit {
                    dst,
                    op: BitOp::And,
                    a,
                    b: low,
                });
            }
            let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
            acc = Some(self.value(Repr::I8, |dst| Inst::ICmp {
                dst,
                op: CmpOp::Ne,
                a: low,
                b: zero,
            }));
        }
        for v in known {
            let flag = self.fixnum_flags[&v];
            acc = Some(match acc {
                None => flag,
                Some(cond) => {
                    let no = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false });
                    self.value(Repr::I8, |dst| Inst::Select {
                        dst,
                        cond,
                        a: flag,
                        b: no,
                    })
                }
            });
        }
        acc.expect("a test")
    }

    // Not one runtime call per op: fixnums stay inline, and only a mixed or
    // overflowing operation reaches the runtime, on a cold edge.
    fn int_paths(
        &mut self,
        fixnums: Value,
        repr: Repr,
        fast: impl FnOnce(&mut Self, BlockId) -> Value,
        slow: impl FnOnce(&mut Self) -> Value,
    ) -> Value {
        let (fast_b, slow_b, join) = (self.f.new_block(), self.f.new_block(), self.f.new_block());
        let result = self.f.new_value(repr);
        self.f.push_param(join, result);
        let flag = (repr == Repr::Tagged).then(|| {
            let flag = self.f.new_value(Repr::I8);
            self.f.push_param(join, flag);
            self.fixnum_flags.insert(result, flag);
            flag
        });
        self.f.cold.insert(slow_b);
        self.f.int_joins.push(join);
        self.f.int_slow.insert(slow_b);
        let holds = self.stored_holds();
        self.push(Inst::Branch {
            cond: fixnums,
            then_: Box::new((fast_b, smallvec![])),
            else_: Box::new((slow_b, smallvec![])),
        });
        self.forget(self.cur);
        if holds && let Some(s) = &mut self.stored {
            s.holds.extend([(fast_b, 0), (slow_b, 0)]);
        }
        self.cur = fast_b;
        let tested: SmallVec<[Value; 2]> = (self.fixnum_tests.get(&fixnums).into_iter().flatten())
            .copied()
            .filter(|&w| self.unset_exempt.insert(w))
            .collect();
        let v = fast(self, slow_b);
        for w in tested {
            self.unset_exempt.remove(&w);
        }
        let (fast_end, mut held) = (self.cur, holds);
        held = held && self.holds_at(fast_end);
        let mut args: Args = smallvec![v];
        if flag.is_some() {
            args.push(self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true }));
        }
        self.push(Inst::Jump { target: join, args });
        self.cur = slow_b;
        let v = slow(self);
        let mut args: Args = smallvec![v];
        if flag.is_some() {
            args.push(self.int_fixnums(&[v]));
        }
        held = held && self.holds_at(self.cur);
        self.push(Inst::Jump { target: join, args });
        self.forget(fast_end);
        self.forget(self.cur);
        if held && let Some(s) = &mut self.stored {
            s.holds.push((join, 0));
        }
        self.cur = join;
        result
    }

    fn int_runtime(&mut self, func: RuntimeFn, args: &[Value]) -> Value {
        let repr = func.ret().expect("returns an Integer word");
        let args: Args = args.iter().copied().collect();
        self.value(repr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func,
            args,
        })
    }

    // Not a RangeError of its own: a Bignum where a C long is needed raises
    // what CRuby's NUM2LONG raises.
    fn int_raw(&mut self, v: Value) -> Value {
        if let Some(&raw) = self.tagged_from.get(&v) {
            return raw;
        }
        if let Some(raw) = self.fixnum_literal(v) {
            return raw;
        }
        let fixnum = self.int_fixnums(&[v]);
        self.int_paths(
            fixnum,
            Repr::I64,
            |cx, _| cx.fixnum_value(v),
            |cx| {
                let args = cx.sited(smallvec![v]);
                cx.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::IntToLong,
                    args,
                })
            },
        )
    }

    fn fixnum_value(&mut self, v: Value) -> Value {
        let word = self.int_word(v);
        let one = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
        self.int_shr(word, one)
    }

    fn int_shr(&mut self, a: Value, b: Value) -> Value {
        self.value(Repr::I64, |dst| Inst::IBit {
            dst,
            op: BitOp::Sar,
            a,
            b,
        })
    }

    fn int_tag(&mut self, v: Value) -> Value {
        let tagged = self.value(Repr::Tagged, |dst| Inst::Box {
            dst,
            val: v,
            from: Boxed::Int,
        });
        self.tagged_from.insert(tagged, v);
        tagged
    }

    // Not for a Bignum: only where a fixnum test dominates it.
    fn int_unbox(&mut self, val: Value) -> Value {
        self.value(Repr::I64, |dst| Inst::Unbox {
            dst,
            val,
            to: Boxed::Int,
        })
    }

    fn int_div_mod(&mut self, kind: Promote, a: Value, b: Value) -> Value {
        let zero = self.tagged_int(0);
        let eq = self.promote_integer(Promote::Cmp(CmpOp::Eq), &[b, zero]);
        let raise = self.zero_div_block();
        self.branch_to(eq, raise);
        let fixnums = self.int_fixnums(&[a, b]);
        self.int_paths(
            fixnums,
            Repr::Tagged,
            |cx, on_ovf| {
                let (x, y) = (cx.int_unbox(a), cx.int_unbox(b));
                let r = match kind {
                    Promote::Div => cx.value(Repr::I64, |dst| Inst::IDivOvf {
                        dst,
                        a: x,
                        b: y,
                        on_ovf,
                    }),
                    _ => cx.value(Repr::I64, |dst| Inst::IMod { dst, a: x, b: y }),
                };
                cx.int_tag(r)
            },
            |cx| {
                let func = match kind {
                    Promote::Div => RuntimeFn::IntDiv,
                    _ => RuntimeFn::IntMod,
                };
                cx.int_runtime(func, &[a, b])
            },
        )
    }

    fn promote_integer(&mut self, kind: Promote, ops: &[Value]) -> Value {
        let a = ops[0];
        let one = |cx: &mut Self| cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
        let arith = |cx: &mut Self, func: RuntimeFn, b: Value| {
            let fixnums = cx.int_fixnums(&[a, b]);
            // Not the XOR on the accumulator: `s + (v ^ 1)` is an add recurrence
            // LLVM folds, `v + (s ^ 1)` is not.
            let carried = |cx: &Self, v: Value| {
                !cx.fixnum_flags.contains_key(&v) && cx.f.is_non_entry_param(v)
            };
            let flip_a = func == RuntimeFn::IntAdd && carried(cx, b) && !carried(cx, a);
            if func == RuntimeFn::IntAdd {
                let block = cx.cur;
                let (value, step) = if flip_a { (b, a) } else { (a, b) };
                (cx.f.step_sites).push(StepSite {
                    block,
                    cond: fixnums,
                    value,
                    step,
                });
            }
            let from_raw = matches!(func, RuntimeFn::IntAdd | RuntimeFn::IntSub)
                && cx.tagged_from.contains_key(&a)
                && cx.fixnum_consts.contains_key(&b);
            let result = cx.int_paths(
                fixnums,
                Repr::Tagged,
                |cx, on_ovf| {
                    let (x, y) = (cx.int_word(a), cx.int_word(b));
                    let (x, y) = if flip_a { (y, x) } else { (x, y) };
                    let one = one(cx);
                    let even = cx.value(Repr::I64, |dst| Inst::IBit {
                        dst,
                        op: BitOp::Xor,
                        a: y,
                        b: one,
                    });
                    let r = match func {
                        RuntimeFn::IntAdd => {
                            let sum = cx.value(Repr::I64, |dst| Inst::IAddOvf {
                                dst,
                                a: x,
                                b: even,
                                on_ovf,
                            });
                            cx.f.untag_adds.insert(sum);
                            sum
                        }
                        RuntimeFn::IntSub => cx.value(Repr::I64, |dst| Inst::ISubOvf {
                            dst,
                            a: x,
                            b: even,
                            on_ovf,
                        }),
                        _ => {
                            let half = cx.int_shr(x, one);
                            let p = cx.value(Repr::I64, |dst| Inst::IMulOvf {
                                dst,
                                a: half,
                                b: even,
                                on_ovf,
                            });
                            cx.value(Repr::I64, |dst| Inst::IBit {
                                dst,
                                op: BitOp::Or,
                                a: p,
                                b: one,
                            })
                        }
                    };
                    cx.value(Repr::Tagged, |dst| Inst::Retag { dst, val: r })
                },
                |cx| cx.int_runtime(func, &[a, b]),
            );
            if from_raw {
                cx.stepped.insert(result);
            }
            result
        };
        let negate = |cx: &mut Self, func: RuntimeFn| {
            let fixnums = cx.int_fixnums(&[a]);
            cx.int_paths(
                fixnums,
                Repr::Tagged,
                |cx, on_ovf| {
                    let x = cx.int_word(a);
                    let two = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 2 });
                    let neg = cx.value(Repr::I64, |dst| Inst::ISubOvf {
                        dst,
                        a: two,
                        b: x,
                        on_ovf,
                    });
                    let r = if func == RuntimeFn::IntAbs {
                        let zero = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                        let below = cx.value(Repr::I8, |dst| Inst::ICmp {
                            dst,
                            op: CmpOp::Lt,
                            a: x,
                            b: zero,
                        });
                        cx.value(Repr::I64, |dst| Inst::Select {
                            dst,
                            cond: below,
                            a: neg,
                            b: x,
                        })
                    } else {
                        neg
                    };
                    cx.value(Repr::Tagged, |dst| Inst::Retag { dst, val: r })
                },
                |cx| cx.int_runtime(func, &[a]),
            )
        };
        match kind {
            Promote::Arith(func) => arith(self, func, ops[1]),
            Promote::Step(func) => {
                let b = self.tagged_int(1);
                arith(self, func, b)
            }
            Promote::Unary(func) => negate(self, func),
            Promote::Cmp(op @ (CmpOp::Lt | CmpOp::Le | CmpOp::Gt | CmpOp::Ge)) => {
                let b = ops[1];
                let fixnums = self.int_fixnums(&[a, b]);
                let result = self.int_paths(
                    fixnums,
                    Repr::I8,
                    |cx, _| {
                        let raw = |cx: &Self, v| cx.tagged_from.get(&v).copied();
                        // Not the tagged words for `length - 1` either: the bound check on `a[j]` under `j <= last` needs it.
                        let (x, y) = match (raw(cx, a), raw(cx, b)) {
                            (None, None)
                                if !cx.stepped.contains(&a) && !cx.stepped.contains(&b) =>
                            {
                                // Not untagged here: two shifts on every compare (tak +16%).
                                (cx.int_word(a), cx.int_word(b))
                            }
                            // Not the tagged words: SCEV cannot see through the tag, so
                            // `i < a.length` would not cover the bound check on `a[i]`.
                            (x, y) => (
                                x.unwrap_or_else(|| cx.int_unbox(a)),
                                y.unwrap_or_else(|| cx.int_unbox(b)),
                            ),
                        };
                        cx.value(Repr::I8, |dst| Inst::ICmp {
                            dst,
                            op,
                            a: x,
                            b: y,
                        })
                    },
                    |cx| {
                        let c = cx.int_runtime(RuntimeFn::IntCmp, &[a, b]);
                        let zero = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                        cx.value(Repr::I8, |dst| Inst::ICmp {
                            dst,
                            op,
                            a: c,
                            b: zero,
                        })
                    },
                );
                // Not `<=`: `i <= n` leaves `i + 1` one past `n`, which may not be a fixnum.
                let bounded = match op {
                    CmpOp::Lt => Some(a),
                    CmpOp::Gt => Some(b),
                    _ => None,
                };
                if let Some(bounded) = bounded {
                    let join = self.cur;
                    (self.f.below_facts).push(BelowFact {
                        join,
                        result,
                        bounded,
                    });
                }
                result
            }
            Promote::Spaceship => {
                let b = ops[1];
                let fixnums = self.int_fixnums(&[a, b]);
                let cmp = self.int_paths(
                    fixnums,
                    Repr::I64,
                    |cx, _| {
                        let (x, y) = (cx.int_word(a), cx.int_word(b));
                        let word = |cx: &mut Self, val| {
                            cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val })
                        };
                        let (zero, one, minus) = (word(cx, 0), word(cx, 1), word(cx, -1));
                        let test = |cx: &mut Self, op| {
                            cx.value(Repr::I8, |dst| Inst::ICmp {
                                dst,
                                op,
                                a: x,
                                b: y,
                            })
                        };
                        let (lt, gt) = (test(cx, CmpOp::Lt), test(cx, CmpOp::Gt));
                        let up = cx.value(Repr::I64, |dst| Inst::Select {
                            dst,
                            cond: gt,
                            a: one,
                            b: zero,
                        });
                        cx.value(Repr::I64, |dst| Inst::Select {
                            dst,
                            cond: lt,
                            a: minus,
                            b: up,
                        })
                    },
                    |cx| cx.int_runtime(RuntimeFn::IntCmp, &[a, b]),
                );
                self.int_tag(cmp)
            }
            Promote::Cmp(op) => {
                let b = ops[1];
                let lit = |cx: &Self, v: Value| cx.fixnum_consts.contains_key(&v);
                // Not the bignum path for a literal: bignums are normalised, so none equals a fixnum.
                let eq = if (lit(self, a) || lit(self, b))
                    && self.f.repr(a) == Repr::Tagged
                    && self.f.repr(b) == Repr::Tagged
                {
                    let (x, y) = (self.int_word(a), self.int_word(b));
                    self.value(Repr::I8, |dst| Inst::ICmp {
                        dst,
                        op: CmpOp::Eq,
                        a: x,
                        b: y,
                    })
                } else {
                    let fixnums = self.int_fixnums(&[a, b]);
                    self.int_paths(
                        fixnums,
                        Repr::I8,
                        |cx, _| {
                            let (x, y) = (cx.int_word(a), cx.int_word(b));
                            cx.value(Repr::I8, |dst| Inst::ICmp {
                                dst,
                                op: CmpOp::Eq,
                                a: x,
                                b: y,
                            })
                        },
                        |cx| cx.int_runtime(RuntimeFn::IntEq, &[a, b]),
                    )
                };
                if op == CmpOp::Ne {
                    self.value(Repr::I8, |dst| Inst::BNot { dst, a: eq })
                } else {
                    eq
                }
            }
            Promote::Zero => {
                let (x, zero) = (self.int_word(a), self.tagged_int(0));
                let z = self.int_word(zero);
                self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Eq,
                    a: x,
                    b: z,
                })
            }
            Promote::ToI => a,
            Promote::ToS => self.int_runtime(RuntimeFn::IntToSTagged, &[a]),
            Promote::ToF => self.int_to_float(a),
            Promote::Div | Promote::Mod => self.int_div_mod(kind, a, ops[1]),
            Promote::And | Promote::Or | Promote::Xor | Promote::Invert => {
                let (b, op) = match kind {
                    Promote::And => (ops[1], pleon_abi::BIT_AND),
                    Promote::Or => (ops[1], pleon_abi::BIT_OR),
                    Promote::Xor => (ops[1], pleon_abi::BIT_XOR),
                    _ => (self.tagged_int(-1), pleon_abi::BIT_XOR),
                };
                let fixnums = self.int_fixnums(&[a, b]);
                let early = |cx: &Self, v: Value| {
                    cx.fixnum_consts.contains_key(&v)
                        || (cx.f.is_non_entry_param(v) && !cx.fixnum_flags.contains_key(&v))
                        || cx.f.params().contains(&v)
                };
                let lit = |cx: &Self, v: Value| cx.fixnum_consts.contains_key(&v);
                let untag_b = if kind != Promote::Xor {
                    None
                } else if lit(self, b) {
                    Some(true)
                } else if lit(self, a) {
                    Some(false)
                } else {
                    // Not by operand position: `a ^ b` and `b ^ a` must untag the
                    // same operand, or LLVM cannot merge them.
                    match (early(self, a), early(self, b)) {
                        (true, true) => Some(b.0 < a.0),
                        (false, true) => Some(true),
                        (true, false) => Some(false),
                        (false, false) => None,
                    }
                };
                self.int_paths(
                    fixnums,
                    Repr::Tagged,
                    |cx, _| {
                        let (x, y) = (cx.int_word(a), cx.int_word(b));
                        let bit = |cx: &mut Self, op, a, b| {
                            cx.value(Repr::I64, |dst| Inst::IBit { dst, op, a, b })
                        };
                        let r = match (kind, op) {
                            (Promote::Invert, _) => {
                                let flip =
                                    cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: -2 });
                                bit(cx, BitOp::Xor, x, flip)
                            }
                            (_, pleon_abi::BIT_AND) => bit(cx, BitOp::And, x, y),
                            (_, pleon_abi::BIT_OR) => {
                                let c = cx.fixnum_consts.get(&b).map(|&c| (x, c));
                                match c.or_else(|| cx.fixnum_consts.get(&a).map(|&c| (y, c))) {
                                    // Not the tagged literal: its tag bit is already set
                                    // in the other word, and LLVM cannot see that through
                                    // `x == x | 3`, so it tests two bits and keeps a select.
                                    Some((keep, c)) => {
                                        let even = cx.value(Repr::I64, |dst| Inst::ConstInt {
                                            dst,
                                            val: c << 1,
                                        });
                                        bit(cx, BitOp::Or, keep, even)
                                    }
                                    None => bit(cx, BitOp::Or, x, y),
                                }
                            }
                            // Not `(x ^ y) | 1` with a param or literal operand: the
                            // `or` would sit on the other operand's chain. Not for two
                            // computed operands: the untag would cost an op with nothing
                            // to move off.
                            _ => match untag_b {
                                Some(untag_b) => {
                                    let (keep, off) = if untag_b { (x, y) } else { (y, x) };
                                    let one = one(cx);
                                    // Not `off ^ 1`: InstCombine moves the constant out of
                                    // a single-use `keep ^ (off ^ 1)`, back onto the chain.
                                    // `off` is a tagged fixnum, so `off - 1` is `off ^ 1`
                                    // without overflow.
                                    let even = cx.value(Repr::I64, |dst| Inst::ISubNsw {
                                        dst,
                                        a: off,
                                        b: one,
                                    });
                                    let r = bit(cx, BitOp::Xor, keep, even);
                                    cx.f.untag_xors.insert(r);
                                    r
                                }
                                None => {
                                    let r = bit(cx, BitOp::Xor, x, y);
                                    let one = one(cx);
                                    bit(cx, BitOp::Or, r, one)
                                }
                            },
                        };
                        cx.value(Repr::Tagged, |dst| Inst::Retag { dst, val: r })
                    },
                    |cx| {
                        let op = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: op });
                        cx.int_runtime(RuntimeFn::IntBits, &[a, b, op])
                    },
                )
            }
            Promote::Even | Promote::Odd => {
                let fixnum = self.int_fixnums(&[a]);
                let even = self.int_paths(
                    fixnum,
                    Repr::I8,
                    |cx, _| {
                        let x = cx.int_word(a);
                        let two = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 2 });
                        let low = cx.value(Repr::I64, |dst| Inst::IBit {
                            dst,
                            op: BitOp::And,
                            a: x,
                            b: two,
                        });
                        let zero = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                        cx.value(Repr::I8, |dst| Inst::ICmp {
                            dst,
                            op: CmpOp::Eq,
                            a: low,
                            b: zero,
                        })
                    },
                    |cx| cx.int_runtime(RuntimeFn::IntEven, &[a]),
                );
                match kind {
                    Promote::Odd => self.value(Repr::I8, |dst| Inst::BNot { dst, a: even }),
                    _ => even,
                }
            }
            Promote::Pow => {
                let args = self.sited(smallvec![a, ops[1]]);
                self.int_runtime(RuntimeFn::IntPow, &args)
            }
            Promote::Shl | Promote::Shr => {
                let (b, left) = (ops[1], kind == Promote::Shl);
                let fixnums = self.int_fixnums(&[a, b]);
                self.int_paths(
                    fixnums,
                    Repr::Tagged,
                    |cx, on_ovf| {
                        let (x, y) = (cx.int_unbox(a), cx.int_unbox(b));
                        let r = cx.value(Repr::I64, |dst| Inst::IShift {
                            dst,
                            left,
                            a: x,
                            b: y,
                            on_ovf,
                            in_width: false,
                        });
                        cx.int_tag(r)
                    },
                    |cx| {
                        let val = i64::from(left);
                        let left = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
                        let args = cx.sited(smallvec![a, b, left]);
                        cx.int_runtime(RuntimeFn::IntShift, &args)
                    },
                )
            }
            // Not a shift of 1 to test: `(x >> i) & 1` is Ruby's answer for
            // every `i`, a negative one or one past the width included.
            Promote::Bit => {
                let i = ops[1];
                let fixnums = self.int_fixnums(&[a, i]);
                self.int_paths(
                    fixnums,
                    Repr::Tagged,
                    |cx, _| {
                        let (x, i) = (cx.fixnum_value(a), cx.fixnum_value(i));
                        let int = |cx: &mut Self, val| {
                            cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val })
                        };
                        let (zero, top) = (int(cx, 0), int(cx, 63));
                        let negative = cx.value(Repr::I8, |dst| Inst::ICmp {
                            dst,
                            op: CmpOp::Lt,
                            a: i,
                            b: zero,
                        });
                        // Not a shift by the raw index: past the width is poison, and
                        // every bit there is the sign.
                        let over = cx.value(Repr::I8, |dst| Inst::ICmp {
                            dst,
                            op: CmpOp::Gt,
                            a: i,
                            b: top,
                        });
                        let capped = cx.value(Repr::I64, |dst| Inst::Select {
                            dst,
                            cond: over,
                            a: top,
                            b: i,
                        });
                        let safe = cx.value(Repr::I64, |dst| Inst::Select {
                            dst,
                            cond: negative,
                            a: zero,
                            b: capped,
                        });
                        let shifted = cx.value(Repr::I64, |dst| Inst::IBit {
                            dst,
                            op: BitOp::Sar,
                            a: x,
                            b: safe,
                        });
                        let one = int(cx, 1);
                        let bit = cx.value(Repr::I64, |dst| Inst::IBit {
                            dst,
                            op: BitOp::And,
                            a: shifted,
                            b: one,
                        });
                        let r = cx.value(Repr::I64, |dst| Inst::Select {
                            dst,
                            cond: negative,
                            a: zero,
                            b: bit,
                        });
                        cx.int_tag(r)
                    },
                    |cx| {
                        // Not the shift path for a Bignum index: it raises RangeError,
                        // and CRuby answers 0 below zero, else the sign bit.
                        let index_fixnum = cx.int_fixnums(&[i]);
                        cx.int_paths(
                            index_fixnum,
                            Repr::Tagged,
                            |cx, _| {
                                let shifted = cx.promote_integer(Promote::Shr, ops);
                                let one = cx.tagged_int(1);
                                cx.promote_integer(Promote::And, &[shifted, one])
                            },
                            |cx| {
                                let zero = cx.tagged_int(0);
                                let below = |cx: &mut Self, v| {
                                    cx.promote_integer(Promote::Cmp(CmpOp::Lt), &[v, zero])
                                };
                                let (neg_i, neg_x) = (below(cx, i), below(cx, a));
                                let (zero, one) = (
                                    cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 }),
                                    cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 }),
                                );
                                let sign = cx.value(Repr::I64, |dst| Inst::Select {
                                    dst,
                                    cond: neg_x,
                                    a: one,
                                    b: zero,
                                });
                                let r = cx.value(Repr::I64, |dst| Inst::Select {
                                    dst,
                                    cond: neg_i,
                                    a: zero,
                                    b: sign,
                                });
                                cx.int_tag(r)
                            },
                        )
                    },
                )
            }
            Promote::Pass => {
                unreachable!("{kind:?} does no Integer work")
            }
        }
    }

    // Not `fptosi` alone: out of range or NaN it is poison, and Ruby raises there.
    fn float_to_int(&mut self, v: Value) -> Value {
        let lo = self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: -I64_END });
        let hi = self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: I64_END });
        let (slow, above, fast, join) = (
            self.f.new_block(),
            self.f.new_block(),
            self.f.new_block(),
            self.f.new_block(),
        );
        let result = self.f.new_value(Repr::Tagged);
        self.f.push_param(join, result);
        let at_least = self.value(Repr::I8, |dst| Inst::FCmp {
            dst,
            op: CmpOp::Ge,
            a: v,
            b: lo,
        });
        self.push(Inst::Branch {
            cond: at_least,
            then_: Box::new((above, smallvec![])),
            else_: Box::new((slow, smallvec![])),
        });
        self.cur = above;
        let below = self.value(Repr::I8, |dst| Inst::FCmp {
            dst,
            op: CmpOp::Lt,
            a: v,
            b: hi,
        });
        self.push(Inst::Branch {
            cond: below,
            then_: Box::new((fast, smallvec![])),
            else_: Box::new((slow, smallvec![])),
        });
        self.cur = fast;
        let exact = self.value(Repr::I64, |dst| Inst::FToI { dst, a: v });
        let exact = self.int_tag(exact);
        self.push(Inst::Jump {
            target: join,
            args: smallvec![exact],
        });
        self.cur = slow;
        let args = self.sited(smallvec![v]);
        let big = self.int_runtime(RuntimeFn::FloatToInt, &args);
        self.push(Inst::Jump {
            target: join,
            args: smallvec![big],
        });
        self.cur = join;
        result
    }

    fn numeric_binary(&mut self, method: MethodId, overload: u32, ops: &[Value]) -> Option<Value> {
        use MethodId as M;
        let (float_recv, op) = match method {
            M::FLOAT_ADD
            | M::FLOAT_SUB
            | M::FLOAT_MUL
            | M::FLOAT_DIV
            | M::FLOAT_MOD
            | M::FLOAT_POW => (true, None),
            M::FLOAT_LT => (true, Some(CmpOp::Lt)),
            M::FLOAT_LE => (true, Some(CmpOp::Le)),
            M::FLOAT_GT => (true, Some(CmpOp::Gt)),
            M::FLOAT_GE => (true, Some(CmpOp::Ge)),
            M::FLOAT_EQ => (true, Some(CmpOp::Eq)),
            M::FLOAT_NE => (true, Some(CmpOp::Ne)),
            _ if overload != check::WITH_OTHER => return None,
            M::INTEGER_ADD
            | M::INTEGER_SUB
            | M::INTEGER_MUL
            | M::INTEGER_DIV
            | M::INTEGER_MOD
            | M::INTEGER_POW => (false, None),
            M::INTEGER_LT => (false, Some(CmpOp::Lt)),
            M::INTEGER_LE => (false, Some(CmpOp::Le)),
            M::INTEGER_GT => (false, Some(CmpOp::Gt)),
            M::INTEGER_GE => (false, Some(CmpOp::Ge)),
            M::INTEGER_EQ => (false, Some(CmpOp::Eq)),
            M::INTEGER_NE => (false, Some(CmpOp::Ne)),
            _ => return None,
        };
        let (a, b) = (ops[0], ops[1]);
        let mixed = overload == check::WITH_OTHER;
        if let Some(op) = op {
            return Some(match (mixed, float_recv) {
                (false, _) => self.value(Repr::I8, |dst| Inst::FCmp { dst, op, a, b }),
                (true, false) => self.int_float_cmp(a, b, op),
                (true, true) => self.int_float_cmp(b, a, op.swapped()),
            });
        }
        let (a, b) = match (mixed, float_recv) {
            (false, _) => (a, b),
            (true, false) => (self.int_to_float(a), b),
            (true, true) => (a, self.int_to_float(b)),
        };
        let op = match method {
            M::FLOAT_ADD | M::INTEGER_ADD => FOp::Add,
            M::FLOAT_SUB | M::INTEGER_SUB => FOp::Sub,
            M::FLOAT_MUL | M::INTEGER_MUL => FOp::Mul,
            M::FLOAT_DIV | M::INTEGER_DIV => FOp::Div,
            M::FLOAT_POW | M::INTEGER_POW => {
                // Not for an Integer exponent: only a fractional one makes a
                // negative base's power Complex.
                if !(mixed && float_recv) {
                    let zero = self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: 0.0 });
                    let negative = self.value(Repr::I8, |dst| Inst::FCmp {
                        dst,
                        op: CmpOp::Lt,
                        a,
                        b: zero,
                    });
                    let whole = self.value(Repr::F64, |dst| Inst::FUnary {
                        dst,
                        op: FUn::Floor,
                        a: b,
                    });
                    let fraction = self.value(Repr::I8, |dst| Inst::FCmp {
                        dst,
                        op: CmpOp::Ne,
                        a: b,
                        b: whole,
                    });
                    let (check, join) = (self.f.new_block(), self.f.new_block());
                    self.push(Inst::Branch {
                        cond: negative,
                        then_: Box::new((check, smallvec![])),
                        else_: Box::new((join, smallvec![])),
                    });
                    self.cur = check;
                    let msg = "a negative Float ** a fractional Float is a Complex, which is not supported yet";
                    let raise = self.raise_message_block(pleon_abi::exc::KIND_RANGE, msg.into());
                    self.branch_to(fraction, raise);
                    self.push(Inst::Jump {
                        target: join,
                        args: smallvec![],
                    });
                    self.cur = join;
                }
                FOp::Pow
            }
            _ => {
                // Not NaN like IEEE: Ruby raises for a zero divisor of `%`.
                let zero = self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: 0.0 });
                let is_zero = self.value(Repr::I8, |dst| Inst::FCmp {
                    dst,
                    op: CmpOp::Eq,
                    a: b,
                    b: zero,
                });
                let raise = self.zero_div_block();
                self.branch_to(is_zero, raise);
                FOp::Mod
            }
        };
        Some(self.value(Repr::F64, |dst| Inst::FBin {
            dst,
            op,
            a,
            b,
            contract: false,
        }))
    }

    fn int_to_float(&mut self, a: Value) -> Value {
        if self.f.repr(a) == Repr::Tagged {
            let fixnum = self.int_fixnums(&[a]);
            return self.int_paths(
                fixnum,
                Repr::F64,
                |cx, _| {
                    let raw = cx.int_unbox(a);
                    cx.value(Repr::F64, |dst| Inst::IToF { dst, a: raw })
                },
                |cx| cx.int_runtime(RuntimeFn::IntToF, &[a]),
            );
        }
        self.value(Repr::F64, |dst| Inst::IToF { dst, a })
    }

    fn math(&mut self, ops: &[Value], overload: u32) -> Value {
        let f = (overload >> 2) as usize;
        let mut args: SmallVec<[Value; 2]> = SmallVec::new();
        for (i, &x) in ops.iter().enumerate() {
            let int = overload & (1 << i) != 0;
            args.push(if int { self.int_to_float(x) } else { x });
        }
        if f >= front::MATH_UNARY {
            let op = if f == front::MATH_UNARY {
                FOp::Atan2
            } else {
                FOp::Hypot
            };
            let (a, b) = (args[0], args[1]);
            return self.value(Repr::F64, |dst| Inst::FBin {
                dst,
                op,
                a,
                b,
                contract: false,
            });
        }
        let (op, mut a) = (FUn::MATH[f], args[0]);
        // Not NaN like libm: CRuby raises outside the domain, and NaN passes.
        let (lo, hi) = match op {
            FUn::Sqrt | FUn::Log | FUn::Log2 | FUn::Log10 => (Some(0.0), None),
            FUn::Asin | FUn::Acos | FUn::Atanh => (Some(-1.0), Some(1.0)),
            FUn::Acosh => (Some(1.0), None),
            _ => (None, None),
        };
        let mut raise = None;
        for (bound, cmp) in [(lo, CmpOp::Lt), (hi, CmpOp::Gt)] {
            let Some(val) = bound else {
                continue;
            };
            let b = self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val });
            let out = self.value(Repr::I8, |dst| Inst::FCmp { dst, op: cmp, a, b });
            let block = match raise {
                Some(block) => block,
                None => {
                    let msg = format!(
                        "Numerical argument is out of domain - {}",
                        front::MATH_FNS[f]
                    );
                    let block =
                        self.raise_message_block(pleon_abi::exc::KIND_MATH_DOMAIN, msg.into());
                    raise = Some(block);
                    block
                }
            };
            self.branch_to(out, block);
        }
        if op == FUn::Sqrt {
            // Not llvm.sqrt(-0.0) alone: it is -0.0, and CRuby gives 0.0.
            let zero = self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: 0.0 });
            a = self.value(Repr::F64, |dst| Inst::FBin {
                dst,
                op: FOp::Add,
                a,
                b: zero,
                contract: false,
            });
        }
        self.value(Repr::F64, |dst| Inst::FUnary { dst, op, a })
    }

    // Not an Array call: `opt_newarray_max` builds none, compares in order
    // and keeps the first of equals.
    fn extreme(&mut self, node: &Node<'pr>, call: &ruby_prism::CallNode<'pr>, max: bool) -> Value {
        let array = call.receiver().and_then(|r| r.as_array_node());
        let array = array.expect("checked Array literal");
        let ret = self.ty(node);
        let elems: SmallVec<[Value; 4]> = (array.elements().iter())
            .map(|e| {
                let v = self.expr(&e).expect("checked element with a value");
                match ret {
                    Ty::Union(_) => self.coerce(Some(v), self.ty(&e), ret).expect("a number"),
                    _ => v,
                }
            })
            .collect();
        let mut best = elems[0];
        for (i, &v) in elems.iter().enumerate().skip(1) {
            let better = self.beats(ret, max, v, best, i == 1);
            let repr = self.f.repr(best);
            best = self.value(repr, |dst| Inst::Select {
                dst,
                cond: better,
                a: v,
                b: best,
            });
        }
        best
    }

    // Not `<` alone: a NaN on either side raises, as `<=>` giving nil does.
    fn beats(&mut self, ty: &Ty, max: bool, v: Value, best: Value, first: bool) -> Value {
        let op = if max { CmpOp::Gt } else { CmpOp::Lt };
        match ty {
            Ty::Int => self.promote_integer(Promote::Cmp(op), &[v, best]),
            Ty::String => {
                let cmp = self.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: RuntimeFn::StrCmp,
                    args: smallvec![v, best],
                });
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op,
                    a: cmp,
                    b: zero,
                })
            }
            Ty::Float => {
                let bad = self.cmp_fail_block(v, best);
                // Not `best` again after the first: it is an earlier `v`, already tested.
                let checked = if first { &[v, best][..] } else { &[v][..] };
                for &x in checked {
                    let nan = self.value(Repr::I8, |dst| Inst::FCmp {
                        dst,
                        op: CmpOp::Ne,
                        a: x,
                        b: x,
                    });
                    self.branch_to(nan, bad);
                }
                self.value(Repr::I8, |dst| Inst::FCmp {
                    dst,
                    op,
                    a: v,
                    b: best,
                })
            }
            _ => {
                let code = self.int_runtime(RuntimeFn::NumCmp, &[v, best]);
                let val =
                    |cx: &mut Self, val| cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
                let nan = val(self, 2);
                let is_nan = self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Eq,
                    a: code,
                    b: nan,
                });
                let bad = self.cmp_fail_block(v, best);
                self.branch_to(is_nan, bad);
                let want = val(self, if max { 1 } else { -1 });
                self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Eq,
                    a: code,
                    b: want,
                })
            }
        }
    }

    // Not `raise_message_block`: the message names both operands.
    fn cmp_fail_block(&mut self, x: Value, y: Value) -> BlockId {
        let b = self.f.new_block();
        let saved = std::mem::replace(&mut self.cur, b);
        let (x, y) = (self.tagged_word(x), self.tagged_word(y));
        let args = self.sited(smallvec![x, y]);
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::CmpFail,
            args,
        });
        self.push(Inst::Unreachable);
        self.cur = saved;
        self.f.cold.insert(b);
        b
    }

    // Not `n[b]` and `n >> b`: CRuby's `int_aref1` reads a Range as
    // `(n >> b) & mask`, a single bit when the ends meet, and `n >> b` when
    // they cross, with the shift done first.
    fn int_bit_range(&mut self, call: &ruby_prism::CallNode<'pr>) -> Value {
        let recv = call.receiver().expect("checked Integer receiver");
        let recv = self.expr(&recv).expect("an Integer");
        let arg = front::arg_values(call)
            .next()
            .expect("checked Range argument");
        let range = front::bit_range(&arg).expect("checked Range literal");
        let excl = range.is_exclude_end();
        let (b, e) = (range.left(), range.right());
        let b = self.expr(&b.expect("both ends")).expect("an Integer");
        let e = self.expr(&e.expect("both ends")).expect("an Integer");
        let lits = (self.fixnum_consts.get(&b).copied()).zip(self.fixnum_consts.get(&e).copied());
        let one = self.tagged_int(1);
        let masked = |cx: &mut Self, shifted: Value, len: Value| {
            let bit = cx.promote_integer(Promote::Shl, &[one, len]);
            let mask = cx.promote_integer(Promote::Arith(RuntimeFn::IntSub), &[bit, one]);
            cx.promote_integer(Promote::And, &[shifted, mask])
        };
        // Not a shift for `b..b` below the width a left shift could fail at.
        let literal_one_bit = lits.is_some_and(|(x, y)| x == y && x > -(1 << 34));
        let shifted = match literal_one_bit {
            true => recv,
            false => self.promote_integer(Promote::Shr, &[recv, b]),
        };
        if let Some((x, y)) = lits {
            return match x.cmp(&y) {
                std::cmp::Ordering::Greater => shifted,
                std::cmp::Ordering::Equal if excl => self.tagged_int(0),
                std::cmp::Ordering::Equal => self.promote_integer(Promote::Bit, &[recv, b]),
                std::cmp::Ordering::Less => {
                    // Not wrapped: past i64 the shift raises as CRuby's does.
                    let len = i128::from(!excl) + i128::from(y) - i128::from(x);
                    if len <= 62 {
                        let mask = self.tagged_int((1 << len) - 1);
                        return self.promote_integer(Promote::And, &[shifted, mask]);
                    }
                    let len = self.tagged_int(len.min(i128::from(i64::MAX)) as i64);
                    masked(self, shifted, len)
                }
            };
        }
        let sub = Promote::Arith(RuntimeFn::IntSub);
        let before = self.vars.clone();
        let below = self.promote_integer(Promote::Cmp(CmpOp::Lt), &[b, e]);
        let (lt, rest) = self.split(below);
        self.cur = lt;
        let mut len = self.promote_integer(sub, &[e, b]);
        if !excl {
            len = self.promote_integer(Promote::Arith(RuntimeFn::IntAdd), &[len, one]);
        }
        let masked = masked(self, shifted, len);
        let narrow = self.arm(Some(masked), before.clone());
        self.cur = rest;
        let same = self.promote_integer(Promote::Cmp(CmpOp::Eq), &[b, e]);
        let (eq, over) = self.split(same);
        self.cur = eq;
        let bit = match excl {
            true => self.tagged_int(0),
            false => self.promote_integer(Promote::Bit, &[recv, b]),
        };
        let point = self.arm(Some(bit), before.clone());
        self.cur = over;
        let wide = self.arm(Some(shifted), before);
        self.join([narrow, point, wide], Some(Repr::Tagged))
            .expect("an Integer")
    }

    // Not `raise_block`: the error's message is the caller's.
    fn raise_message_block(&mut self, kind: usize, msg: Cow<'static, str>) -> BlockId {
        let b = self.f.new_block();
        let saved = std::mem::replace(&mut self.cur, b);
        self.raise_message(&(kind, msg));
        self.push(Inst::Unreachable);
        self.cur = saved;
        self.f.cold.insert(b);
        b
    }

    fn int_float_cmp(&mut self, i: Value, f: Value, op: CmpOp) -> Value {
        if self.f.repr(i) == Repr::Tagged {
            let fixnum = self.int_fixnums(&[i]);
            return self.int_paths(
                fixnum,
                Repr::I8,
                |cx, _| {
                    let raw = cx.int_unbox(i);
                    cx.int_float_cmp(raw, f, op)
                },
                |cx| {
                    let r = cx.int_runtime(RuntimeFn::IntFloatCmpTagged, &[i, f]);
                    cx.cmp_code(r, op)
                },
            );
        }
        let bound = |cx: &mut Self, val| cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
        let (lo, hi) = (bound(self, -EXACT_INT_END), bound(self, EXACT_INT_END));
        let (above, exact, slow, join) = (
            self.f.new_block(),
            self.f.new_block(),
            self.f.new_block(),
            self.f.new_block(),
        );
        let result = self.f.new_value(Repr::I8);
        self.f.push_param(join, result);
        let at_least = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Ge,
            a: i,
            b: lo,
        });
        self.push(Inst::Branch {
            cond: at_least,
            then_: Box::new((above, smallvec![])),
            else_: Box::new((slow, smallvec![])),
        });
        self.cur = above;
        let at_most = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Le,
            a: i,
            b: hi,
        });
        self.push(Inst::Branch {
            cond: at_most,
            then_: Box::new((exact, smallvec![])),
            else_: Box::new((slow, smallvec![])),
        });
        self.cur = exact;
        let a = self.int_to_float(i);
        let narrow = self.value(Repr::I8, |dst| Inst::FCmp { dst, op, a, b: f });
        self.push(Inst::Jump {
            target: join,
            args: smallvec![narrow],
        });
        self.cur = slow;
        let r = self.value(Repr::I64, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::IntFloatCmp,
            args: smallvec![i, f],
        });
        let wide = self.cmp_code(r, op);
        self.push(Inst::Jump {
            target: join,
            args: smallvec![wide],
        });
        self.cur = join;
        result
    }

    // Not a plain signed compare: 2 means NaN, which no ordering holds.
    fn cmp_code(&mut self, r: Value, op: CmpOp) -> Value {
        let (op, val) = match op {
            CmpOp::Lt => (CmpOp::Eq, -1),
            CmpOp::Gt => (CmpOp::Eq, 1),
            CmpOp::Le => (CmpOp::Le, 0),
            CmpOp::Ge => (CmpOp::Ult, 2),
            op => (op, 0),
        };
        let b = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
        self.value(Repr::I8, |dst| Inst::ICmp { dst, op, a: r, b })
    }

    // Not `ArrayIndex`: its out-of-bounds raise is codegen's, which cannot
    // reach a handler, so programs with `rescue` test the bounds here.
    fn checked_index(&mut self, arr: Value, index: Value, site: SiteId) -> Value {
        self.checked_index_or(arr, index, site, None)
    }

    fn raise_message(&mut self, &(kind, ref msg): &(usize, Cow<'static, str>)) {
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: kind as i64,
        });
        let val = msg.as_bytes().into();
        let msg = self.value(Repr::Ptr, |dst| Inst::ConstStr {
            dst,
            val,
            binary: false,
        });
        let args = self.sited(smallvec![kind, msg]);
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::RaiseKind,
            args,
        });
    }

    fn checked_index_or(
        &mut self,
        arr: Value,
        index: Value,
        site: SiteId,
        nil: Option<&(usize, Cow<'static, str>)>,
    ) -> Value {
        let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
        let inside = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Ult,
            a: index,
            b: len,
        });
        let (hit, from_end, outside) = (self.f.new_block(), self.f.new_block(), self.f.new_block());
        let at = self.f.new_value(Repr::I64);
        self.f.push_param(hit, at);
        self.push(Inst::Branch {
            cond: inside,
            then_: Box::new((hit, smallvec![index])),
            else_: Box::new((from_end, smallvec![])),
        });
        self.cur = from_end;
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        let neg = self.value(Repr::I64, |dst| Inst::ISubWrap {
            dst,
            a: zero,
            b: len,
        });
        let back = self.value(Repr::I64, |dst| Inst::ISubWrap {
            dst,
            a: index,
            b: neg,
        });
        let within = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Ult,
            a: back,
            b: len,
        });
        self.push(Inst::Branch {
            cond: within,
            then_: Box::new((hit, smallvec![back])),
            else_: Box::new((outside, smallvec![])),
        });
        self.cur = outside;
        match nil {
            // Not labelled as `Array#[]`: CRuby's `[]` returns nil, so the TypeError is the caller's.
            Some(nil) => {
                let labels = std::mem::take(&mut self.at.labels);
                self.raise_message(nil);
                self.at.labels = labels;
            }
            None => {
                let site = self.value(Repr::Raw, |dst| Inst::ConstSite { dst, site });
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::IndexError,
                    args: smallvec![index, len, site],
                });
            }
        }
        self.push(Inst::Unreachable);
        self.cur = hit;
        at
    }

    fn branch_to(&mut self, cond: Value, raise: BlockId) {
        let ok = self.f.new_block();
        self.push(Inst::Branch {
            cond,
            then_: Box::new((raise, smallvec![])),
            else_: Box::new((ok, smallvec![])),
        });
        self.cur = ok;
    }

    fn statements(&mut self, stmts: Option<StatementsNode<'pr>>) -> Option<Value> {
        let mut last = None;
        for stmt in stmts.iter().flat_map(|s| s.body().iter()) {
            // Not lowered after `return`: nothing runs it, and joins in it
            // would have no live arm to take values from.
            if !self.live {
                break;
            }
            let outer = self.at;
            self.at = At {
                offset: stmt.location().start(),
                labels: Labels::None,
            };
            last = self.expr(&stmt);
            self.at = outer;
        }
        last
    }

    // Not a runtime call per store: an index inside the array is one unsigned
    // compare, an append is an inline push and a negative index within range
    // is one add; only padding and errors go out of line.
    fn array_set(&mut self, node: &Node<'pr>, operands: &[Value]) -> Value {
        let (arr, index, val) = (operands[0], operands[1], operands[2]);
        let recv = call_receiver(node);
        let Ty::Array(elem) = self.used_ty(&recv) else {
            unreachable!("checked Array receiver")
        };
        let slot = self.slot_word(val, elem);
        self.array_store(arr, index, slot, elem.has_nil());
        val
    }

    fn array_store(&mut self, arr: Value, index: Value, val: Value, pad: bool) {
        let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
        let inside = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Ult,
            a: index,
            b: len,
        });
        let (t, e) = self.split(inside);
        let before = self.vars.clone();
        self.cur = t;
        self.push(Inst::ArraySet {
            arr,
            index,
            val,
            data: None,
        });
        let t = self.arm(None, before);
        self.cur = e;
        let at_end = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Eq,
            a: index,
            b: len,
        });
        let (push, far) = self.split(at_end);
        let before = self.vars.clone();
        self.cur = push;
        self.push(Inst::ArrayPush { arr, val });
        let push = self.arm(None, before);
        self.cur = far;
        let before = self.vars.clone();
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        let negative = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Lt,
            a: index,
            b: zero,
        });
        let (from_end, slow) = (self.f.new_block(), self.f.new_block());
        self.push(Inst::Branch {
            cond: negative,
            then_: Box::new((from_end, smallvec![])),
            else_: Box::new((slow, smallvec![])),
        });
        self.cur = from_end;
        let adjusted = self.value(Repr::I64, |dst| Inst::IAddNsw {
            dst,
            a: index,
            b: len,
        });
        let in_range = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Ult,
            a: adjusted,
            b: len,
        });
        let wrapped = self.f.new_block();
        self.push(Inst::Branch {
            cond: in_range,
            then_: Box::new((wrapped, smallvec![])),
            else_: Box::new((slow, smallvec![])),
        });
        self.cur = wrapped;
        self.push(Inst::ArraySet {
            arr,
            index: adjusted,
            val,
            data: None,
        });
        let wrapped = self.arm(None, before);
        self.cur = slow;
        let pad = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(pad),
        });
        let args = self.sited(smallvec![arr, index, pad]);
        let slot = self.value(Repr::Raw, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ArraySlot,
            args,
        });
        self.push(Inst::SlotSet { slot, val });
        let slow = self.arm(None, Vec::new());
        self.join([push, wrapped, slow], None);
        let e = self.arm(None, Vec::new());
        self.join([t, e], None);
    }

    // Not re-reading after the right side: like Ruby, it is evaluated after
    // the element is read, and the store finds the slot again.
    fn index_operator_write(
        &mut self,
        node: &Node<'pr>,
        w: &ruby_prism::IndexOperatorWriteNode<'pr>,
    ) -> Option<Value> {
        let recv_node = w.receiver().expect("checked receiver");
        let index = (w.arguments().and_then(|a| a.arguments().first())).expect("checked index");
        let recv = self.expr(&recv_node).expect("checked container");
        // Not the operator's label: a nil index raises before the operator runs.
        let labels = std::mem::take(&mut self.at.labels);
        let src_key = self.expr(&index).expect("checked index with a value");
        let mut key = src_key;
        let recv_ty = self.used_ty(&recv_node);
        // Not the operator's label: the bignum raises in the conversion,
        // before the operator runs.
        if matches!(recv_ty, Ty::Array(_)) && self.f.repr(key) == Repr::Tagged {
            key = self.int_raw(key);
        }
        self.at.labels = labels;
        let operator = self.at;
        // Not the operator's label: the read raises before the operator runs.
        self.at.labels = Labels::Op(recv_ty, b"[]");
        let (value, keys) = (w.value(), (src_key, key));
        let v =
            self.index_operator_write_inner(node, &value, recv_ty, recv, keys, (operator, None));
        self.at = operator;
        v
    }

    // Not any expression: evaluating it twice must give the same index with
    // no other effect, so only locals, literals and built-in Integer
    // arithmetic and Array reads. A user class's `+` or `[]` counts calls,
    // and Ruby runs it once per `a[i]`.
    fn pure_index(&self, node: &Node<'_>) -> bool {
        if node.as_local_variable_read_node().is_some() || node.as_integer_node().is_some() {
            return true;
        }
        if let Some(p) = node.as_parentheses_node() {
            return front::inner(&p).is_some_and(|n| self.pure_index(&n));
        }
        let Some(call) = node.as_call_node() else {
            return false;
        };
        let builtin = self.table.calls.get(&NodeId::of(node)).is_some_and(|r| {
            matches!(
                r.method,
                MethodId::INTEGER_ADD
                    | MethodId::INTEGER_SUB
                    | MethodId::INTEGER_MUL
                    | MethodId::ARRAY_FETCH
                    | MethodId::ARRAY_AT
            )
        });
        builtin
            && self.table.calls[&NodeId::of(node)].arms.is_none()
            && call.block().is_none()
            && call.receiver().is_some_and(|r| self.pure_index(&r))
            && front::arg_values(&call).all(|a| self.pure_index(&a))
    }

    // Not the plain store: `a[i] = a[i] op v` finds the slot twice, and the
    // store's own bounds check and slow path keep LLVM from merging it with
    // the read's. With `a` and `i` free of side effects it is `a[i] op= v`.
    fn array_update(&mut self, call: &ruby_prism::CallNode<'pr>) -> Option<Option<Value>> {
        let recv_node = call.receiver()?;
        let recv_name = recv_node.as_local_variable_read_node()?.name();
        let mut args = front::arg_values(call);
        let (index, value) = (args.next()?, args.next()?);
        if args.next().is_some() || !self.pure_index(&index) {
            return None;
        }
        let op = unparenthesized(value).as_call_node()?;
        if op.block().is_some() || front::arg_values(&op).count() != 1 {
            return None;
        }
        let read_node = op.receiver()?;
        let read = read_node.as_call_node()?;
        let read_recv = read.receiver()?;
        let mut read_args = front::arg_values(&read);
        let read_index = read_args.next()?;
        if read.name().as_slice() != b"[]"
            || read.block().is_some()
            || read_args.next().is_some()
            || read_recv.as_local_variable_read_node()?.name().as_slice() != recv_name.as_slice()
            || read_index.location().as_slice() != index.location().as_slice()
            || self.table.calls.get(&NodeId::of(&read_node))?.method != MethodId::ARRAY_FETCH
        {
            return None;
        }
        let recv_ty = self.used_ty(&recv_node);
        if !matches!(recv_ty, Ty::Array(_)) {
            return None;
        }
        let recv = self.expr(&recv_node).expect("checked container");
        let src_key = self.expr(&index).expect("checked index with a value");
        let mut key = src_key;
        if self.f.repr(key) == Repr::Tagged {
            key = self.int_raw(key);
        }
        // Not the store's site: errors report where `a[i]` and the operator
        // would have, as in the plain form.
        let outer = self.at;
        let op_node = op.as_node();
        let operator = self.at_of(&op_node).unwrap_or(outer);
        self.at = self.at_of(&read_node).unwrap_or(outer);
        let nil = self.table.nil_uses.get(&NodeId::of(&read_node));
        let rhs = front::arg_values(&op).next().expect("one argument");
        let keys = (src_key, key);
        let v =
            self.index_operator_write_inner(&op_node, &rhs, recv_ty, recv, keys, (operator, nil));
        self.at = outer;
        Some(v)
    }

    fn index_operator_write_inner(
        &mut self,
        node: &Node<'pr>,
        value: &Node<'pr>,
        recv_ty: &Ty,
        recv: Value,
        (src_key, key): (Value, Value),
        (operator, nil): (At<'a, 'pr>, Option<&(usize, Cow<'static, str>)>),
    ) -> Option<Value> {
        match recv_ty {
            Ty::Array(elem) => {
                let site = self.raise_site(None);
                let at = match (self.rescue, nil) {
                    (true, _) => self.checked_index_or(recv, key, site, nil),
                    (false, missing) => {
                        let (site, missing) = match missing {
                            // Not labelled as `Array#[]`: CRuby's `[]` returns nil, so the error is the caller's.
                            Some(&(kind, ref msg)) => {
                                let labels = std::mem::take(&mut self.at.labels);
                                let site = self.raise_site(None);
                                self.at.labels = labels;
                                let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
                                    dst,
                                    val: kind as i64,
                                });
                                let val = msg.as_bytes().into();
                                let msg = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                                    dst,
                                    val,
                                    binary: false,
                                });
                                (site, Some((kind, msg)))
                            }
                            None => (site, None),
                        };
                        self.value(Repr::I64, |dst| Inst::ArrayIndex {
                            dst,
                            arr: recv,
                            index: key,
                            site,
                            len: None,
                            missing,
                        })
                    }
                };
                let cur = self.element_or_raise(elem, [recv, at], nil);
                let before = self.clobbers;
                self.at = operator;
                let rhs = self.expr(value);
                let v = self
                    .call_resolved(node, smallvec![cur], &[rhs])
                    .expect("checked element with a value");
                let val = self.slot_word(v, elem);
                if self.clobbers == before {
                    self.push(Inst::ArraySet {
                        arr: recv,
                        index: at,
                        val,
                        data: None,
                    });
                    let n = self.f.blocks[self.cur.0 as usize].insts.len();
                    self.stored = Some(Stored {
                        arr: recv,
                        keys: [src_key, key],
                        val,
                        holds: smallvec![(self.cur, n)],
                    });
                } else {
                    self.array_store(recv, key, val, false);
                }
                Some(v)
            }
            Ty::Hash(kv) => {
                let (k, v_ty) = (&kv.0, &kv.1);
                let (find, error) = match k.repr() {
                    Repr::Ptr if *k == Ty::String => {
                        (RuntimeFn::HashFindStr, RuntimeFn::KeyErrorObj)
                    }
                    Repr::Ptr => (RuntimeFn::HashFindObj, RuntimeFn::KeyErrorObj),
                    _ => (RuntimeFn::HashFind, RuntimeFn::KeyError),
                };
                let key = self.key_word(key, k);
                let index = self.value(Repr::I64, |dst| Inst::CallRuntime {
                    dst: Some(dst),
                    func: find,
                    args: smallvec![recv, key],
                });
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                let found = self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Ge,
                    a: index,
                    b: zero,
                });
                let (hit, miss) = self.split(found);
                self.cur = miss;
                let args = self.sited(smallvec![recv, key]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: error,
                    args,
                });
                self.push(Inst::Unreachable);
                self.cur = hit;
                let entry = self.value(Repr::Raw, |dst| Inst::HashEntry {
                    dst,
                    hash: recv,
                    index,
                });
                let cur = self.slot_value(v_ty, |dst| Inst::EntryGet {
                    dst,
                    entry,
                    word: 1,
                });
                let before = self.clobbers;
                self.at = operator;
                let rhs = self.expr(value);
                let v = self
                    .call_resolved(node, smallvec![cur], &[rhs])
                    .expect("checked value with a value");
                self.hash_unfrozen(recv, &[]);
                if self.clobbers == before {
                    let val = self.slot_word(v, v_ty);
                    self.push(Inst::EntrySet {
                        entry,
                        word: 1,
                        val,
                    });
                } else {
                    self.hash_store(recv, (k, v_ty), key, v);
                }
                Some(v)
            }
            _ => unreachable!("checked Array or Hash receiver"),
        }
    }

    // Not `ArrayFetch`: outside the array Ruby gives nil instead of raising.
    fn elem_or_nil(
        &mut self,
        node: &Node<'pr>,
        method: MethodId,
        operands: &[Value],
    ) -> Option<Value> {
        let call = node.as_call_node().expect("an Array method is a call");
        let Ty::Array(elem) = self.used_ty(&call.receiver().expect("checked receiver")) else {
            unreachable!("checked Array receiver")
        };
        let opt = self.ty(node);
        let arr = operands[0];
        let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
        let mut reported = None;
        let index = match method {
            MethodId::ARRAY_AT => {
                let i = operands[1];
                reported = Some(i);
                i
            }
            MethodId::ARRAY_FIRST | MethodId::ARRAY_SHIFT => {
                self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 })
            }
            _ => {
                let one = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: -1 });
                self.value(Repr::I64, |dst| Inst::IAddNsw {
                    dst,
                    a: len,
                    b: one,
                })
            }
        };
        let reported = reported.unwrap_or(index);
        let take = match method {
            MethodId::ARRAY_POP => Take::Last,
            MethodId::ARRAY_SHIFT => Take::First,
            _ => Take::No,
        };
        let missing = self.table.nil_uses.get(&NodeId::of(node));
        // Not labelled as `Array#first` when `missing` is set: CRuby's returns
        // nil, so the error is the caller's.
        let labels = missing.map(|_| std::mem::take(&mut self.at.labels));
        let from_end = method == MethodId::ARRAY_AT;
        let v = self.get_or_nil_at(
            [arr, len, index, reported],
            elem,
            opt,
            take,
            missing,
            from_end,
        );
        if let Some(labels) = labels {
            self.at.labels = labels;
        }
        v
    }

    // Not two signed checks: a negative index is a huge unsigned one.
    fn get_or_nil(
        &mut self,
        ops: [Value; 4],
        elem: &Ty,
        opt: &Ty,
        take: Take,
        missing: Option<&(usize, Cow<'static, str>)>,
    ) -> Option<Value> {
        self.get_or_nil_at(ops, elem, opt, take, missing, false)
    }

    // Not a sign test first: an index inside takes one unsigned compare, and
    // only a miss tries it from the end, on a cold block LLVM keeps as a branch.
    fn get_or_nil_at(
        &mut self,
        [arr, len, mut index, reported]: [Value; 4],
        elem: &Ty,
        opt: &Ty,
        take: Take,
        missing: Option<&(usize, Cow<'static, str>)>,
        from_end: bool,
    ) -> Option<Value> {
        let inside = self.value(Repr::I8, |dst| Inst::ICmp {
            dst,
            op: CmpOp::Ult,
            a: index,
            b: len,
        });
        let (t, e) = match from_end {
            false => self.split(inside),
            true => {
                let (t, back_b, e) = (self.f.new_block(), self.f.new_block(), self.f.new_block());
                let at = self.f.new_value(Repr::I64);
                self.f.push_param(t, at);
                self.push(Inst::Branch {
                    cond: inside,
                    then_: Box::new((t, smallvec![index])),
                    else_: Box::new((back_b, smallvec![])),
                });
                self.forget(self.cur);
                self.f.cold.insert(back_b);
                self.cur = back_b;
                let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                let neg = self.value(Repr::I64, |dst| Inst::ISubWrap {
                    dst,
                    a: zero,
                    b: len,
                });
                let back = self.value(Repr::I64, |dst| Inst::ISubWrap {
                    dst,
                    a: index,
                    b: neg,
                });
                let within = self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op: CmpOp::Ult,
                    a: back,
                    b: len,
                });
                self.push(Inst::Branch {
                    cond: within,
                    then_: Box::new((t, smallvec![back])),
                    else_: Box::new((e, smallvec![])),
                });
                self.forget(self.cur);
                index = at;
                (t, e)
            }
        };
        let before = self.vars.clone();
        self.cur = t;
        let x = self.value(elem.repr(), |dst| Inst::ArrayGet {
            dst,
            arr,
            index,
            data: None,
        });
        match take {
            Take::Last => self.push(Inst::ArraySetLen { arr, len: index }),
            Take::First => self.push(Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::ArrayShift,
                args: smallvec![arr],
            }),
            Take::No => {}
        }
        let hole = (!elem.has_nil()).then(|| self.hole_arm(x, reported, opt, missing));
        let x = self.coerce_slot(Some(x), elem, opt);
        let hit = self.arm(x, before);
        self.cur = e;
        let nil = match (opt.has_nil(), missing) {
            (true, _) => self.coerce(None, &Ty::Nil, opt),
            (false, Some(missing)) => {
                self.raise_message(missing);
                self.live = false;
                None
            }
            (false, None) => {
                let args = self.sited(smallvec![reported, len]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::IndexError,
                    args,
                });
                self.live = false;
                None
            }
        };
        let miss = self.arm(nil, Vec::new());
        self.join(
            [Some(hit), hole, Some(miss)].into_iter().flatten(),
            opt.value_repr(),
        )
    }

    // Not the miss arm: the element exists, so `pop` and `shift` have taken it.
    fn hole_arm(
        &mut self,
        x: Value,
        index: Value,
        opt: &Ty,
        missing: Option<&(usize, Cow<'static, str>)>,
    ) -> Arm {
        let hole = self.value(Repr::I8, |dst| Inst::IsHole { dst, val: x });
        let (h, ok) = self.split(hole);
        self.f.cold.insert(h);
        let before = self.vars.clone();
        self.cur = h;
        let nil = match (opt.has_nil(), missing) {
            (true, _) => self.coerce(None, &Ty::Nil, opt),
            (false, Some(missing)) => {
                self.raise_message(missing);
                self.live = false;
                None
            }
            (false, None) => {
                let args = self.sited(smallvec![index]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::HoleError,
                    args,
                });
                self.live = false;
                None
            }
        };
        let arm = self.arm(nil, before);
        self.cur = ok;
        self.live = true;
        arm
    }

    // Not for a nilable element: a store past its end writes nil itself.
    fn raise_on_hole(&mut self, x: Value, index: Value, nil: Option<&(usize, Cow<'static, str>)>) {
        let hole = self.value(Repr::I8, |dst| Inst::IsHole { dst, val: x });
        let b = self.f.new_block();
        let saved = std::mem::replace(&mut self.cur, b);
        match nil {
            // Not labelled as `Array#[]`: CRuby's `[]` returns nil, so the error is the caller's.
            Some(nil) => {
                let labels = std::mem::take(&mut self.at.labels);
                self.raise_message(nil);
                self.at.labels = labels;
            }
            None => {
                let args = self.sited(smallvec![index]);
                self.push(Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::HoleError,
                    args,
                });
            }
        }
        self.push(Inst::Unreachable);
        self.cur = saved;
        self.f.cold.insert(b);
        let holds = self.stored_holds();
        self.branch_to(hole, b);
        if holds && let Some(s) = &mut self.stored {
            s.holds.push((self.cur, 0));
        }
    }

    // Not `slot_value`: the hole test reads the slot word before a tuple is unboxed.
    fn element_or_raise(
        &mut self,
        ty: &Ty,
        [arr, index]: [Value; 2],
        nil: Option<&(usize, Cow<'static, str>)>,
    ) -> Value {
        let x = self.value(ty.repr(), |dst| Inst::ArrayGet {
            dst,
            arr,
            index,
            data: None,
        });
        if !ty.has_nil() {
            self.raise_on_hole(x, index, nil);
        }
        self.slot_read(x, ty)
    }

    fn multi_write(&mut self, w: &ruby_prism::MultiWriteNode<'pr>) -> Option<Value> {
        let targets = front::Targets::of_write(w);
        let mut places = FxHashMap::default();
        self.target_places(&targets, &mut places);
        let value = w.value();
        let (src, result) = match front::literal_list(&value) {
            Some(list) => (self.list_src(&targets, &list), None),
            None => {
                let v = self.expr(&value);
                (Rhs::Val(v, Cow::Borrowed(self.final_ty(&value))), v)
            }
        };
        self.destructure(&targets, src, &places);
        result
    }

    fn final_ty(&self, node: &Node<'pr>) -> &'a Ty {
        let table = self.table;
        match table.coercions.get(&NodeId::of(node)) {
            Some(to) => to,
            None => self.ty(node),
        }
    }

    fn target_places(&mut self, targets: &front::Targets<'pr>, places: &mut Places) {
        let rest = targets.rest.as_ref().and_then(|(_, t)| t.as_ref());
        for t in targets.lefts.iter().chain(rest).chain(&targets.rights) {
            if let Some(nested) = front::Targets::nested(t) {
                self.target_places(&nested, places);
            } else if let Some(i) = t.as_index_target_node() {
                let recv = self.expr(&i.receiver()).expect("checked container");
                let index = (i.arguments().and_then(|a| a.arguments().first())).expect("checked");
                let index = self.expr(&index);
                places.insert(NodeId::of(t), (recv, index));
            } else if let Some(c) = t.as_call_target_node() {
                let recv = self.expr(&c.receiver()).expect("checked receiver");
                places.insert(NodeId::of(t), (recv, None));
            }
        }
    }

    fn list_src(
        &mut self,
        targets: &front::Targets<'pr>,
        list: &ruby_prism::ArrayNode<'pr>,
    ) -> Rhs<'a> {
        let elements = list.elements();
        let n = elements.len();
        let items = (elements.iter().enumerate())
            .map(|(i, e)| {
                let target = match targets.slot(i, n) {
                    front::Slot::Left(j) => Some(&targets.lefts[j]),
                    front::Slot::Right(j) => Some(&targets.rights[j]),
                    front::Slot::Rest | front::Slot::Drop => None,
                };
                let nested = target.and_then(front::Targets::nested);
                match (nested, front::literal_list(&e)) {
                    (Some(nested), Some(inner)) => self.list_src(&nested, &inner),
                    _ => {
                        let v = self.expr(&e);
                        Rhs::Val(v, Cow::Borrowed(self.final_ty(&e)))
                    }
                }
            })
            .collect();
        Rhs::List(items)
    }

    // Not a load from nil: `a, b = t` with t nil gives each target nil.
    fn nil_or_slot(&mut self, t: Value, i: usize, elem: &Ty, opt: &Ty) -> Option<Value> {
        let missing = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: t });
        let (none, some) = self.split(missing);
        let before = self.vars.clone();
        self.cur = none;
        let nil = self.coerce(None, &Ty::Nil, opt);
        let none = self.arm(nil, before);
        self.cur = some;
        let before = self.vars.clone();
        let x = self.tuple_get(t, i, elem);
        let x = self.coerce(x, elem, opt);
        let some = self.arm(x, before);
        self.join([none, some], opt.value_repr())
    }

    fn destructure(&mut self, targets: &front::Targets<'pr>, src: Rhs<'a>, places: &Places) {
        let (l, r) = (targets.lefts.len(), targets.rights.len());
        let mut lefts: SmallVec<[Option<Rhs<'a>>; 4]> = smallvec![None; l];
        let mut rights: SmallVec<[Option<Rhs<'a>>; 2]> = smallvec![None; r];
        let mut rest: Option<(Value, Ty)> = None;
        match src {
            Rhs::Val(Some(t), ty) if matches!(*ty, Ty::Tuple(_)) => {
                let Ty::Tuple(ts) = &*ty else {
                    unreachable!("a tuple type")
                };
                let parts = self.tuple_parts(t, ts);
                let items = (parts.into_iter().zip(ts.iter()))
                    .map(|(v, e)| Rhs::Val(v, Cow::Owned(e.clone())))
                    .collect();
                return self.destructure(targets, Rhs::List(items), places);
            }
            Rhs::Val(Some(t), ty) if check::nilable_tuple(&ty).is_some() => {
                let ts = check::nilable_tuple(&ty).expect("matched");
                let items = (ts.iter().enumerate())
                    .map(|(i, e)| {
                        let opt = Ty::union([e.clone(), Ty::Nil]);
                        let v = self.nil_or_slot(t, i, e, &opt);
                        Rhs::Val(v, Cow::Owned(opt))
                    })
                    .collect();
                return self.destructure(targets, Rhs::List(items), places);
            }
            Rhs::Val(v, ty) => {
                let Some(elem) = check::array_parts(&ty) else {
                    return self.destructure(targets, Rhs::List(vec![Rhs::Val(v, ty)]), places);
                };
                let arr = v.expect("an Array may be nil, a Tuple never");
                let len = match ty.has_nil() {
                    false => self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr }),
                    true => self.nilable_len(arr),
                };
                let opt = check::elem_or_nil(elem);
                for (i, slot) in lefts.iter_mut().enumerate() {
                    let index = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: i as i64 });
                    let (want, miss) = self.fetched(&targets.lefts[i], elem, &opt);
                    let x = self.get_or_nil([arr, len, index, index], elem, &want, Take::No, miss);
                    *slot = Some(Rhs::Val(x, Cow::Owned(want.clone())));
                }
                if let Some((_, target)) = &targets.rest {
                    let fixed = (l + r) as i64;
                    let fixed = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: fixed });
                    let more = self.value(Repr::I64, |dst| Inst::ISubNsw {
                        dst,
                        a: len,
                        b: fixed,
                    });
                    let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                    let short = self.value(Repr::I8, |dst| Inst::ICmp {
                        dst,
                        op: CmpOp::Lt,
                        a: more,
                        b: zero,
                    });
                    let k = self.value(Repr::I64, |dst| Inst::Select {
                        dst,
                        cond: short,
                        a: zero,
                        b: more,
                    });
                    let start = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: l as i64 });
                    if target.is_some() {
                        let kind = elem.array_elem_kind().expect("checked storable");
                        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
                            dst,
                            val: i64::from(kind),
                        });
                        let slice = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                            dst: Some(dst),
                            func: RuntimeFn::ArraySlice,
                            args: smallvec![arr, start, k, kind],
                        });
                        rest = Some((slice, Ty::Array(Box::new(elem.clone()))));
                    }
                    let base = self.value(Repr::I64, |dst| Inst::IAddNsw {
                        dst,
                        a: start,
                        b: k,
                    });
                    for (n, slot) in rights.iter_mut().enumerate() {
                        let j = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: n as i64 });
                        let index =
                            self.value(Repr::I64, |dst| Inst::IAddNsw { dst, a: base, b: j });
                        let (want, miss) = self.fetched(&targets.rights[n], elem, &opt);
                        let x =
                            self.get_or_nil([arr, len, index, index], elem, &want, Take::No, miss);
                        *slot = Some(Rhs::Val(x, Cow::Owned(want.clone())));
                    }
                }
            }
            Rhs::List(items) => {
                let n = items.len();
                let mut kept: SmallVec<[(Option<Value>, Cow<'a, Ty>); 4]> = SmallVec::new();
                for (i, item) in items.into_iter().enumerate() {
                    match targets.slot(i, n) {
                        front::Slot::Left(j) => lefts[j] = Some(item),
                        front::Slot::Right(j) => rights[j] = Some(item),
                        front::Slot::Rest => match item {
                            Rhs::Val(v, ty) => kept.push((v, ty)),
                            Rhs::List(_) => unreachable!("only a nested target takes a list"),
                        },
                        front::Slot::Drop => {}
                    }
                }
                if let Some((splat, Some(_))) = &targets.rest {
                    let arr = self.rest_array(splat, &kept);
                    rest = Some((arr, self.ty(splat).clone()));
                }
            }
        }
        let nil = || Rhs::Val(None, Cow::Owned(Ty::Nil));
        for (t, src) in targets.lefts.iter().zip(lefts) {
            self.bind(t, src.unwrap_or_else(nil), places);
        }
        if let (Some((_, Some(t))), Some((v, ty))) = (&targets.rest, rest) {
            self.bind(t, Rhs::Val(Some(v), Cow::Owned(ty)), places);
        }
        for (t, src) in targets.rights.iter().zip(rights) {
            self.bind(t, src.unwrap_or_else(nil), places);
        }
    }

    // Not `T?` for a fetch target: the miss path raises instead of boxing a nil to check.
    fn fetched(
        &self,
        target: &Node<'pr>,
        elem: &Ty,
        opt: &Ty,
    ) -> (Ty, Option<&'static (usize, Cow<'static, str>)>) {
        match !elem.has_nil() && self.table.fetch_targets.contains(&NodeId::of(target)) {
            true => (elem.clone(), Some(&TOO_FEW)),
            false => (opt.clone(), None),
        }
    }

    fn nilable_len(&mut self, arr: Value) -> Value {
        let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: arr });
        let (t, e) = self.split(nil);
        let before = self.vars.clone();
        self.cur = t;
        let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
        let empty = self.arm(Some(zero), before);
        self.cur = e;
        let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
        let full = self.arm(Some(len), Vec::new());
        self.join([empty, full], Some(Repr::I64))
            .expect("both arms are live")
    }

    fn rest_array(&mut self, splat: &Node<'pr>, items: &[(Option<Value>, Cow<'a, Ty>)]) -> Value {
        let Ty::Array(elem) = self.ty(splat) else {
            unreachable!("checked rest")
        };
        let vals: SmallVec<[Value; 4]> = (items.iter())
            .map(|(v, ty)| {
                let v = self.coerce(*v, ty, elem).expect("checked storable");
                self.slot_word(v, elem)
            })
            .collect();
        let kind = elem.array_elem_kind().expect("checked storable");
        let len = vals.len() as i64;
        let len = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: len });
        let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(kind),
        });
        let arr = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::ArrayNew,
            args: smallvec![len, kind],
        });
        for (index, &val) in vals.iter().enumerate() {
            let index = index as u32;
            self.push(Inst::ArrayInit { arr, index, val });
        }
        arr
    }

    fn bind(&mut self, target: &Node<'pr>, src: Rhs<'a>, places: &Places) {
        if let Some(nested) = front::Targets::nested(target) {
            return self.destructure(&nested, src, places);
        }
        let Rhs::Val(v, ty) = src else {
            unreachable!("only a nested target takes a list")
        };
        let table = self.table;
        let id = NodeId::of(target);
        let (v, ty) = match table.fetch_targets.contains(&id) && ty.has_nil() {
            true => {
                let narrow = check::without_nil(&ty);
                (
                    self.nil_checked(v, &ty, &narrow, &TOO_FEW),
                    Cow::Owned(narrow),
                )
            }
            false => (v, ty),
        };
        if let Some(t) = target.as_local_variable_target_node() {
            let v = match table.coercions.get(&id) {
                Some(to) => self.coerce(v, &ty, to),
                None => v,
            };
            self.set_var(t.name().as_slice(), v);
        } else if target.as_instance_variable_target_node().is_some() {
            let v = match table.coercions.get(&id) {
                Some(to) => self.coerce(v, &ty, to),
                None => v,
            };
            self.ivar_set(target, v, &ty);
        } else if let Some((name, want)) = table.typed_consts.get(&id) {
            let v = self.coerce(v, &ty, want);
            self.const_set(name, v, want);
        } else {
            let (recv, index) = places[&id];
            self.preset.insert(id, v);
            let v = self.expr(target);
            let mut vals: SmallVec<[Option<Value>; 2]> = SmallVec::new();
            if target.as_index_target_node().is_some() {
                vals.push(index);
            }
            vals.push(v);
            self.call_resolved(target, smallvec![recv], &vals);
        }
    }

    fn split(&mut self, cond: Value) -> (BlockId, BlockId) {
        let (t, e) = (self.f.new_block(), self.f.new_block());
        let holds = self.stored_holds();
        self.push(Inst::Branch {
            cond,
            then_: Box::new((t, smallvec![])),
            else_: Box::new((e, smallvec![])),
        });
        self.forget(self.cur);
        if holds && let Some(s) = &mut self.stored {
            s.holds.extend([(t, 0), (e, 0)]);
        }
        (t, e)
    }

    fn forget(&mut self, block: BlockId) {
        if let Some(s) = &mut self.stored {
            s.holds.retain(|(b, _)| *b != block);
        }
    }

    fn stored_holds(&self) -> bool {
        self.holds_at(self.cur)
    }

    fn holds_at(&self, block: BlockId) -> bool {
        let Some(s) = &self.stored else {
            return false;
        };
        let Some(&(_, from)) = s.holds.iter().rev().find(|(b, _)| *b == block) else {
            return false;
        };
        !self.f.blocks[block.0 as usize].insts[from..]
            .iter()
            .any(|i| self.writes_elements(i))
    }

    // Not every `may_resize` call: one that keeps arrays leaves the written
    // element where it was, as `clobbers` counts it.
    fn writes_elements(&self, inst: &Inst) -> bool {
        match inst {
            Inst::CallRuntime { func, .. } if func.keeps_arrays() => false,
            _ => writes_elements(inst),
        }
    }

    // Not a load: the update that wrote this element dominates the read, and
    // nothing since could have written the array. Only when the index is the
    // same value, so a local index; `a[b[i]]` reads again.
    fn reread(&mut self, node: &Node<'pr>, operands: &[Value]) -> Option<Option<Value>> {
        let s = self.stored.as_ref()?;
        if s.arr != operands[0] || !s.keys.contains(&operands[1]) || !self.stored_holds() {
            return None;
        }
        let val = s.val;
        let call = node.as_call_node()?;
        let Ty::Array(elem) = self.used_ty(&call.receiver()?) else {
            return None;
        };
        let opt = self.ty(node);
        Some(self.coerce_slot(Some(val), elem, opt))
    }

    fn arm(&mut self, value: Option<Value>, restore: Vec<Var>) -> Arm {
        Arm {
            block: self.cur,
            vars: std::mem::replace(&mut self.vars, restore),
            value,
            live: self.live,
        }
    }

    fn printf(&mut self, call: &ruby_prism::CallNode<'pr>) {
        let mut args = front::arg_values(call);
        let format = args.next().and_then(|f| f.as_string_node());
        let format = format.expect("checked literal format");
        let pieces = front::printf_pieces(format.unescaped()).expect("checked format");
        let vals: Vec<_> = args
            .map(|arg| {
                let func = match self.ty(&arg) {
                    Ty::Int => RuntimeFn::PrintIntTagged,
                    Ty::Float => RuntimeFn::PrintF64,
                    _ => RuntimeFn::PrintStr,
                };
                (func, self.expr(&arg).expect("a printable value"))
            })
            .collect();
        let mut vals = vals.into_iter();
        for piece in pieces {
            let (func, val) = match piece {
                front::Piece::Text(val) => {
                    let val = val.into();
                    let s = self.value(Repr::Ptr, |dst| Inst::ConstStr {
                        dst,
                        val,
                        binary: false,
                    });
                    (RuntimeFn::PrintStr, s)
                }
                _ => vals.next().expect("checked argument count"),
            };
            self.push(Inst::CallRuntime {
                dst: None,
                func,
                args: smallvec![val],
            });
        }
    }

    fn integer_of_str(&mut self, val: Value) -> Value {
        let args = self.sited(smallvec![val]);
        self.value(Repr::Tagged, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::IntegerOfStrTagged,
            args,
        })
    }

    // Not `Test::Int` then an unboxed String: an Integer
    // member is already the Integer word.
    fn integer_of_promoted(&mut self, val: Value) -> Value {
        let int = self.value(Repr::I8, |dst| Inst::Test {
            dst,
            val,
            test: Test::Int,
        });
        let (t, e) = self.split(int);
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = t;
        let int = self.arm(Some(val), before);
        self.cur = e;
        self.live = live;
        let s = self.value(Repr::Ptr, |dst| Inst::Unbox {
            dst,
            val,
            to: Boxed::Ptr,
        });
        let parsed = self.integer_of_str(s);
        let parsed = self.arm(Some(parsed), Vec::new());
        self.join([int, parsed], Some(Repr::Tagged))
            .expect("Integer has a value")
    }

    fn integer_of_tagged(&mut self, val: Value) -> Value {
        self.integer_of_promoted(val)
    }

    // Not the join of the `||` first: that boxes each arm for the join to
    // tag-test it again.
    fn integer_of_or(&mut self, or: &ruby_prism::OrNode<'pr>, wide: &'a Ty) -> Value {
        let l = self.expr(&or.left()).expect("a nilable value");
        let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: l });
        let (t, e) = self.split(nil);
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = t;
        let right = or.right();
        let r = self.integer_of_arm(&right);
        let rhs = self.arm(Some(r), before);
        self.cur = e;
        self.live = live;
        let inner = check::without_nil(wide);
        let v = self.unbox(Some(l), wide, &inner).expect("a value type");
        let v = match inner {
            Ty::Int => v,
            Ty::String => self.integer_of_str(v),
            _ => self.integer_of_tagged(v),
        };
        let lhs = self.arm(Some(v), Vec::new());
        self.join([rhs, lhs], Some(Repr::Tagged))
            .expect("Integer has a value")
    }

    fn integer_of_arm(&mut self, node: &Node<'pr>) -> Value {
        let v = self.integer_of_arm_raw(node);
        match self.f.repr(v) {
            Repr::I64 => self.int_tag(v),
            _ => v,
        }
    }

    fn integer_of_arm_raw(&mut self, node: &Node<'pr>) -> Value {
        if let Some(val) = literal_integer(node) {
            return self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
        }
        let v = self.expr(node).expect("an Integer or a String");
        match self.f.repr(v) {
            Repr::I64 => v,
            Repr::Ptr => self.integer_of_str(v),
            _ => self.integer_of_tagged(v),
        }
    }

    fn or_value(
        &mut self,
        or: &ruby_prism::OrNode<'pr>,
        wide: &'a Ty,
        joined: &'a Ty,
    ) -> Option<Value> {
        let l = self.expr(&or.left()).expect("a nilable value");
        let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: l });
        let (t, e) = self.split(nil);
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = t;
        let r = self.expr(&or.right());
        let rhs = self.arm(r, before);
        self.cur = e;
        self.live = live;
        let inner = check::without_nil(wide);
        let v = self.unbox(Some(l), wide, &inner);
        let v = self.coerce(v, &inner, joined);
        let lhs = self.arm(v, Vec::new());
        self.join([rhs, lhs], joined.value_repr())
    }

    fn and_value(&mut self, and: &ruby_prism::AndNode<'pr>, joined: &'a Ty) -> Option<Value> {
        let l = self.expr(&and.left()).expect("a bool");
        let (t, e) = self.split(l);
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = t;
        let r = self.expr(&and.right());
        let rhs = self.arm(r, before);
        self.cur = e;
        self.live = live;
        let no = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false });
        let v = self.coerce(Some(no), &Ty::Bool, joined);
        let lhs = self.arm(v, Vec::new());
        self.join([rhs, lhs], joined.value_repr())
    }

    // Not lowered as `x || (x = v)`: the store takes `v` as the slot holds
    // it, while the result takes it as the `||=` gives it.
    fn or_write(
        &mut self,
        node: &Node<'pr>,
        read: Option<Value>,
        (read_ty, slot): (&'a Ty, &'a Ty),
        value: &Node<'pr>,
        store: impl FnOnce(&mut Self, Value),
    ) -> Option<Value> {
        let read = read.expect("checked readable target");
        let truthy = if *read_ty == Ty::Bool {
            read
        } else {
            self.value(Repr::I8, |dst| Inst::Test {
                dst,
                val: read,
                test: Test::Truthy,
            })
        };
        self.or_branch(node, truthy, slot, value, store, |cx, result| {
            let inner = check::without_nil(read_ty);
            let x = match inner == *read_ty {
                true => Some(read),
                false => cx.unbox(Some(read), read_ty, &inner),
            };
            cx.coerce(x, &inner, result)
        })
    }

    fn or_branch(
        &mut self,
        node: &Node<'pr>,
        truthy: Value,
        slot: &Ty,
        value: &Node<'pr>,
        store: impl FnOnce(&mut Self, Value),
        hit: impl FnOnce(&mut Self, &Ty) -> Option<Value>,
    ) -> Option<Value> {
        let result = self.ty(node);
        let (t, e) = self.split(truthy);
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = e;
        let v = self.expr(value);
        let vt = self.final_ty(value);
        let stored = self.coerce(v, vt, slot).expect("checked stored value");
        store(self, stored);
        let r = self.coerce(v, vt, result);
        let rhs = self.arm(r, before);
        self.cur = t;
        self.live = live;
        let x = hit(self, result);
        let lhs = self.arm(x, Vec::new());
        self.join([rhs, lhs], result.value_repr())
    }

    fn index_or_write(
        &mut self,
        node: &Node<'pr>,
        w: &ruby_prism::IndexOrWriteNode<'pr>,
    ) -> Option<Value> {
        let recv_node = w.receiver().expect("checked receiver");
        let index = (w.arguments().and_then(|a| a.arguments().first())).expect("checked index");
        let recv = self.expr(&recv_node).expect("checked container");
        let key = self.expr(&index).expect("checked index with a value");
        let table = self.table;
        let OrWriteTys {
            read: read_ty,
            slot,
        } = &table.or_writes[&NodeId::of(node)];
        match self.used_ty(&recv_node) {
            Ty::Array(elem) => {
                let key = match self.f.repr(key) {
                    Repr::Tagged => self.int_raw(key),
                    _ => key,
                };
                let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr: recv });
                let read =
                    self.get_or_nil_at([recv, len, key, key], elem, read_ty, Take::No, None, true);
                self.or_write(node, read, (read_ty, slot), &w.value(), |cx, v| {
                    let v = cx.slot_word(v, elem);
                    cx.array_store(recv, key, v, true);
                })
            }
            Ty::Hash(kv) if !slot.has_nil() && *slot != Ty::Bool => {
                // Not a read of the stored word: a found value cannot be nil or false.
                let (index, found, ..) = self.hash_find(&kv.0, recv, key);
                self.or_branch(
                    node,
                    found,
                    slot,
                    &w.value(),
                    |cx, v| {
                        cx.hash_unfrozen(recv, &[]);
                        cx.hash_store(recv, (&kv.0, &kv.1), key, v);
                    },
                    |cx, result| {
                        let x = cx.hash_value_at(recv, index, &kv.1);
                        cx.coerce_slot(Some(x), &kv.1, result)
                    },
                )
            }
            Ty::Hash(kv) => {
                let read = self.hash_op(kv, read_ty, MethodId::HASH_AT, 0, &[recv, key], None);
                self.or_write(node, read, (read_ty, slot), &w.value(), |cx, v| {
                    cx.hash_unfrozen(recv, &[]);
                    cx.hash_store(recv, (&kv.0, &kv.1), key, v);
                })
            }
            Ty::Tuple(_) => {
                let at = table.tuple_slots[&NodeId::of(node)] as usize;
                let read = self.tuple_get(recv, at, read_ty);
                self.or_write(node, read, (read_ty, slot), &w.value(), |cx, v| {
                    let val = cx.slot_word(v, slot);
                    let offset = tuple_offset(at);
                    cx.push(Inst::TupleSlotSet {
                        obj: recv,
                        offset,
                        val,
                    });
                })
            }
            _ => unreachable!("checked Array or Hash receiver"),
        }
    }

    fn logical(&mut self, left: &Node<'pr>, right: &Node<'pr>, and: bool) -> Value {
        let l = self.cond(left);
        // Not lowered: the checker did not type a right that cannot run.
        if self.table.folded(left).is_some_and(|t| t != and) {
            return l;
        }
        let (t, e) = self.split(l);
        let (eval_right, short) = if and { (t, e) } else { (e, t) };
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = eval_right;
        let r = self.cond(right);
        let rhs = self.arm(Some(r), before);
        self.cur = short;
        self.live = live;
        let lhs = self.arm(Some(l), Vec::new());
        self.join_with([rhs, lhs], Some(Repr::I8), true)
            .expect("bool has a run-time value")
    }

    fn branches(
        &mut self,
        node: &Node<'pr>,
        predicate: &Node<'pr>,
        then_: Option<Node<'pr>>,
        else_: Option<Node<'pr>>,
    ) -> Option<Value> {
        let repr = self.ty(node).value_repr();
        let c = self.cond(predicate);
        match self.const_bool(c) {
            Some(true) if self.is_confined(else_.as_ref()) => {
                return self.only_side(then_, else_, repr);
            }
            Some(false) if self.is_confined(then_.as_ref()) => {
                return self.only_side(else_, then_, repr);
            }
            _ => {}
        }
        let (t, e) = self.split(c);
        let (before, live) = (self.vars.clone(), self.live);
        self.cur = t;
        let v = self.side(then_);
        let then_arm = self.arm(v, before);
        self.cur = e;
        self.live = live;
        let v = self.side(else_);
        let else_arm = self.arm(v, Vec::new());
        self.join([then_arm, else_arm], repr)
    }

    fn side(&mut self, node: Option<Node<'pr>>) -> Option<Value> {
        let node = node?;
        if let Some(e) = node.as_else_node() {
            return self.statements(e.statements());
        }
        match node.as_statements_node() {
            Some(s) => self.statements(Some(s)),
            None => self.expr(&node),
        }
    }

    // Not any earlier block: a constant condition is made where it is tested.
    fn const_bool(&self, v: Value) -> Option<bool> {
        let insts = &self.f.blocks[self.cur.0 as usize].insts;
        match insts.iter().rev().find(|i| i.dst() == Some(v))? {
            Inst::ConstBool { val, .. } => Some(*val),
            _ => None,
        }
    }

    // Not skippable otherwise, even if it never runs: later code may read a
    // local it assigns, or need the arm it leaves by to have a value.
    fn is_confined(&self, side: Option<&Node<'pr>>) -> bool {
        side.is_none_or(|node| {
            let mut assigned = Assigned(FxHashSet::default(), false, self.blk());
            assigned.visit(node);
            let mut exits = Exits(false);
            exits.visit(node);
            assigned.0.is_empty() && !assigned.1 && !exits.0
        })
    }

    fn only_side(
        &mut self,
        taken: Option<Node<'pr>>,
        skipped: Option<Node<'pr>>,
        repr: Option<Repr>,
    ) -> Option<Value> {
        let (before, live) = (self.vars.clone(), self.live);
        let v = self.side(taken);
        if self.live {
            return repr.map(|r| v.unwrap_or_else(|| self.value(r, |dst| Inst::ConstNil { dst })));
        }
        // Not skipped after all: callers expect what follows to stay live,
        // with a value only this side can give.
        let taken = self.arm(v, before);
        self.cur = self.f.new_block();
        self.live = live;
        let v = self.side(skipped);
        let skipped = self.arm(v, Vec::new());
        self.join([taken, skipped], repr)
    }

    fn when_arms(
        &mut self,
        level: &Node<'pr>,
        subject: Option<(Option<Value>, &'a Ty)>,
        whens: &[WhenNode<'pr>],
        else_: Option<&ElseNode<'pr>>,
        nil: Option<Arm>,
    ) -> Option<Value> {
        let Some((w, rest)) = whens.split_first() else {
            return else_.and_then(|e| self.statements(e.statements()));
        };
        let mut matched: SmallVec<[Arm; 2]> = SmallVec::new();
        let mut exhausted = false;
        for cond in w.conditions().iter() {
            let (v, covers) = self.when_test(subject, &cond);
            let (t, e) = self.split(v);
            matched.push(Arm {
                block: t,
                vars: self.vars.clone(),
                value: None,
                live: self.live,
            });
            self.cur = e;
            if covers {
                exhausted = true;
                break;
            }
        }
        let live = self.live && !exhausted;
        let (unmatched, else_block) = (std::mem::take(&mut self.vars), self.cur);
        if matched.len() == 1 {
            let only = matched.pop().expect("a `when` has a value");
            (self.cur, self.vars) = (only.block, only.vars);
        } else {
            self.join(matched, None);
        }
        let repr = self.ty(level).value_repr();
        let v = self.statements(w.statements());
        let then_arm = self.arm(v, unmatched);
        self.cur = else_block;
        self.live = live;
        let v = match rest.first().map(|n| n.as_node()) {
            _ if !self.live => None,
            None => {
                if let Some(nil) = nil {
                    let fell = self.arm(None, Vec::new());
                    self.join([fell, nil], None);
                }
                else_.and_then(|e| self.statements(e.statements()))
            }
            Some(next) => {
                let v = self.when_arms(&next, subject, rest, else_, nil);
                let table = self.table;
                match table.coercions.get(&NodeId::of(&next)) {
                    Some(to) => self.coerce(v, self.ty(&next), to),
                    None => v,
                }
            }
        };
        let else_arm = self.arm(v, Vec::new());
        self.join([then_arm, else_arm], repr)
    }

    fn case_in(&mut self, node: &Node<'pr>, n: &ruby_prism::CaseMatchNode<'pr>) -> Option<Value> {
        let p = n.predicate().expect("`case/in` has a subject");
        let subject = (self.expr(&p), self.ty(&p));
        let arms: SmallVec<[ruby_prism::InNode<'pr>; 4]> = (n.conditions().iter())
            .map(|w| w.as_in_node().expect("validated `in`"))
            .collect();
        let detailed = self.table.detailed.contains(&NodeId::of(node));
        self.in_arms(node, subject, &arms, n.else_clause().as_ref(), detailed)
    }

    // Not a bool per pattern: each failed test jumps to the next `in`, or,
    // with one pattern and no `else`, raises naming what failed, as CRuby does.
    fn in_arms(
        &mut self,
        level: &Node<'pr>,
        subject: (Option<Value>, &'a Ty),
        arms: &[ruby_prism::InNode<'pr>],
        else_: Option<&ElseNode<'pr>>,
        detailed: bool,
    ) -> Option<Value> {
        let Some((arm, rest)) = arms.split_first() else {
            return match else_ {
                Some(e) => self.statements(e.statements()),
                None => {
                    self.no_match(subject, None, false);
                    self.cur = self.f.new_block();
                    self.live = false;
                    None
                }
            };
        };
        let (pattern, guard) = front::guarded(arm.pattern());
        let mut fails = match detailed {
            true => Fails::Raise(subject),
            false => Fails::Next(SmallVec::new()),
        };
        self.pat_test(&pattern, subject.0, &mut fails);
        self.pat_bind(&pattern, subject.0);
        if let Some((g, unless)) = guard {
            let c = self.cond(&g);
            let c = match unless {
                true => self.value(Repr::I8, |dst| Inst::BNot { dst, a: c }),
                false => c,
            };
            self.fail_unless(c, &mut fails, |cx| {
                (cx.const_str(b"guard clause does not return true"), false)
            });
        }
        let repr = self.ty(level).value_repr();
        let v = self.statements(arm.statements());
        let then_arm = self.arm(v, Vec::new());
        let edges = match fails {
            Fails::Next(edges) if !edges.is_empty() => edges,
            _ => return self.join([then_arm], repr),
        };
        self.join(edges, None);
        let v = match rest.first().map(|n| n.as_node()) {
            None => self.in_arms(level, subject, &[], else_, false),
            Some(next) => {
                let v = self.in_arms(&next, subject, rest, else_, false);
                let table = self.table;
                match table.coercions.get(&NodeId::of(&next)) {
                    Some(to) if self.live => self.coerce(v, self.ty(&next), to),
                    _ => v,
                }
            }
        };
        let else_arm = self.arm(v, Vec::new());
        self.join([then_arm, else_arm], repr)
    }

    fn match_one(
        &mut self,
        value: &Node<'pr>,
        pattern: &Node<'pr>,
        required: bool,
    ) -> Option<Value> {
        let subject = (self.expr(value), self.ty(value));
        if required {
            self.pat_test(pattern, subject.0, &mut Fails::Raise(subject));
            self.pat_bind(pattern, subject.0);
            return None;
        }
        let mut fails = Fails::Next(SmallVec::new());
        self.pat_test(pattern, subject.0, &mut fails);
        self.pat_bind(pattern, subject.0);
        let yes = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true });
        let yes = self.arm(Some(yes), Vec::new());
        let edges = match fails {
            Fails::Next(edges) if !edges.is_empty() => edges,
            _ => return self.join([yes], Some(Repr::I8)),
        };
        self.join(edges, None);
        let no = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false });
        let no = self.arm(Some(no), Vec::new());
        self.join([yes, no], Some(Repr::I8))
    }

    // Not the static object: CRuby gives a new one per evaluation, unless
    // `borrow_static_strings` shows no use can tell.
    fn str_lit(&mut self, s: Value) -> Value {
        self.value(Repr::Ptr, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::StrLit,
            args: smallvec![s],
        })
    }

    fn literal_bytes(&self, v: Value) -> Option<Box<[u8]>> {
        let src = self.static_literal(v);
        let insts = &self.f.blocks[self.cur.0 as usize].insts;
        insts.iter().rev().find_map(|i| match i {
            Inst::ConstStr {
                dst,
                val,
                binary: false,
            } if *dst == src => Some(val.clone()),
            _ => None,
        })
    }

    fn static_literal(&self, v: Value) -> Value {
        let insts = &self.f.blocks[self.cur.0 as usize].insts;
        let lit = insts.iter().rev().find_map(|i| match i {
            Inst::CallRuntime {
                dst: Some(d),
                func: RuntimeFn::StrLit,
                args,
            } if *d == v => Some(args[0]),
            _ => None,
        });
        match lit {
            Some(src)
                if insts
                    .iter()
                    .any(|i| i.dst() == Some(src) && matches!(i, Inst::ConstStr { .. })) =>
            {
                src
            }
            _ => v,
        }
    }

    fn const_str(&mut self, text: &[u8]) -> Value {
        let val: Box<[u8]> = text.into();
        self.value(Repr::Ptr, |dst| Inst::ConstStr {
            dst,
            val,
            binary: false,
        })
    }

    fn concat(&mut self, parts: &[Value]) -> Value {
        let mut acc = parts[0];
        for &b in &parts[1..] {
            acc = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::StrConcat,
                args: smallvec![acc, b],
            });
        }
        acc
    }

    // Not a value: it raises `NoMatchingPattern(Key)Error` on `subject`.
    fn no_match(&mut self, subject: (Option<Value>, &'a Ty), reason: Option<Value>, key: bool) {
        let shown = self.inspect(subject.0, subject.1);
        let reason = reason.unwrap_or_else(|| self.value(Repr::Ptr, |dst| Inst::ConstNil { dst }));
        let key = self.value(Repr::I64, |dst| Inst::ConstInt {
            dst,
            val: i64::from(key),
        });
        let args = self.sited(smallvec![shown, reason, key]);
        self.push(Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::NoMatch,
            args,
        });
        self.push(Inst::Unreachable);
    }

    fn fail_unless(
        &mut self,
        c: Value,
        fails: &mut Fails<'a>,
        reason: impl FnOnce(&mut Self) -> (Value, bool),
    ) {
        let (ok, bad) = self.split(c);
        self.cur = bad;
        match fails {
            Fails::Next(edges) => edges.push(Arm {
                block: bad,
                vars: self.vars.clone(),
                value: None,
                live: true,
            }),
            Fails::Raise(subject) => {
                let subject = *subject;
                let (r, key) = reason(self);
                self.no_match(subject, Some(r), key);
            }
        }
        self.cur = ok;
    }

    fn pat_info(&self, pat: &Node<'pr>) -> &'a (check::Pat, Ty) {
        let table = self.table;
        &table.pats[&NodeId::of(pat)]
    }

    fn does_not_return_true(&mut self, pattern: Value, v: Option<Value>, ty: &Ty) -> Value {
        let shown = self.inspect(v, ty);
        let eq = self.const_str(b" === ");
        let tail = self.const_str(b" does not return true");
        self.concat(&[pattern, eq, shown, tail])
    }

    fn source(&mut self, node: &Node<'pr>) -> Value {
        self.const_str(node.location().as_slice())
    }

    fn pat_member(
        &mut self,
        v: Option<Value>,
        ty: &'a Ty,
        class: &Option<check::IsA>,
        member: &Ty,
        fails: &mut Fails<'a>,
        reason: impl FnOnce(&mut Self) -> (Value, bool),
    ) -> Option<Value> {
        if let Some(test) = class {
            let c = self.type_test(ty, v, test);
            self.fail_unless(c, fails, reason);
        }
        self.unbox(v, ty, member)
    }

    fn pat_test(&mut self, pat: &Node<'pr>, v: Option<Value>, fails: &mut Fails<'a>) {
        let (test, ty) = self.pat_info(pat);
        match test {
            check::Pat::Any => {}
            check::Pat::Capture => {
                let c = pat.as_capture_pattern_node().expect("a capture");
                self.pat_test(&c.value(), v, fails);
            }
            check::Pat::Alt => {
                let a = pat.as_alternation_pattern_node().expect("an alternative");
                let mut left = Fails::Next(SmallVec::new());
                self.pat_test(&a.left(), v, &mut left);
                let Fails::Next(edges) = left else {
                    unreachable!("built above")
                };
                if edges.is_empty() {
                    return;
                }
                let matched = self.arm(None, Vec::new());
                self.join(edges, None);
                self.pat_test(&a.right(), v, fails);
                let also = self.arm(None, Vec::new());
                self.join([matched, also], None);
            }
            check::Pat::Class(isa) => {
                let c = self.type_test(ty, v, isa);
                self.fail_unless(c, fails, |cx| {
                    let name = cx.source(pat);
                    (cx.does_not_return_true(name, v, ty), false)
                });
            }
            check::Pat::Value { class, member, eq } => {
                let shown = |cx: &mut Self, v, ty| {
                    let name = cx.source(pat);
                    (cx.does_not_return_true(name, v, ty), false)
                };
                let x = self.pat_member(v, ty, class, member, fails, |cx| shown(cx, v, ty));
                let (c, compared) = self.value_test(pat, x, member, *eq);
                self.fail_unless(c, fails, |cx| match compared {
                    Some(b) => {
                        let name = cx.inspect(Some(b), member);
                        (cx.does_not_return_true(name, x, member), false)
                    }
                    None => shown(cx, x, member),
                });
            }
            check::Pat::Array {
                class,
                member,
                min,
                rest,
            } => {
                let deconstruct = |cx: &mut Self| {
                    let shown = cx.inspect(v, ty);
                    let tail = cx.const_str(b" does not respond to #deconstruct");
                    (cx.concat(&[shown, tail]), false)
                };
                let arr = self.pat_member(v, ty, class, member, fails, deconstruct);
                let arr = arr.expect("an Array has a value");
                let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
                let want = self.value(Repr::I64, |dst| Inst::ConstInt {
                    dst,
                    val: i64::from(*min),
                });
                let op = if *rest { CmpOp::Ge } else { CmpOp::Eq };
                let c = self.value(Repr::I8, |dst| Inst::ICmp {
                    dst,
                    op,
                    a: len,
                    b: want,
                });
                self.fail_unless(c, fails, |cx| {
                    let shown = cx.inspect(Some(arr), member);
                    let given = cx.value(Repr::Ptr, |dst| Inst::CallRuntime {
                        dst: Some(dst),
                        func: RuntimeFn::IntToS,
                        args: smallvec![len],
                    });
                    let mid = cx.const_str(b" length mismatch (given ");
                    let plus = if *rest { "+" } else { "" };
                    let mut digits = itoa::Buffer::new();
                    let mut text: SmallVec<[u8; 32]> = SmallVec::new();
                    text.extend_from_slice(b", expected ");
                    text.extend_from_slice(digits.format(*min).as_bytes());
                    text.extend_from_slice(plus.as_bytes());
                    text.push(b')');
                    let tail = cx.const_str(&text);
                    (cx.concat(&[shown, mid, given, tail]), false)
                });
                let Ty::Array(elem) = member else {
                    unreachable!("an Array member")
                };
                for (p, x) in self.array_parts(pat, arr, len, elem) {
                    self.pat_test(&p, x, fails);
                }
            }
            check::Pat::Tuple { class, member } => {
                let deconstruct = |cx: &mut Self| {
                    let shown = cx.inspect(v, ty);
                    let tail = cx.const_str(b" does not respond to #deconstruct");
                    (cx.concat(&[shown, tail]), false)
                };
                let t = self.pat_member(v, ty, class, member, fails, deconstruct);
                let t = t.expect("a tuple has a value");
                for (p, x) in self.tuple_pat_parts(pat, t, member) {
                    self.pat_test(&p, x, fails);
                }
            }
            check::Pat::Hash {
                class,
                member,
                exact,
            } => {
                let deconstruct = |cx: &mut Self| {
                    let shown = cx.inspect(v, ty);
                    let tail = cx.const_str(b" does not respond to #deconstruct_keys");
                    (cx.concat(&[shown, tail]), false)
                };
                let h = self.pat_member(v, ty, class, member, fails, deconstruct);
                let h = h.expect("a Hash has a value");
                let Ty::Hash(kv) = member else {
                    unreachable!("a Hash member")
                };
                let h_pat = pat.as_hash_pattern_node().expect("a hash pattern");
                let mut keys: SmallVec<[Value; 4]> = SmallVec::new();
                for e in &h_pat.elements() {
                    let assoc = e.as_assoc_node().expect("validated");
                    let name: Box<[u8]> = assoc
                        .key()
                        .as_symbol_node()
                        .expect("validated")
                        .unescaped()
                        .into();
                    let key = self.value(Repr::Ptr, |dst| Inst::ConstSym { dst, name });
                    keys.push(key);
                    let index = self.hash_index(h, key);
                    let zero = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 0 });
                    let found = self.value(Repr::I8, |dst| Inst::ICmp {
                        dst,
                        op: CmpOp::Ge,
                        a: index,
                        b: zero,
                    });
                    self.fail_unless(found, fails, |cx| {
                        let shown = cx.inspect(Some(key), &Ty::Symbol);
                        let head = cx.const_str(b"key not found: ");
                        (cx.concat(&[head, shown]), true)
                    });
                    let value = assoc.value();
                    if value.as_implicit_node().is_none() {
                        let x = self.hash_value(h, index, &kv.1);
                        self.pat_test(&value, x, fails);
                    }
                }
                if *exact {
                    let len = self.value(Repr::I64, |dst| Inst::HashLen { dst, hash: h });
                    let n = self.value(Repr::I64, |dst| Inst::ConstInt {
                        dst,
                        val: keys.len() as i64,
                    });
                    let c = self.value(Repr::I8, |dst| Inst::ICmp {
                        dst,
                        op: CmpOp::Eq,
                        a: len,
                        b: n,
                    });
                    self.fail_unless(c, fails, |cx| {
                        let tail = cx.const_str(b" is not empty");
                        if keys.is_empty() && h_pat.rest().is_none() {
                            let shown = cx.inspect(Some(h), member);
                            return (cx.concat(&[shown, tail]), false);
                        }
                        let kind = cx.value(Repr::I64, |dst| Inst::ConstInt {
                            dst,
                            val: i64::from(pleon_abi::ELEM_STRING),
                        });
                        let n = cx.value(Repr::I64, |dst| Inst::ConstInt {
                            dst,
                            val: keys.len() as i64,
                        });
                        let arr = cx.value(Repr::Ptr, |dst| Inst::CallRuntime {
                            dst: Some(dst),
                            func: RuntimeFn::ArrayNew,
                            args: smallvec![n, kind],
                        });
                        for (index, &val) in keys.iter().enumerate() {
                            let index = index as u32;
                            cx.push(Inst::ArrayInit { arr, index, val });
                        }
                        let rest = cx.value(Repr::Ptr, |dst| Inst::CallRuntime {
                            dst: Some(dst),
                            func: RuntimeFn::InspectRest,
                            args: smallvec![h, arr],
                        });
                        let head = cx.const_str(b"rest of ");
                        (cx.concat(&[head, rest, tail]), false)
                    });
                }
            }
        }
    }

    // Not shared with the test: the values it loaded live in blocks that
    // do not dominate the arm, so binding loads them again.
    fn pat_bind(&mut self, pat: &Node<'pr>, v: Option<Value>) {
        let (test, ty) = self.pat_info(pat);
        let table = self.table;
        let bind = |cx: &mut Self, target: &Node<'pr>, v: Option<Value>, ty: &Ty| {
            if let Some(bound) = table.pat_binds.get(&NodeId::of(target)) {
                let x = cx.unbox(v, ty, bound);
                cx.bind(
                    target,
                    Rhs::Val(x, Cow::Borrowed(bound)),
                    &Places::default(),
                );
            }
        };
        match test {
            check::Pat::Any => {
                if pat.as_local_variable_target_node().is_some() {
                    bind(self, pat, v, ty);
                }
            }
            check::Pat::Capture => {
                let c = pat.as_capture_pattern_node().expect("a capture");
                self.pat_bind(&c.value(), v);
                bind(self, &c.target().as_node(), v, ty);
            }
            check::Pat::Alt | check::Pat::Class(_) | check::Pat::Value { .. } => {}
            check::Pat::Array { member, .. } => {
                let arr = self.unbox(v, ty, member).expect("an Array has a value");
                let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
                let Ty::Array(elem) = member else {
                    unreachable!("an Array member")
                };
                for (p, x) in self.array_parts(pat, arr, len, elem) {
                    self.pat_bind(&p, x);
                }
                let a = pat.as_array_pattern_node().expect("an array pattern");
                let target = a
                    .rest()
                    .and_then(|r| r.as_splat_node())
                    .and_then(|r| r.expression());
                if let Some(t) = target.filter(|t| table.pat_binds.contains_key(&NodeId::of(t))) {
                    let (pre, post) = (a.requireds().len() as i64, a.posts().len() as i64);
                    let start = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: pre });
                    let fixed = self.value(Repr::I64, |dst| Inst::ConstInt {
                        dst,
                        val: pre + post,
                    });
                    let k = self.value(Repr::I64, |dst| Inst::ISubNsw {
                        dst,
                        a: len,
                        b: fixed,
                    });
                    let kind = elem.array_elem_kind().expect("checked storable");
                    let kind = self.value(Repr::I64, |dst| Inst::ConstInt {
                        dst,
                        val: i64::from(kind),
                    });
                    let slice = self.value(Repr::Ptr, |dst| Inst::CallRuntime {
                        dst: Some(dst),
                        func: RuntimeFn::ArraySlice,
                        args: smallvec![arr, start, k, kind],
                    });
                    bind(self, &t, Some(slice), member);
                }
            }
            check::Pat::Tuple { member, .. } => {
                let t = self.unbox(v, ty, member).expect("a tuple has a value");
                for (p, x) in self.tuple_pat_parts(pat, t, member) {
                    self.pat_bind(&p, x);
                }
                let a = pat.as_array_pattern_node().expect("an array pattern");
                let target = a
                    .rest()
                    .and_then(|r| r.as_splat_node())
                    .and_then(|r| r.expression());
                if let Some(target) = target {
                    if let Some(slice @ Ty::Tuple(_)) = table.pat_binds.get(&NodeId::of(&target)) {
                        let Ty::Tuple(ts) = member else {
                            unreachable!("a tuple member")
                        };
                        let pre = a.requireds().len();
                        let parts = self.tuple_parts(t, ts);
                        let vals: SmallVec<[Value; 4]> = parts[pre..pre + slice_len(slice)]
                            .iter()
                            .map(|v| v.expect("checked storable"))
                            .collect();
                        let x = self.tuple_new(slice, &vals);
                        bind(self, &target, Some(x), slice);
                    }
                }
            }
            check::Pat::Hash { member, .. } => {
                let h = self.unbox(v, ty, member).expect("a Hash has a value");
                let Ty::Hash(kv) = member else {
                    unreachable!("a Hash member")
                };
                let h_pat = pat.as_hash_pattern_node().expect("a hash pattern");
                for e in &h_pat.elements() {
                    let assoc = e.as_assoc_node().expect("validated");
                    let name: Box<[u8]> = assoc
                        .key()
                        .as_symbol_node()
                        .expect("validated")
                        .unescaped()
                        .into();
                    let key = self.value(Repr::Ptr, |dst| Inst::ConstSym { dst, name });
                    let index = self.hash_index(h, key);
                    let x = self.hash_value(h, index, &kv.1);
                    let value = assoc.value();
                    match value.as_implicit_node() {
                        Some(imp) => bind(self, &imp.value(), x, &kv.1),
                        None => self.pat_bind(&value, x),
                    }
                }
            }
        }
    }

    fn array_parts(
        &mut self,
        pat: &Node<'pr>,
        arr: Value,
        len: Value,
        elem: &Ty,
    ) -> SmallVec<[(Node<'pr>, Option<Value>); 4]> {
        let a = pat.as_array_pattern_node().expect("an array pattern");
        let post = a.posts().len() as i64;
        let mut out = SmallVec::new();
        for (i, p) in a.requireds().iter().enumerate() {
            let index = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val: i as i64 });
            out.push((p, self.array_get(arr, index, elem)));
        }
        for (j, p) in a.posts().iter().enumerate() {
            let back = self.value(Repr::I64, |dst| Inst::ConstInt {
                dst,
                val: post - j as i64,
            });
            let index = self.value(Repr::I64, |dst| Inst::ISubNsw {
                dst,
                a: len,
                b: back,
            });
            out.push((p, self.array_get(arr, index, elem)));
        }
        out
    }

    fn array_get(&mut self, arr: Value, index: Value, elem: &Ty) -> Option<Value> {
        elem.value_repr()?;
        Some(self.element_or_raise(elem, [arr, index], None))
    }

    fn tuple_pat_parts(
        &mut self,
        pat: &Node<'pr>,
        t: Value,
        member: &Ty,
    ) -> SmallVec<[(Node<'pr>, Option<Value>); 4]> {
        let Ty::Tuple(ts) = member else {
            unreachable!("a tuple member")
        };
        let a = pat.as_array_pattern_node().expect("an array pattern");
        let n = ts.len();
        let post = a.posts().len();
        let slots = (0..a.requireds().len()).chain(n - post..n);
        let nodes = a.requireds().iter().chain(a.posts().iter());
        nodes
            .zip(slots)
            .map(|(p, i)| {
                let x = self.tuple_get(t, i, &ts[i]);
                (p, x)
            })
            .collect()
    }

    fn hash_index(&mut self, hash: Value, key: Value) -> Value {
        self.value(Repr::I64, |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::HashFindObj,
            args: smallvec![hash, key],
        })
    }

    fn hash_value(&mut self, hash: Value, index: Value, v: &Ty) -> Option<Value> {
        v.value_repr()?;
        let entry = self.value(Repr::Raw, |dst| Inst::HashEntry { dst, hash, index });
        Some(self.slot_value(v, |dst| Inst::EntryGet {
            dst,
            entry,
            word: 1,
        }))
    }

    fn value_test(
        &mut self,
        pat: &Node<'pr>,
        x: Option<Value>,
        member: &Ty,
        eq: (MethodId, u32),
    ) -> (Value, Option<Value>) {
        let a = x.expect("a compared value has a run-time value");
        if member == &Ty::Bool && pat.as_true_node().is_some() {
            return (a, None);
        }
        if member == &Ty::Bool && pat.as_false_node().is_some() {
            return (self.value(Repr::I8, |dst| Inst::BNot { dst, a }), None);
        }
        let pinned = match pat.as_pinned_variable_node() {
            Some(p) => Some(p.variable()),
            None => pat.as_pinned_expression_node().map(|p| p.expression()),
        };
        let cond = pinned.as_ref().unwrap_or(pat);
        if eq.0 == MethodId::RANGE_INCLUDE {
            let parts = self.range_parts(cond);
            return (self.range_include(parts, a), None);
        }
        let b = self.expr(cond).expect("checked pattern value has a value");
        if member == &Ty::Bool {
            let (t, e) = self.split(a);
            let (before, live) = (self.vars.clone(), self.live);
            self.cur = t;
            let same = self.arm(Some(b), before);
            self.cur = e;
            self.live = live;
            let not_b = self.value(Repr::I8, |dst| Inst::BNot { dst, a: b });
            let flipped = self.arm(Some(not_b), Vec::new());
            let eq = self
                .join([same, flipped], Some(Repr::I8))
                .expect("bool has a run-time value");
            return (eq, Some(b));
        }
        if matches!(eq, (MethodId::SYMBOL_EQ, _)) {
            let op = CmpOp::Eq;
            return (
                self.value(Repr::I8, |dst| Inst::ICmp { dst, op, a, b }),
                Some(b),
            );
        }
        let c = self.call(cond, eq, &[a, b]).expect("`==` gives a bool");
        (c, Some(b))
    }

    // Not a test on what is left once `covers`: the classes so far covered the rest.
    fn when_test(
        &mut self,
        subject: Option<(Option<Value>, &'a Ty)>,
        cond: &Node<'pr>,
    ) -> (Value, bool) {
        let Some((subject, ty)) = subject else {
            return (self.cond(cond), false);
        };
        let res = self.table.whens[&NodeId::of(cond)];
        if res.0 == MethodId::IS_A {
            let table = self.table;
            return match table.tests.get(&NodeId::of(cond)) {
                Some(test) => (self.type_test(ty, subject, test), test.always),
                None => (
                    self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false }),
                    false,
                ),
            };
        }
        if self.table.when_exhausts.contains(&NodeId::of(cond)) {
            // Not a compare: the checker proved nothing else is left to match.
            return (
                self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: true }),
                true,
            );
        }
        (self.when_value(subject, ty, res, cond), false)
    }

    fn when_value(
        &mut self,
        subject: Option<Value>,
        ty: &Ty,
        res: (MethodId, u32),
        cond: &Node<'pr>,
    ) -> Value {
        let a = subject.expect("checked subject has a value");
        let table = self.table;
        let guard = table.when_guards.get(&NodeId::of(cond));
        let Some((wide, inner)) = guard.filter(|_| ty.has_nil()) else {
            return self.when_compare(a, res, cond);
        };
        let nil = self.value(Repr::I8, |dst| Inst::IsNil { dst, val: a });
        let (t, e) = self.split(nil);
        let before = self.vars.clone();
        self.cur = t;
        let no = self.value(Repr::I8, |dst| Inst::ConstBool { dst, val: false });
        let hit = self.arm(Some(no), before);
        self.cur = e;
        let a = self.unbox(Some(a), wide, inner).expect("a value type");
        let v = self.when_compare(a, res, cond);
        let miss = self.arm(Some(v), Vec::new());
        self.join([hit, miss], Some(Repr::I8))
            .expect("`==` gives a bool")
    }

    fn when_compare(&mut self, a: Value, res: (MethodId, u32), cond: &Node<'pr>) -> Value {
        if res.0 == MethodId::RANGE_INCLUDE {
            let parts = self.range_parts(cond);
            return self.range_include(parts, a);
        }
        let b = self.expr(cond).expect("checked `when` value has a value");
        if matches!(res, (MethodId::SYMBOL_EQ, _)) {
            let op = CmpOp::Eq;
            return self.value(Repr::I8, |dst| Inst::ICmp { dst, op, a, b });
        }
        self.call(cond, res, &[a, b]).expect("`==` gives a bool")
    }

    fn join(&mut self, arms: impl IntoIterator<Item = Arm>, result: Option<Repr>) -> Option<Value> {
        self.join_with(arms, result, false)
    }

    fn join_with(
        &mut self,
        arms: impl IntoIterator<Item = Arm>,
        result: Option<Repr>,
        facts: bool,
    ) -> Option<Value> {
        let block = self.f.new_block();
        let mut live: SmallVec<[Arm; 2]> = SmallVec::new();
        for arm in arms {
            if arm.live {
                live.push(arm);
            } else {
                self.f.block_mut(arm.block).insts.push(Inst::Unreachable);
            }
        }
        if live.is_empty() {
            self.cur = block;
            self.live = false;
            return None;
        }
        let arms = live;
        self.live = true;
        let shortest = arms.iter().map(|a| a.vars.len()).min().unwrap_or(0);
        let longest = arms.iter().map(|a| a.vars.len()).max().unwrap_or(0);
        let at = |a: &Arm, i: usize| a.vars.get(i).copied().unwrap_or(Var::Unset);
        let fact_slots: &[usize] = if facts { &self.fact_slots } else { &[] };
        // Not past the shortest arm otherwise: the locals beyond it were
        // made inside one arm and are out of scope after the join.
        let len = (fact_slots.iter())
            .filter(|&&i| i < longest)
            .fold(shortest, |len, &i| len.max(i + 1));
        let mut merged = Vec::with_capacity(len);
        let mut merged_vars = Vec::new();
        for i in 0..len {
            let first = at(&arms[0], i);
            let val = arms.iter().find_map(|a| match at(a, i) {
                Var::Val(v) => Some(v),
                _ => None,
            });
            // Not Unset for a local that only some arms assign: the checker
            // lets it be read where a fact proves the assigning arm ran, as
            // in `a && (x = v)`, so the other arms pass a placeholder that
            // nothing reads.
            let var = if arms.iter().all(|a| at(a, i) == first) {
                first
            } else if let (Some(v), true) = (
                val,
                (arms.iter()).all(|a| matches!(at(a, i), Var::Val(_)))
                    || (arms.iter()).all(|a| matches!(at(a, i), Var::Val(_) | Var::Unset))
                        && fact_slots.contains(&i),
            ) {
                let p = self.f.new_value(self.f.repr(v));
                self.f.push_param(block, p);
                merged_vars.push(i);
                Var::Val(p)
            } else {
                Var::Unset
            };
            merged.push(var);
        }
        let result = result.map(|r| {
            let p = self.f.new_value(r);
            self.f.push_param(block, p);
            p
        });
        for arm in &arms {
            let mut args: Args = Args::new();
            for &i in &merged_vars {
                let v = match at(arm, i) {
                    Var::Val(v) => v,
                    _ => {
                        let Var::Val(p) = merged[i] else {
                            unreachable!("a merged local is a block param")
                        };
                        self.cur = arm.block;
                        self.zero_of(self.f.repr(p))
                    }
                };
                args.push(v);
            }
            if let Some(r) = result {
                // An arm without a value is nil, as `if` without `else` gives.
                let v = arm.value.unwrap_or_else(|| {
                    let dst = self.f.new_value(self.f.repr(r));
                    self.f
                        .block_mut(arm.block)
                        .insts
                        .push(Inst::ConstNil { dst });
                    dst
                });
                args.push(v);
            }
            self.f.block_mut(arm.block).insts.push(Inst::Jump {
                target: block,
                args,
            });
        }
        self.cur = block;
        self.vars = merged;
        result
    }

    // Runs `body` with a counter from `start` while `cond` holds, carrying the
    // counter and the locals the block assigns through the loop header.
    // With `last`, the loop leaves once the counter equals it, before the
    // increment could overflow.
    fn counted_loop(
        &mut self,
        assigned: &Assigned<'_>,
        start: Value,
        last: Option<Value>,
        cond: impl FnOnce(&mut Self, Value) -> Value,
        body: impl FnOnce(&mut Self, Value),
    ) {
        self.looped(
            assigned,
            Some(start),
            |cx, i| {
                let c = cond(cx, i.expect("counted"));
                cx.split(c)
            },
            |cx, i| {
                let i = i.expect("counted");
                body(cx, i);
                if !cx.live {
                    return (None, None);
                }
                let stop = last.map(|last| {
                    cx.value(Repr::I8, |dst| Inst::ICmp {
                        dst,
                        op: CmpOp::Eq,
                        a: i,
                        b: last,
                    })
                });
                let one = cx.value(Repr::I64, |dst| Inst::ConstInt { dst, val: 1 });
                let next = cx.value(Repr::I64, |dst| Inst::IAddNsw { dst, a: i, b: one });
                (Some(next), stop)
            },
        );
    }

    // Not a raw counter: either end may be a Bignum, and a
    // tagged counter compared with the end lets ranges prove it a fixnum
    // when the end is one.
    fn tagged_loop(
        &mut self,
        assigned: &Assigned<'_>,
        start: Value,
        step: Option<Value>,
        cond: impl FnOnce(&mut Self, Value) -> Value,
        body: impl FnOnce(&mut Self, Value),
    ) {
        self.looped(
            assigned,
            Some(start),
            |cx, v| {
                let c = cond(cx, v.expect("counted"));
                cx.split(c)
            },
            |cx, v| {
                let v = v.expect("counted");
                body(cx, v);
                if !cx.live {
                    return (None, None);
                }
                let step = step.unwrap_or_else(|| cx.tagged_int(1));
                let next = cx.promote_integer(Promote::Arith(RuntimeFn::IntAdd), &[v, step]);
                (Some(next), None)
            },
        );
    }

    // Carries the assigned locals, and the counter when `start` is given,
    // through the header. `body` returns the next counter once the body ends
    // live, and a condition that leaves the loop instead of continuing.
    fn looped(
        &mut self,
        assigned: &Assigned<'_>,
        start: Option<Value>,
        head: impl FnOnce(&mut Self, Option<Value>) -> (BlockId, BlockId),
        body: impl FnOnce(&mut Self, Option<Value>) -> (Option<Value>, Option<Value>),
    ) {
        let header = self.f.new_block();
        let carried = self.carry(assigned, header);
        let counter = start.map(|start| {
            let i = self.f.new_value(self.f.repr(start));
            self.f.insert_param(header, i);
            i
        });
        let args = start
            .into_iter()
            .chain(carried.iter().map(|&(_, v)| v))
            .collect();
        self.push(Inst::Jump {
            target: header,
            args,
        });
        self.cur = header;
        let (body_block, mut exit) = head(self, counter);
        let (mut at_header, live) = (self.vars.clone(), self.live);
        self.cur = body_block;
        let (next, stop) = body(self, counter);
        if self.live {
            let mut after = None;
            if let Some(stop) = stop {
                let (done, cont) = self.split(stop);
                let join = self.f.new_block();
                let params: Args = carried
                    .iter()
                    .map(|&(_, v)| {
                        let p = self.f.new_value(self.f.repr(v));
                        self.f.push_param(join, p);
                        p
                    })
                    .collect();
                self.cur = done;
                let args = carried
                    .iter()
                    .map(|&(slot, _)| self.carried(slot))
                    .collect();
                self.push(Inst::Jump { target: join, args });
                after = Some((join, params));
                self.cur = cont;
            }
            let args = next
                .into_iter()
                .chain(carried.iter().map(|&(slot, _)| self.carried(slot)))
                .collect();
            self.push(Inst::Jump {
                target: header,
                args,
            });
            if let Some((join, params)) = after {
                self.cur = exit;
                let args = carried.iter().map(|&(slot, _)| match at_header[slot] {
                    Var::Val(v) => v,
                    _ => unreachable!("carried slots hold header parameters"),
                });
                self.push(Inst::Jump {
                    target: join,
                    args: args.collect(),
                });
                for (&(slot, _), &p) in carried.iter().zip(&params) {
                    at_header[slot] = Var::Val(p);
                }
                exit = join;
            }
        } else {
            self.push(Inst::Unreachable);
        }
        self.cur = exit;
        (self.vars, self.live) = (at_header, live);
    }

    // Not every live local: those the loop never assigns keep one value,
    // so only the assigned ones need header parameters.
    fn carry(&mut self, assigned: &Assigned<'_>, header: BlockId) -> Vec<(usize, Value)> {
        let mut slots: Vec<usize> = if assigned.1 {
            (0..self.vars.len()).collect()
        } else {
            let mut slots: Vec<usize> = (assigned.0.iter())
                .filter_map(|name| self.index.get(*name).copied())
                .collect();
            slots.sort_unstable();
            slots.dedup();
            slots
        };
        slots.retain(|&i| matches!(self.vars.get(i), Some(Var::Val(_))));
        slots
            .into_iter()
            .map(|i| {
                let Var::Val(v) = self.vars[i] else {
                    unreachable!("filtered above")
                };
                let p = self.f.new_value(self.f.repr(v));
                self.f.push_param(header, p);
                self.vars[i] = Var::Val(p);
                (i, v)
            })
            .collect()
    }

    fn carried(&self, slot: usize) -> Value {
        match self.vars[slot] {
            Var::Val(v) => v,
            _ => unreachable!("a local assigned before the loop stays assigned"),
        }
    }

    fn blk(&self) -> Option<&'pr [u8]> {
        match self.ctx {
            Some(i) => self.frames[i].blk,
            None => self.closure_block.and_then(|c| c.3),
        }
    }

    // Not every yielded value for a closure or a method: like Ruby, a block
    // ignores the extra ones, and the checker matched the others.
    fn run_block(
        &mut self,
        block: &Blk<'pr>,
        yielded: &[Option<Value>],
        value: Option<Repr>,
        sink: usize,
        scope: &Scope,
    ) -> Option<Value> {
        match *block {
            Blk::Node(ref b) => {
                let outer = std::mem::replace(&mut self.scope, scope.clone());
                let v = self.block_body(b, yielded, value, sink);
                self.scope = outer;
                v
            }
            Blk::Outer => self.yield_(yielded, value),
            // Not the current scope's frames: the lambda is called by the
            // iterator, whose frames sit in `scope.outer`.
            Blk::Proc(obj, arity, ret) => {
                let args = std::iter::once(obj).chain(yielded[..arity].iter().flatten().copied());
                let outer = self.called_from.replace(Arc::clone(&scope.outer));
                let v = self.call_closure(obj, args, ret);
                self.called_from = outer;
                v
            }
            Blk::Symbol(ref sym) => {
                let res = self.resolved(sym);
                let mut operands = Args::new();
                match self.table.symbol_preludes.contains(&NodeId::of(sym)) {
                    true => self.pass(sym, Some(res.method), &yielded[..1], &mut operands),
                    false => {
                        operands.extend(yielded[0]);
                        self.pass(sym, Some(res.method), &[], &mut operands);
                    }
                }
                if let Some(arms) = res.arms.as_deref() {
                    return self.union_call(sym, &arms.0, &operands);
                }
                let v = self.call(sym, (res.method, res.overload), &operands);
                match v {
                    Some(raw) if res.sig.ret == Ty::Int && self.f.repr(raw) == Repr::I64 => {
                        Some(self.int_tag(raw))
                    }
                    v => v,
                }
            }
        }
    }

    // Not a new scope for every local: only the block's own, which shadow
    // the caller's for the body and vanish after it.
    fn block_body(
        &mut self,
        block: &BlockNode<'pr>,
        yielded: &[Option<Value>],
        value: Option<Repr>,
        sink: usize,
    ) -> Option<Value> {
        let shadowed: SmallVec<[(&[u8], Option<Slot>); 4]> = block
            .locals()
            .iter()
            .map(|l| (l.as_slice(), self.index.remove_entry(l.as_slice())))
            .collect();
        self.open_cells(NodeId::of(&block.as_node()));
        let table = self.table;
        let parts;
        let names = front::block_params(block);
        let yielded = match table.splats.get(&NodeId::of(&block.as_node())) {
            Some(Ty::Tuple(ts)) => {
                let t = yielded[0].expect("a tuple has a run-time value");
                parts = self.tuple_parts(t, ts);
                &parts[..]
            }
            Some(Ty::Array(e)) => {
                let arr = yielded[0].expect("an Array has a run-time value");
                let len = self.value(Repr::I64, |dst| Inst::ArrayLen { dst, arr });
                let opt = check::elem_or_nil(e);
                // Not read when the block never mentions the parameter: a
                // short inner `Array[Float]` would raise for a nil it never sees.
                let seen = (**e == Ty::Float).then(|| front::block_mentions_all(block, &names));
                parts = (0..names.len())
                    .map(|i| {
                        if seen.as_ref().is_some_and(|s| !s[i]) {
                            return Some(
                                self.value(Repr::F64, |dst| Inst::ConstFloat { dst, val: 0.0 }),
                            );
                        }
                        let val = i as i64;
                        let index = self.value(Repr::I64, |dst| Inst::ConstInt { dst, val });
                        self.get_or_nil([arr, len, index, index], e, &opt, Take::No, None)
                    })
                    .collect();
                &parts[..]
            }
            _ => yielded,
        };
        let scope = NodeId::of(&block.as_node());
        for (p, &v) in names.iter().zip(yielded) {
            self.bind_param(scope, p, v);
        }
        self.jumps.push(Jumps {
            handlers: self.handlers.len(),
            nexts: Vec::new(),
            value,
            sink,
        });
        let v = self.body(front::block_body(block));
        let v = self.close_body(v);
        for (name, prev) in shadowed.into_iter().rev() {
            let inner = match prev {
                Some((key, i)) => self.index.insert(key, i),
                None => self.index.remove(name),
            };
            // Not left set: a later join would merge this slot with whatever
            // another arm put there, and the two can differ in repr.
            if let Some(slot) = inner.and_then(|i| self.vars.get_mut(i)) {
                *slot = Var::Unset;
            }
        }
        v
    }

    // Not a copy of the body before the loop: `begin ... end while c` tests
    // `c` after the body, as the loop's stop, so the body is lowered once.
    fn loop_(
        &mut self,
        predicate: &Node<'pr>,
        body: Option<StatementsNode<'pr>>,
        while_: bool,
        test_after: bool,
    ) {
        let mut assigned = Assigned(FxHashSet::default(), false, self.blk());
        assigned.visit(predicate);
        if let Some(b) = &body {
            assigned.visit(&b.as_node());
        }
        let sink = self.sinks.len();
        self.sinks.push(Sink {
            handlers: self.handlers.len(),
            arms: Vec::new(),
            base: self.vars.len(),
            valued: false,
        });
        self.looped(
            &assigned,
            None,
            |cx, _| {
                if test_after {
                    let (body, exit) = (cx.f.new_block(), cx.f.new_block());
                    cx.push(Inst::Jump {
                        target: body,
                        args: SmallVec::new(),
                    });
                    return (body, exit);
                }
                let c = cx.cond(predicate);
                let (t, e) = cx.split(c);
                if while_ { (t, e) } else { (e, t) }
            },
            |cx, _| {
                cx.jumps.push(Jumps {
                    handlers: cx.handlers.len(),
                    nexts: Vec::new(),
                    value: None,
                    sink,
                });
                let v = cx.statements(body);
                cx.close_body(v);
                if !test_after || !cx.live {
                    return (None, None);
                }
                let c = cx.cond(predicate);
                let stop = if while_ {
                    cx.value(Repr::I8, |dst| Inst::BNot { dst, a: c })
                } else {
                    c
                };
                (None, Some(stop))
            },
        );
        self.close_sink(None, None);
    }
}

type Slot = (Box<[u8]>, usize);

enum Fails<'a> {
    Next(SmallVec<[Arm; 4]>),
    Raise((Option<Value>, &'a Ty)),
}

fn slice_len(ty: &Ty) -> usize {
    match ty {
        Ty::Tuple(ts) => ts.len(),
        _ => unreachable!("a tuple slice"),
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

fn writes_elements(inst: &Inst) -> bool {
    matches!(
        inst,
        Inst::ArraySet { .. }
            | Inst::DataSet { .. }
            | Inst::ArrayCopy { .. }
            | Inst::SlotSet { .. }
            | Inst::ArrayPush { .. }
            | Inst::ArrayInit { .. }
            | Inst::ArraySetLen { .. }
    ) || inst.may_resize()
}

struct Stored {
    arr: Value,
    keys: [Value; 2],
    val: Value,
    holds: SmallVec<[(BlockId, usize); 4]>,
}

fn unparenthesized<'pr>(node: Node<'pr>) -> Node<'pr> {
    match node.as_parentheses_node().and_then(|p| front::inner(&p)) {
        Some(inner) => unparenthesized(inner),
        None => node,
    }
}

fn reads_string(func: RuntimeFn, i: usize) -> bool {
    match func {
        RuntimeFn::StrAppend | RuntimeFn::RaiseKind => i == 1,
        RuntimeFn::IoWrite | RuntimeFn::StrBufPushTagged => i == 1,
        RuntimeFn::FileOpen => i >= 1,
        RuntimeFn::StrEq
        | RuntimeFn::StrConcat
        | RuntimeFn::StrLength
        | RuntimeFn::StrAt
        | RuntimeFn::StrDup
        | RuntimeFn::StrB
        | RuntimeFn::StrUplus
        | RuntimeFn::StrUminus
        | RuntimeFn::StrBufPushStr
        | RuntimeFn::PutsStr
        | RuntimeFn::PrintStr
        | RuntimeFn::PutcStr
        | RuntimeFn::WriteStr
        | RuntimeFn::FileDelete
        | RuntimeFn::HashFindObj
        | RuntimeFn::HashFindStr
        | RuntimeFn::HashInsertStr
        | RuntimeFn::StrBytesize
        | RuntimeFn::StrGetbyte
        | RuntimeFn::StrGetbyteFetch
        | RuntimeFn::StrSlice
        | RuntimeFn::StrMul
        | RuntimeFn::StrGsub
        | RuntimeFn::StrSub
        | RuntimeFn::StrTr
        | RuntimeFn::StrFormat
        | RuntimeFn::StrFormatN
        | RuntimeFn::FileBinread
        | RuntimeFn::FileBinwrite
        | RuntimeFn::FileReadable
        | RuntimeFn::FileBasename
        | RuntimeFn::FileExpandPath
        | RuntimeFn::StrCmp
        | RuntimeFn::StrIndex
        | RuntimeFn::StrSplit
        | RuntimeFn::StrStrip
        | RuntimeFn::StrInclude
        | RuntimeFn::StrAffix => true,
        _ => false,
    }
}

fn holds_array(ty: &Ty) -> bool {
    ty.members().iter().any(|m| matches!(m, Ty::Array(_)))
}

fn literal_integer(node: &Node<'_>) -> Option<i64> {
    let string = node.as_string_node()?;
    pleon_abi::kernel::parse(string.unescaped()).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Take {
    No,
    First,
    Last,
}

fn strip_parens<'pr>(n: Node<'pr>) -> Node<'pr> {
    match n.as_parentheses_node().and_then(|p| front::inner(&p)) {
        Some(inner) => strip_parens(inner),
        None => n,
    }
}

// Not Symbol, Float or Class: their immediates may share nil/false/true's words.
fn object_id_is_word(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::String | Ty::Instance(..) | Ty::Array(_) | Ty::Hash(_) | Ty::Range(_) => true,
        Ty::Union(ms) => ms.iter().all(object_id_is_word),
        _ => false,
    }
}

fn object_id_has_int(ty: &Ty) -> bool {
    match ty {
        Ty::Int => true,
        Ty::Union(ms) => ms.iter().any(object_id_has_int),
        _ => false,
    }
}

#[cfg(test)]
pub mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn math_tables_agree() {
        assert_eq!(front::MATH_FNS.len(), front::MATH_LABELS.len());
        assert_eq!(FUn::MATH.len(), front::MATH_UNARY);
        for (name, label) in front::MATH_FNS.iter().zip(front::MATH_LABELS) {
            assert_eq!(label, format!("Math.{name}"));
        }
    }

    const ALL_RUNTIME_FNS: [RuntimeFn; RuntimeFn::COUNT] = [
        RuntimeFn::Init,
        RuntimeFn::Shutdown,
        RuntimeFn::PutsI64,
        RuntimeFn::PutsBool,
        RuntimeFn::PutsStr,
        RuntimeFn::StrConcat,
        RuntimeFn::StrEq,
        RuntimeFn::StrLength,
        RuntimeFn::IntToS,
        RuntimeFn::StrBufNew,
        RuntimeFn::StrBufPushStr,
        RuntimeFn::StrBufFinish,
        RuntimeFn::ZeroDivision,
        RuntimeFn::Alloc,
        RuntimeFn::ArrayNew,
        RuntimeFn::ArrayWithCapacity,
        RuntimeFn::ArrayGrow,
        RuntimeFn::IndexError,
        RuntimeFn::PutsArray,
        RuntimeFn::BoxFloat,
        RuntimeFn::PutsTagged,
        RuntimeFn::PutsF64,
        RuntimeFn::FloatToS,
        RuntimeFn::IntFloatCmp,
        RuntimeFn::StrBufPushFloat,
        RuntimeFn::SymToS,
        RuntimeFn::StrToSym,
        RuntimeFn::HashNew,
        RuntimeFn::HashFind,
        RuntimeFn::HashFindObj,
        RuntimeFn::HashFindStr,
        RuntimeFn::HashInsert,
        RuntimeFn::HashInsertObj,
        RuntimeFn::HashRemoveAt,
        RuntimeFn::HashKeys,
        RuntimeFn::HashValues,
        RuntimeFn::KeyError,
        RuntimeFn::KeyErrorObj,
        RuntimeFn::HashFrozenError,
        RuntimeFn::ObjectId,
        RuntimeFn::StepError,
        RuntimeFn::ArraySlot,
        RuntimeFn::HoleError,
        RuntimeFn::NegativeSize,
        RuntimeFn::GcRoot,
        RuntimeFn::RaiseObject,
        RuntimeFn::ExcTake,
        RuntimeFn::ExcRestore,
        RuntimeFn::ExcMessage,
        RuntimeFn::ErrinfoGet,
        RuntimeFn::ErrinfoSet,
        RuntimeFn::Reraise,
        RuntimeFn::ClassName,
        RuntimeFn::PutsClass,
        RuntimeFn::Exit,
        RuntimeFn::Abort,
        RuntimeFn::ExitNow,
        RuntimeFn::ExcFullMessage,
        RuntimeFn::ExcBacktrace,
        RuntimeFn::ExcWithMessage,
        RuntimeFn::ArraySlice,
        RuntimeFn::InspectObj,
        RuntimeFn::InspectTagged,
        RuntimeFn::NoMatch,
        RuntimeFn::RaiseKind,
        RuntimeFn::InspectRest,
        RuntimeFn::Argv,
        RuntimeFn::PrintStr,
        RuntimeFn::PrintF64,
        RuntimeFn::PrintBool,
        RuntimeFn::PutcI64,
        RuntimeFn::PutcStr,
        RuntimeFn::IntChr,
        RuntimeFn::ChrError,
        RuntimeFn::ArrayShift,
        RuntimeFn::ArrayEq,
        RuntimeFn::ArrayReverse,
        RuntimeFn::ArrayRotate,
        RuntimeFn::ArrayFillFirst,
        RuntimeFn::ArraySplice,
        RuntimeFn::ArrayTimes,
        RuntimeFn::StrAt,
        RuntimeFn::WriteStr,
        RuntimeFn::FileOpen,
        RuntimeFn::FileDelete,
        RuntimeFn::IoWrite,
        RuntimeFn::IoGets,
        RuntimeFn::IoClose,
        RuntimeFn::ClockGettime,
        RuntimeFn::ClockGettimeInt,
        RuntimeFn::ClockId,
        RuntimeFn::FloatRound,
        RuntimeFn::ArraySortBy,
        RuntimeFn::ArrayPackBytes,
        RuntimeFn::ArrayTranspose,
        RuntimeFn::HashDup,
        RuntimeFn::StrLit,
        RuntimeFn::StrDup,
        RuntimeFn::StrB,
        RuntimeFn::StrUplus,
        RuntimeFn::StrUminus,
        RuntimeFn::StrFreeze,
        RuntimeFn::StrFrozen,
        RuntimeFn::StrAppend,
        RuntimeFn::StrAppendCp,
        RuntimeFn::HashInsertStr,
        RuntimeFn::StrBytesize,
        RuntimeFn::StrGetbyte,
        RuntimeFn::StrGetbyteFetch,
        RuntimeFn::StrSetbyte,
        RuntimeFn::StrSlice,
        RuntimeFn::StrMul,
        RuntimeFn::StrGsub,
        RuntimeFn::StrSub,
        RuntimeFn::StrTr,
        RuntimeFn::StrFormat,
        RuntimeFn::StrFormatN,
        RuntimeFn::FileBinread,
        RuntimeFn::FileBinwrite,
        RuntimeFn::FileReadable,
        RuntimeFn::FileBasename,
        RuntimeFn::FileExpandPath,
        RuntimeFn::StrCmp,
        RuntimeFn::StrIndex,
        RuntimeFn::StrSplit,
        RuntimeFn::StrStrip,
        RuntimeFn::StrAffix,
        RuntimeFn::StrInclude,
        RuntimeFn::IntAdd,
        RuntimeFn::IntSub,
        RuntimeFn::IntMul,
        RuntimeFn::IntNeg,
        RuntimeFn::IntAbs,
        RuntimeFn::IntCmp,
        RuntimeFn::IntEq,
        RuntimeFn::IntFromI64,
        RuntimeFn::IntToLong,
        RuntimeFn::IntToSTagged,
        RuntimeFn::PutsIntTagged,
        RuntimeFn::PrintIntTagged,
        RuntimeFn::StrBufPushIntTagged,
        RuntimeFn::IntDiv,
        RuntimeFn::IntMod,
        RuntimeFn::IntPow,
        RuntimeFn::IntShift,
        RuntimeFn::IntToF,
        RuntimeFn::IntFloatCmpTagged,
        RuntimeFn::FloatToInt,
        RuntimeFn::IntFromDecimal,
        RuntimeFn::IntegerOfStrTagged,
        RuntimeFn::StrToITagged,
        RuntimeFn::IntBits,
        RuntimeFn::IntLowWord,
        RuntimeFn::IntToSRadix,
        RuntimeFn::NumCmp,
        RuntimeFn::CmpFail,
        RuntimeFn::IntEven,
        RuntimeFn::StrBytesTagged,
        RuntimeFn::RangeToATagged,
        RuntimeFn::RangeSumTagged,
        RuntimeFn::FiberNew,
        RuntimeFn::FiberResume,
        RuntimeFn::FiberYield,
        RuntimeFn::ToSTagged,
        RuntimeFn::ToITagged,
        RuntimeFn::StrBufPushTagged,
        RuntimeFn::CompiledOut,
    ];

    #[test]
    fn runtime_fn_attributes_never_contradict_each_other() {
        for func in ALL_RUNTIME_FNS {
            if func.effects() != Effects::Any {
                assert!(!func.may_collect(), "{func:?} collects");
                assert!(!func.noreturn(), "{func:?} does not return");
            }
            if func.fresh() {
                assert!(
                    matches!(func.ret(), Some(Repr::Ptr | Repr::Raw)),
                    "{func:?} is fresh without a pointer result"
                );
            }
            if func.noreturn() {
                assert_eq!(func.effects(), Effects::Any, "{func:?}");
                assert!(func.ret().is_none(), "{func:?} returns a value");
            }
        }
    }

    #[test]
    fn freezing_and_switching_calls_do_not_keep_frozen_bits() {
        for func in [
            RuntimeFn::StrFreeze,
            RuntimeFn::StrUminus,
            RuntimeFn::FiberResume,
            RuntimeFn::FiberYield,
            RuntimeFn::ExcFullMessage,
        ] {
            assert!(!func.keeps_frozen(), "{func:?}");
        }
    }

    // Not a root on the cold arm: the message is built outside the GC heap.
    #[test]
    fn frozen_hash_errors_do_not_collect() {
        assert!(!RuntimeFn::HashFrozenError.may_collect());
    }

    #[test]
    fn quiet_methods_lower_to_nothing_that_can_raise_or_run_user_code() {
        use crate::check::MethodId as M;
        const SNIPPETS: &[(M, &str)] = &[
            (M::INTEGER_ADD, "1 + 2"),
            (M::INTEGER_SUB, "1 - 2"),
            (M::INTEGER_MUL, "2 * 3"),
            (M::KERNEL_PUTS, "puts 1"),
            (M::KERNEL_PRINT, "print 1"),
            (M::KERNEL_PRINTF, "printf(\"%d\\n\", 1)"),
            (M::STREAM_WRITE, "$stderr.puts \"a\""),
            (M::INTEGER_LT, "1 < 2"),
            (M::INTEGER_LE, "1 <= 2"),
            (M::INTEGER_GT, "1 > 2"),
            (M::INTEGER_GE, "1 >= 2"),
            (M::INTEGER_EQ, "1 == 2"),
            (M::INTEGER_NE, "1 != 2"),
            (M::INTEGER_CMP, "1 <=> 2"),
            (M::INTEGER_NEG, "x = 1\n-x"),
            (M::BOOL_NOT, "!true"),
            (M::STRING_CONCAT, "\"a\" + \"b\""),
            (M::STRING_EQ, "\"a\" == \"b\""),
            (M::STRING_NE, "\"a\" != \"b\""),
            (M::STRING_LENGTH, "\"a\".length"),
            (M::STRING_UPLUS, "+\"a\""),
            (M::STRING_UMINUS, "-\"a\""),
            (M::STRING_FREEZE, "\"a\".freeze"),
            (M::STRING_TO_S, "\"a\".to_s"),
            (M::STRING_FROZEN, "\"a\".frozen?"),
            (M::STRING_DUP, "\"a\".dup"),
            (M::STRING_B, "\"a\".b"),
            (M::INTEGER_TO_S, "1.to_s"),
            (M::ARRAY_PUSH, "[1].push(2)"),
            (M::ARRAY_SIZE, "[1].size"),
            (M::ARRAY_EMPTY, "[1].empty?"),
            (M::INTEGER_TIMES, "2.times { |i| puts i }"),
            (M::INTEGER_UPTO, "1.upto(2) { |i| puts i }"),
            (M::NIL_P, "1.nil?"),
            (M::IS_A, "1.is_a?(Integer)"),
            (M::ARRAY_FIRST, "[1].first"),
            (M::ARRAY_LAST, "[1].last"),
            (M::ARRAY_POP, "[1].pop"),
            (M::ARRAY_SHIFT, "[1].shift"),
            (M::ARRAY_DUP, "[1].dup"),
            (M::ARRAY_EQ, "[1] == [2]"),
            (M::ARRAY_NE, "[1] != [2]"),
            (M::ARRAY_REVERSE_BANG, "[1].reverse!"),
            (M::ARRAY_CLEAR, "[1].clear"),
            (M::FLOAT_ADD, "1.0 + 2.0"),
            (M::FLOAT_SUB, "1.0 - 2.0"),
            (M::FLOAT_MUL, "1.0 * 2.0"),
            (M::FLOAT_DIV, "1.0 / 2.0"),
            (M::FLOAT_LT, "1.0 < 2.0"),
            (M::FLOAT_LE, "1.0 <= 2.0"),
            (M::FLOAT_GT, "1.0 > 2.0"),
            (M::FLOAT_GE, "1.0 >= 2.0"),
            (M::FLOAT_EQ, "1.0 == 2.0"),
            (M::FLOAT_NE, "1.0 != 2.0"),
            (M::FLOAT_NEG, "x = 1.0\n-x"),
            (M::FLOAT_TO_S, "1.0.to_s"),
            (M::FLOAT_ABS, "1.0.abs"),
            (M::INTEGER_TO_F, "1.to_f"),
            (M::INTEGER_TO_I, "1.to_i"),
            (M::FLOAT_TO_F, "1.0.to_f"),
            (M::SYMBOL_EQ, ":a == :b"),
            (M::SYMBOL_NE, ":a != :b"),
            (M::SYMBOL_TO_S, ":a.to_s"),
            (M::HASH_AT, "{ 1 => 2 }[1]"),
            (M::HASH_KEY_P, "{ 1 => 2 }.key?(1)"),
            (M::HASH_SIZE, "{ 1 => 2 }.size"),
            (M::HASH_EMPTY, "{ 1 => 2 }.empty?"),
            (M::HASH_KEYS, "{ 1 => 2 }.keys"),
            (M::HASH_VALUES, "{ 1 => 2 }.values"),
            (M::HASH_EACH, "{ 1 => 2 }.each { |k, v| puts k + v }"),
            (M::HASH_EACH_KEY, "{ 1 => 2 }.each_key { |k| puts k }"),
            (M::HASH_EACH_VALUE, "{ 1 => 2 }.each_value { |v| puts v }"),
            (M::RANGE_INCLUDE, "(1..2).include?(1)"),
            (M::RANGE_FIRST, "(1..2).first"),
            (M::RANGE_LAST, "(1..2).last"),
            (M::RANGE_SIZE, "(1..2).size"),
            (M::RANGE_EXCLUDE_END, "(1..2).exclude_end?"),
            (M::RANGE_EACH, "(1..2).each { |i| puts i }"),
            (M::INTEGER_AND, "1 & 2"),
            (M::INTEGER_OR, "1 | 2"),
            (M::INTEGER_XOR, "1 ^ 2"),
            (M::INTEGER_INVERT, "~1"),
            (M::INTEGER_ABS, "x = 1\nx.abs"),
            (M::INTEGER_EVEN, "1.even?"),
            (M::INTEGER_ODD, "1.odd?"),
            (M::INTEGER_ZERO, "1.zero?"),
            (M::INTEGER_SUCC, "1.succ"),
            (M::INTEGER_PRED, "1.pred"),
            (M::EXCEPTION_MESSAGE, "RuntimeError.new(\"x\").message"),
            (M::EXCEPTION_CAUSE, "RuntimeError.new(\"x\").cause"),
            (M::SYSTEM_EXIT_STATUS, "SystemExit.new.status"),
            (M::SYSTEM_EXIT_SUCCESS, "SystemExit.new.success?"),
            (M::BOOL_EQ, "true == false"),
            (M::BOOL_NE, "true != false"),
            (M::BOOL_AND, "true & false"),
            (M::BOOL_OR, "true | false"),
            (M::BOOL_XOR, "true ^ false"),
        ];
        let (env, diags) = crate::types::load_sig_dir(Path::new("tests/programs/sig")).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        let quiet = (0..1 << 16).map(M).filter(|m| m.quiet());
        let untested: Vec<_> = quiet
            .filter(|m| !SNIPPETS.iter().any(|(s, _)| s == m))
            .collect();
        assert!(untested.is_empty(), "no snippet for {untested:?}");
        for (method, src) in SNIPPETS {
            assert!(method.quiet(), "{method:?} is not quiet");
            assert_lowers_to_nothing_that_can_raise(&env, *method, src);
        }
    }

    fn assert_lowers_to_nothing_that_can_raise(
        env: &crate::types::Env,
        method: crate::check::MethodId,
        src: &str,
    ) {
        use crate::check;
        let unit = front::parse("q.rb", src.as_bytes()).unwrap();
        let checked =
            check::check_unit_with_core(&unit, env).unwrap_or_else(|d| panic!("{src}: {d:?}"));
        assert!(
            checked.table.calls.values().any(|r| r.method == method),
            "{src} does not call {method:?}"
        );
        let funcs = lower_unit(
            &unit,
            &checked,
            "main",
            &Origin::main("q.rb"),
            false,
            false,
            |_, m| m.to_string(),
        );
        for inst in funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts) {
            let bad = match inst {
                Inst::CallVtable { .. } | Inst::CallIndirect { .. } => true,
                Inst::CallRuntime { func, .. } => func.may_raise(),
                _ => false,
            };
            assert!(!bad, "{src} lowers to {inst:?}");
        }
    }

    #[test]
    fn quiet_on_fixnum_methods_lower_to_nothing_that_can_raise_given_fixnum_literals() {
        use crate::check::{self, MethodId as M};
        const SNIPPETS: &[(M, &str)] = &[
            (M::KERNEL_PUTC, "putc 65"),
            (M::STRING_AT, "\"ab\"[1]"),
            (M::ARRAY_AT, "[1][0]"),
            (M::FLOAT_ROUND_DIGITS, "1.25.round(1)"),
        ];
        let (env, diags) = crate::types::load_sig_dir(Path::new("tests/programs/sig")).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        let quiet = (0..1 << 16).map(M).filter(|m| m.quiet_on_fixnum());
        let untested: Vec<_> = quiet
            .filter(|m| !SNIPPETS.iter().any(|(s, _)| s == m))
            .collect();
        assert!(untested.is_empty(), "no snippet for {untested:?}");
        for (method, src) in SNIPPETS {
            assert!(
                method.quiet_on_fixnum(),
                "{method:?} is not quiet_on_fixnum"
            );
            assert_lowers_to_nothing_that_can_raise(&env, *method, src);
            let unit = front::parse("q.rb", src.as_bytes()).unwrap();
            let checked = check::check_unit_with_core(&unit, &env).unwrap();
            assert!(
                !needs_errinfo(&checked.table, Some(unit.ast.node())),
                "{src} needs errinfo"
            );
        }
    }

    #[test]
    fn quiet_on_fixnum_methods_need_errinfo_given_computed_arguments() {
        use crate::check;
        let (env, diags) = crate::types::load_sig_dir(Path::new("tests/programs/sig")).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        for src in [
            "i = 65 + 1\nputc i",
            "i = 1 + 1\n\"ab\"[i]",
            "i = 0 + 1\n[1][i]",
            "putc 4611686018427387904",
        ] {
            let unit = front::parse("q.rb", src.as_bytes()).unwrap();
            let checked =
                check::check_unit_with_core(&unit, &env).unwrap_or_else(|d| panic!("{src}: {d:?}"));
            assert!(
                needs_errinfo(&checked.table, Some(unit.ast.node())),
                "{src} does not need errinfo"
            );
        }
    }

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
        f.sites.push(Site {
            frames: Box::new([]),
            note: None,
        });
        let site = f.new_value(Repr::Raw);
        f.block_mut(ovf).insts = vec![
            Inst::ConstSite {
                dst: site,
                site: SiteId(0),
            },
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::ZeroDivision,
                args: smallvec![site],
            },
            Inst::Unreachable,
        ];
        f
    }

    #[test]
    fn lowering_matches_snapshots() {
        use crate::{check, expect, types};
        expect::assert_no_orphans("tests/programs", "mir");
        let sigs = types::read_sig_dir(Path::new("tests/programs/sig")).unwrap();
        let (env, diags) = types::load_env(&sigs);
        assert!(diags.is_empty(), "{diags:?}");
        let (complex_env, diags) = types::load_env_for(&sigs, true);
        assert!(diags.is_empty(), "{diags:?}");
        let failures: Vec<_> = expect::files("tests/programs", "rb")
            .iter()
            .filter_map(|rb| {
                let src = std::fs::read(rb).unwrap();
                let path = expect::rel(rb);
                let mut unit = front::parse(&path, &src).unwrap();
                // Not lowered here: following requires is the CLI's, and
                // tests/cli.rs runs these through it.
                if !front::requires(&unit).is_empty() {
                    return None;
                }
                let env = match front::names_complex(&unit) && !front::defines_complex(&unit) {
                    true => {
                        unit = front::with_complex(&unit).unwrap();
                        &complex_env
                    }
                    false => &env,
                };
                let mut checked = check::check_unit_with_core(&unit, env);
                if unit.wants_array_ops.get() {
                    unit = front::with_array_ops(&unit).unwrap();
                    checked = check::check_unit_with_core(&unit, env);
                }
                let checked = checked.unwrap_or_else(|d| panic!("{path}: {d:?}"));
                let origin = Origin::main(&path);
                let rescue = front::has_rescue(&unit);
                let funcs =
                    lower_unit(
                        &unit,
                        &checked,
                        "main",
                        &origin,
                        rescue,
                        false,
                        |c, m| match c {
                            Some(c) => format!("{c}#{m}"),
                            None => m.to_string(),
                        },
                    );
                validate_unit(&funcs).unwrap_or_else(|e| panic!("{path}: {e}"));
                let text: String = funcs.iter().map(|f| f.to_string()).collect();
                expect::assert_expect(&rb.with_extension("mir"), &text).err()
            })
            .collect();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn a_raise_with_a_message_needs_no_gc_root_and_no_call() {
        use crate::{check, types};
        let (env, diags) = types::load_sig_dir(Path::new("tests/programs/sig")).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        let src = b"n = 1\nraise ArgumentError, \"bad\" if n > 2\nputs n\n";
        let unit = front::parse("g.rb", src).unwrap();
        let checked = check::check_unit_with_core(&unit, &env).unwrap();
        let origin = Origin::main("g.rb");
        let funcs = lower_unit(
            &unit,
            &checked,
            "main",
            &origin,
            false,
            false,
            |c, m| match c {
                Some(c) => format!("{c}#{m}"),
                None => m.to_string(),
            },
        );
        let guard = &funcs[0];
        let calls = guard
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter(|i| matches!(i, Inst::CallStatic { .. }))
            .count();
        assert_eq!(calls, 0);
        assert!(guard.gc_roots().iter().all(|&r| !r));
    }

    #[test]
    fn only_returns_is_true_for_an_empty_body() {
        let mut f = Function::new("f");
        f.blocks[0].insts = vec![Inst::Return { value: None }];
        assert!(f.only_returns());
        assert!(!puts_sum("main", 1, 2).only_returns());
    }

    #[test]
    fn prints_text() {
        let f = puts_sum("main", 1, 2);
        assert_eq!(
            f.to_string(),
            "fn main {\n\
             b0:\n  v0 = const 1\n  v1 = const 2\n  v2 = iadd.ovf v0, v1 else b1\n  \
             call.runtime puts_i64(v2)\n  ret\n\
             b1:\n  v3 = const s0\n  call.runtime zero_division(v3)\n  unreachable\ns0:\n}\n"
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
        f.blocks[1].insts[2] = Inst::Return { value: None };
        assert!(f.validate().unwrap_err().contains("unreachable"));
    }

    #[test]
    fn rejects_raising_call_whose_site_is_not_a_const_site() {
        let mut f = puts_sum("main", 1, 2);
        f.blocks[1].insts[0] = Inst::CallRuntime {
            dst: Some(Value(3)),
            func: RuntimeFn::StrBufNew,
            args: smallvec![Value(0)],
        };
        assert!(f.validate().unwrap_err().contains("has no site"));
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
        f.push_param(BlockId(1), p);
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
        f.blocks[0].insts[2] = Inst::FBin {
            dst: Value(2),
            op: FOp::Add,
            a: Value(0),
            b: Value(1),
            contract: false,
        };
        assert!(f.validate().unwrap_err().contains("expected F64"));
    }

    #[test]
    fn rejects_jump_argument_with_wrong_repr() {
        let mut f = Function::new("main");
        let t = f.new_block();
        let (p, x) = (f.new_value(Repr::I64), f.new_value(Repr::F64));
        f.push_param(t, p);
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

    fn two_edge_join(second: Args) -> (Function, BlockId) {
        let mut f = Function::new("f");
        let join = f.new_block();
        let (c, x, p) = (
            f.new_value(Repr::I8),
            f.new_value(Repr::I64),
            f.new_value(Repr::I64),
        );
        f.push_param(join, p);
        f.blocks[0].insts = vec![
            Inst::ConstBool { dst: c, val: true },
            Inst::ConstInt { dst: x, val: 1 },
            Inst::Branch {
                cond: c,
                then_: Box::new((join, smallvec![x])),
                else_: Box::new((join, second)),
            },
        ];
        f.block_mut(join).insts = vec![Inst::Return { value: Some(p) }];
        f.int_joins = vec![join];
        (f, join)
    }

    #[test]
    fn threading_a_join_gives_each_incoming_edge_its_own_copy() {
        let (mut f, join) = two_edge_join(smallvec![Value(1)]);
        f.thread_joins();
        assert!(matches!(
            f.blocks[join.0 as usize].insts[..],
            [Inst::Unreachable]
        ));
        assert_eq!(f.blocks.len(), 4);
        assert!(matches!(
            f.blocks[2].insts[..],
            [Inst::Return {
                value: Some(Value(1))
            }]
        ));
    }

    #[test]
    fn threading_keeps_a_join_with_an_edge_of_the_wrong_arity() {
        let (mut f, join) = two_edge_join(smallvec![]);
        f.thread_joins();
        assert!(matches!(
            f.blocks[join.0 as usize].insts[..],
            [Inst::Return { .. }]
        ));
        assert_eq!(f.blocks.len(), 2);
    }

    #[test]
    fn a_function_collects_if_anything_it_reaches_does() {
        let call = |func| Inst::CallStatic {
            dst: None,
            func: FuncId(func),
            args: smallvec![],
        };
        let mut funcs: Vec<Function> = (0..6).map(|_| Function::new("f")).collect();
        funcs[0].blocks[0].insts = vec![Inst::Return { value: None }];
        funcs[1].blocks[0].insts = vec![call(1), call(0)];
        funcs[2].blocks[0].insts = vec![call(3)];
        funcs[3].blocks[0].insts = vec![Inst::CallVtable {
            dst: None,
            slot: 0,
            args: smallvec![],
        }];
        funcs[4].external = true;
        funcs[5].blocks[0].insts = vec![call(9)];
        mark_quiet_callees(&mut funcs);
        assert_eq!(
            &*funcs[0].quiet_callees,
            &[true, true, false, false, false, false]
        );
    }

    #[test]
    fn roots_no_pointer_across_a_call_that_never_collects() {
        let mut f = Function::new("f");
        let (obj, n) = (f.new_value(Repr::Ptr), f.new_value(Repr::I64));
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: n, val: 1 },
            Inst::CallRuntime {
                dst: Some(obj),
                func: RuntimeFn::IntToS,
                args: smallvec![n],
            },
            Inst::CallStatic {
                dst: None,
                func: FuncId(0),
                args: smallvec![],
            },
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsStr,
                args: smallvec![obj],
            },
            Inst::Return { value: None },
        ];
        f.quiet_callees = Arc::from([true]);
        assert!(!f.gc_roots()[obj.0 as usize]);
        f.quiet_callees = Arc::from([false]);
        assert!(f.gc_roots()[obj.0 as usize]);
    }

    #[test]
    fn roots_only_pointers_live_across_a_collecting_call() {
        let mut f = Function::new("f");
        let (kept, dropped, n) = (
            f.new_value(Repr::Ptr),
            f.new_value(Repr::Ptr),
            f.new_value(Repr::I64),
        );
        let (fresh, loop_) = (f.new_value(Repr::Ptr), f.new_block());
        let (carried, tmp) = (f.new_value(Repr::Ptr), f.new_value(Repr::Ptr));
        f.blocks[0].insts = vec![
            Inst::ConstStr {
                dst: kept,
                val: Box::default(),
                binary: false,
            },
            Inst::ConstStr {
                dst: dropped,
                val: Box::default(),
                binary: false,
            },
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsStr,
                args: smallvec![dropped],
            },
            Inst::ConstInt { dst: n, val: 1 },
            Inst::CallRuntime {
                dst: Some(fresh),
                func: RuntimeFn::IntToS,
                args: smallvec![n],
            },
            Inst::Jump {
                target: loop_,
                args: smallvec![fresh],
            },
        ];
        // The block param is live around the loop, across the next `to_s`.
        f.block_mut(loop_).params = smallvec![carried];
        f.block_mut(loop_).insts = vec![
            Inst::CallRuntime {
                dst: Some(tmp),
                func: RuntimeFn::IntToS,
                args: smallvec![n],
            },
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsStr,
                args: smallvec![carried],
            },
            Inst::Jump {
                target: loop_,
                args: smallvec![carried],
            },
        ];
        f.validate().unwrap();
        let roots = f.gc_roots();
        assert_eq!(
            [kept, dropped, n, fresh, carried].map(|v| roots[v.0 as usize]),
            [false, false, false, false, true]
        );
        let Inst::Jump { args, .. } = f.blocks[0].insts.last_mut().unwrap() else {
            unreachable!()
        };
        *args = smallvec![kept];
        assert!(!f.gc_roots()[carried.0 as usize]);
    }

    #[test]
    fn roots_never_live_together_share_a_frame_slot() {
        let mut f = Function::new("f");
        let n = f.new_value(Repr::I64);
        let [a, b, c, t, u] = [(); 5].map(|_| f.new_value(Repr::Ptr));
        let to_s = |dst| Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::IntToS,
            args: smallvec![n],
        };
        let puts = |v| Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::PutsStr,
            args: smallvec![v],
        };
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: n, val: 1 },
            to_s(a),
            to_s(t),
            puts(a),
            to_s(b),
            to_s(c),
            to_s(u),
            puts(b),
            puts(c),
            Inst::Return { value: None },
        ];
        f.validate().unwrap();
        let (roots, live_in) = f.gc_roots_and_live_in();
        assert_eq!([a, b, c].map(|v| roots[v.0 as usize]), [true; 3]);
        let (slots, size) = f.gc_slots(&roots, &live_in, &f.reverse_postorder());
        assert_eq!(slots[a.0 as usize], slots[b.0 as usize]);
        assert_ne!(slots[b.0 as usize], slots[c.0 as usize]);
        assert_eq!(size, 2);
    }

    fn to_s_into(n: Value, dst: Value) -> Inst {
        Inst::CallRuntime {
            dst: Some(dst),
            func: RuntimeFn::IntToS,
            args: smallvec![n],
        }
    }

    fn puts_of(v: Value) -> Inst {
        Inst::CallRuntime {
            dst: None,
            func: RuntimeFn::PutsStr,
            args: smallvec![v],
        }
    }

    fn jump_to(target: BlockId, args: &[Value]) -> Inst {
        Inst::Jump {
            target,
            args: args.iter().copied().collect(),
        }
    }

    fn assert_distinct(slots: &[Option<u32>], vals: &[Value]) {
        for (i, a) in vals.iter().enumerate() {
            for b in &vals[i + 1..] {
                assert_ne!(slots[a.0 as usize], slots[b.0 as usize], "{a} and {b}");
            }
        }
    }

    #[test]
    fn loop_param_does_not_share_a_slot_with_live_in_roots() {
        let mut f = Function::new("f");
        let (head, exit) = (f.new_block(), f.new_block());
        let n = f.new_value(Repr::I64);
        let [y, x, p, z, w] = [(); 5].map(|_| f.new_value(Repr::Ptr));
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: n, val: 1 },
            to_s_into(n, y),
            to_s_into(n, x),
            jump_to(head, &[y]),
        ];
        f.block_mut(head).params = smallvec![p];
        f.block_mut(head).insts = vec![
            to_s_into(n, z),
            to_s_into(n, w),
            puts_of(p),
            puts_of(w),
            Inst::Branch {
                cond: n,
                then_: Box::new((head, smallvec![z])),
                else_: Box::new((exit, smallvec![])),
            },
        ];
        f.block_mut(exit).insts = vec![puts_of(x), Inst::Return { value: None }];
        f.validate().unwrap();
        let (roots, live_in) = f.gc_roots_and_live_in();
        assert_eq!([x, y, p, z].map(|v| roots[v.0 as usize]), [true; 4]);
        let (slots, size) = f.gc_slots(&roots, &live_in, &f.reverse_postorder());
        assert_distinct(&slots, &[x, p, z]);
        assert_eq!(size, 3);
    }

    #[test]
    fn join_params_do_not_share_a_slot_with_each_other_or_live_in_roots() {
        let mut f = Function::new("f");
        let (left, right, join) = (f.new_block(), f.new_block(), f.new_block());
        let n = f.new_value(Repr::I64);
        let [s, q1, r1, q2, r2, q, r, t, u] = [(); 9].map(|_| f.new_value(Repr::Ptr));
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: n, val: 1 },
            to_s_into(n, s),
            Inst::Branch {
                cond: n,
                then_: Box::new((left, smallvec![])),
                else_: Box::new((right, smallvec![])),
            },
        ];
        f.block_mut(left).insts =
            vec![to_s_into(n, q1), to_s_into(n, r1), jump_to(join, &[q1, r1])];
        f.block_mut(right).insts =
            vec![to_s_into(n, q2), to_s_into(n, r2), jump_to(join, &[q2, r2])];
        f.block_mut(join).params = smallvec![q, r];
        f.block_mut(join).insts = vec![
            to_s_into(n, t),
            to_s_into(n, u),
            puts_of(q),
            puts_of(r),
            puts_of(s),
            puts_of(t),
            puts_of(u),
            Inst::Return { value: None },
        ];
        f.validate().unwrap();
        let (roots, live_in) = f.gc_roots_and_live_in();
        assert_eq!([s, q, r, t].map(|v| roots[v.0 as usize]), [true; 4]);
        let (slots, size) = f.gc_slots(&roots, &live_in, &f.reverse_postorder());
        assert_distinct(&slots, &[s, q, r, t]);
        assert_eq!(size, 4);
    }

    #[test]
    fn multi_word_root_takes_contiguous_slots_around_one_word_roots() {
        let mut f = Function::new("f");
        let pair = Repr::Tuple(crate::types::TupleRepr::of(&[Repr::Ptr, Repr::Ptr]));
        let n = f.new_value(Repr::I64);
        let [x0, x1, x2, t0, t1, g, y, k] = [(); 8].map(|_| f.new_value(Repr::Ptr));
        let tup = f.new_value(pair);
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: n, val: 1 },
            to_s_into(n, x0),
            to_s_into(n, x1),
            to_s_into(n, x2),
            puts_of(x1),
            to_s_into(n, t0),
            to_s_into(n, t1),
            Inst::TupleMake {
                dst: tup,
                vals: smallvec![t0, t1],
            },
            to_s_into(n, y),
            to_s_into(n, k),
            Inst::TupleGet {
                dst: g,
                tuple: tup,
                index: 0,
            },
            puts_of(g),
            puts_of(y),
            puts_of(x0),
            puts_of(x2),
            Inst::Return { value: None },
        ];
        f.validate().unwrap();
        let (roots, live_in) = f.gc_roots_and_live_in();
        assert_eq!([x0, x2, tup, y].map(|v| roots[v.0 as usize]), [true; 4]);
        let (slots, size) = f.gc_slots(&roots, &live_in, &f.reverse_postorder());
        let at = |v: Value| slots[v.0 as usize].unwrap();
        assert_eq!([at(x0), at(x2), at(tup), at(y)], [0, 2, 3, 1]);
        assert_eq!(size, 5);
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

    #[test]
    fn rejects_comparison_result_used_as_integer() {
        let mut f = Function::new("main");
        let (a, c) = (f.new_value(Repr::I64), f.new_value(Repr::I64));
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: a, val: 1 },
            Inst::ICmp {
                dst: c,
                op: CmpOp::Lt,
                a,
                b: a,
            },
            Inst::Return { value: None },
        ];
        assert!(f.validate().unwrap_err().contains("expected I8"));
    }

    #[test]
    fn rejects_not_of_integer() {
        let mut f = Function::new("main");
        let (a, d) = (f.new_value(Repr::I64), f.new_value(Repr::I8));
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: a, val: 1 },
            Inst::BNot { dst: d, a },
            Inst::Return { value: None },
        ];
        assert!(f.validate().unwrap_err().contains("expected I8"));
    }
}
