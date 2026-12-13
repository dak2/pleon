use std::cell::{OnceCell, RefCell};
use std::fmt::Write;
use std::mem::offset_of;
use std::path::Path;
use std::sync::OnceLock;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::debug_info::{
    AsDIScope, DICompileUnit, DIFlags, DIFlagsConstants, DILocation, DISubprogram,
    DISubroutineType, DWARFEmissionKind, DWARFSourceLanguage, DebugInfoBuilder,
};
use inkwell::intrinsics::Intrinsic;
use inkwell::llvm_sys;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::{FlagBehavior, Linkage, Module};
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{
    ByteOrdering, CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine,
    TargetTriple,
};
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, StructType};
use inkwell::values::{
    AggregateValueEnum, AsValueRef, BasicMetadataValueEnum, BasicValue, BasicValueEnum,
    CallSiteValue, FastMathFlags, FloatValue, FunctionValue, GlobalValue, InstructionOpcode,
    InstructionValue, IntValue, LLVMTailCallKind, MetadataValue, PhiValue, PointerValue,
};
use inkwell::{AddressSpace, FloatPredicate, GlobalVisibility, IntPredicate, OptimizationLevel};
use pleon_abi::{
    ARRAY_GAP_MAX, ARRAY_GAP_SHIFT, CLASS_FLOAT, CLASS_INTEGER, CLASS_STRING, CLASS_SYMBOL,
    ELEM_SLOT, FLAG_ASCII, FLAG_BINARY, FLAG_FROZEN, FLAG_SHARED, FLAG_STATIC, FLONUM_MASK,
    FLONUM_ZERO, Header, RArray, RFloat, RHash, RString, TAG_FALSE, TAG_FLONUM, TAG_INT, TAG_NIL,
    TAG_TRUE,
};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use crate::mir::{
    self, BitOp, BlockId, Boxed, CmpOp, Effects, FOp, FUn, Function, Inst, RuntimeFn, Site, SiteId,
    Test, Value, ValueSet, Vtable,
};
use crate::types::Repr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptLevel {
    Debug,
    Release,
}

pub fn method_symbol(class: &str, method: &str, singleton: bool) -> String {
    let sep = if singleton { "S" } else { "I" };
    format!("_PLEON{}.{}.{}", escape(class), sep, escape(method))
}

pub(crate) const UNIT_PREFIX: &str = "_PLEONunit$";
pub(crate) const TOP_LEVEL_DEF_PREFIX: &str = "_PLEONObject.";

const MEMORY_NONE: u64 = 0;
const MEMORY_READ: u64 = 0b01_01_01_01_01_01;
const MEMORY_ARG_WRITE: u64 = 0b11;
const MEMORY_OUTPUT: u64 = 0b11_00;
const MEMORY_OUTPUT_STR: u64 = 0b11_01;
const MEMORY_BUF_WRITE: u64 = MEMORY_READ | MEMORY_ARG_WRITE | INACCESSIBLE_MEM_READWRITE;
const INACCESSIBLE_MEM_SHIFT: u64 = 2;
const MOD_REF: u64 = 0b11;
const INACCESSIBLE_MEM_READWRITE: u64 = MOD_REF << INACCESSIBLE_MEM_SHIFT;
const ALLOC_KIND_ALLOC: u64 = 1;
const ALLOC_SIZE_ARG0_ONLY: u64 = 0xFFFF_FFFF;
const ALLOC_ALIGN: u64 = 8;

pub fn unit_symbol(path: &str) -> String {
    format!("{UNIT_PREFIX}{}", escape(path))
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            let _ = write!(out, "${:x}$", c as u32);
        }
    }
    out
}

#[derive(Debug, Default)]
pub struct MessageOverrides {
    pub to_s: Vec<Option<String>>,
    pub message: Vec<Option<String>>,
}

#[derive(Debug, Default)]
pub struct Shared {
    pub rescue: bool,
    pub vtables: Vec<Vtable>,
}

// Not all read by units: the glue alone reads the class names and error
// kinds, so a unit's object stays valid when only those change.
#[derive(Debug, Default)]
pub struct Program {
    pub shared: Shared,
    pub exported: FxHashSet<String>,
    pub class_names: Vec<std::sync::Arc<str>>,
    pub class_sizes: Vec<u32>,
    pub class_subtrees: Vec<(u32, u32)>,
    // Not built when no exception overrides `to_s` or `message`.
    pub message_overrides: Option<MessageOverrides>,
    pub exc_kinds: Vec<ExcKind>,
    pub metas: Vec<Meta>,
    pub gvars: Vec<std::sync::Arc<str>>,
    // Not only the symbols code makes: `to_sym` must find a literal's object.
    pub symbols: Vec<Box<[u8]>>,
}

#[derive(Debug)]
pub struct Meta {
    pub class: std::sync::Arc<str>,
    pub class_id: u32,
    pub size: u32,
    pub pointers: std::sync::Arc<[u32]>,
}

pub fn gvar_symbol(name: &str) -> String {
    format!("_PLEONgvar.{}", escape(name))
}

pub fn meta_symbol(class: &str) -> String {
    format!("_PLEONmeta{}", escape(class))
}

// The class of one of the errors the runtime raises, by `EXC_KINDS` order.
#[derive(Debug)]
pub struct ExcKind {
    pub class_id: u32,
    pub size: u32,
    pub pointers: std::sync::Arc<[u32]>,
}

pub fn vtable_symbol(class: &str, method: &str) -> String {
    format!("_PLEONvt{}.{}", escape(class), escape(method))
}

pub struct Codegen {
    machine: TargetMachine,
    opt: OptLevel,
}

impl Codegen {
    pub fn new(opt: OptLevel) -> Result<Self, String> {
        let machine = target_machine(opt, &host_triple()?)?;
        let data = machine.get_target_data();
        // Not target layout: the static string image is built from host `offset_of!`.
        if data.get_pointer_byte_size(None) as usize != size_of::<usize>()
            || data.get_byte_ordering() != host_byte_ordering()
        {
            return Err("target layout differs from the host runtime's".into());
        }
        Ok(Codegen { machine, opt })
    }

    pub fn emit_unit(
        &self,
        funcs: &[Function],
        shared: &Shared,
        exported: &FxHashSet<String>,
        kind: Artifact,
        out: &Path,
    ) -> Result<(), String> {
        let ctx = Context::create();
        let mut unit = self.build_unit(&ctx, funcs, shared, exported)?;
        unit.optimize(self.opt == OptLevel::Release, Some(funcs))?;
        unit.write(kind, out)
    }

    pub fn emit_unit_object(
        &self,
        funcs: &[Function],
        shared: &Shared,
        exported: &FxHashSet<String>,
    ) -> Result<MemoryBuffer<'_>, String> {
        let ctx = Context::create();
        let mut unit = self.build_unit(&ctx, funcs, shared, exported)?;
        unit.optimize(self.opt == OptLevel::Release, Some(funcs))?;
        (unit.machine)
            .write_to_memory_buffer(&unit.module, FileType::Object)
            .map_err(err)
    }

    // Not one file per unit: `--emit llvm-ir` writes the whole program as one
    // module, linked like the executable would be.
    pub fn emit_program_ir(
        &self,
        units: &[Vec<Function>],
        program: &Program,
        out: &Path,
    ) -> Result<(), String> {
        let ctx = Context::create();
        let mut built = units
            .iter()
            .map(|funcs| self.build_unit(&ctx, funcs, &program.shared, &program.exported));
        let mut first = built.next().ok_or("no units")??;
        for unit in built {
            first.module.link_in_module(unit?.module).map_err(err)?;
        }
        first.define_vtables(&program.shared.vtables);
        // Not labeled: each unit's sites are known only to its own build, and
        // linking merges the units first.
        first.optimize(self.opt == OptLevel::Release, None)?;
        first.write(Artifact::Ir, out)
    }

    fn build_unit<'ctx>(
        &'ctx self,
        ctx: &'ctx Context,
        funcs: &[Function],
        shared: &'ctx Shared,
        exported: &FxHashSet<String>,
    ) -> Result<Unit<'ctx, 'ctx>, String> {
        mir::validate_unit(funcs)?;
        let mut unit = Unit::new(ctx, "unit", &self.machine, &shared.vtables);
        unit.rescue = shared.rescue;
        unit.release = self.opt == OptLevel::Release;
        unit.enable_debug_lines();
        let fns = funcs
            .iter()
            .map(|f| unit.declare(f, exported))
            .collect::<Result<Vec<_>, _>>()?;
        for (i, (f, &func)) in funcs.iter().zip(&fns).enumerate() {
            if !f.external {
                FnCx::new(&mut unit, i, funcs, func, &fns).translate()?;
            }
        }
        if let Some(di) = &unit.di {
            di.builder.finalize();
        }
        Ok(unit)
    }

    pub fn emit_glue(
        &self,
        unit_inits: &[String],
        program: &Program,
        out: &Path,
    ) -> Result<(), String> {
        let ctx = Context::create();
        let mut unit = Unit::new(&ctx, "glue", &self.machine, &[]);
        unit.define_vtables(&program.shared.vtables);
        unit.define_class_names(&program.class_names, &program.class_sizes);
        unit.define_exc_kinds(program);
        unit.define_metas(&program.metas);
        unit.define_gvars(&program.gvars);
        unit.define_symbols(&program.symbols);
        unit.define_message_overrides(program.message_overrides.as_ref());
        let i32t = ctx.i32_type();
        let main_ty = i32t.fn_type(&[i32t.into(), unit.ptr().into()], false);
        let main = unit.module.add_function("main", main_ty, None);
        unit.keep_frame_pointer(main);
        let mut callees = Vec::with_capacity(unit_inits.len() + 2);
        callees.push(unit.runtime(RuntimeFn::Init));
        let mut seen = FxHashSet::default();
        let void_ty = ctx.void_type().fn_type(&[], false);
        for name in unit_inits {
            if is_reserved(name) || !seen.insert(name) {
                return Err(format!("symbol {name} is reserved or declared twice"));
            }
            if !name.starts_with(UNIT_PREFIX) {
                return Err(format!("{name} is not a unit initializer symbol"));
            }
            callees.push(unit.module.add_function(name, void_ty, None));
        }
        callees.push(unit.runtime(RuntimeFn::Shutdown));
        let uncaught = program.shared.rescue.then(|| {
            let f = unit.module.add_function("pleon_rt_uncaught", void_ty, None);
            unit.add_attr(f, "noreturn");
            f
        });
        let class = uncaught.map(|_| unit.exc_class());
        let b = &unit.builder;
        b.position_at_end(ctx.append_basic_block(main, "entry"));
        let argc = main.get_nth_param(0).ok_or("main has no argc")?;
        let argc = b
            .build_int_s_extend(argc.into_int_value(), ctx.i64_type(), "")
            .map_err(err)?;
        let argv = main.get_nth_param(1).ok_or("main has no argv")?;
        let inits = callees.len() - 1;
        for (i, f) in callees.into_iter().enumerate() {
            let args: &[_] = if i == 0 {
                &[argc.into(), argv.into()]
            } else {
                &[]
            };
            b.build_call(f, args, "").map_err(err)?;
            // Not after `pleon_rt_init` or the last: nothing raises there.
            let (Some(report), Some(class)) = (uncaught, class) else {
                continue;
            };
            if i == 0 || i == inits {
                continue;
            }
            let pending = b
                .build_load(i32t, class.as_pointer_value(), "")
                .map_err(err)?
                .into_int_value();
            let raised = b
                .build_int_compare(IntPredicate::NE, pending, i32t.const_zero(), "")
                .map_err(err)?;
            let (fail, next) = (
                ctx.append_basic_block(main, "uncaught"),
                ctx.append_basic_block(main, ""),
            );
            b.build_conditional_branch(raised, fail, next)
                .map_err(err)?;
            b.position_at_end(fail);
            b.build_call(report, &[], "").map_err(err)?;
            b.build_unreachable().map_err(err)?;
            b.position_at_end(next);
        }
        b.build_return(Some(&i32t.const_zero())).map_err(err)?;
        // Not optimized: the body is a straight line of calls.
        unit.optimize(false, None)?;
        unit.write(Artifact::Object, out)
    }
}

// Not left `noreturn`: AArch64 reruns SimplifyCFG in its backend, which would
// delete the end label after such a call, and the call's record with it.
fn allow_return(call: InstructionValue<'_>) -> Result<(), String> {
    let call = CallSiteValue::try_from(call).map_err(|()| "not a call")?;
    let noreturn = Attribute::get_named_enum_kind_id("noreturn");
    call.remove_enum_attribute(AttributeLoc::Function, noreturn);
    if let Some(callee) = call.get_called_fn_value() {
        callee.remove_enum_attribute(AttributeLoc::Function, noreturn);
    }
    Ok(())
}

fn call_entry(symbol: &str) -> String {
    let (section, symbol) = match cfg!(target_os = "macos") {
        true => (
            "__DATA,__pleon_bt,regular,no_dead_strip",
            format!("_{symbol}"),
        ),
        false => ("pleon_bt,\"aw\"", symbol.to_string()),
    };
    format!(
        "92:\n.pushsection {section}\n.p2align 3\n.quad 91b\n.quad 92b\n.quad {symbol}\n.popsection"
    )
}

// SAFETY: `v` must be a live value.
unsafe fn value_name<'a>(v: llvm_sys::prelude::LLVMValueRef) -> &'a [u8] {
    let mut len = 0;
    // SAFETY: the name lives as long as the value.
    unsafe {
        let p = llvm_sys::core::LLVMGetValueName2(v, &mut len);
        std::slice::from_raw_parts(p.cast(), len)
    }
}

type Levels = SmallVec<[(usize, u32); 4]>;

// SAFETY: `loc` must be null or a location of the unit `di` describes.
unsafe fn levels(di: &Di<'_>, mut loc: llvm_sys::prelude::LLVMMetadataRef) -> Levels {
    let mut out = Levels::new();
    // SAFETY: each link of the chain is a location.
    unsafe {
        while !loc.is_null() {
            let line = llvm_sys::debuginfo::LLVMDILocationGetLine(loc);
            let scope = llvm_sys::debuginfo::LLVMDILocationGetScope(loc) as usize;
            if let (Some(site), Some(&f)) = (line.checked_sub(1), di.scopes.get(&scope)) {
                out.push((f, site));
            }
            loc = llvm_sys::debuginfo::LLVMDILocationGetInlinedAt(loc);
        }
    }
    out
}

fn frames_of<'s>(
    funcs: &'s [Function],
    levels: &'s [(usize, u32)],
) -> impl Iterator<Item = &'s mir::SiteFrame> {
    (levels.iter())
        .filter_map(|&(f, s)| funcs.get(f)?.sites.get(s as usize))
        .flat_map(|site| site.frames.iter())
}

fn is_reserved(symbol: &str) -> bool {
    symbol == "main" || symbol.starts_with("pleon_rt_")
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn host_byte_ordering() -> ByteOrdering {
    if cfg!(target_endian = "little") {
        ByteOrdering::LittleEndian
    } else {
        ByteOrdering::BigEndian
    }
}

fn target_machine(opt: OptLevel, triple: &TargetTriple) -> Result<TargetMachine, String> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| {
        // Not per-triple: the flag is process-global and this runs once, so the first
        // triple would decide for every later one.
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            // Not the machine scheduler: on apple-m1 it buys no cycles across the suite
            // and costs ~5% of codegen time.
            let args = [c"pleon".as_ptr(), c"-enable-misched=false".as_ptr()];
            unsafe {
                llvm_sys::support::LLVMParseCommandLineOptions(
                    args.len() as std::ffi::c_int,
                    args.as_ptr(),
                    std::ptr::null(),
                )
            };
        }
        Target::initialize_native(&InitializationConfig::default())
    })
    .clone()?;
    let target = Target::from_triple(triple).map_err(err)?;
    let level = match opt {
        OptLevel::Debug => OptimizationLevel::None,
        OptLevel::Release => OptimizationLevel::Aggressive,
    };
    // Not the host CPU's features: binaries must run on other machines of the same arch.
    // Not `generic` on Apple arm64: apple-m1 cuts so_mandelbrot cycles 16% and sudoku
    // instructions 4%, and every such Mac is at least an M1.
    let cpu = if is_apple_arm64(triple) {
        "apple-m1"
    } else {
        "generic"
    };
    target
        .create_target_machine(triple, cpu, "", level, RelocMode::PIC, CodeModel::Default)
        .ok_or_else(|| format!("no target machine for {triple}"))
}

fn is_apple_arm64(triple: &TargetTriple) -> bool {
    let t = triple.as_str().to_bytes();
    t.starts_with(b"arm64-apple-") || t.starts_with(b"aarch64-apple-")
}

// Not the default triple on macOS: it carries the host OS version, and ld
// warns on objects built for a newer macOS than the one being linked for.
pub fn target_triple() -> Result<String, String> {
    Ok(host_triple()?.as_str().to_string_lossy().into_owned())
}

fn host_triple() -> Result<TargetTriple, String> {
    let host = TargetMachine::get_default_triple();
    if !cfg!(target_os = "macos") {
        return Ok(host);
    }
    let host = host.as_str().to_string_lossy().into_owned();
    let arch = host.split('-').next().unwrap_or("arm64");
    let requested = std::env::var("MACOSX_DEPLOYMENT_TARGET").ok();
    let version = macos_deployment_target(requested.as_deref())?;
    Ok(TargetTriple::create(&format!(
        "{arch}-apple-macosx{version}"
    )))
}

// Not a silent fallback for a malformed value: `cc` reads the same variable,
// so the object and the link would target different macOS versions.
fn macos_deployment_target(requested: Option<&str>) -> Result<&str, String> {
    match requested {
        Some(v) if is_macos_version(v) => Ok(v),
        Some(v) => Err(format!(
            "MACOSX_DEPLOYMENT_TARGET={v:?} is not a macOS version"
        )),
        None if cfg!(target_arch = "aarch64") => Ok("11.0"),
        None => Ok("10.12"),
    }
}

fn is_macos_version(s: &str) -> bool {
    let parts: Vec<_> = s.split('.').collect();
    (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|c| c.is_ascii_digit()))
}

#[derive(Clone, Copy)]
pub enum Artifact {
    Object,
    Ir,
}

struct Unit<'ctx, 'm> {
    ctx: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    machine: &'m TargetMachine,
    runtime_fns: [Option<FunctionValue<'ctx>>; RuntimeFn::COUNT],
    overflow_fns: [Option<FunctionValue<'ctx>>; 3],
    float_fns: [Option<FunctionValue<'ctx>>; FUn::COUNT],
    float_bin_fns: [Option<FunctionValue<'ctx>>; 3],
    strings: FxHashMap<(Box<[u8]>, bool), GlobalValue<'ctx>>,
    c_strings: FxHashMap<std::sync::Arc<str>, GlobalValue<'ctx>>,
    symbols: FxHashMap<Box<[u8]>, GlobalValue<'ctx>>,
    classes: FxHashMap<std::sync::Arc<[u32]>, GlobalValue<'ctx>>,
    shapes: FxHashMap<std::sync::Arc<[u32]>, GlobalValue<'ctx>>,
    gc_top: Option<GlobalValue<'ctx>>,
    exc_class: Option<GlobalValue<'ctx>>,
    slow_ran: Option<GlobalValue<'ctx>>,
    holes: Option<GlobalValue<'ctx>>,
    rescue: bool,
    release: bool,
    vtables: &'m [Vtable],
    vtable_globals: FxHashMap<u32, GlobalValue<'ctx>>,
    tbaa: Tbaa<'ctx>,
    nounwind: Attribute,
    nomerge: Attribute,
    memory_kind: u32,
    invariant_load: (u32, MetadataValue<'ctx>),
    bool_range: MetadataValue<'ctx>,
    argv: Option<ArgvLoad<'ctx>>,
    array_ptr: ArrayPtr<'ctx>,
    const_slots: FxHashMap<std::sync::Arc<str>, GlobalValue<'ctx>>,
    gvar_slots: FxHashMap<std::sync::Arc<str>, GlobalValue<'ctx>>,
    len_range: (u32, MetadataValue<'ctx>),
    frame_address: Option<FunctionValue<'ctx>>,
    di: Option<Di<'ctx>>,
}

// Not for debuggers: a call's line is its site's index plus one, so that
// after inlining, a call's location chain names the site of each frame it
// was inlined through. Stripped before the object is written.
struct Di<'ctx> {
    builder: DebugInfoBuilder<'ctx>,
    unit: DICompileUnit<'ctx>,
    ty: DISubroutineType<'ctx>,
    scopes: FxHashMap<usize, usize>,
    sites: FxHashMap<usize, (usize, u32)>,
}

#[derive(Clone, Copy)]
struct ArrayPtr<'ctx> {
    nonnull: u32,
    align: (u32, MetadataValue<'ctx>),
    deref: (u32, MetadataValue<'ctx>),
}

#[derive(Clone, Copy)]
struct ArgvLoad<'ctx> {
    global: GlobalValue<'ctx>,
    array: ArrayPtr<'ctx>,
}

struct Tbaa<'ctx> {
    len: MetadataValue<'ctx>,
    hash_len: MetadataValue<'ctx>,
    cap: MetadataValue<'ctx>,
    ptr: MetadataValue<'ctx>,
    slot: MetadataValue<'ctx>,
    gvar: MetadataValue<'ctx>,
    slow: MetadataValue<'ctx>,
    holes: MetadataValue<'ctx>,
    str_flags: MetadataValue<'ctx>,
    header_flags: MetadataValue<'ctx>,
    str_hash: MetadataValue<'ctx>,
    str_len: MetadataValue<'ctx>,
    str_ptr: MetadataValue<'ctx>,
    str_byte: MetadataValue<'ctx>,
    root: MetadataValue<'ctx>,
    ivars: RefCell<FxHashMap<u32, MetadataValue<'ctx>>>,
    tuples: RefCell<FxHashMap<u32, MetadataValue<'ctx>>>,
}

impl<'ctx> Tbaa<'ctx> {
    // Not one scalar type for the header and the slots: a slot store must not
    // be assumed to clobber `len` or `ptr`, or no loop over an array hoists them.
    fn new(ctx: &'ctx Context) -> Self {
        let i64t = ctx.i64_type();
        let off = |at: usize| BasicMetadataValueEnum::from(i64t.const_int(at as u64, false));
        let node = |ops: &[BasicMetadataValueEnum<'ctx>]| ctx.metadata_node(ops);
        let name = |s: &str| BasicMetadataValueEnum::from(ctx.metadata_string(s));
        let link = |m: MetadataValue<'ctx>| BasicMetadataValueEnum::from(m);
        let root = node(&[name("pleon")]);
        let word = node(&[name("word"), link(root), off(0)]);
        let (len, cap, ptr) = (
            offset_of!(RArray, len),
            offset_of!(RArray, cap),
            offset_of!(RArray, ptr),
        );
        let array = node(&[
            name("RArray"),
            link(word),
            off(len),
            link(word),
            off(cap),
            link(word),
            off(ptr),
        ]);
        let field = |at: usize| node(&[link(array), link(word), off(at)]);
        let hash_len_at = offset_of!(RHash, len);
        let hash = node(&[name("RHash"), link(word), off(hash_len_at)]);
        let slot = node(&[name("slot"), link(root), off(0)]);
        let gvar = node(&[name("gvar"), link(root), off(0)]);
        let slow = node(&[name("slow"), link(root), off(0)]);
        let holes = node(&[name("holes"), link(root), off(0)]);
        let str_header = offset_of!(RString, header);
        let (flags_at, hash_at) = (
            str_header + offset_of!(Header, flags),
            str_header + offset_of!(Header, class),
        );
        let (str_len_at, str_ptr_at) = (offset_of!(RString, len), offset_of!(RString, ptr));
        let scalar = |s: &str| node(&[name(s), link(root), off(0)]);
        let any_flags = scalar("header.flags");
        let (flags_ty, hash_ty, len_ty, ptr_ty) = (
            node(&[name("str.flags"), link(any_flags), off(0)]),
            scalar("str.hash"),
            scalar("str.len"),
            scalar("str.ptr"),
        );
        let string = node(&[
            name("RString"),
            link(flags_ty),
            off(flags_at),
            link(hash_ty),
            off(hash_at),
            link(len_ty),
            off(str_len_at),
            link(ptr_ty),
            off(str_ptr_at),
        ]);
        let str_field =
            |ty: MetadataValue<'ctx>, at: usize| node(&[link(string), link(ty), off(at)]);
        let bytes = scalar("str.byte");
        Tbaa {
            str_flags: str_field(flags_ty, flags_at),
            header_flags: node(&[link(any_flags), link(any_flags), off(0)]),
            str_hash: str_field(hash_ty, hash_at),
            str_len: str_field(len_ty, str_len_at),
            str_ptr: str_field(ptr_ty, str_ptr_at),
            str_byte: node(&[link(bytes), link(bytes), off(0)]),
            len: field(len),
            hash_len: node(&[link(hash), link(word), off(hash_len_at)]),
            cap: field(cap),
            ptr: field(ptr),
            slot: node(&[link(slot), link(slot), off(0)]),
            gvar: node(&[link(gvar), link(gvar), off(0)]),
            slow: node(&[link(slow), link(slow), off(0)]),
            holes: node(&[link(holes), link(holes), off(0)]),
            root,
            ivars: RefCell::default(),
            tuples: RefCell::default(),
        }
    }

    // Not one type for every ivar: a store to `b2.vx` would be assumed to
    // clobber `b.x`, and a loop over objects would reload every field.
    fn ivar(&self, ctx: &'ctx Context, offset: u32) -> MetadataValue<'ctx> {
        self.slot_tag(&self.ivars, ctx, "ivar", offset)
    }

    // Not `ivar`: a tuple slot at +16 would alias every class's first ivar.
    fn tuple(&self, ctx: &'ctx Context, offset: u32) -> MetadataValue<'ctx> {
        self.slot_tag(&self.tuples, ctx, "tuple", offset)
    }

    fn slot_tag(
        &self,
        cache: &RefCell<FxHashMap<u32, MetadataValue<'ctx>>>,
        ctx: &'ctx Context,
        kind: &str,
        offset: u32,
    ) -> MetadataValue<'ctx> {
        *cache.borrow_mut().entry(offset).or_insert_with(|| {
            let name = ctx.metadata_string(&format!("{kind}+{offset}"));
            let zero = ctx.i64_type().const_zero();
            let ty = ctx.metadata_node(&[name.into(), self.root.into(), zero.into()]);
            ctx.metadata_node(&[ty.into(), ty.into(), zero.into()])
        })
    }
}

fn pred_counts(f: &Function) -> Vec<u8> {
    let mut n = vec![0u8; f.blocks.len()];
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        for (t, _) in inst.successors() {
            let c = &mut n[t.0 as usize];
            *c = c.saturating_add(1);
        }
    }
    n
}

struct FastLive {
    root: Vec<u32>,
    words: usize,
    live_in: Vec<u64>,
}

impl FastLive {
    fn new(f: &Function, order: &[u32]) -> Self {
        let n = f.value_reprs.len();
        let mut root: Vec<u32> = (0..n as u32).collect();
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::Retag { dst, val } = inst {
                root[dst.0 as usize] = val.0;
            }
        }
        // Not a plain chain walk per value: a long retag chain would be O(n^2).
        for v in 0..n {
            let mut r = v as u32;
            while root[r as usize] != r {
                root[r as usize] = root[root[r as usize] as usize];
                r = root[r as usize];
            }
            root[v] = r;
        }
        let words = n.div_ceil(64).max(1);
        let nb = f.blocks.len();
        let (mut live_in, mut def) = (vec![0u64; nb * words], vec![0u64; nb * words]);
        let (mut succ_start, mut succ) = (Vec::with_capacity(nb + 1), Vec::new());
        let bit = |r: u32| (r as usize / 64, 1u64 << (r % 64));
        for (b, blk) in f.blocks.iter().enumerate() {
            let at = b * words;
            succ_start.push(succ.len() as u32);
            for &p in &blk.params {
                let (w, m) = bit(root[p.0 as usize]);
                def[at + w] |= m;
            }
            for inst in &blk.insts {
                for u in inst.uses() {
                    let (w, m) = bit(root[u.0 as usize]);
                    if def[at + w] & m == 0 {
                        live_in[at + w] |= m;
                    }
                }
                succ.extend(inst.successors().map(|(t, _)| t.0));
                if let Some(d) = inst.dst()
                    && !matches!(inst, Inst::Retag { .. })
                {
                    let (w, m) = bit(d.0);
                    def[at + w] |= m;
                }
            }
        }
        succ_start.push(succ.len() as u32);
        // Not a second pass to confirm: without a back edge the first one is exact.
        let mut pos = vec![u32::MAX; nb];
        for (i, &b) in order.iter().enumerate() {
            pos[b as usize] = i as u32;
        }
        let acyclic = order.iter().all(|&b| {
            let (s, e) = (succ_start[b as usize], succ_start[b as usize + 1]);
            succ[s as usize..e as usize]
                .iter()
                .all(|&t| pos[t as usize] > pos[b as usize])
        });
        let mut changed = true;
        while changed {
            changed = false;
            for &b in order.iter().rev() {
                let at = b as usize * words;
                let (s, e) = (succ_start[b as usize], succ_start[b as usize + 1]);
                for w in 0..words {
                    let mut out = 0;
                    for &t in &succ[s as usize..e as usize] {
                        out |= live_in[t as usize * words + w];
                    }
                    let new = live_in[at + w] | (out & !def[at + w]);
                    if new != live_in[at + w] {
                        live_in[at + w] = new;
                        changed = true;
                    }
                }
            }
            changed &= !acyclic;
        }
        FastLive {
            root,
            words,
            live_in,
        }
    }

    fn root(&self, v: Value) -> u32 {
        self.root[v.0 as usize]
    }

    fn live_in(&self, block: u32, root: u32) -> bool {
        let at = block as usize * self.words + root as usize / 64;
        self.live_in[at] & (1 << (root % 64)) != 0
    }
}

#[derive(Debug, Clone, Copy)]
enum OverflowOp {
    Add,
    Sub,
    Mul,
}

impl OverflowOp {
    fn intrinsic(self) -> &'static str {
        match self {
            OverflowOp::Add => "llvm.sadd.with.overflow",
            OverflowOp::Sub => "llvm.ssub.with.overflow",
            OverflowOp::Mul => "llvm.smul.with.overflow",
        }
    }
}

impl<'ctx, 'm> Unit<'ctx, 'm> {
    fn new(
        ctx: &'ctx Context,
        name: &str,
        machine: &'m TargetMachine,
        vtables: &'m [Vtable],
    ) -> Self {
        let module = ctx.create_module(name);
        module.set_triple(&machine.get_triple());
        module.set_data_layout(&machine.get_target_data().get_data_layout());
        Unit {
            ctx,
            module,
            builder: ctx.create_builder(),
            machine,
            runtime_fns: [None; RuntimeFn::COUNT],
            overflow_fns: [None; 3],
            float_fns: [None; FUn::COUNT],
            float_bin_fns: [None; 3],
            strings: FxHashMap::default(),
            c_strings: FxHashMap::default(),
            symbols: FxHashMap::default(),
            classes: FxHashMap::default(),
            shapes: FxHashMap::default(),
            gc_top: None,
            exc_class: None,
            slow_ran: None,
            holes: None,
            rescue: false,
            release: false,
            vtables,
            vtable_globals: FxHashMap::default(),
            tbaa: Tbaa::new(ctx),
            nounwind: ctx.create_enum_attribute(Attribute::get_named_enum_kind_id("nounwind"), 0),
            nomerge: ctx.create_enum_attribute(Attribute::get_named_enum_kind_id("nomerge"), 0),
            memory_kind: Attribute::get_named_enum_kind_id("memory"),
            invariant_load: (ctx.get_kind_id("invariant.load"), ctx.metadata_node(&[])),
            bool_range: ctx.metadata_node(&[
                ctx.i8_type().const_zero().into(),
                ctx.i8_type().const_int(2, false).into(),
            ]),
            array_ptr: Self::array_ptr_meta(ctx),
            const_slots: FxHashMap::default(),
            gvar_slots: FxHashMap::default(),
            argv: None,
            len_range: (
                ctx.get_kind_id("range"),
                ctx.metadata_node(&[
                    ctx.i64_type().const_zero().into(),
                    ctx.i64_type()
                        .const_int(pleon_abi::FIXNUM_MAX as u64 + 1, false)
                        .into(),
                ]),
            ),
            frame_address: None,
            di: None,
        }
    }

    fn enable_debug_lines(&mut self) {
        let i32t = self.ctx.i32_type();
        self.module.add_basic_value_flag(
            "Debug Info Version",
            FlagBehavior::Warning,
            i32t.const_int(3, false),
        );
        let (builder, unit) = self.module.create_debug_info_builder(
            true,
            DWARFSourceLanguage::C,
            "unit",
            "",
            "pleon",
            false,
            "",
            0,
            "",
            DWARFEmissionKind::LineTablesOnly,
            0,
            false,
            false,
            "",
            "",
        );
        let ty = builder.create_subroutine_type(unit.get_file(), None, &[], DIFlags::PUBLIC);
        self.di = Some(Di {
            builder,
            unit,
            ty,
            scopes: FxHashMap::default(),
            sites: FxHashMap::default(),
        });
    }

    // Not the method's signature: it returns with the error pending before
    // the caller reads a result, so no argument or value is touched.
    fn define_missing(&mut self, symbol: &str, msg: &str) -> Result<(), String> {
        if (self.module.get_function(symbol)).is_some_and(|f| f.count_basic_blocks() > 0) {
            return Ok(());
        }
        let ctx = self.ctx;
        let ptr = self.ptr();
        let void_ty = ctx.void_type().fn_type(&[], false);
        let f = (self.module.get_function(symbol))
            .unwrap_or_else(|| self.module.add_function(symbol, void_ty, None));
        f.set_linkage(inkwell::module::Linkage::Internal);
        let raise_ty = ctx.void_type().fn_type(
            &[ctx.i64_type().into(), ptr.into(), ptr.into(), ptr.into()],
            false,
        );
        let raise = (self.module.get_function("pleon_rt_raise_kind")).unwrap_or_else(|| {
            self.module
                .add_function("pleon_rt_raise_kind", raise_ty, None)
        });
        // Not `noreturn`: a rescue program may return through the unwinder.
        let cold = ctx.create_enum_attribute(
            inkwell::attributes::Attribute::get_named_enum_kind_id("cold"),
            0,
        );
        raise.add_attribute(inkwell::attributes::AttributeLoc::Function, cold);
        let text = self.static_string(msg.as_bytes(), pleon_abi::CLASS_STRING, "", false);
        let frame_fn = self.frame_address()?;
        let b = ctx.create_builder();
        b.position_at_end(ctx.append_basic_block(f, "entry"));
        let frame = b
            .build_call(frame_fn, &[ctx.i32_type().const_zero().into()], "")
            .map_err(err)?
            .try_as_basic_value()
            .basic()
            .ok_or("llvm.frameaddress returned void")?;
        let kind = ctx
            .i64_type()
            .const_int(pleon_abi::exc::KIND_NO_METHOD as u64, false);
        let null = ptr.into_pointer_type().const_null();
        let args = [
            kind.into(),
            text.as_pointer_value().into(),
            null.into(),
            frame.into(),
        ];
        b.build_call(raise, &args, "").map_err(err)?;
        b.build_return(None).map_err(err)?;
        Ok(())
    }

    fn frame_address(&mut self) -> Result<FunctionValue<'ctx>, String> {
        if let Some(f) = self.frame_address {
            return Ok(f);
        }
        let f = Intrinsic::find("llvm.frameaddress")
            .and_then(|i| i.get_declaration(&self.module, &[self.ptr().as_basic_type_enum()]))
            .ok_or("no llvm.frameaddress")?;
        self.frame_address = Some(f);
        Ok(f)
    }

    fn label_calls(&mut self, funcs: &[Function]) -> Result<(), String> {
        let Some(di) = self.di.take() else {
            return Ok(());
        };
        let asm_ty = self.ctx.void_type().fn_type(&[], false);
        let asm = |text: String| {
            (self.ctx).create_inline_asm(asm_ty, text, String::new(), true, false, None, false)
        };
        let start = asm("91:".into());
        let mut calls = Vec::new();
        for func in self.module.get_functions() {
            for bb in func.get_basic_blocks() {
                let mut at = bb.get_first_instruction();
                while let Some(i) = at {
                    at = i.get_next_instruction();
                    if i.get_opcode() == InstructionOpcode::Call {
                        calls.push(i);
                    }
                }
            }
        }
        let mut chains: FxHashMap<Levels, PointerValue<'ctx>> = FxHashMap::default();
        let mut widened: FxHashMap<(usize, u32, Levels), GlobalValue<'ctx>> = FxHashMap::default();
        for call in calls {
            let raw = call.as_value_ref();
            // SAFETY: `raw` is a call instruction of this module, and its
            // callee a value of it.
            let (loc, name) = unsafe {
                let callee = llvm_sys::core::LLVMGetCalledValue(raw);
                if !llvm_sys::core::LLVMIsAInlineAsm(callee).is_null() {
                    continue;
                }
                let name = (!llvm_sys::core::LLVMIsAFunction(callee).is_null())
                    .then(|| value_name(callee));
                (llvm_sys::debuginfo::LLVMInstructionGetDebugLoc(raw), name)
            };
            match name {
                Some(n) if n.starts_with(b"llvm.") => {}
                Some(n) if n.starts_with(b"pleon_rt_") => {
                    // SAFETY: as above.
                    let (n, outer) = unsafe {
                        let outer = match loc.is_null() {
                            true => Levels::new(),
                            false => {
                                levels(&di, llvm_sys::debuginfo::LLVMDILocationGetInlinedAt(loc))
                            }
                        };
                        (llvm_sys::core::LLVMGetNumArgOperands(raw), outer)
                    };
                    if n < 2 || outer.is_empty() {
                        continue;
                    }
                    // SAFETY: the call has `n` arguments.
                    let arg = unsafe { llvm_sys::core::LLVMGetOperand(raw, n - 2) };
                    let Some(&(f, site)) = di.sites.get(&(arg as usize)) else {
                        continue;
                    };
                    let key = (f, site, outer);
                    let g = match widened.get(&key) {
                        Some(&g) => g,
                        None => {
                            let own = &funcs[f].sites[site as usize];
                            let frames = own.frames.iter().chain(frames_of(funcs, &key.2));
                            let init = self.site_init(frames, own.note.as_deref());
                            let g = self.module.add_global(init.get_type(), None, "");
                            g.set_initializer(&init);
                            self.read_only(g, align_of::<u64>() as u32);
                            widened.insert(key, g);
                            g
                        }
                    };
                    // SAFETY: operand `n - 2` is the site, a pointer like `g`.
                    unsafe {
                        llvm_sys::core::LLVMSetOperand(
                            raw,
                            n - 2,
                            g.as_pointer_value().as_value_ref(),
                        )
                    };
                }
                _ => {
                    // SAFETY: `loc` is the call's location, if any.
                    let chain = match loc.is_null() {
                        true => continue,
                        false => unsafe { levels(&di, loc) },
                    };
                    if chain.is_empty() {
                        continue;
                    }
                    let n = chains.len();
                    let end = match chains.get(&chain) {
                        Some(&end) => end,
                        None => {
                            let symbol = format!("pleon_bt_{n}");
                            let init = self.site_init(frames_of(funcs, &chain), None);
                            let g = self.module.add_global(init.get_type(), None, &symbol);
                            g.set_initializer(&init);
                            g.set_constant(true);
                            g.set_linkage(Linkage::Internal);
                            g.set_alignment(align_of::<u64>() as u32);
                            if g.get_name().to_bytes() != symbol.as_bytes() {
                                return Err(format!("symbol {symbol} is taken"));
                            }
                            let end = asm(call_entry(&symbol));
                            chains.insert(chain, end);
                            end
                        }
                    };
                    allow_return(call)?;
                    let next = call.get_next_instruction().ok_or("a call ends its block")?;
                    let b = &self.builder;
                    b.position_before(&call);
                    b.build_indirect_call(asm_ty, start, &[], "").map_err(err)?;
                    b.position_before(&next);
                    b.build_indirect_call(asm_ty, end, &[], "").map_err(err)?;
                }
            }
        }
        self.builder.clear_insertion_position();
        Ok(())
    }

    fn vtable(&mut self, slot: u32) -> Result<(GlobalValue<'ctx>, u32), String> {
        let vt = self
            .vtables
            .get(slot as usize)
            .ok_or_else(|| format!("no vtable {slot}"))?;
        if let Some(&g) = self.vtable_globals.get(&slot) {
            return Ok((g, vt.base));
        }
        let ty = self.ptr().array_type(vt.entries.len() as u32);
        let g = match self.module.get_global(&vt.symbol) {
            Some(g) => g,
            None => {
                let g = self.module.add_global(ty, None, &vt.symbol);
                g.set_constant(true);
                g
            }
        };
        self.vtable_globals.insert(slot, g);
        Ok((g, vt.base))
    }

    // Not internal: every unit that calls through a table reads it by name.
    fn define_vtables(&mut self, vtables: &[Vtable]) {
        let ptr = self.ptr().into_pointer_type();
        let void_ty = self.ctx.void_type().fn_type(&[], false);
        for (symbol, msg) in vtables.iter().flat_map(|v| &v.stubs) {
            self.define_missing(symbol, msg)
                .expect("a missing-method stub builds");
        }
        for vt in vtables {
            let entries: Vec<_> = (vt.entries.iter())
                .map(|e| match e {
                    Some(name) => {
                        let f = (self.module.get_function(name))
                            .unwrap_or_else(|| self.module.add_function(name, void_ty, None));
                        f.as_global_value().as_pointer_value()
                    }
                    None => ptr.const_null(),
                })
                .collect();
            let init = ptr.const_array(&entries);
            let g = match self.module.get_global(&vt.symbol) {
                Some(g) => g,
                None => self.module.add_global(init.get_type(), None, &vt.symbol),
            };
            g.set_initializer(&init);
            g.set_constant(true);
        }
    }

    fn chars(&self) -> GlobalValue<'ctx> {
        self.char_table("pleon_rt_chars")
    }

    fn binary_chars(&self) -> GlobalValue<'ctx> {
        self.char_table("pleon_rt_binary_chars")
    }

    fn char_table(&self, name: &str) -> GlobalValue<'ctx> {
        self.module.get_global(name).unwrap_or_else(|| {
            let ty = self
                .ctx
                .i8_type()
                .array_type(256 * size_of::<RString>() as u32);
            let g = self.module.add_global(ty, None, name);
            g.set_constant(true);
            g.set_alignment(align_of::<RString>() as u32);
            g
        })
    }

    fn exc_class(&mut self) -> GlobalValue<'ctx> {
        if let Some(g) = self.exc_class {
            return g;
        }
        let i32t = self.ctx.i32_type();
        let g = self.module.add_global(i32t, None, "pleon_rt_exc_class");
        g.set_alignment(align_of::<u32>() as u32);
        self.exc_class = Some(g);
        g
    }

    fn slow_ran(&mut self) -> GlobalValue<'ctx> {
        if let Some(g) = self.slow_ran {
            return g;
        }
        let g = (self.module).add_global(self.ctx.i8_type(), None, "pleon_rt_slow_ran");
        // Not default visibility: that makes every access go through the GOT.
        g.set_visibility(GlobalVisibility::Hidden);
        self.slow_ran = Some(g);
        g
    }

    fn holes(&mut self) -> GlobalValue<'ctx> {
        if let Some(g) = self.holes {
            return g;
        }
        let g = (self.module).add_global(self.ctx.i8_type(), None, "pleon_rt_holes");
        // Not default visibility: that makes every access go through the GOT.
        g.set_visibility(GlobalVisibility::Hidden);
        self.holes = Some(g);
        g
    }

    fn define_message_overrides(&mut self, overrides: Option<&MessageOverrides>) {
        let ptr = self.ptr().into_pointer_type();
        let fn_ty = ptr.fn_type(&[ptr.into()], false);
        let tables = [
            ("pleon_exc_to_s", overrides.map(|o| &o.to_s)),
            ("pleon_exc_message", overrides.map(|o| &o.message)),
        ];
        for (name, entries) in tables {
            let init = match entries {
                Some(entries) => {
                    let entries: Vec<_> = (entries.iter())
                        .map(|e| match e {
                            Some(sym) => (self.module.get_function(sym))
                                .unwrap_or_else(|| {
                                    self.module
                                        .add_function(sym, fn_ty, Some(Linkage::External))
                                })
                                .as_global_value()
                                .as_pointer_value(),
                            None => ptr.const_null(),
                        })
                        .collect();
                    let table = self.module.add_global(
                        ptr.array_type(entries.len() as u32),
                        None,
                        &format!("{name}.table"),
                    );
                    table.set_initializer(&ptr.const_array(&entries));
                    table.set_constant(true);
                    table.set_linkage(Linkage::Internal);
                    table.as_pointer_value()
                }
                None => ptr.const_null(),
            };
            let g = self.module.add_global(ptr, None, name);
            g.set_initializer(&init);
            g.set_constant(true);
        }
    }

    fn define_exc_kinds(&mut self, program: &Program) {
        let i8t = self.ctx.i8_type();
        let flag = self.module.add_global(i8t, None, "pleon_rescue");
        flag.set_initializer(&i8t.const_int(u64::from(program.shared.rescue), false));
        flag.set_constant(true);
        let i64t = self.ctx.i64_type();
        let ptr = self.ptr();
        let ty = self
            .ctx
            .struct_type(&[i64t.into(), i64t.into(), ptr], false);
        let null = ptr.into_pointer_type().const_null();
        let entries: Vec<_> = (0..pleon_abi::EXC_KINDS.len())
            .map(|k| match program.exc_kinds.get(k) {
                Some(e) => {
                    let class = self.class(&e.pointers).as_pointer_value();
                    let id = i64t.const_int(u64::from(e.class_id), false);
                    let size = i64t.const_int(u64::from(e.size), false);
                    ty.const_named_struct(&[id.into(), size.into(), class.into()])
                }
                None => ty.const_named_struct(&[
                    i64t.const_zero().into(),
                    i64t.const_zero().into(),
                    null.into(),
                ]),
            })
            .collect();
        let init = ty.const_array(&entries);
        let table = self
            .module
            .add_global(init.get_type(), None, "pleon_exc_kinds");
        table.set_initializer(&init);
        table.set_constant(true);
    }

    // Not allocated at startup: a static object needs no root of its own,
    // and the collector traces each through `pleon_statics`.
    fn define_metas(&mut self, metas: &[Meta]) {
        let i32t = self.ctx.i32_type();
        let i64t = self.ctx.i64_type();
        let ptr = self.ptr().into_pointer_type();
        let objects: Vec<_> = metas
            .iter()
            .map(|m| {
                let slots = (m.size as usize - size_of::<pleon_abi::Header>()) / 8;
                let class = self.class(&m.pointers).as_pointer_value();
                let fields: [BasicValueEnum; 4] = [
                    i32t.const_int(u64::from(m.class_id), false).into(),
                    i32t.const_int(u64::from(pleon_abi::FLAG_STATIC), false)
                        .into(),
                    class.into(),
                    i64t.array_type(slots as u32).const_zero().into(),
                ];
                let init = self.ctx.const_struct(&fields, false);
                let g = self
                    .module
                    .add_global(init.get_type(), None, &meta_symbol(&m.class));
                g.set_initializer(&init);
                g.set_alignment(align_of::<u64>() as u32);
                g.as_pointer_value()
            })
            .collect();
        let init = ptr.const_array(&objects);
        let table = self
            .module
            .add_global(init.get_type(), None, "pleon_statics");
        table.set_initializer(&init);
        table.set_constant(true);
        let count = self.module.add_global(i64t, None, "pleon_static_count");
        count.set_initializer(&i64t.const_int(metas.len() as u64, false));
        count.set_constant(true);
    }

    fn meta(&mut self, class: &str, size: u32) -> PointerValue<'ctx> {
        let name = meta_symbol(class);
        let g = (self.module.get_global(&name)).unwrap_or_else(|| {
            let bytes = self.ctx.i8_type().array_type(size);
            let g = self.module.add_global(bytes, None, &name);
            g.set_alignment(align_of::<u64>() as u32);
            g
        });
        g.as_pointer_value()
    }

    fn gc_top(&mut self) -> GlobalValue<'ctx> {
        if let Some(g) = self.gc_top {
            return g;
        }
        let g = self.module.add_global(self.ptr(), None, "pleon_gc_top");
        g.set_visibility(GlobalVisibility::Hidden);
        self.gc_top = Some(g);
        g
    }

    fn overflow_fn(&mut self, op: OverflowOp) -> Result<FunctionValue<'ctx>, String> {
        if let Some(f) = self.overflow_fns[op as usize] {
            return Ok(f);
        }
        let i64t = self.ctx.i64_type();
        let name = op.intrinsic();
        let f = Intrinsic::find(name)
            .and_then(|i| i.get_declaration(&self.module, &[i64t.into()]))
            .ok_or_else(|| format!("missing intrinsic {name}"))?;
        self.overflow_fns[op as usize] = Some(f);
        Ok(f)
    }

    fn float_fn(&mut self, op: FUn, name: &str) -> Result<FunctionValue<'ctx>, String> {
        if let Some(f) = self.float_fns[op as usize] {
            return Ok(f);
        }
        let f = self.float_decl(name, 1)?;
        self.float_fns[op as usize] = Some(f);
        Ok(f)
    }

    fn float_bin_fn(&mut self, op: FOp, name: &str) -> Result<FunctionValue<'ctx>, String> {
        let slot = op as usize - FOp::Pow as usize;
        if let Some(f) = self.float_bin_fns[slot] {
            return Ok(f);
        }
        let f = self.float_decl(name, 2)?;
        self.float_bin_fns[slot] = Some(f);
        Ok(f)
    }

    // Not only intrinsics: libm has functions LLVM has none for, such as `cbrt`.
    fn float_decl(&self, name: &str, arity: usize) -> Result<FunctionValue<'ctx>, String> {
        let f64t = self.ctx.f64_type();
        if name.starts_with("llvm.") {
            return Intrinsic::find(name)
                .and_then(|i| i.get_declaration(&self.module, &[f64t.into()]))
                .ok_or_else(|| format!("missing intrinsic {name}"));
        }
        if let Some(f) = self.module.get_function(name) {
            return Ok(f);
        }
        let params = [f64t.into(); 2];
        let f = self
            .module
            .add_function(name, f64t.fn_type(&params[..arity], false), None);
        // Not `errnomem: write`, which LLVM infers for libm: nothing reads
        // errno, and it would keep the call from hoisting or merging.
        for attr in ["nounwind", "willreturn", "nofree", "nosync", "speculatable"] {
            let kind = Attribute::get_named_enum_kind_id(attr);
            f.add_attribute(
                AttributeLoc::Function,
                self.ctx.create_enum_attribute(kind, 0),
            );
        }
        f.add_attribute(
            AttributeLoc::Function,
            self.ctx
                .create_enum_attribute(self.memory_kind, MEMORY_NONE),
        );
        Ok(f)
    }

    fn argv_load(&mut self) -> ArgvLoad<'ctx> {
        if let Some(a) = self.argv {
            return a;
        }
        let global = (self.module)
            .get_global("pleon_argv")
            .unwrap_or_else(|| self.module.add_global(self.ptr(), None, "pleon_argv"));
        let a = ArgvLoad {
            global,
            array: self.array_ptr,
        };
        self.argv = Some(a);
        a
    }

    fn array_ptr_meta(ctx: &'ctx Context) -> ArrayPtr<'ctx> {
        let i64t = ctx.i64_type();
        let size = size_of::<RArray>() as u64;
        ArrayPtr {
            nonnull: ctx.get_kind_id("nonnull"),
            align: (
                ctx.get_kind_id("align"),
                ctx.metadata_node(&[i64t.const_int(8, false).into()]),
            ),
            deref: (
                ctx.get_kind_id("dereferenceable"),
                ctx.metadata_node(&[i64t.const_int(size, false).into()]),
            ),
        }
    }

    fn ptr(&self) -> BasicTypeEnum<'ctx> {
        self.ctx.ptr_type(AddressSpace::default()).into()
    }

    fn ty(&self, repr: Repr) -> Option<BasicTypeEnum<'ctx>> {
        Some(match repr {
            Repr::I64 | Repr::Tagged => self.ctx.i64_type().into(),
            Repr::F64 => self.ctx.f64_type().into(),
            Repr::I8 => self.ctx.i8_type().into(),
            Repr::Ptr | Repr::Raw => self.ptr(),
            Repr::None => return None,
            // Not a named type: literal structs of the same fields are one type,
            // so units agree without sharing declarations.
            Repr::Tuple(t) => {
                let fields: SmallVec<[BasicTypeEnum<'ctx>; 4]> =
                    t.fields().iter().filter_map(|&r| self.ty(r)).collect();
                self.ctx.struct_type(&fields, false).into()
            }
        })
    }

    fn fn_type(&self, params: &[Repr], ret: Option<Repr>) -> inkwell::types::FunctionType<'ctx> {
        let params: Vec<BasicMetadataTypeEnum> = params
            .iter()
            .filter_map(|&r| self.ty(r).map(Into::into))
            .collect();
        match ret.and_then(|r| self.ty(r)) {
            Some(t) => t.fn_type(&params, false),
            None => self.ctx.void_type().fn_type(&params, false),
        }
    }

    // Not a call to the runtime per evaluation: MIR wraps a literal in
    // `StrLit` wherever a new object is observable.
    fn string(&mut self, val: &[u8], binary: bool) -> GlobalValue<'ctx> {
        let key = (val.into(), binary);
        if let Some(&g) = self.strings.get(&key) {
            return g;
        }
        let g = self.static_string(val, CLASS_STRING, "", binary);
        self.read_only(g, align_of::<RString>() as u32);
        self.strings.insert(key, g);
        g
    }

    // Not private: every unit names a symbol by the same global, and the
    // linker keeps one, so equal symbols share an address.
    fn symbol(&mut self, name: &[u8]) -> GlobalValue<'ctx> {
        if let Some(g) = self.symbols.get(name) {
            return *g;
        }
        let symbol = format!("_PLEONsym.{}", escape(&String::from_utf8_lossy(name)));
        let g = self.static_string(name, CLASS_SYMBOL, &symbol, false);
        g.set_constant(true);
        g.set_linkage(Linkage::LinkOnceODR);
        g.set_alignment(align_of::<RString>() as u32);
        self.symbols.insert(name.into(), g);
        g
    }

    // Not shared between units: a constant belongs to the file that assigns it.
    fn constant_slot(&mut self, name: &std::sync::Arc<str>) -> GlobalValue<'ctx> {
        if let Some(&g) = self.const_slots.get(name) {
            return g;
        }
        let symbol = format!("_PLEONconst.{}", escape(name));
        let ptr = self.ctx.ptr_type(AddressSpace::default());
        let g = self.module.add_global(ptr, None, &symbol);
        g.set_initializer(&ptr.const_null());
        g.set_linkage(Linkage::Internal);
        self.const_slots.insert(name.clone(), g);
        g
    }

    // Not defined here: the glue defines every global once and lists it for
    // the collector, so units only refer to it.
    fn gvar_slot(&mut self, name: &std::sync::Arc<str>) -> GlobalValue<'ctx> {
        if let Some(&g) = self.gvar_slots.get(name) {
            return g;
        }
        let g = self
            .module
            .add_global(self.ctx.i64_type(), None, &gvar_symbol(name));
        g.set_visibility(GlobalVisibility::Hidden);
        g.set_alignment(align_of::<u64>() as u32);
        self.gvar_slots.insert(name.clone(), g);
        g
    }

    fn define_gvars(&mut self, names: &[std::sync::Arc<str>]) {
        let i64t = self.ctx.i64_type();
        let slots: Vec<_> = (names.iter())
            .map(|n| {
                let g = self.gvar_slot(n);
                g.set_initializer(&i64t.const_zero());
                g.as_pointer_value()
            })
            .collect();
        let init = self
            .ctx
            .ptr_type(AddressSpace::default())
            .const_array(&slots);
        let table = self.module.add_global(init.get_type(), None, "pleon_gvars");
        table.set_initializer(&init);
        table.set_constant(true);
        let count = self.module.add_global(i64t, None, "pleon_gvar_count");
        count.set_initializer(&i64t.const_int(names.len() as u64, false));
        count.set_constant(true);
    }

    fn define_symbols(&mut self, names: &[Box<[u8]>]) {
        let syms: Vec<_> = (names.iter())
            .map(|n| self.symbol(n).as_pointer_value())
            .collect();
        let init = (self.ctx.ptr_type(AddressSpace::default())).const_array(&syms);
        let table = self.module.add_global(init.get_type(), None, "pleon_syms");
        table.set_initializer(&init);
        table.set_constant(true);
        let i64t = self.ctx.i64_type();
        let count = self.module.add_global(i64t, None, "pleon_sym_count");
        count.set_initializer(&i64t.const_int(names.len() as u64, false));
        count.set_constant(true);
    }

    fn static_string(
        &mut self,
        val: &[u8],
        class_id: u32,
        name: &str,
        binary: bool,
    ) -> GlobalValue<'ctx> {
        let bytes = self.ctx.const_string(val, false);
        let bytes_g = self.module.add_global(bytes.get_type(), None, "");
        bytes_g.set_initializer(&bytes);
        self.read_only(bytes_g, 1);

        let mut flags = FLAG_STATIC | FLAG_FROZEN;
        if val.is_ascii() {
            flags |= FLAG_ASCII;
        }
        if binary {
            flags |= FLAG_BINARY;
        }
        let mut obj = [0u8; size_of::<RString>()];
        let header = offset_of!(RString, header);
        let put = |obj: &mut [u8], at: usize, b: &[u8]| obj[at..at + b.len()].copy_from_slice(b);
        put(
            &mut obj,
            header + offset_of!(Header, class_id),
            &class_id.to_ne_bytes(),
        );
        put(
            &mut obj,
            header + offset_of!(Header, flags),
            &flags.to_ne_bytes(),
        );
        put(
            &mut obj,
            header + offset_of!(Header, class),
            &pleon_abi::string_hash(val).to_ne_bytes(),
        );
        put(&mut obj, offset_of!(RString, len), &val.len().to_ne_bytes());
        // Not a named struct type: a packed byte image with the pointer
        // spliced in keeps the layout tied to the runtime's `offset_of!`.
        let at = offset_of!(RString, ptr);
        let end = at + size_of::<*const u8>();
        let raw = |b: &[u8]| self.ctx.const_string(b, false);
        let fields: [BasicValueEnum; 3] = [
            raw(&obj[..at]).into(),
            bytes_g.as_pointer_value().into(),
            raw(&obj[end..]).into(),
        ];
        let init = self.ctx.const_struct(&fields, true);
        let g = self.module.add_global(init.get_type(), None, name);
        g.set_initializer(&init);
        g
    }

    fn c_string(&mut self, s: &std::sync::Arc<str>) -> PointerValue<'ctx> {
        if let Some(g) = self.c_strings.get(s) {
            return g.as_pointer_value();
        }
        let init = self.ctx.const_string(s.as_bytes(), true);
        let g = self.module.add_global(init.get_type(), None, "");
        g.set_initializer(&init);
        self.read_only(g, 1);
        self.c_strings.insert(std::sync::Arc::clone(s), g);
        g.as_pointer_value()
    }

    fn site(&mut self, site: &Site) -> GlobalValue<'ctx> {
        let init = self.site_init(site.frames.iter(), site.note.as_deref());
        let g = self.module.add_global(init.get_type(), None, "");
        g.set_initializer(&init);
        self.read_only(g, align_of::<u64>() as u32);
        g
    }

    fn site_init<'s>(
        &mut self,
        frames: impl Iterator<Item = &'s mir::SiteFrame>,
        note: Option<&str>,
    ) -> inkwell::values::StructValue<'ctx> {
        let ptr = self.ptr().into_pointer_type();
        let i64t = self.ctx.i64_type();
        let frame_ty = self
            .ctx
            .struct_type(&[ptr.into(), ptr.into(), i64t.into()], false);
        let frames: Vec<_> = frames
            .map(|f| {
                let fields: [BasicValueEnum; 3] = [
                    self.c_string(&f.file).into(),
                    self.c_string(&f.label).into(),
                    i64t.const_int(u64::from(f.line), false).into(),
                ];
                frame_ty.const_named_struct(&fields)
            })
            .collect();
        let note = match note {
            Some(n) => self.c_string(&std::sync::Arc::from(n)),
            None => ptr.const_null(),
        };
        let fields: [BasicValueEnum; 3] = [
            i64t.const_int(frames.len() as u64, false).into(),
            note.into(),
            frame_ty.const_array(&frames).into(),
        ];
        self.ctx.const_struct(&fields, false)
    }

    fn define_class_names(&mut self, names: &[std::sync::Arc<str>], sizes: &[u32]) {
        let ptr = self.ptr().into_pointer_type();
        let strings: Vec<_> = names.iter().map(|n| self.c_string(n)).collect();
        let init = ptr.const_array(&strings);
        let table = self
            .module
            .add_global(init.get_type(), None, "pleon_class_names");
        table.set_initializer(&init);
        table.set_constant(true);
        let i64t = self.ctx.i64_type();
        let count = self.module.add_global(i64t, None, "pleon_class_count");
        count.set_initializer(&i64t.const_int(names.len() as u64, false));
        count.set_constant(true);
        let i32t = self.ctx.i32_type();
        let sizes: Vec<_> = sizes
            .iter()
            .map(|&n| i32t.const_int(u64::from(n), false))
            .collect();
        let init = i32t.const_array(&sizes);
        let table = self
            .module
            .add_global(init.get_type(), None, "pleon_class_sizes");
        table.set_initializer(&init);
        table.set_constant(true);
    }

    // Not one per class: classes with the same pointer slots share a descriptor.
    fn class(&mut self, pointers: &std::sync::Arc<[u32]>) -> GlobalValue<'ctx> {
        if let Some(&g) = self.classes.get(pointers) {
            return g;
        }
        let i32t = self.ctx.i32_type();
        let words: Vec<_> = std::iter::once(pointers.len() as u32)
            .chain(pointers.iter().copied())
            .map(|w| i32t.const_int(u64::from(w), false))
            .collect();
        let init = i32t.const_array(&words);
        let g = self.module.add_global(init.get_type(), None, "");
        g.set_initializer(&init);
        self.read_only(g, align_of::<u32>() as u32);
        self.classes.insert(std::sync::Arc::clone(pointers), g);
        g
    }

    // `[pointer count, pointer slots..., element count, kinds...]`: the
    // collector reads the head like any class's.
    fn shape(&mut self, kinds: &std::sync::Arc<[u32]>) -> GlobalValue<'ctx> {
        if let Some(&g) = self.shapes.get(kinds) {
            return g;
        }
        let i32t = self.ctx.i32_type();
        let pointers: Vec<u32> = (0..kinds.len() as u32)
            .filter(|&i| pleon_abi::holds_objects(kinds[i as usize]))
            .collect();
        let words: Vec<_> = std::iter::once(pointers.len() as u32)
            .chain(pointers)
            .chain(std::iter::once(kinds.len() as u32))
            .chain(kinds.iter().copied())
            .map(|w| i32t.const_int(u64::from(w), false))
            .collect();
        let init = i32t.const_array(&words);
        let g = self.module.add_global(init.get_type(), None, "");
        g.set_initializer(&init);
        self.read_only(g, align_of::<u32>() as u32);
        self.shapes.insert(std::sync::Arc::clone(kinds), g);
        g
    }

    fn read_only(&self, g: GlobalValue<'ctx>, align: u32) {
        g.set_constant(true);
        g.set_linkage(Linkage::Private);
        g.set_unnamed_addr(true);
        g.set_alignment(align);
    }

    fn runtime(&mut self, rf: RuntimeFn) -> FunctionValue<'ctx> {
        if let Some(f) = self.runtime_fns[rf as usize] {
            return f;
        }
        let mut params: SmallVec<[Repr; 6]> = rf.params().iter().copied().collect();
        if rf.takes_site() {
            params.extend([Repr::Raw, Repr::Raw]);
        }
        let f = (self.module).add_function(rf.symbol(), self.fn_type(&params, rf.ret()), None);
        for (i, _) in rf
            .params()
            .iter()
            .enumerate()
            .filter(|&(_, &r)| r == Repr::I8)
        {
            self.add_zeroext(f, i as u32);
        }
        // Not unwinding: raising exits the process, and a Rust panic aborts at
        // the `extern "C"` boundary.
        self.add_attr(f, "nounwind");
        // Not `noreturn` with a `rescue`: raises return to the handler.
        if rf.noreturn() {
            if !self.rescue {
                self.add_attr(f, "noreturn");
            }
            self.add_attr(f, "cold");
        }
        if rf.exits() {
            self.add_attr(f, "noreturn");
            self.add_attr(f, "cold");
        }
        // Not `willreturn` for inaccessible memory: the overflow exit lives there.
        let (memory, returns, speculatable) = match rf.effects() {
            Effects::Pure => (Some(MEMORY_NONE), true, true),
            Effects::ReadOnly => (Some(MEMORY_READ), true, false),
            Effects::ArgWrite => (Some(MEMORY_ARG_WRITE), true, false),
            Effects::Output => (Some(MEMORY_OUTPUT), false, false),
            Effects::OutputStr => (Some(MEMORY_OUTPUT_STR), false, false),
            Effects::BufWrite => (Some(MEMORY_BUF_WRITE), false, false),
            Effects::ReadAlloc => (Some(MEMORY_READ | INACCESSIBLE_MEM_READWRITE), false, false),
            Effects::Any => (None, false, false),
        };
        if let Some(memory) = memory {
            f.add_attribute(
                AttributeLoc::Function,
                self.ctx.create_enum_attribute(self.memory_kind, memory),
            );
        }
        if returns {
            self.add_attr(f, "willreturn");
        }
        if speculatable {
            self.add_attr(f, "speculatable");
        }
        if rf.ret().is_some() {
            self.add_value_attr(f, AttributeLoc::Return, "noundef", 0);
        }
        for i in 0..rf.params().len() as u32 {
            self.add_value_attr(f, AttributeLoc::Param(i), "noundef", 0);
        }
        for &i in rf.nonnull_params() {
            self.add_value_attr(f, AttributeLoc::Param(i), "nonnull", 0);
        }
        if rf.takes_site() {
            let site = rf.params().len() as u32;
            self.add_value_attr(f, AttributeLoc::Param(site), "noundef", 0);
            self.add_value_attr(f, AttributeLoc::Param(site), "nonnull", 0);
            self.add_value_attr(f, AttributeLoc::Param(site + 1), "noundef", 0);
            self.add_value_attr(f, AttributeLoc::Param(site + 1), "nonnull", 0);
        }
        if rf.effects() == Effects::OutputStr {
            self.add_value_attr(f, AttributeLoc::Param(0), "readonly", 0);
            self.add_value_attr(f, AttributeLoc::Param(0), "captures", 0);
        }
        if rf.effects() == Effects::BufWrite {
            self.add_value_attr(f, AttributeLoc::Param(0), "captures", 0);
        }
        // Not `memory` or `nofree`: it writes through both and may realloc.
        if rf == RuntimeFn::ArraySplice {
            for i in [0, 3] {
                self.add_value_attr(f, AttributeLoc::Param(i), "captures", 0);
            }
        }
        if rf.returns_array() {
            self.add_value_attr(f, AttributeLoc::Return, "nonnull", 0);
            self.add_value_attr(f, AttributeLoc::Return, "align", 8);
            let size = size_of::<RArray>() as u64;
            self.add_value_attr(f, AttributeLoc::Return, "dereferenceable", size);
        }
        if rf.returns_slot() {
            self.add_value_attr(f, AttributeLoc::Return, "nonnull", 0);
            self.add_value_attr(f, AttributeLoc::Return, "align", 8);
            self.add_value_attr(f, AttributeLoc::Return, "dereferenceable", 8);
            for i in 1..rf.params().len() as u32 {
                self.add_value_attr(f, AttributeLoc::Param(i), "noundef", 0);
            }
        }
        if rf.returns_nonnull() {
            self.add_value_attr(f, AttributeLoc::Return, "nonnull", 0);
        }
        if rf == RuntimeFn::StrAt {
            self.add_value_attr(
                f,
                AttributeLoc::Return,
                "align",
                align_of::<RString>() as u64,
            );
            let size = size_of::<RString>() as u64;
            self.add_value_attr(f, AttributeLoc::Return, "dereferenceable_or_null", size);
        }
        if rf.fresh() {
            self.add_value_attr(f, AttributeLoc::Return, "noalias", 0);
            self.add_value_attr(f, AttributeLoc::Return, "nonnull", 0);
        }
        // Not `uninitialized` or `zeroed`: the runtime writes the header,
        // which LLVM must not assume.
        if rf.allocates() {
            self.add_value_attr(f, AttributeLoc::Function, "allockind", ALLOC_KIND_ALLOC);
            let family = self.ctx.create_string_attribute("alloc-family", "pleon_gc");
            f.add_attribute(AttributeLoc::Function, family);
            if rf == RuntimeFn::Alloc {
                self.add_value_attr(f, AttributeLoc::Function, "allocsize", ALLOC_SIZE_ARG0_ONLY);
            }
            self.add_value_attr(f, AttributeLoc::Return, "align", ALLOC_ALIGN);
        }
        let f = if rf.cold_preserving() {
            self.preserving(f)
        } else {
            f
        };
        self.runtime_fns[rf as usize] = Some(f);
        f
    }

    // Not a direct C call: it clobbers x9-x15, so values live across even a
    // cold store slow path need callee-saved registers, and the allocator
    // spills them in the hot path.
    fn preserving(&mut self, target: FunctionValue<'ctx>) -> FunctionValue<'ctx> {
        let name = format!("{}$pm", target.get_name().to_str().unwrap_or("rt"));
        let w = self.module.add_function(
            &name,
            target.get_type(),
            Some(inkwell::module::Linkage::Internal),
        );
        w.set_call_conventions(PRESERVE_MOST_CC);
        let locs = std::iter::once(AttributeLoc::Function)
            .chain(std::iter::once(AttributeLoc::Return))
            .chain((0..target.count_params()).map(AttributeLoc::Param));
        for loc in locs {
            for a in target.attributes(loc) {
                w.add_attribute(loc, a);
            }
        }
        self.add_attr(w, "noinline");
        self.add_attr(w, "cold");
        let bd = self.ctx.create_builder();
        bd.position_at_end(self.ctx.append_basic_block(w, ""));
        let args: SmallVec<[BasicMetadataValueEnum<'ctx>; 6]> =
            w.get_param_iter().map(Into::into).collect();
        let call = bd.build_call(target, &args, "").expect("a wrapper call");
        match call.try_as_basic_value().basic() {
            Some(v) => bd.build_return(Some(&v)),
            None => bd.build_return(None),
        }
        .expect("a wrapper return");
        w
    }

    fn add_value_attr(&self, f: FunctionValue<'ctx>, loc: AttributeLoc, name: &str, value: u64) {
        let kind = Attribute::get_named_enum_kind_id(name);
        f.add_attribute(loc, self.ctx.create_enum_attribute(kind, value));
    }

    fn add_zeroext(&self, f: FunctionValue<'ctx>, param: u32) {
        let kind = Attribute::get_named_enum_kind_id("zeroext");
        f.add_attribute(
            AttributeLoc::Param(param),
            self.ctx.create_enum_attribute(kind, 0),
        );
    }

    // Not left to the target: x86-64 omits frame pointers by default, and
    // backtraces walk them. Probes too: a frame larger than a page would
    // otherwise step over a Fiber stack's one-page guard.
    fn keep_frame_pointer(&self, f: FunctionValue<'ctx>) {
        f.add_attribute(
            AttributeLoc::Function,
            self.ctx
                .create_string_attribute("frame-pointer", "non-leaf"),
        );
        f.add_attribute(
            AttributeLoc::Function,
            self.ctx
                .create_string_attribute("probe-stack", "inline-asm"),
        );
    }

    fn add_attr(&self, f: FunctionValue<'ctx>, name: &str) {
        let kind = Attribute::get_named_enum_kind_id(name);
        f.add_attribute(
            AttributeLoc::Function,
            self.ctx.create_enum_attribute(kind, 0),
        );
    }

    fn declare(
        &mut self,
        f: &Function,
        exported: &FxHashSet<String>,
    ) -> Result<FunctionValue<'ctx>, String> {
        if is_reserved(&f.name) || self.module.get_function(&f.name).is_some() {
            return Err(format!("symbol {} is reserved or declared twice", f.name));
        }
        let params: SmallVec<[Repr; 4]> = f.params().iter().map(|&p| f.repr(p)).collect();
        // Not checked in emit_glue: it only sees the symbol, and calls it as `fn()`.
        if f.name.starts_with(UNIT_PREFIX)
            && (params.iter().any(|&r| r != Repr::None) || f.ret.is_some_and(|r| r != Repr::None))
        {
            return Err(format!(
                "unit initializer {} must take and return nothing",
                f.name
            ));
        }
        let func = self
            .module
            .add_function(&f.name, self.fn_type(&params, f.ret), None);
        // Not inferable for a callee in another unit.
        func.add_attribute(AttributeLoc::Function, self.nounwind);
        if f.external {
            return Ok(func);
        }
        for i in 0..func.count_params() {
            self.add_value_attr(func, AttributeLoc::Param(i), "noundef", 0);
        }
        if let Some(bytes) = f.closure_bytes {
            self.add_value_attr(func, AttributeLoc::Param(0), "nonnull", 0);
            self.add_value_attr(func, AttributeLoc::Param(0), "align", 8);
            self.add_value_attr(
                func,
                AttributeLoc::Param(0),
                "dereferenceable",
                u64::from(bytes),
            );
        }
        if let Some(i) = f.block_arg {
            let i = AttributeLoc::Param(i as u32);
            self.add_value_attr(func, i, "noundef", 0);
            self.add_value_attr(func, i, "nonnull", 0);
            self.add_value_attr(func, i, "align", 8);
            self.add_value_attr(
                func,
                i,
                "dereferenceable",
                u64::from(crate::mir::CLOSURE_FN) + 8,
            );
        }
        // Not external by default: calls are by FuncId within the unit, and
        // only the glue and units that call it reach in.
        if !f.name.starts_with(UNIT_PREFIX) && !exported.contains(&f.name) {
            func.set_linkage(Linkage::Internal);
        }
        if f.body {
            for attr in ["cold", "noinline", "minsize"] {
                self.add_value_attr(func, AttributeLoc::Function, attr, 0);
            }
        }
        if f.cont {
            let attrs: &[&str] = match f.cont_loop {
                true => &["cold", "noinline"],
                false => &["cold", "noinline", "optnone"],
            };
            for attr in attrs {
                self.add_value_attr(func, AttributeLoc::Function, attr, 0);
            }
        }
        if f.optsize {
            self.add_value_attr(func, AttributeLoc::Function, "optsize", 0);
        }
        // Not `willreturn`: a pure body that never ends must still not be dropped.
        if f.pure {
            for attr in ["nofree", "nosync"] {
                self.add_value_attr(func, AttributeLoc::Function, attr, 0);
            }
            func.add_attribute(
                AttributeLoc::Function,
                self.ctx
                    .create_enum_attribute(self.memory_kind, MEMORY_NONE),
            );
        }
        if f.always_inline {
            self.add_value_attr(func, AttributeLoc::Function, "alwaysinline", 0);
        }
        if f.never_inline {
            self.add_value_attr(func, AttributeLoc::Function, "noinline", 0);
        }
        self.keep_frame_pointer(func);
        // Not one shared .text on ELF: `--gc-sections` can only drop whole
        // sections. Mach-O dead-strips per symbol already.
        if !cfg!(target_os = "macos") {
            func.set_section(Some(&format!(".text.{}", f.name)));
        }
        Ok(func)
    }

    fn optimize(&mut self, optimize: bool, funcs: Option<&[Function]>) -> Result<(), String> {
        self.module.verify().map_err(err)?;
        if optimize {
            self.module
                .run_passes("default<O3>", self.machine, PassBuilderOptions::create())
                .map_err(err)?;
            // Not reused after O3: GlobalDCE erases strings nothing reads,
            // and the sites built below would point at freed globals.
            self.c_strings.clear();
        }
        if let Some(funcs) = funcs {
            self.label_calls(funcs)?;
        }
        // SAFETY: the module is owned and no builder is positioned in it.
        unsafe { llvm_sys::debuginfo::LLVMStripModuleDebugInfo(self.module.as_mut_ptr()) };
        self.di = None;
        Ok(())
    }

    fn write(self, kind: Artifact, out: &Path) -> Result<(), String> {
        match kind {
            Artifact::Object => self
                .machine
                .write_to_file(&self.module, FileType::Object, out)
                .map_err(err),
            Artifact::Ir => self.module.print_to_file(out).map_err(err),
        }
    }
}

// Not 1:1: a raise is rare next to the calls each check follows.
const EXC_WEIGHT: u64 = 2000;
const PRESERVE_MOST_CC: u32 = 14;

fn fixnum_shl_max(c: i64) -> u64 {
    let bits = 64 - (c ^ (c >> 63)).leading_zeros();
    62u64.saturating_sub(u64::from(bits))
}

struct FnCx<'u, 'ctx, 'm> {
    unit: &'u mut Unit<'ctx, 'm>,
    index: usize,
    f: &'u Function,
    funcs: &'u [Function],
    func: FunctionValue<'ctx>,
    fns: &'u [FunctionValue<'ctx>],
    scope: Option<DISubprogram<'ctx>>,
    blocks: Vec<Option<(BasicBlock<'ctx>, SmallVec<[PhiValue<'ctx>; 2]>)>>,
    values: Vec<Option<BasicValueEnum<'ctx>>>,
    slots: Vec<Option<u32>>,
    frame_slots: u32,
    frame: Option<(PointerValue<'ctx>, StructType<'ctx>)>,
    prev_top: Option<PointerValue<'ctx>>,
    deferred_roots: Vec<ValueSet>,
    unlinked: Vec<bool>,
    at: usize,
    sites: Vec<Option<GlobalValue<'ctx>>>,
    // Values that hold `ExcPending`, so branches on them are unlikely.
    exc_conds: FxHashSet<Value>,
    preds: Vec<u8>,
    live: OnceCell<FastLive>,
    hot_ovf: bool,
    idx: usize,
    last_read: RefCell<Option<(usize, FxHashMap<u32, usize>)>>,
    remat: FxHashMap<u32, Remat<'ctx>>,
    swap: Option<(BasicValueEnum<'ctx>, BasicValueEnum<'ctx>)>,
}

struct Remat<'ctx> {
    of: IntValue<'ctx>,
    lhs: IntValue<'ctx>,
    rhs: IntValue<'ctx>,
    sub: bool,
    at: Option<DILocation<'ctx>>,
}

impl<'u, 'ctx, 'm> FnCx<'u, 'ctx, 'm> {
    fn new(
        unit: &'u mut Unit<'ctx, 'm>,
        index: usize,
        funcs: &'u [Function],
        func: FunctionValue<'ctx>,
        fns: &'u [FunctionValue<'ctx>],
    ) -> Self {
        let f = &funcs[index];
        let hot_ovf = unit.release
            && !f.cont
            && (f.blocks.iter().flat_map(|b| &b.insts))
                .any(|i| matches!(i, Inst::IAddOvf { .. } | Inst::ISubOvf { .. }));
        FnCx {
            unit,
            index,
            f,
            funcs,
            func,
            fns,
            scope: None,
            blocks: vec![None; f.blocks.len()],
            values: vec![None; f.value_reprs.len()],
            slots: Vec::new(),
            frame_slots: 0,
            deferred_roots: Vec::new(),
            frame: None,
            prev_top: None,
            unlinked: vec![false; f.blocks.len()],
            at: 0,
            sites: vec![None; f.sites.len()],
            exc_conds: FxHashSet::default(),
            // Not counted elsewhere: only a hot overflow check rebuilds an operand.
            preds: if hot_ovf { pred_counts(f) } else { Vec::new() },
            live: OnceCell::new(),
            hot_ovf,
            idx: 0,
            last_read: RefCell::new(None),
            remat: FxHashMap::default(),
            swap: None,
        }
    }

    fn b(&self) -> &Builder<'ctx> {
        &self.unit.builder
    }

    fn has_value(&self, v: Value) -> bool {
        self.unit.ty(self.f.repr(v)).is_some()
    }

    fn get(&self, v: Value) -> Result<BasicValueEnum<'ctx>, String> {
        let got = (self.values.get(v.0 as usize).copied().flatten())
            .ok_or_else(|| format!("{v} used before definition"))?;
        Ok(match self.swap {
            Some((old, new)) if got == old => new,
            _ => got,
        })
    }

    fn int(&self, v: Value) -> Result<IntValue<'ctx>, String> {
        Ok(self.get(v)?.into_int_value())
    }

    fn nuw(&self, dst: Value, v: IntValue<'ctx>) -> Result<(), String> {
        if let Some(i) = v.as_instruction().filter(|_| self.f.nuw.contains(&dst)) {
            i.set_no_unsigned_wrap_flag(true)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn set(&mut self, dst: Value, v: impl Into<BasicValueEnum<'ctx>>) {
        self.values[dst.0 as usize] = Some(v.into());
    }

    fn block(&mut self, id: BlockId) -> Result<BasicBlock<'ctx>, String> {
        let i = id.0 as usize;
        if let Some((bb, _)) = &self.blocks[i] {
            return Ok(*bb);
        }
        let bb = self.unit.ctx.append_basic_block(self.func, "");
        let here = self.b().get_insert_block();
        self.b().position_at_end(bb);
        let mut phis = SmallVec::new();
        for &p in &self.f.blocks[i].params {
            if let Some(t) = self.unit.ty(self.f.repr(p)) {
                let phi = self.b().build_phi(t, "").map_err(err)?;
                self.set(p, phi.as_basic_value());
                phis.push(phi);
            }
        }
        if let Some(h) = here {
            self.b().position_at_end(h);
        }
        self.blocks[i] = Some((bb, phis));
        Ok(bb)
    }

    fn edge(&mut self, id: BlockId, args: &[Value]) -> Result<BasicBlock<'ctx>, String> {
        let bb = self.block(id)?;
        let mut from = self.b().get_insert_block().ok_or("no insert block")?;
        let mut target = bb;
        if self.unlinked[self.at] && !self.unlinked[id.0 as usize] {
            let link = self.unit.ctx.append_basic_block(self.func, "link");
            self.b().position_at_end(link);
            self.link_frame()?;
            self.root_deferred(id)?;
            self.b().build_unconditional_branch(bb).map_err(err)?;
            self.b().position_at_end(from);
            (from, target) = (link, link);
        }
        let vals = self.values_of(args)?;
        let phis = &self.blocks[id.0 as usize]
            .as_ref()
            .ok_or("missing block")?
            .1;
        for (phi, v) in phis.iter().zip(&vals) {
            phi.add_incoming(&[(v, from)]);
        }
        Ok(target)
    }

    fn values_of(&self, args: &[Value]) -> Result<SmallVec<[BasicValueEnum<'ctx>; 4]>, String> {
        args.iter()
            .filter(|&&a| self.has_value(a))
            .map(|&a| self.get(a))
            .collect()
    }

    fn args(&self, args: &[Value]) -> Result<SmallVec<[BasicMetadataValueEnum<'ctx>; 4]>, String> {
        Ok(self.values_of(args)?.into_iter().map(Into::into).collect())
    }

    // Not every block: unreachable ones are skipped, since only reachable code
    // is checked for dominance.
    fn translate(mut self) -> Result<(), String> {
        if let Some(di) = &mut self.unit.di {
            let sp = di.builder.create_function(
                di.unit.as_debug_info_scope(),
                &self.f.name,
                None,
                di.unit.get_file(),
                0,
                di.ty,
                true,
                true,
                0,
                DIFlags::PUBLIC,
                false,
            );
            self.func.set_subprogram(sp);
            di.scopes.insert(sp.as_mut_ptr() as usize, self.index);
            self.scope = Some(sp);
        }
        self.locate(0);
        let order = self.f.reverse_postorder();
        let entry = self.unit.ctx.append_basic_block(self.func, "b0");
        self.blocks[0] = Some((entry, SmallVec::new()));
        let params: SmallVec<[Value; 4]> = (self.f.params().iter().copied())
            .filter(|&p| self.has_value(p))
            .collect();
        for (p, v) in params.into_iter().zip(self.func.get_params()) {
            self.set(p, v);
        }
        for &i in &order {
            self.block(BlockId(i))?;
        }
        for &i in &order {
            let bb = self.block(BlockId(i))?;
            self.b().position_at_end(bb);
            self.at = i as usize;
            if i == 0 {
                self.push_frame(&order)?;
                self.assume_fixnum_params()?;
            }
            for &p in &self.f.blocks[i as usize].params {
                self.root(p)?;
            }
            self.remat_operand(i)?;
            for (k, inst) in self.f.blocks[i as usize].insts.iter().enumerate() {
                self.idx = k;
                self.inst(inst)?;
                if let Some(d) = inst.dst() {
                    self.root(d)?;
                }
            }
            self.swap = None;
        }
        self.b().unset_current_debug_location();
        Ok(())
    }

    // Not for every Tagged param: only those the `fix$` guard has tested, and a
    // kernel is entered from `fix$` or from itself with them proven fixnums.
    fn assume_fixnum_params(&mut self) -> Result<(), String> {
        if !self.f.pure {
            return Ok(());
        }
        for &p in &self.f.assume_fixnum {
            if self.f.repr(p) != Repr::Tagged {
                continue;
            }
            let word = self.get(p)?.into_int_value();
            self.assume_odd(word)?;
        }
        Ok(())
    }

    fn locate(&self, line: u32) {
        let (Some(di), Some(sp)) = (&self.unit.di, self.scope) else {
            return;
        };
        let at = (di.builder).create_debug_location(
            self.unit.ctx,
            line,
            0,
            sp.as_debug_info_scope(),
            None,
        );
        self.b().set_current_debug_location(at);
    }

    // Not a frame per call site: one per function, zeroed at entry, links
    // every root slot into the collector's chain until the function returns.
    fn push_frame(&mut self, order: &[u32]) -> Result<(), String> {
        let (roots, live_in) = self.f.gc_roots_and_live_in();
        let (slots, n) = self.f.gc_slots(&roots, &live_in, order);
        self.slots = slots;
        self.frame_slots = n;
        if n == 0 {
            return Ok(());
        }
        let ctx = self.unit.ctx;
        let ptr = self.unit.ptr();
        let ty = ctx.struct_type(
            &[ptr, ctx.i64_type().into(), ptr.array_type(n).into()],
            false,
        );
        let top = self.unit.gc_top().as_pointer_value();
        let bd = self.b();
        let frame = bd.build_alloca(ty, "gc_frame").map_err(err)?;
        let prev = bd.build_load(ptr, top, "").map_err(err)?;
        self.frame = Some((frame, ty));
        self.prev_top = Some(prev.into_pointer_value());
        self.unlinked = self.frameless_prefix(order);
        self.deferred_roots = live_in;
        if !self.unlinked[0] {
            self.link_frame()?;
        }
        Ok(())
    }

    fn link_frame(&mut self) -> Result<(), String> {
        let (frame, ty) = self.frame.ok_or("linking a missing frame")?;
        let prev = self.prev_top.ok_or("linking without the previous top")?;
        let ctx = self.unit.ctx;
        let i64t = ctx.i64_type();
        let n = self.frame_slots;
        let top = self.unit.gc_top().as_pointer_value();
        let bd = self.b();
        let field = |i| bd.build_struct_gep(ty, frame, i, "").map_err(err);
        bd.build_store(field(0)?, prev).map_err(err)?;
        bd.build_store(field(1)?, i64t.const_int(u64::from(n), false))
            .map_err(err)?;
        let bytes = i64t.const_int(u64::from(n) * size_of::<usize>() as u64, false);
        let zero = ctx.i8_type().const_zero();
        bd.build_memset(field(2)?, align_of::<usize>() as u32, zero, bytes)
            .map_err(err)?;
        bd.build_store(top, frame).map_err(err)?;
        Ok(())
    }

    // Not stored where defined: a prefix has no safepoint, so a root that is
    // live into the first linked block is stored on the edge that links.
    fn root_deferred(&self, target: BlockId) -> Result<(), String> {
        for v in (self.deferred_roots.get(target.0 as usize))
            .into_iter()
            .flat_map(ValueSet::iter)
        {
            self.store_root(Value(v))?;
        }
        Ok(())
    }

    // Not the entry alone: a base case that returns before its first call or
    // raise then pays for no frame. Only blocks that nothing outside the
    // prefix enters qualify, so each edge out of it links the frame.
    fn frameless_prefix(&self, order: &[u32]) -> Vec<bool> {
        let blocks = &self.f.blocks;
        let mut prefix = vec![false; blocks.len()];
        for &i in order {
            prefix[i as usize] = blocks[i as usize].insts.iter().all(|inst| {
                // Not `frame_free`: a fixnum box is only a tag, and a runtime
                // call that neither collects nor raises needs no roots or frame.
                inst.frame_free()
                    || matches!(inst, Inst::Box { dst, .. } if self.f.fixnums.contains(dst))
                    || matches!(inst, Inst::CallRuntime { func, .. }
                        if !func.may_collect() && !func.may_raise() && !func.exits())
            });
        }
        let mut changed = true;
        while changed {
            changed = false;
            for &i in order {
                for (t, _) in blocks[i as usize].insts.iter().flat_map(Inst::successors) {
                    let t = t.0 as usize;
                    if prefix[t] && !prefix[i as usize] {
                        prefix[t] = false;
                        changed = true;
                    }
                }
            }
        }
        prefix
    }

    fn pop_frame(&self) -> Result<(), String> {
        let (Some(_), Some(prev)) = (self.frame, self.prev_top) else {
            return Ok(());
        };
        if self.unlinked[self.at] {
            return Ok(());
        }
        let top = self.unit.gc_top.ok_or("frame without its global")?;
        self.b()
            .build_store(top.as_pointer_value(), prev)
            .map_err(err)?;
        Ok(())
    }

    fn site(&mut self, site: SiteId) -> Result<PointerValue<'ctx>, String> {
        let i = site.0 as usize;
        if let Some(g) = self.sites[i] {
            return Ok(g.as_pointer_value());
        }
        let g = self.unit.site(&self.f.sites[i]);
        self.sites[i] = Some(g);
        if let Some(di) = &mut self.unit.di {
            let key = g.as_pointer_value().as_value_ref() as usize;
            di.sites.insert(key, (self.index, site.0));
        }
        Ok(g.as_pointer_value())
    }

    fn frame_ptr(&mut self) -> Result<PointerValue<'ctx>, String> {
        let f = self.unit.frame_address()?;
        let zero = self.unit.ctx.i32_type().const_zero();
        let call = self.b().build_call(f, &[zero.into()], "").map_err(err)?;
        Ok(call
            .try_as_basic_value()
            .basic()
            .ok_or("llvm.frameaddress returned void")?
            .into_pointer_value())
    }

    fn root(&self, v: Value) -> Result<(), String> {
        if self.unlinked[self.at] {
            return Ok(());
        }
        self.store_root(v)
    }

    fn store_root(&self, v: Value) -> Result<(), String> {
        let (Some((frame, ty)), Some(&Some(slot))) = (self.frame, self.slots.get(v.0 as usize))
        else {
            return Ok(());
        };
        let mut words = SmallVec::<[BasicValueEnum<'ctx>; 4]>::new();
        self.pointer_words(self.get(v)?, self.f.repr(v), &mut words)?;
        let i32t = self.unit.ctx.i32_type();
        for (i, w) in (slot..).zip(words) {
            let at = [
                i32t.const_zero(),
                i32t.const_int(2, false),
                i32t.const_int(u64::from(i), false),
            ];
            let p = unsafe { self.b().build_in_bounds_gep(ty, frame, &at, "") }.map_err(err)?;
            self.b().build_store(p, w).map_err(err)?;
        }
        Ok(())
    }

    // Not the tuple itself: each pointer field takes a root slot of its own.
    fn pointer_words(
        &self,
        v: BasicValueEnum<'ctx>,
        repr: Repr,
        out: &mut SmallVec<[BasicValueEnum<'ctx>; 4]>,
    ) -> Result<(), String> {
        match repr {
            Repr::Ptr | Repr::Tagged => out.push(v),
            Repr::Tuple(t) => {
                for (i, &r) in t.fields().iter().enumerate() {
                    if r.pointers() == 0 {
                        continue;
                    }
                    let x = (self
                        .b()
                        .build_extract_value(v.into_struct_value(), i as u32, ""))
                    .map_err(err)?;
                    self.pointer_words(x, r, out)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn inst(&mut self, inst: &Inst) -> Result<(), String> {
        let ctx = self.unit.ctx;
        let i64t = ctx.i64_type();
        match inst {
            Inst::ConstInt { dst, val } => self.set(*dst, i64t.const_int(*val as u64, true)),
            Inst::ConstStr { dst, val, binary } => {
                let g = self.unit.string(val, *binary);
                self.set(*dst, g.as_pointer_value());
            }
            Inst::ConstSym { dst, name } => {
                let g = self.unit.symbol(name);
                self.set(*dst, g.as_pointer_value());
            }
            Inst::ConstAddr { dst, name } => {
                let g = self.unit.constant_slot(name);
                self.set(*dst, g.as_pointer_value());
            }
            Inst::ConstGet {
                dst,
                name,
                nullable,
            } => {
                let g = self.unit.constant_slot(name);
                let ptr = self.unit.ptr();
                let v = (self.b().build_load(ptr, g.as_pointer_value(), "")).map_err(err)?;
                let load = v.as_instruction_value().ok_or("constant is not a load")?;
                match nullable {
                    false => self.array_ptr_metadata(load, self.unit.array_ptr)?,
                    true => self.object_slot_metadata(load)?,
                }
                self.set(*dst, v);
            }
            Inst::GvarGet {
                dst,
                name,
                constant,
            } => {
                let g = self.unit.gvar_slot(name);
                let repr = self.f.repr(*dst);
                let ty = self.unit.ty(repr).ok_or("a global has a value")?;
                let v = (self.b().build_load(ty, g.as_pointer_value(), "")).map_err(err)?;
                let load = v.as_instruction_value().ok_or("a global is not a load")?;
                self.tag(Some(load), self.unit.tbaa.gvar)?;
                if *constant {
                    match repr {
                        Repr::Ptr => self.object_slot_metadata(load)?,
                        _ => {
                            let (_, empty) = self.unit.invariant_load;
                            let noundef = self.unit.ctx.get_kind_id("noundef");
                            load.set_metadata(empty, noundef).map_err(err)?;
                        }
                    }
                }
                self.set(*dst, v);
            }
            Inst::GvarSet { name, val } => {
                let g = self.unit.gvar_slot(name);
                let v = self.get(*val)?;
                let store = self.b().build_store(g.as_pointer_value(), v).map_err(err)?;
                self.tag(Some(store), self.unit.tbaa.gvar)?;
            }
            Inst::ConstClass { dst, pointers } => {
                let g = self.unit.class(pointers);
                self.set(*dst, g.as_pointer_value());
            }
            Inst::ConstMeta { dst, class, size } => {
                let p = self.unit.meta(class, *size);
                self.set(*dst, p);
            }
            Inst::TupleMake { dst, vals } => {
                let ty = (self.unit.ty(self.f.repr(*dst)))
                    .ok_or("a tuple without fields")?
                    .into_struct_type();
                let mut agg: AggregateValueEnum = ty.get_poison().into();
                for (i, &v) in vals.iter().enumerate() {
                    agg = (self.b().build_insert_value(agg, self.get(v)?, i as u32, ""))
                        .map_err(err)?;
                }
                self.set(*dst, agg.as_basic_value_enum());
            }
            Inst::TupleGet { dst, tuple, index } => {
                let agg = self.get(*tuple)?.into_struct_value();
                let v = self.b().build_extract_value(agg, *index, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::ConstShape { dst, kinds } => {
                let g = self.unit.shape(kinds);
                self.set(*dst, g.as_pointer_value());
            }
            Inst::ConstFn { dst, func } => {
                let f = *self
                    .fns
                    .get(func.0 as usize)
                    .ok_or_else(|| format!("missing function f{}", func.0))?;
                self.set(*dst, f.as_global_value().as_pointer_value());
            }
            Inst::CallIndirect { dst, callee, args } => {
                let callee = self.get(*callee)?.into_pointer_value();
                self.call_ptr(*dst, callee, args)?;
            }
            Inst::ConstBool { dst, val } => {
                self.set(*dst, ctx.i8_type().const_int(u64::from(*val), false))
            }
            Inst::ConstFloat { dst, val } => self.set(*dst, ctx.f64_type().const_float(*val)),
            Inst::ConstNil { dst } => match self.f.repr(*dst) {
                Repr::Ptr => self.set(*dst, self.unit.ptr().into_pointer_type().const_null()),
                _ => self.set(*dst, i64t.const_int(TAG_NIL, false)),
            },
            Inst::Box { dst, val, from } => {
                let v = match from {
                    Boxed::Int if self.f.fixnums.contains(dst) => {
                        let n = self.int(*val)?;
                        let bd = self.b();
                        let shifted = bd.build_int_nsw_add(n, n, "").map_err(err)?;
                        bd.build_or(shifted, i64t.const_int(TAG_INT, false), "")
                            .map_err(err)?
                    }
                    Boxed::Int => self.box_int(*val)?,
                    Boxed::Float => self.box_float(*val)?,
                    Boxed::Bool => {
                        let bd = self.b();
                        let b = bd
                            .build_int_z_extend(self.int(*val)?, i64t, "")
                            .map_err(err)?;
                        let shift = i64t
                            .const_int(u64::from((TAG_TRUE ^ TAG_FALSE).trailing_zeros()), false);
                        let b = bd.build_left_shift(b, shift, "").map_err(err)?;
                        bd.build_or(b, i64t.const_int(TAG_FALSE, false), "")
                            .map_err(err)?
                    }
                    Boxed::Ptr => {
                        let p = self.get(*val)?.into_pointer_value();
                        self.b().build_ptr_to_int(p, i64t, "").map_err(err)?
                    }
                };
                self.set(*dst, v);
            }
            Inst::Unbox { dst, val, to } => {
                let v = self.int(*val)?;
                let bd = self.b();
                let out: BasicValueEnum = match to {
                    Boxed::Int => self.unbox_int(v)?.into(),
                    Boxed::Float => self.unbox_float(v)?.into(),
                    Boxed::Bool => {
                        let t = i64t.const_int(TAG_TRUE, false);
                        let c = bd
                            .build_int_compare(IntPredicate::EQ, v, t, "")
                            .map_err(err)?;
                        bd.build_int_z_extend(c, ctx.i8_type(), "")
                            .map_err(err)?
                            .into()
                    }
                    Boxed::Ptr => bd
                        .build_int_to_ptr(v, self.unit.ptr().into_pointer_type(), "")
                        .map_err(err)?
                        .into(),
                };
                self.set(*dst, out);
            }
            Inst::Test { dst, val, test } => {
                let c = self.test(*val, *test)?;
                let v = self
                    .b()
                    .build_int_z_extend(c, ctx.i8_type(), "")
                    .map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IsNil { dst, val } => {
                let bd = self.b();
                let c = match self.get(*val)? {
                    BasicValueEnum::PointerValue(p) => bd.build_is_null(p, "").map_err(err)?,
                    v => {
                        let v = v.into_int_value();
                        let nil = i64t.const_int(TAG_NIL, false);
                        bd.build_int_compare(IntPredicate::EQ, v, nil, "")
                            .map_err(err)?
                    }
                };
                let v = bd.build_int_z_extend(c, ctx.i8_type(), "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IsHole { dst, val } | Inst::IsUnset { dst, val } => {
                let bd = self.b();
                let c = match self.get(*val)? {
                    BasicValueEnum::PointerValue(p) => bd.build_is_null(p, "").map_err(err)?,
                    BasicValueEnum::FloatValue(f) => {
                        let bits = bd.build_bit_cast(f, i64t, "").map_err(err)?;
                        let hole = i64t.const_int(pleon_abi::HOLE_FLOAT, false);
                        bd.build_int_compare(IntPredicate::EQ, bits.into_int_value(), hole, "")
                            .map_err(err)?
                    }
                    v => {
                        let v = v.into_int_value();
                        let hole = match self.f.repr(*val) {
                            Repr::Tagged => TAG_NIL,
                            Repr::I8 => 2,
                            // Not a test: a raw Integer array never pads.
                            _ => {
                                self.set(*dst, ctx.i8_type().const_zero());
                                return Ok(());
                            }
                        };
                        let hole = v.get_type().const_int(hole, false);
                        bd.build_int_compare(IntPredicate::EQ, v, hole, "")
                            .map_err(err)?
                    }
                };
                let v = bd.build_int_z_extend(c, ctx.i8_type(), "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::ClassOf { dst, obj } => {
                let p = self.get(*obj)?.into_pointer_value();
                let at = self.field_ptr(p, offset_of!(Header, class_id))?;
                let id = self.load_class_id(at)?;
                let v = self.b().build_int_z_extend(id, i64t, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IAddNsw { dst, a, b } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let v = self.b().build_int_nsw_add(a, b, "").map_err(err)?;
                self.nuw(*dst, v)?;
                self.set(*dst, v);
            }
            Inst::ISubNsw { dst, a, b } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let v = self.b().build_int_nsw_sub(a, b, "").map_err(err)?;
                self.nuw(*dst, v)?;
                self.set(*dst, v);
            }
            Inst::IMulNsw { dst, a, b } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let v = self.b().build_int_nsw_mul(a, b, "").map_err(err)?;
                self.nuw(*dst, v)?;
                self.set(*dst, v);
            }
            Inst::Select { dst, cond, a, b } => {
                let c = self.truthy(*cond)?;
                let (a, b) = (self.get(*a)?, self.get(*b)?);
                let v = self.b().build_select(c, a, b, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::ISubWrap { dst, a, b } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let v = self.b().build_int_sub(a, b, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IAddOvf { dst, a, b, on_ovf } => {
                self.int_ovf(OverflowOp::Add, *dst, *a, *b, *on_ovf)?
            }
            Inst::ISubOvf { dst, a, b, on_ovf } => {
                self.int_ovf(OverflowOp::Sub, *dst, *a, *b, *on_ovf)?
            }
            Inst::IMulOvf { dst, a, b, on_ovf } => {
                self.int_ovf(OverflowOp::Mul, *dst, *a, *b, *on_ovf)?
            }
            Inst::IDivOvf { dst, a, b, on_ovf } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let bd = self.b();
                let min = i64t.const_int(i64::MIN as u64, true);
                let neg1 = i64t.const_all_ones();
                let a_min = bd
                    .build_int_compare(IntPredicate::EQ, a, min, "")
                    .map_err(err)?;
                let b_neg1 = bd
                    .build_int_compare(IntPredicate::EQ, b, neg1, "")
                    .map_err(err)?;
                let of = bd.build_and(a_min, b_neg1, "").map_err(err)?;
                self.branch_on_overflow(of, *on_ovf)?;
                let bd = self.b();
                let q = bd.build_int_signed_div(a, b, "").map_err(err)?;
                let r = bd.build_int_signed_rem(a, b, "").map_err(err)?;
                let adjust = self.floor_adjust(r, b)?;
                let bd = self.b();
                let adjust = bd.build_int_z_extend(adjust, i64t, "").map_err(err)?;
                let v = bd.build_int_sub(q, adjust, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IMod { dst, a, b } if self.f.plain_rem.contains(dst) => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let v = self.b().build_int_unsigned_rem(a, b, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IMod { dst, a, b } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let bd = self.b();
                // Not srem by -1: MIN % -1 is undefined in LLVM, and x % -1 == x % 1 == 0.
                let b_neg1 = bd
                    .build_int_compare(IntPredicate::EQ, b, i64t.const_all_ones(), "")
                    .map_err(err)?;
                let b = bd
                    .build_select(b_neg1, i64t.const_int(1, false), b, "")
                    .map_err(err)?
                    .into_int_value();
                let r = bd.build_int_signed_rem(a, b, "").map_err(err)?;
                let adjust = self.floor_adjust(r, b)?;
                let bd = self.b();
                // Not `r + select(adjust, b, 0)`: with a constant `b`, arm64 lowers that
                // to a shifted `and` feeding the add, one cycle longer on a loop-carried
                // chain. A variable `b` is canonicalized back to it by InstCombine.
                let sum = bd.build_int_nsw_add(r, b, "").map_err(err)?;
                let v = bd.build_select(adjust, sum, r, "").map_err(err)?;
                if self.f.below_div.contains(dst) {
                    let below = bd
                        .build_int_compare(IntPredicate::ULT, v.into_int_value(), b, "")
                        .map_err(err)?;
                    self.assume(below)?;
                }
                self.set(*dst, v);
            }
            Inst::IBit { dst, op, a, b } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let bd = self.b();
                let v = match op {
                    BitOp::And => bd.build_and(a, b, ""),
                    BitOp::Or => bd.build_or(a, b, ""),
                    BitOp::Xor => bd.build_xor(a, b, ""),
                    BitOp::Sar => bd.build_right_shift(a, b, true, ""),
                }
                .map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IShift {
                dst,
                left,
                a,
                b,
                on_ovf,
                in_width,
            } => {
                let (a, b) = (self.int(*a)?, self.int(*b)?);
                let v = match b.get_sign_extended_constant() {
                    Some(count @ 0..64) if !*left || count < 63 => {
                        let n = i64t.const_int(count as u64, false);
                        self.shift_in_width(a, n, *left, *on_ovf)?
                    }
                    _ if *in_width => self.shift_in_width(a, b, *left, *on_ovf)?,
                    _ => self.shift_checked(a, b, *left, *on_ovf)?,
                };
                self.set(*dst, v);
            }
            Inst::ICmp { dst, op, a, b } => {
                let cmp = match self.get(*a)? {
                    BasicValueEnum::PointerValue(pa) => {
                        let pb = self.get(*b)?.into_pointer_value();
                        let pred = match op {
                            CmpOp::Ne => IntPredicate::NE,
                            _ => IntPredicate::EQ,
                        };
                        self.b().build_int_compare(pred, pa, pb, "")
                    }
                    _ => {
                        let (a, b) = (self.int(*a)?, self.int(*b)?);
                        let pred = match op {
                            CmpOp::Eq => IntPredicate::EQ,
                            CmpOp::Ne => IntPredicate::NE,
                            CmpOp::Lt => IntPredicate::SLT,
                            CmpOp::Le => IntPredicate::SLE,
                            CmpOp::Gt => IntPredicate::SGT,
                            CmpOp::Ge => IntPredicate::SGE,
                            CmpOp::Ult => IntPredicate::ULT,
                        };
                        self.b().build_int_compare(pred, a, b, "")
                    }
                }
                .map_err(err)?;
                let v = self
                    .b()
                    .build_int_z_extend(cmp, ctx.i8_type(), "")
                    .map_err(err)?;
                self.set(*dst, v);
            }
            Inst::HasBit { dst, mask, bit } => {
                let mask = self.int(*mask)?;
                let bd = self.b();
                let bits = i64t.const_int(1 << bit, false);
                let and = bd.build_and(mask, bits, "").map_err(err)?;
                let set = bd
                    .build_int_compare(IntPredicate::NE, and, i64t.const_zero(), "")
                    .map_err(err)?;
                let v = bd.build_int_z_extend(set, ctx.i8_type(), "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::Retag { dst, val } => {
                let v = self.int(*val)?;
                // Not left to LLVM: it cannot see through the overflow intrinsic that a
                // sum is odd, so the nil test at each join of the kernel would stay.
                if self.f.pure && self.f.fixnums.contains(dst) {
                    self.assume_odd(v)?;
                }
                self.set(*dst, v);
            }
            Inst::BNot { dst, a } => {
                let a = self.int(*a)?;
                let one = ctx.i8_type().const_int(1, false);
                let v = self.b().build_xor(a, one, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::FBin {
                dst,
                op,
                a,
                b,
                contract,
            } => {
                let (a, b) = (self.float(*a)?, self.float(*b)?);
                let bd = self.b();
                let v = match op {
                    FOp::Add => bd.build_float_add(a, b, ""),
                    FOp::Sub => bd.build_float_sub(a, b, ""),
                    FOp::Mul => bd.build_float_mul(a, b, ""),
                    FOp::Div => bd.build_float_div(a, b, ""),
                    FOp::Mod => return self.float_mod(*dst, a, b),
                    FOp::Pow => return self.float_binary_fn(*dst, FOp::Pow, "llvm.pow", a, b),
                    FOp::Atan2 => {
                        return self.float_binary_fn(*dst, FOp::Atan2, "llvm.atan2", a, b);
                    }
                    FOp::Hypot => return self.float_binary_fn(*dst, FOp::Hypot, "hypot", a, b),
                }
                .map_err(err)?;
                // Not an error when the builder folded constants: nothing is left to fuse.
                if let Some(inst) = v.as_instruction().filter(|_| *contract) {
                    inst.set_fast_math_flags(FastMathFlags::AllowContract)
                        .map_err(|e| format!("{e:?}"))?;
                }
                self.set(*dst, v);
            }
            Inst::FCmp { dst, op, a, b } => {
                let (a, b) = (self.float(*a)?, self.float(*b)?);
                // Not ordered for `!=`: NaN != NaN holds in Ruby.
                let pred = match op {
                    CmpOp::Eq => FloatPredicate::OEQ,
                    CmpOp::Ne => FloatPredicate::UNE,
                    CmpOp::Lt => FloatPredicate::OLT,
                    CmpOp::Le => FloatPredicate::OLE,
                    CmpOp::Gt => FloatPredicate::OGT,
                    CmpOp::Ge => FloatPredicate::OGE,
                    CmpOp::Ult => return Err("floats have no unsigned comparison".into()),
                };
                let bd = self.b();
                let c = bd.build_float_compare(pred, a, b, "").map_err(err)?;
                let v = bd.build_int_z_extend(c, ctx.i8_type(), "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::FUnary { dst, op, a } => {
                let a = self.float(*a)?;
                let v = match op {
                    FUn::Neg => self.b().build_float_neg(a, "").map_err(err)?,
                    op => self.float_intrinsic(*op, op.symbol(), a)?,
                };
                self.set(*dst, v);
            }
            Inst::IToF { dst, a } => {
                let a = self.int(*a)?;
                let v = (self.b().build_signed_int_to_float(a, ctx.f64_type(), "")).map_err(err)?;
                self.set(*dst, v);
            }
            Inst::FToI { dst, a } => {
                let a = self.float(*a)?;
                let v = (self.b().build_float_to_signed_int(a, ctx.i64_type(), "")).map_err(err)?;
                self.set(*dst, v);
            }
            Inst::IvarGet { dst, obj, offset } => {
                let ty = self
                    .unit
                    .ty(self.f.repr(*dst))
                    .ok_or("ivar without a value")?;
                let slot = self.ivar_slot(*obj, *offset)?;
                let v = self.b().build_load(ty, slot, "").map_err(err)?;
                self.tag(v.as_instruction_value(), self.unit.tbaa.ivar(ctx, *offset))?;
                self.narrow_known(*dst, v.as_instruction_value())?;
                self.set(*dst, v);
            }
            Inst::IvarSet { obj, offset, val } => {
                let slot = self.ivar_slot(*obj, *offset)?;
                let v = self.get(*val)?;
                let store = self.b().build_store(slot, v).map_err(err)?;
                self.tag(Some(store), self.unit.tbaa.ivar(ctx, *offset))?;
            }
            Inst::TupleSlotGet { dst, obj, offset } => {
                let ty = self
                    .unit
                    .ty(self.f.repr(*dst))
                    .ok_or("tuple slot without a value")?;
                let slot = self.ivar_slot(*obj, *offset)?;
                let v = self.b().build_load(ty, slot, "").map_err(err)?;
                self.tag(v.as_instruction_value(), self.unit.tbaa.tuple(ctx, *offset))?;
                self.narrow_known(*dst, v.as_instruction_value())?;
                self.set(*dst, v);
            }
            Inst::TupleSlotSet { obj, offset, val } => {
                let slot = self.ivar_slot(*obj, *offset)?;
                let v = self.get(*val)?;
                let store = self.b().build_store(slot, v).map_err(err)?;
                self.tag(Some(store), self.unit.tbaa.tuple(ctx, *offset))?;
            }
            Inst::ClosureGet { dst, obj, offset } => {
                let ty = self
                    .unit
                    .ty(self.f.repr(*dst))
                    .ok_or("closure slot without a value")?;
                let slot = self.ivar_slot(*obj, *offset)?;
                let v = self.b().build_load(ty, slot, "").map_err(err)?;
                self.mark_invariant(v.as_instruction_value())?;
                self.set(*dst, v);
            }
            Inst::ClosureSet { obj, offset, val } => {
                let slot = self.ivar_slot(*obj, *offset)?;
                let v = self.get(*val)?;
                let store = self.b().build_store(slot, v).map_err(err)?;
                self.mark_invariant(Some(store))?;
            }
            Inst::ArrayLen { dst, arr } if self.f.nil_safe.contains(dst) => {
                let arr = self.non_nil(*arr)?;
                let at = self.field_ptr(arr, offset_of!(RArray, len))?;
                let i64t = self.unit.ctx.i64_type();
                let load = self.b().build_load(i64t, at, "").map_err(err)?;
                self.tag(load.as_instruction_value(), self.unit.tbaa.len)?;
                self.non_negative(load.into_int_value());
                self.set(*dst, load);
            }
            Inst::ArrayLen { dst, arr } => {
                let len = self.array_field(*arr, offset_of!(RArray, len))?;
                self.set(*dst, len);
            }
            Inst::ArraySetLen { arr, len } => {
                let ptr = self.get(*arr)?.into_pointer_value();
                let at = self.field_ptr(ptr, offset_of!(RArray, len))?;
                let v = self.get(*len)?;
                let store = self.b().build_store(at, v).map_err(err)?;
                self.tag(Some(store), self.unit.tbaa.len)?;
            }
            Inst::ArrayCopy { arr, at, src, len } => {
                let i64t = self.unit.ctx.i64_type();
                let dst = self.slot_at(*arr, self.int(*at)?)?;
                let src = {
                    let s = self.get(*src)?.into_pointer_value();
                    self.data_ptr(s)?
                };
                let bytes = self
                    .b()
                    .build_int_mul(
                        self.int(*len)?,
                        i64t.const_int(size_of::<i64>() as u64, false),
                        "",
                    )
                    .map_err(err)?;
                let align = align_of::<i64>() as u32;
                let call = self
                    .b()
                    .build_memmove(dst, align, src, align, bytes)
                    .map_err(err)?;
                self.tag_slot(call.as_instruction())?;
            }
            Inst::ArrayFetch {
                dst,
                arr,
                index,
                site,
                len,
                data,
            } => {
                let ty = self
                    .unit
                    .ty(self.f.repr(*dst))
                    .ok_or("element without a value")?;
                let nonneg = self.f.nonneg_index.contains(dst);
                let at = self.element_index(*arr, *index, *site, *len, nonneg)?;
                let slot = self.slot_of(*arr, *data, at)?;
                let v = self.b().build_load(ty, slot, "").map_err(err)?;
                self.tag_slot(v.as_instruction_value())?;
                self.mark_present(*dst, v.as_instruction_value())?;
                self.set(*dst, v);
            }
            Inst::ArrayIndex {
                dst,
                arr,
                index,
                site,
                len,
                missing,
            } => {
                let len = match len {
                    Some(len) => self.int(*len)?,
                    None => self.array_field(*arr, offset_of!(RArray, len))?,
                };
                let nonneg = self.f.nonneg_index.contains(dst);
                let at = self.index_in(len, *index, *site, *missing, nonneg)?;
                self.set(*dst, at);
            }
            Inst::ArrayGet {
                dst,
                arr,
                index,
                data,
            } => {
                let ty = self
                    .unit
                    .ty(self.f.repr(*dst))
                    .ok_or("element without a value")?;
                let at = self.int(*index)?;
                let slot = self.slot_of(*arr, *data, at)?;
                let v = self.b().build_load(ty, slot, "").map_err(err)?;
                self.tag_slot(v.as_instruction_value())?;
                self.mark_present(*dst, v.as_instruction_value())?;
                self.set(*dst, v);
            }
            Inst::ArraySet {
                arr,
                index,
                val,
                data,
            } => {
                let at = self.int(*index)?;
                let slot = self.slot_of(*arr, *data, at)?;
                let v = self.get(*val)?;
                let store = self.b().build_store(slot, v).map_err(err)?;
                self.tag_slot(Some(store))?;
            }
            Inst::ArrayData { dst, arr } => {
                let arr = match self.f.nil_safe.contains(dst) {
                    true => self.non_nil(*arr)?,
                    false => self.get(*arr)?.into_pointer_value(),
                };
                let data = self.data_ptr(arr)?;
                self.set(*dst, data);
            }
            Inst::DataSet { data, index, val } => {
                let data = self.get(*data)?.into_pointer_value();
                let at = self.int(*index)?;
                let slot = self.unit.ctx.i64_type();
                // SAFETY: callers pass an index below the length.
                let slot =
                    unsafe { self.b().build_in_bounds_gep(slot, data, &[at], "") }.map_err(err)?;
                let v = self.get(*val)?;
                self.b().build_store(slot, v).map_err(err)?;
            }
            Inst::SlotSet { slot, val } => {
                let at = self.get(*slot)?.into_pointer_value();
                let v = self.get(*val)?;
                self.b().build_store(at, v).map_err(err)?;
            }
            Inst::ArrayPush { arr, val } => {
                let slot = self.push_slot(*arr)?;
                let v = self.get(*val)?;
                let store = self.b().build_store(slot, v).map_err(err)?;
                self.tag_slot(Some(store))?;
            }
            Inst::Frozen { dst, obj } => {
                let obj = match self.f.nil_safe.contains(dst) {
                    true => self.non_nil(*obj)?,
                    false => self.get(*obj)?.into_pointer_value(),
                };
                self.frozen(*dst, obj)?;
            }
            Inst::HashLen { dst, hash } => {
                let tag = self.unit.tbaa.hash_len;
                let len = self.word_field(*hash, offset_of!(RHash, len), Some(tag))?;
                self.non_negative(len);
                self.set(*dst, len);
            }
            Inst::HashEntry { dst, hash, index } => {
                let h = self.get(*hash)?.into_pointer_value();
                let field = self.field_ptr(h, offset_of!(RHash, entries))?;
                let entries = self
                    .b()
                    .build_load(self.unit.ptr(), field, "")
                    .map_err(err)?;
                let entry_ty = ctx.i64_type().array_type(2);
                let at = self.int(*index)?;
                // SAFETY: callers pass an index below the length.
                let entry = unsafe {
                    self.b()
                        .build_in_bounds_gep(entry_ty, entries.into_pointer_value(), &[at], "")
                }
                .map_err(err)?;
                self.set(*dst, entry);
            }
            Inst::EntryGet { dst, entry, word } => {
                let ty = self
                    .unit
                    .ty(self.f.repr(*dst))
                    .ok_or("entry word without a value")?;
                let slot = self.entry_word(*entry, *word)?;
                let v = self.b().build_load(ty, slot, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::EntrySet { entry, word, val } => {
                let slot = self.entry_word(*entry, *word)?;
                let v = self.get(*val)?;
                self.b().build_store(slot, v).map_err(err)?;
            }
            Inst::ArrayInit { arr, index, val } => {
                let at = self.unit.ctx.i64_type().const_int(u64::from(*index), false);
                let slot = self.slot_at(*arr, at)?;
                let v = self.get(*val)?;
                let store = self.b().build_store(slot, v).map_err(err)?;
                self.tag_slot(Some(store))?;
            }
            Inst::CallStatic { dst, func, args } => {
                let f = *self
                    .fns
                    .get(func.0 as usize)
                    .ok_or_else(|| format!("call to missing function f{}", func.0))?;
                let call = self.call(f, *dst, args)?;
                // Not merged with an equal call: each keeps its own site.
                if let Some(d) = dst {
                    let value = call.try_as_basic_value().basic();
                    self.narrow_known(*d, value.and_then(|v| v.as_instruction_value()))?;
                }
                match self.funcs[func.0 as usize].pure {
                    false => call.add_attribute(AttributeLoc::Function, self.unit.nomerge),
                    // Not a loop: a pure recursion that never ends must still raise
                    // SystemStackError, and LLVM's accumulator TRE would spin instead.
                    // Not `notail` in a dispatcher: its two calls are all it does, and a
                    // `tail` jump runs them without a prologue before the test.
                    true if self.f.tail_calls => {
                        call.set_tail_call_kind(LLVMTailCallKind::LLVMTailCallKindTail)
                    }
                    true => call.set_tail_call_kind(LLVMTailCallKind::LLVMTailCallKindNoTail),
                }
            }
            Inst::CallVtable { dst, slot, args } => self.call_vtable(*dst, *slot, args)?,
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::Argv,
                ..
            } => self.load_argv(*dst)?,
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::IntChr,
                args,
            } => {
                let x = self.args(args)?[0].into_int_value();
                let i8t = self.unit.ctx.i8_type();
                let size = x.get_type().const_int(size_of::<RString>() as u64, false);
                let offset = self.b().build_int_mul(x, size, "").map_err(err)?;
                let chars = self.unit.chars().as_pointer_value();
                // SAFETY: the guard before the call keeps `x` within the 256 entries.
                let p = unsafe { self.b().build_in_bounds_gep(i8t, chars, &[offset], "") }
                    .map_err(err)?;
                self.set(*dst, BasicValueEnum::from(p));
            }
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::StrBytesize,
                args,
            } => {
                let s = self.args(args)?[0].into_pointer_value();
                let at = self.field_ptr(s, offset_of!(RString, len))?;
                let i64t = self.unit.ctx.i64_type();
                let len = self.b().build_load(i64t, at, "").map_err(err)?;
                self.set(*dst, len);
            }
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::StrGetbyteFetch,
                args,
            } => {
                let byte = self.str_byte(args, false)?;
                self.set(*dst, BasicValueEnum::from(byte));
            }
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::StrGetbyte,
                args,
            } => {
                let byte = self.str_byte(args, true)?;
                self.set(*dst, BasicValueEnum::from(byte));
            }
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::StrSetbyte,
                args,
            } => self.str_setbyte(args)?,
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::ArrayShift,
                args,
            } => self.array_shift(args)?,
            // Not a runtime call: one flag test and a store.
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::StrFreeze,
                args,
            } => {
                let obj = self.args(args)?[0].into_pointer_value();
                self.freeze(obj)?;
            }
            // Not a runtime call: one flag test.
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::StrFrozen,
                args,
            } => {
                let s = self.args(args)?[0].into_pointer_value();
                self.frozen(*dst, s)?;
            }
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::StrAt,
                args,
            } => {
                let at = self.str_at(args)?;
                self.set(*dst, BasicValueEnum::from(at));
            }
            Inst::CallRuntime {
                dst: Some(dst),
                func: RuntimeFn::Alloc,
                args,
            } => {
                let f = self.unit.runtime(RuntimeFn::Alloc);
                self.call(f, Some(*dst), args)?;
                self.clear_fields(*dst, args[0])?;
            }
            Inst::CallRuntime { dst, func, args } => {
                let f = self.unit.runtime(*func);
                match func.takes_site() {
                    true => {
                        let mut vals = self.args(args)?;
                        vals.push(self.frame_ptr()?.into());
                        let call = self.b().build_call(f, &vals, "").map_err(err)?;
                        call.set_call_convention(f.get_call_conventions());
                        if let Some(d) = dst {
                            let v = call.try_as_basic_value().basic();
                            self.set(*d, v.ok_or("void raising call")?);
                        }
                    }
                    false => {
                        let call = self.call(f, *dst, args)?;
                        self.narrow_result(*func, call)?;
                    }
                }
            }
            Inst::SetSite { site } => self.locate(site.0.wrapping_add(1)),
            Inst::ConstSite { dst, site } => {
                let p = self.site(*site)?;
                self.set(*dst, p);
            }
            Inst::Jump { target, args } => {
                let t = self.edge(*target, args)?;
                self.b().build_unconditional_branch(t).map_err(err)?;
            }
            Inst::Branch { cond, then_, else_ } => {
                let c = self.truthy(*cond)?;
                let t = self.edge(then_.0, &then_.1)?;
                let e = self.edge(else_.0, &else_.1)?;
                let br = self.b().build_conditional_branch(c, t, e).map_err(err)?;
                let unlikely_then = self.exc_conds.contains(cond) || self.f.cold.contains(&then_.0);
                let weights = match (unlikely_then, self.f.cold.contains(&else_.0)) {
                    (true, _) => Some((1, EXC_WEIGHT)),
                    (false, true) => Some((EXC_WEIGHT, 1)),
                    _ => None,
                };
                if let Some((w_then, w_else)) = weights {
                    self.set_weights(br, w_then, w_else)?;
                }
            }
            Inst::ExcPending { dst } => {
                let g = self.unit.exc_class().as_pointer_value();
                let i32t = ctx.i32_type();
                let bd = self.b();
                let class = bd.build_load(i32t, g, "").map_err(err)?.into_int_value();
                let c = bd
                    .build_int_compare(IntPredicate::NE, class, i32t.const_zero(), "")
                    .map_err(err)?;
                let v = bd.build_int_z_extend(c, ctx.i8_type(), "").map_err(err)?;
                self.exc_conds.insert(*dst);
                self.set(*dst, v);
            }
            Inst::ExcClass { dst } => {
                let g = self.unit.exc_class().as_pointer_value();
                let bd = self.b();
                let class = bd
                    .build_load(ctx.i32_type(), g, "")
                    .map_err(err)?
                    .into_int_value();
                let v = bd.build_int_z_extend(class, i64t, "").map_err(err)?;
                self.set(*dst, v);
            }
            Inst::SlowRan { dst } => {
                let g = self.unit.slow_ran().as_pointer_value();
                let v = (self.b().build_load(ctx.i8_type(), g, "")).map_err(err)?;
                let load = v.as_instruction_value();
                self.tag(load, self.unit.tbaa.slow)?;
                if let Some(load) = load {
                    load.set_metadata(self.unit.bool_range, ctx.get_kind_id("range"))
                        .map_err(err)?;
                    load.set_metadata(self.unit.invariant_load.1, ctx.get_kind_id("noundef"))
                        .map_err(err)?;
                }
                self.set(*dst, v);
            }
            Inst::HolesSeen { dst } => {
                let g = self.unit.holes().as_pointer_value();
                let v = (self.b().build_load(ctx.i8_type(), g, "")).map_err(err)?;
                let load = v.as_instruction_value();
                self.tag(load, self.unit.tbaa.holes)?;
                if let Some(load) = load {
                    load.set_metadata(self.unit.bool_range, ctx.get_kind_id("range"))
                        .map_err(err)?;
                    load.set_metadata(self.unit.invariant_load.1, ctx.get_kind_id("noundef"))
                        .map_err(err)?;
                }
                self.set(*dst, v);
            }
            Inst::HolesMark => {
                let g = self.unit.holes().as_pointer_value();
                let store = self.b().build_store(g, ctx.i8_type().const_int(1, false));
                self.tag(Some(store.map_err(err)?), self.unit.tbaa.holes)?;
            }
            Inst::SlowMark | Inst::SlowClear => {
                let g = self.unit.slow_ran().as_pointer_value();
                let on = u64::from(matches!(inst, Inst::SlowMark));
                let store = self.b().build_store(g, ctx.i8_type().const_int(on, false));
                self.tag(Some(store.map_err(err)?), self.unit.tbaa.slow)?;
            }
            Inst::SlowSet { value } => {
                let g = self.unit.slow_ran().as_pointer_value();
                let v = self.get(*value)?;
                let store = self.b().build_store(g, v);
                self.tag(Some(store.map_err(err)?), self.unit.tbaa.slow)?;
            }
            Inst::ExcClear => {
                let g = self.unit.exc_class().as_pointer_value();
                self.b()
                    .build_store(g, ctx.i32_type().const_zero())
                    .map_err(err)?;
            }
            Inst::Return { value } => {
                self.pop_frame()?;
                let v = match value {
                    Some(v) if self.has_value(*v) => Some(self.get(*v)?),
                    _ => None,
                };
                match v {
                    Some(v) => self.b().build_return(Some(&v)),
                    None => self.b().build_return(None),
                }
                .map_err(err)?;
            }
            Inst::Unreachable => {
                self.b().build_unreachable().map_err(err)?;
            }
        }
        Ok(())
    }

    fn float(&self, v: Value) -> Result<FloatValue<'ctx>, String> {
        Ok(self.get(v)?.into_float_value())
    }

    fn float_intrinsic(
        &mut self,
        op: FUn,
        name: &str,
        a: FloatValue<'ctx>,
    ) -> Result<FloatValue<'ctx>, String> {
        let decl = self.unit.float_fn(op, name)?;
        let call = self.b().build_call(decl, &[a.into()], "").map_err(err)?;
        call.try_as_basic_value()
            .basic()
            .map(|v| v.into_float_value())
            .ok_or_else(|| format!("{name} returned nothing"))
    }

    fn float_binary_fn(
        &mut self,
        dst: Value,
        op: FOp,
        name: &str,
        a: FloatValue<'ctx>,
        b: FloatValue<'ctx>,
    ) -> Result<(), String> {
        let decl = self.unit.float_bin_fn(op, name)?;
        let call = self
            .b()
            .build_call(decl, &[a.into(), b.into()], "")
            .map_err(err)?;
        let v = call
            .try_as_basic_value()
            .basic()
            .ok_or_else(|| format!("{name} returned nothing"))?;
        self.set(dst, v);
        Ok(())
    }

    // Not `frem` alone: Ruby's result takes the divisor's sign, like `IMod`.
    fn float_mod(
        &mut self,
        dst: Value,
        a: FloatValue<'ctx>,
        b: FloatValue<'ctx>,
    ) -> Result<(), String> {
        let zero = self.unit.ctx.f64_type().const_zero();
        let bd = self.b();
        let r = bd.build_float_rem(a, b, "").map_err(err)?;
        let r_neg = bd
            .build_float_compare(FloatPredicate::OLT, r, zero, "")
            .map_err(err)?;
        let b_neg = bd
            .build_float_compare(FloatPredicate::OLT, b, zero, "")
            .map_err(err)?;
        let nonzero = bd
            .build_float_compare(FloatPredicate::ONE, r, zero, "")
            .map_err(err)?;
        let signs = bd.build_xor(r_neg, b_neg, "").map_err(err)?;
        let adjust = bd.build_and(signs, nonzero, "").map_err(err)?;
        let sum = bd.build_float_add(r, b, "").map_err(err)?;
        let v = bd.build_select(adjust, sum, r, "").map_err(err)?;
        self.set(dst, v);
        Ok(())
    }

    fn tag(
        &self,
        inst: Option<InstructionValue<'ctx>>,
        tag: MetadataValue<'ctx>,
    ) -> Result<(), String> {
        let kind = self.unit.ctx.get_kind_id("tbaa");
        if let Some(inst) = inst {
            inst.set_metadata(tag, kind).map_err(err)?;
        }
        Ok(())
    }

    fn tag_slot(&self, inst: Option<InstructionValue<'ctx>>) -> Result<(), String> {
        self.tag(inst, self.unit.tbaa.slot)
    }

    // Not on cell slots: a captured variable's cell is written after capture.
    fn mark_invariant(&self, inst: Option<InstructionValue<'ctx>>) -> Result<(), String> {
        let ctx = self.unit.ctx;
        let kind = ctx.get_kind_id("invariant.group");
        if let Some(inst) = inst {
            inst.set_metadata(ctx.metadata_node(&[]), kind)
                .map_err(err)?;
        }
        Ok(())
    }

    // Not a tag per class: every object's flags share a header, and a test
    // must stay behind any store to them.
    fn header_flags(
        &self,
        obj: PointerValue<'ctx>,
    ) -> Result<(PointerValue<'ctx>, IntValue<'ctx>, IntValue<'ctx>), String> {
        let i32t = self.unit.ctx.i32_type();
        let at = self.field_ptr(obj, offset_of!(Header, flags))?;
        let bd = self.b();
        let flags = bd.build_load(i32t, at, "").map_err(err)?.into_int_value();
        self.tag(flags.as_instruction_value(), self.unit.tbaa.header_flags)?;
        let bit = bd
            .build_and(flags, i32t.const_int(FLAG_FROZEN.into(), false), "")
            .map_err(err)?;
        Ok((at, flags, bit))
    }

    // Not an unconditional store: a static object is already frozen and lies
    // in read-only memory.
    fn freeze(&mut self, obj: PointerValue<'ctx>) -> Result<(), String> {
        let i32t = self.unit.ctx.i32_type();
        let (at, flags, bit) = self.header_flags(obj)?;
        let join = self.after("freeze_done")?;
        let set = self.unit.ctx.append_basic_block(self.func, "freeze_set");
        let bd = self.b();
        let open = bd
            .build_int_compare(IntPredicate::EQ, bit, i32t.const_zero(), "")
            .map_err(err)?;
        bd.build_conditional_branch(open, set, join).map_err(err)?;
        bd.position_at_end(set);
        let frozen = bd
            .build_or(flags, i32t.const_int(FLAG_FROZEN.into(), false), "")
            .map_err(err)?;
        let store = bd.build_store(at, frozen).map_err(err)?;
        self.tag(Some(store), self.unit.tbaa.header_flags)?;
        let bd = self.b();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        Ok(())
    }

    fn frozen(&mut self, dst: Value, obj: PointerValue<'ctx>) -> Result<(), String> {
        let i32t = self.unit.ctx.i32_type();
        let i8t = self.unit.ctx.i8_type();
        let (_, _, bit) = self.header_flags(obj)?;
        let bd = self.b();
        let frozen = bd
            .build_int_compare(IntPredicate::NE, bit, i32t.const_zero(), "")
            .map_err(err)?;
        let v = bd.build_int_z_extend(frozen, i8t, "").map_err(err)?;
        self.set(dst, BasicValueEnum::from(v));
        Ok(())
    }

    fn ivar_slot(&self, obj: Value, offset: u32) -> Result<PointerValue<'ctx>, String> {
        let obj = self.get(obj)?.into_pointer_value();
        let i8t = self.unit.ctx.i8_type();
        let at = self.unit.ctx.i64_type().const_int(u64::from(offset), false);
        // SAFETY: the offset comes from the class layout, inside the allocation.
        unsafe { self.b().build_in_bounds_gep(i8t, obj, &[at], "") }.map_err(err)
    }

    fn field_ptr(
        &self,
        obj: PointerValue<'ctx>,
        offset: usize,
    ) -> Result<PointerValue<'ctx>, String> {
        let i8t = self.unit.ctx.i8_type();
        let at = self.unit.ctx.i64_type().const_int(offset as u64, false);
        // SAFETY: the offset is a field of the runtime's `RArray`.
        unsafe { self.b().build_in_bounds_gep(i8t, obj, &[at], "") }.map_err(err)
    }

    fn array_field(&self, arr: Value, offset: usize) -> Result<IntValue<'ctx>, String> {
        let tbaa = &self.unit.tbaa;
        let tag = match offset {
            o if o == offset_of!(RArray, len) => tbaa.len,
            o if o == offset_of!(RArray, cap) => tbaa.cap,
            _ => return Err("untagged array field".into()),
        };
        let len = self.word_field(arr, offset, Some(tag))?;
        if offset == offset_of!(RArray, len) {
            self.non_negative(len);
        }
        Ok(len)
    }

    fn non_negative(&self, word: IntValue<'ctx>) {
        let (kind, range) = self.unit.len_range;
        if let Some(load) = word.as_instruction_value() {
            let _ = load.set_metadata(range, kind);
        }
    }

    fn word_field(
        &self,
        obj: Value,
        offset: usize,
        tag: Option<MetadataValue<'ctx>>,
    ) -> Result<IntValue<'ctx>, String> {
        let obj = self.get(obj)?.into_pointer_value();
        let at = self.field_ptr(obj, offset)?;
        let i64t = self.unit.ctx.i64_type();
        let load = self.b().build_load(i64t, at, "").map_err(err)?;
        if let Some(tag) = tag {
            self.tag(load.as_instruction_value(), tag)?;
        }
        Ok(load.into_int_value())
    }

    fn data_ptr(&self, arr: PointerValue<'ctx>) -> Result<PointerValue<'ctx>, String> {
        let field = self.field_ptr(arr, offset_of!(RArray, ptr))?;
        let load = self
            .b()
            .build_load(self.unit.ptr(), field, "")
            .map_err(err)?;
        self.tag(load.as_instruction_value(), self.unit.tbaa.ptr)?;
        Ok(load.into_pointer_value())
    }

    // Not a Hash stand-in too: the empty Array's zeroed flags read as unfrozen.
    fn non_nil(&self, obj: Value) -> Result<PointerValue<'ctx>, String> {
        let obj = self.get(obj)?.into_pointer_value();
        let ctx = self.unit.ctx;
        let name = "pleon.nil_array";
        let empty = match self.unit.module.get_global(name) {
            Some(g) => g,
            None => {
                let ty = ctx
                    .i64_type()
                    .array_type(size_of::<RArray>().div_ceil(8) as u32);
                let g = self.unit.module.add_global(ty, None, name);
                g.set_initializer(&ty.const_zero());
                g.set_constant(true);
                g.set_alignment(8);
                g.set_unnamed_addr(true);
                g.set_linkage(Linkage::Internal);
                g
            }
        };
        let is_nil = self.b().build_is_null(obj, "").map_err(err)?;
        let pick = self
            .b()
            .build_select(is_nil, empty.as_pointer_value(), obj, "")
            .map_err(err)?;
        Ok(pick.into_pointer_value())
    }

    fn slot_of(
        &self,
        arr: Value,
        data: Option<Value>,
        at: IntValue<'ctx>,
    ) -> Result<PointerValue<'ctx>, String> {
        match data {
            Some(data) => self.slot_in(self.get(data)?.into_pointer_value(), at),
            None => self.slot_at(arr, at),
        }
    }

    fn entry_word(&self, entry: Value, word: u32) -> Result<PointerValue<'ctx>, String> {
        let entry = self.get(entry)?.into_pointer_value();
        let i64t = self.unit.ctx.i64_type();
        let at = i64t.const_int(u64::from(word), false);
        // SAFETY: an entry is two words.
        unsafe { self.b().build_in_bounds_gep(i64t, entry, &[at], "") }.map_err(err)
    }

    fn slot_at(&self, arr: Value, at: IntValue<'ctx>) -> Result<PointerValue<'ctx>, String> {
        let arr = self.get(arr)?.into_pointer_value();
        let ptr = self.data_ptr(arr)?;
        self.slot_in(ptr, at)
    }

    fn slot_in(
        &self,
        ptr: PointerValue<'ctx>,
        at: IntValue<'ctx>,
    ) -> Result<PointerValue<'ctx>, String> {
        const _: () = assert!(ELEM_SLOT == size_of::<i64>());
        let slot = self.unit.ctx.i64_type();
        // SAFETY: callers pass an index below the length.
        unsafe { self.b().build_in_bounds_gep(slot, ptr, &[at], "") }.map_err(err)
    }

    // Not a runtime call per ASCII index: it is a flag test, two compares and
    // a byte load; only a non-ASCII string leaves the inline path.
    fn str_at(&mut self, args: &[Value]) -> Result<PointerValue<'ctx>, String> {
        let vals = self.args(args)?;
        let (s, index) = (vals[0].into_pointer_value(), vals[1].into_int_value());
        let ctx = self.unit.ctx;
        let (i8t, i32t, i64t, ptrt) = (
            ctx.i8_type(),
            ctx.i32_type(),
            ctx.i64_type(),
            self.unit.ptr(),
        );
        let flags_at =
            self.field_ptr(s, offset_of!(RString, header) + offset_of!(Header, flags))?;
        let len_at = self.field_ptr(s, offset_of!(RString, len))?;
        let data_at = self.field_ptr(s, offset_of!(RString, ptr))?;
        let join = self.after("str_at")?;
        let (ascii, from_end, hit, slow) = (
            ctx.append_basic_block(self.func, "ascii"),
            ctx.append_basic_block(self.func, "str_from_end"),
            ctx.append_basic_block(self.func, "str_char"),
            ctx.append_basic_block(self.func, "str_at_slow"),
        );
        let slow_fn = self.unit.runtime(RuntimeFn::StrAt);
        let bd = self.b();
        let flags = bd
            .build_load(i32t, flags_at, "")
            .map_err(err)?
            .into_int_value();
        self.tag(flags.as_instruction_value(), self.unit.tbaa.str_flags)?;
        let encoding = i32t.const_int((FLAG_ASCII | FLAG_BINARY).into(), false);
        let bit = bd.build_and(flags, encoding, "").map_err(err)?;
        let bytewise = bd
            .build_int_compare(IntPredicate::NE, bit, i32t.const_zero(), "")
            .map_err(err)?;
        bd.build_conditional_branch(bytewise, ascii, slow)
            .map_err(err)?;
        bd.position_at_end(ascii);
        let len = bd
            .build_load(i64t, len_at, "")
            .map_err(err)?
            .into_int_value();
        let inside = bd
            .build_int_compare(IntPredicate::ULT, index, len, "")
            .map_err(err)?;
        bd.build_conditional_branch(inside, hit, from_end)
            .map_err(err)?;
        bd.position_at_end(from_end);
        let back = bd.build_int_add(index, len, "").map_err(err)?;
        let back_inside = bd
            .build_int_compare(IntPredicate::ULT, back, len, "")
            .map_err(err)?;
        bd.build_conditional_branch(back_inside, hit, join)
            .map_err(err)?;
        bd.position_at_end(hit);
        let at = bd.build_phi(i64t, "").map_err(err)?;
        at.add_incoming(&[(&index, ascii), (&back, from_end)]);
        let data = bd
            .build_load(ptrt, data_at, "")
            .map_err(err)?
            .into_pointer_value();
        // SAFETY: `at` is below `len`, which `data` covers.
        let byte_at = unsafe {
            bd.build_in_bounds_gep(i8t, data, &[at.as_basic_value().into_int_value()], "")
        }
        .map_err(err)?;
        let byte = bd
            .build_load(i8t, byte_at, "")
            .map_err(err)?
            .into_int_value();
        let byte = bd.build_int_z_extend(byte, i64t, "").map_err(err)?;
        let size = i64t.const_int(size_of::<RString>() as u64, false);
        let offset = bd.build_int_mul(byte, size, "").map_err(err)?;
        let is_binary = bd
            .build_int_compare(
                IntPredicate::NE,
                bd.build_and(flags, i32t.const_int(FLAG_BINARY.into(), false), "")
                    .map_err(err)?,
                i32t.const_zero(),
                "",
            )
            .map_err(err)?;
        let chars = bd
            .build_select(
                is_binary,
                self.unit.binary_chars().as_pointer_value(),
                self.unit.chars().as_pointer_value(),
                "",
            )
            .map_err(err)?
            .into_pointer_value();
        // SAFETY: a byte is below the 256 entries.
        let ch = unsafe { bd.build_in_bounds_gep(i8t, chars, &[offset], "") }.map_err(err)?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(slow);
        let call = bd
            .build_call(slow_fn, &[s.into(), index.into()], "")
            .map_err(err)?;
        let slow_v = call
            .try_as_basic_value()
            .basic()
            .ok_or("void str_at")?
            .into_pointer_value();
        let slow_end = bd.get_insert_block().ok_or("no insert block")?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let out = bd.build_phi(ptrt, "").map_err(err)?;
        out.add_incoming(&[
            (&ch, hit),
            (&ptrt.into_pointer_type().const_null(), from_end),
            (&slow_v, slow_end),
        ]);
        Ok(out.as_basic_value().into_pointer_value())
    }

    fn str_offset(
        &mut self,
        s: PointerValue<'ctx>,
        index: IntValue<'ctx>,
        miss: BasicBlock<'ctx>,
    ) -> Result<IntValue<'ctx>, String> {
        let ctx = self.unit.ctx;
        let i64t = ctx.i64_type();
        let len_at = self.field_ptr(s, offset_of!(RString, len))?;
        let (from_end, hit) = (
            ctx.append_basic_block(self.func, "byte_from_end"),
            ctx.append_basic_block(self.func, "byte_hit"),
        );
        let bd = self.b();
        let entry = bd.get_insert_block().ok_or("no insert block")?;
        let len = bd.build_load(i64t, len_at, "").map_err(err)?;
        self.tag(len.as_instruction_value(), self.unit.tbaa.str_len)?;
        let len = len.into_int_value();
        let inside = bd
            .build_int_compare(IntPredicate::ULT, index, len, "")
            .map_err(err)?;
        bd.build_conditional_branch(inside, hit, from_end)
            .map_err(err)?;
        bd.position_at_end(from_end);
        let back = bd.build_int_add(index, len, "").map_err(err)?;
        let back_inside = bd
            .build_int_compare(IntPredicate::ULT, back, len, "")
            .map_err(err)?;
        bd.build_conditional_branch(back_inside, hit, miss)
            .map_err(err)?;
        bd.position_at_end(hit);
        let at = bd.build_phi(i64t, "").map_err(err)?;
        at.add_incoming(&[(&index, entry), (&back, from_end)]);
        Ok(at.as_basic_value().into_int_value())
    }

    fn str_data(&mut self, s: PointerValue<'ctx>) -> Result<PointerValue<'ctx>, String> {
        let data_at = self.field_ptr(s, offset_of!(RString, ptr))?;
        let ptrt = self.unit.ptr();
        let data = self.b().build_load(ptrt, data_at, "").map_err(err)?;
        self.tag(data.as_instruction_value(), self.unit.tbaa.str_ptr)?;
        Ok(data.into_pointer_value())
    }

    // Not a runtime call per byte: only a miss calls the runtime.
    fn str_byte(&mut self, args: &[Value], tagged: bool) -> Result<IntValue<'ctx>, String> {
        let mut vals = self.args(args)?;
        let (s, index) = (vals[0].into_pointer_value(), vals[1].into_int_value());
        let ctx = self.unit.ctx;
        let (i8t, i64t) = (ctx.i8_type(), ctx.i64_type());
        let join = self.after("getbyte")?;
        let miss = ctx.append_basic_block(self.func, "getbyte_miss");
        let at = self.str_offset(s, index, miss)?;
        let data = self.str_data(s)?;
        let bd = self.b();
        // SAFETY: `at` is below `len`, which `data` covers.
        let byte_at = unsafe { bd.build_in_bounds_gep(i8t, data, &[at], "") }.map_err(err)?;
        let byte = bd.build_load(i8t, byte_at, "").map_err(err)?;
        self.tag(byte.as_instruction_value(), self.unit.tbaa.str_byte)?;
        let byte = byte.into_int_value();
        let mut byte = bd.build_int_z_extend(byte, i64t, "").map_err(err)?;
        if tagged {
            byte = bd
                .build_left_shift(byte, i64t.const_int(1, false), "")
                .map_err(err)?;
            byte = bd
                .build_or(byte, i64t.const_int(TAG_INT, false), "")
                .map_err(err)?;
        }
        let hit = bd.get_insert_block().ok_or("no insert block")?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(miss);
        let slow = if tagged {
            i64t.const_int(TAG_NIL, false)
        } else {
            vals.push(self.frame_ptr()?.into());
            let slow_fn = self.unit.runtime(RuntimeFn::StrGetbyteFetch);
            let call = self.b().build_call(slow_fn, &vals, "").map_err(err)?;
            call.try_as_basic_value()
                .basic()
                .ok_or("void getbyte")?
                .into_int_value()
        };
        let bd = self.b();
        let miss = bd.get_insert_block().ok_or("no insert block")?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let out = bd.build_phi(i64t, "").map_err(err)?;
        out.add_incoming(&[(&byte, hit), (&slow, miss)]);
        Ok(out.as_basic_value().into_int_value())
    }

    // Not a runtime call per byte: only a frozen, shared or out-of-range String calls it.
    fn str_setbyte(&mut self, args: &[Value]) -> Result<(), String> {
        let mut vals = self.args(args)?;
        let (s, index, value) = (
            vals[0].into_pointer_value(),
            vals[1].into_int_value(),
            vals[2].into_int_value(),
        );
        let ctx = self.unit.ctx;
        let (i8t, i32t) = (ctx.i8_type(), ctx.i32_type());
        let join = self.after("setbyte")?;
        let (slow, writable) = (
            ctx.append_basic_block(self.func, "setbyte_slow"),
            ctx.append_basic_block(self.func, "setbyte_writable"),
        );
        let slow_fn = self.unit.runtime(RuntimeFn::StrSetbyte);
        let flags_at =
            self.field_ptr(s, offset_of!(RString, header) + offset_of!(Header, flags))?;
        let hash_at = self.field_ptr(s, offset_of!(RString, header) + offset_of!(Header, class))?;
        let ptrt = self.unit.ptr();
        let bd = self.b();
        let flags = bd.build_load(i32t, flags_at, "").map_err(err)?;
        self.tag(flags.as_instruction_value(), self.unit.tbaa.str_flags)?;
        let flags = flags.into_int_value();
        let locked = i32t.const_int(u64::from(FLAG_FROZEN | FLAG_SHARED), false);
        let bits = bd.build_and(flags, locked, "").map_err(err)?;
        let open = bd
            .build_int_compare(IntPredicate::EQ, bits, i32t.const_zero(), "")
            .map_err(err)?;
        bd.build_conditional_branch(open, writable, slow)
            .map_err(err)?;
        bd.position_at_end(writable);
        let at = self.str_offset(s, index, slow)?;
        let data = self.str_data(s)?;
        let bd = self.b();
        let byte = bd.build_int_truncate(value, i8t, "").map_err(err)?;
        // SAFETY: `at` is below `len`, which `data` covers.
        let byte_at = unsafe { bd.build_in_bounds_gep(i8t, data, &[at], "") }.map_err(err)?;
        let store = bd.build_store(byte_at, byte).map_err(err)?;
        self.tag(Some(store), self.unit.tbaa.str_byte)?;
        // Not a branch: a byte with its top bit set clears FLAG_ASCII (2) by shifting bit 7 down.
        let wide = bd.build_int_z_extend(byte, i32t, "").map_err(err)?;
        let high = bd
            .build_right_shift(wide, i32t.const_int(6, false), false, "")
            .map_err(err)?;
        let clear = bd
            .build_and(high, i32t.const_int(u64::from(FLAG_ASCII), false), "")
            .map_err(err)?;
        let keep = bd.build_not(clear, "").map_err(err)?;
        let flags = bd.build_and(flags, keep, "").map_err(err)?;
        let store = bd.build_store(flags_at, flags).map_err(err)?;
        self.tag(Some(store), self.unit.tbaa.str_flags)?;
        // Not kept: the cached hash in `header.class` no longer matches the bytes.
        let store = bd
            .build_store(hash_at, ptrt.into_pointer_type().const_null())
            .map_err(err)?;
        self.tag(Some(store), self.unit.tbaa.str_hash)?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(slow);
        vals.push(self.frame_ptr()?.into());
        let bd = self.b();
        bd.build_call(slow_fn, &vals, "").map_err(err)?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        Ok(())
    }

    // Not a runtime call per `shift`: dropping the first slot is four field
    // updates; only a full gap, which compacts the buffer, leaves the inline path.
    fn array_shift(&mut self, args: &[Value]) -> Result<(), String> {
        let arr = self.args(args)?[0].into_pointer_value();
        let ctx = self.unit.ctx;
        let (i32t, i64t) = (ctx.i32_type(), ctx.i64_type());
        let join = self.after("shift")?;
        let (slow, fast) = (
            ctx.append_basic_block(self.func, "shift_slow"),
            ctx.append_basic_block(self.func, "shift_fast"),
        );
        let slow_fn = self.unit.runtime(RuntimeFn::ArrayShift);
        let (ptr_tag, cap_tag, len_tag) =
            (self.unit.tbaa.ptr, self.unit.tbaa.cap, self.unit.tbaa.len);
        let flags_at =
            self.field_ptr(arr, offset_of!(RArray, header) + offset_of!(Header, flags))?;
        let (len_at, cap_at, ptr_at) = (
            self.field_ptr(arr, offset_of!(RArray, len))?,
            self.field_ptr(arr, offset_of!(RArray, cap))?,
            self.field_ptr(arr, offset_of!(RArray, ptr))?,
        );
        let bd = self.b();
        let flags = bd
            .build_load(i32t, flags_at, "")
            .map_err(err)?
            .into_int_value();
        let full = i32t.const_int(u64::from(ARRAY_GAP_MAX << ARRAY_GAP_SHIFT), false);
        let gap = bd.build_and(flags, full, "").map_err(err)?;
        let room = bd
            .build_int_compare(IntPredicate::NE, gap, full, "")
            .map_err(err)?;
        let br = bd.build_conditional_branch(room, fast, slow).map_err(err)?;
        self.set_weights(br, EXC_WEIGHT, 1)?;
        let bd = self.b();
        bd.position_at_end(fast);
        let one_gap = i32t.const_int(1 << ARRAY_GAP_SHIFT, false);
        let flags = bd.build_int_add(flags, one_gap, "").map_err(err)?;
        bd.build_store(flags_at, flags).map_err(err)?;
        let data = bd.build_load(self.unit.ptr(), ptr_at, "").map_err(err)?;
        self.tag(data.as_instruction_value(), ptr_tag)?;
        let bd = self.b();
        let next = unsafe {
            bd.build_in_bounds_gep(
                i64t,
                data.into_pointer_value(),
                &[i64t.const_int(1, false)],
                "",
            )
        }
        .map_err(err)?;
        let store = bd.build_store(ptr_at, next).map_err(err)?;
        self.tag(Some(store), ptr_tag)?;
        for (at, tag) in [(cap_at, cap_tag), (len_at, len_tag)] {
            let bd = self.b();
            let v = bd.build_load(i64t, at, "").map_err(err)?;
            self.tag(v.as_instruction_value(), tag)?;
            let bd = self.b();
            let v = bd
                .build_int_nsw_sub(v.into_int_value(), i64t.const_int(1, false), "")
                .map_err(err)?;
            let store = bd.build_store(at, v).map_err(err)?;
            self.tag(Some(store), tag)?;
        }
        let bd = self.b();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(slow);
        bd.build_call(slow_fn, &[arr.into()], "").map_err(err)?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        Ok(())
    }

    fn after(&self, name: &str) -> Result<BasicBlock<'ctx>, String> {
        let here = self.b().get_insert_block().ok_or("no insert block")?;
        Ok(self.unit.ctx.insert_basic_block_after(here, name))
    }

    // Not a runtime call per `fetch`: an index inside the array is two
    // compares and a load; only a miss leaves the inline path, to raise.
    fn element_index(
        &mut self,
        arr: Value,
        index: Value,
        site: SiteId,
        len: Option<Value>,
        nonneg: bool,
    ) -> Result<IntValue<'ctx>, String> {
        let len = match len {
            Some(len) => self.int(len)?,
            None => self.array_field(arr, offset_of!(RArray, len))?,
        };
        self.index_in(len, index, site, None, nonneg)
    }

    fn index_in(
        &mut self,
        len: IntValue<'ctx>,
        index: Value,
        site: SiteId,
        missing: Option<(Value, Value)>,
        nonneg: bool,
    ) -> Result<IntValue<'ctx>, String> {
        let index_v = self.int(index)?;
        let ctx = self.unit.ctx;
        let hit = self.after("in_bounds")?;
        let outside = ctx.append_basic_block(self.func, "outside");
        let bd = self.b();
        let inside = bd
            .build_int_compare(IntPredicate::ULT, index_v, len, "")
            .map_err(err)?;
        let at = match nonneg {
            true => {
                let br = bd
                    .build_conditional_branch(inside, hit, outside)
                    .map_err(err)?;
                self.set_weights(br, 2000, 1)?;
                index_v
            }
            // Not a select on the sign: it costs three ops per read; a negative index takes this cold branch.
            false => {
                let entry = bd.get_insert_block().ok_or("no insert block")?;
                let from_end = ctx.insert_basic_block_after(entry, "from_end");
                let br = bd
                    .build_conditional_branch(inside, hit, from_end)
                    .map_err(err)?;
                self.set_weights(br, 2000, 1)?;
                bd.position_at_end(from_end);
                let back = bd.build_int_add(index_v, len, "").map_err(err)?;
                let within = bd
                    .build_int_compare(IntPredicate::ULT, back, len, "")
                    .map_err(err)?;
                let br = bd
                    .build_conditional_branch(within, hit, outside)
                    .map_err(err)?;
                self.set_weights(br, 2000, 1)?;
                bd.position_at_end(hit);
                let phi = bd.build_phi(ctx.i64_type(), "").map_err(err)?;
                phi.add_incoming(&[(&index_v, entry), (&back, from_end)]);
                phi.as_basic_value().into_int_value()
            }
        };
        self.b().position_at_end(outside);
        let (raise, args) = match missing {
            Some((kind, msg)) => (RuntimeFn::RaiseKind, [self.get(kind)?, self.get(msg)?]),
            None => (RuntimeFn::IndexError, [index_v.into(), len.into()]),
        };
        let raise = self.unit.runtime(raise);
        let site = self.site(site)?;
        let frame = self.frame_ptr()?;
        let bd = self.b();
        let args = [args[0].into(), args[1].into(), site.into(), frame.into()];
        bd.build_call(raise, &args, "").map_err(err)?;
        bd.build_unreachable().map_err(err)?;
        bd.position_at_end(hit);
        Ok(at)
    }

    fn push_slot(&mut self, arr: Value) -> Result<PointerValue<'ctx>, String> {
        let len = self.array_field(arr, offset_of!(RArray, len))?;
        let cap = self.array_field(arr, offset_of!(RArray, cap))?;
        let (room, full) = (
            self.after("room")?,
            self.unit.ctx.append_basic_block(self.func, "grow"),
        );
        let join = self.unit.ctx.append_basic_block(self.func, "slot");
        let has_room = self
            .b()
            .build_int_compare(IntPredicate::SLT, len, cap, "")
            .map_err(err)?;
        self.b()
            .build_conditional_branch(has_room, room, full)
            .map_err(err)?;
        self.b().position_at_end(room);
        let fast = self.slot_at(arr, len)?;
        let one = self.unit.ctx.i64_type().const_int(1, false);
        let next = self.b().build_int_nsw_add(len, one, "").map_err(err)?;
        let arr_p = self.get(arr)?.into_pointer_value();
        let len_at = self.field_ptr(arr_p, offset_of!(RArray, len))?;
        let store = self.b().build_store(len_at, next).map_err(err)?;
        self.tag(Some(store), self.unit.tbaa.len)?;
        self.b().build_unconditional_branch(join).map_err(err)?;
        self.b().position_at_end(full);
        let f = self.unit.runtime(RuntimeFn::ArrayGrow);
        let call = self.b().build_call(f, &[arr_p.into()], "").map_err(err)?;
        call.set_call_convention(f.get_call_conventions());
        let slow = call.try_as_basic_value().basic();
        let slow = slow.ok_or("array_grow returned void")?.into_pointer_value();
        self.b().build_unconditional_branch(join).map_err(err)?;
        self.b().position_at_end(join);
        let slot = self.b().build_phi(self.unit.ptr(), "").map_err(err)?;
        slot.add_incoming(&[(&fast, room), (&slow, full)]);
        Ok(slot.as_basic_value().into_pointer_value())
    }

    // Not a runtime call per tag: an Integer that fits in 63 bits is tagged
    // inline; only the rest are boxed.
    fn box_int(&mut self, val: Value) -> Result<IntValue<'ctx>, String> {
        let n = self.int(val)?;
        let i64t = self.unit.ctx.i64_type();
        let one = i64t.const_int(1, false);
        let (fast, slow) = (
            self.after("tag_int")?,
            self.unit.ctx.append_basic_block(self.func, "box_int"),
        );
        let join = self.unit.ctx.append_basic_block(self.func, "tagged");
        let bd = self.b();
        let shifted = bd.build_left_shift(n, one, "").map_err(err)?;
        let back = bd.build_right_shift(shifted, one, true, "").map_err(err)?;
        let fits = bd
            .build_int_compare(IntPredicate::EQ, back, n, "")
            .map_err(err)?;
        let br = (bd.build_conditional_branch(fits, fast, slow)).map_err(err)?;
        self.set_weights(br, EXC_WEIGHT, 1)?;
        let bd = self.b();
        bd.position_at_end(fast);
        let tagged = bd
            .build_or(shifted, i64t.const_int(TAG_INT, false), "")
            .map_err(err)?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(slow);
        let f = self.unit.runtime(RuntimeFn::IntFromI64);
        let bd = self.b();
        let boxed = bd.build_call(f, &[n.into()], "").map_err(err)?;
        let boxed = boxed
            .try_as_basic_value()
            .basic()
            .ok_or("box_int returned void")?
            .into_int_value();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let phi = bd.build_phi(i64t, "").map_err(err)?;
        phi.add_incoming(&[(&tagged, fast), (&boxed, slow)]);
        Ok(phi.as_basic_value().into_int_value())
    }

    fn test(&mut self, val: Value, test: Test) -> Result<IntValue<'ctx>, String> {
        let i64t = self.unit.ctx.i64_type();
        let v = match (self.get(val)?, test) {
            // Not a header load: the object word is 8-byte aligned like a
            // tagged pointer, so the same check reads its class.
            (BasicValueEnum::PointerValue(p), Test::Class(lo, hi)) => {
                let v = self.b().build_ptr_to_int(p, i64t, "").map_err(err)?;
                return self.class_is(v, lo, hi);
            }
            (BasicValueEnum::PointerValue(p), Test::ObjClass(lo, hi)) => {
                let at = self.field_ptr(p, offset_of!(Header, class_id))?;
                let id = self.load_class_id(at)?;
                return self.class_range(id, lo, hi);
            }
            // Not a tag check: a nullable pointer is true unless null.
            (BasicValueEnum::PointerValue(p), _) => {
                return self.b().build_is_not_null(p, "").map_err(err);
            }
            (v, _) => v.into_int_value(),
        };
        let bd = self.b();
        let is = |a: u64| bd.build_int_compare(IntPredicate::EQ, v, i64t.const_int(a, false), "");
        match test {
            Test::Truthy => {
                let rest = bd
                    .build_and(v, i64t.const_int(!TAG_FALSE, false), "")
                    .map_err(err)?;
                bd.build_int_compare(IntPredicate::NE, rest, i64t.const_zero(), "")
                    .map_err(err)
            }
            Test::Bool => {
                let (f, t) = (is(TAG_FALSE).map_err(err)?, is(TAG_TRUE).map_err(err)?);
                bd.build_or(f, t, "").map_err(err)
            }
            Test::Int => {
                let low = bd
                    .build_and(v, i64t.const_int(TAG_INT, false), "")
                    .map_err(err)?;
                let fixnum = bd
                    .build_int_compare(IntPredicate::NE, low, i64t.const_zero(), "")
                    .map_err(err)?;
                self.tagged_or_boxed(v, fixnum, CLASS_INTEGER)
            }
            Test::Float => {
                let low = bd
                    .build_and(v, i64t.const_int(FLONUM_MASK, false), "")
                    .map_err(err)?;
                let flonum = bd
                    .build_int_compare(IntPredicate::EQ, low, i64t.const_int(TAG_FLONUM, false), "")
                    .map_err(err)?;
                self.tagged_or_boxed(v, flonum, CLASS_FLOAT)
            }
            Test::Class(lo, hi) => self.class_is(v, lo, hi),
            Test::ObjClass(..) => Err("an object class test on a non-pointer".into()),
        }
    }

    // Not an `or` of both tests: an immediate would pay for the class check.
    fn tagged_or_boxed(
        &mut self,
        v: IntValue<'ctx>,
        tagged: IntValue<'ctx>,
        class: u32,
    ) -> Result<IntValue<'ctx>, String> {
        let ctx = self.unit.ctx;
        let entry = self.b().get_insert_block().ok_or("no insert block")?;
        let slow = self.after("boxed_int")?;
        let join = ctx.insert_basic_block_after(slow, "is_int");
        self.b()
            .build_conditional_branch(tagged, join, slow)
            .map_err(err)?;
        self.b().position_at_end(slow);
        let boxed = self.class_is(v, class, class + 1)?;
        let slow_end = self.b().get_insert_block().ok_or("no insert block")?;
        let bd = self.b();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let phi = bd.build_phi(ctx.bool_type(), "").map_err(err)?;
        phi.add_incoming(&[
            (&ctx.bool_type().const_all_ones(), entry),
            (&boxed, slow_end),
        ]);
        Ok(phi.as_basic_value().into_int_value())
    }

    // Not a load on every value: only an object word has a header to read.
    fn class_is(&mut self, v: IntValue<'ctx>, lo: u32, hi: u32) -> Result<IntValue<'ctx>, String> {
        let ctx = self.unit.ctx;
        let i64t = ctx.i64_type();
        let entry = self.b().get_insert_block().ok_or("no insert block")?;
        let (load, join) = (
            self.after("object")?,
            ctx.append_basic_block(self.func, "class_is"),
        );
        let bd = self.b();
        let low = bd.build_and(v, i64t.const_int(7, false), "").map_err(err)?;
        let aligned = bd
            .build_int_compare(IntPredicate::EQ, low, i64t.const_zero(), "")
            .map_err(err)?;
        let nonzero = bd
            .build_int_compare(IntPredicate::NE, v, i64t.const_int(TAG_NIL, false), "")
            .map_err(err)?;
        let object = bd.build_and(aligned, nonzero, "").map_err(err)?;
        bd.build_conditional_branch(object, load, join)
            .map_err(err)?;
        bd.position_at_end(load);
        let p = bd
            .build_int_to_ptr(v, self.unit.ptr().into_pointer_type(), "")
            .map_err(err)?;
        let at = self.field_ptr(p, offset_of!(Header, class_id))?;
        let id = self.load_class_id(at)?;
        let same = self.class_range(id, lo, hi)?;
        let bd = self.b();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let phi = bd.build_phi(ctx.bool_type(), "").map_err(err)?;
        phi.add_incoming(&[(&ctx.bool_type().const_zero(), entry), (&same, load)]);
        Ok(phi.as_basic_value().into_int_value())
    }

    fn class_range(
        &mut self,
        id: IntValue<'ctx>,
        lo: u32,
        hi: u32,
    ) -> Result<IntValue<'ctx>, String> {
        let i32t = self.unit.ctx.i32_type();
        let bd = self.b();
        Ok(if hi == lo + 1 {
            bd.build_int_compare(
                IntPredicate::EQ,
                id,
                i32t.const_int(u64::from(lo), false),
                "",
            )
            .map_err(err)?
        } else {
            let off = bd
                .build_int_sub(id, i32t.const_int(u64::from(lo), false), "")
                .map_err(err)?;
            bd.build_int_compare(
                IntPredicate::ULT,
                off,
                i32t.const_int(u64::from(hi - lo), false),
                "",
            )
            .map_err(err)?
        })
    }

    fn unbox_int(&mut self, v: IntValue<'ctx>) -> Result<IntValue<'ctx>, String> {
        let one = self.unit.ctx.i64_type().const_int(1, false);
        self.b().build_right_shift(v, one, true, "").map_err(err)
    }

    fn set_weights(
        &self,
        br: InstructionValue<'ctx>,
        w_then: u64,
        w_else: u64,
    ) -> Result<(), String> {
        let ctx = self.unit.ctx;
        let i32t = ctx.i32_type();
        let weights = ctx.metadata_node(&[
            ctx.metadata_string("branch_weights").into(),
            i32t.const_int(w_then, false).into(),
            i32t.const_int(w_else, false).into(),
        ]);
        br.set_metadata(weights, ctx.get_kind_id("prof"))
            .map_err(err)
    }

    // Not a heap object for most Floats: those in the flonum range are
    // rotated into the tagged word inline, as `pleon_abi::flonum` does.
    fn box_float(&mut self, val: Value) -> Result<IntValue<'ctx>, String> {
        let x = self.float(val)?;
        let ctx = self.unit.ctx;
        let i64t = ctx.i64_type();
        let c = |n: u64| i64t.const_int(n, false);
        let (fast, slow) = (
            self.after("flonum")?,
            ctx.append_basic_block(self.func, "box_float"),
        );
        let join = ctx.append_basic_block(self.func, "tagged");
        let bd = self.b();
        let bits = bd
            .build_bit_cast(x, i64t, "")
            .map_err(err)?
            .into_int_value();
        let top = bd.build_right_shift(bits, c(60), false, "").map_err(err)?;
        let top = bd.build_and(top, c(7), "").map_err(err)?;
        let top = bd.build_int_sub(top, c(3), "").map_err(err)?;
        let top = bd.build_and(top, c(!1), "").map_err(err)?;
        let in_range = bd
            .build_int_compare(IntPredicate::EQ, top, c(0), "")
            .map_err(err)?;
        let odd = bd
            .build_int_compare(IntPredicate::NE, bits, c(0x3000_0000_0000_0000), "")
            .map_err(err)?;
        let in_range = bd.build_and(in_range, odd, "").map_err(err)?;
        let zero = bd
            .build_int_compare(IntPredicate::EQ, bits, c(0), "")
            .map_err(err)?;
        let fits = bd.build_or(in_range, zero, "").map_err(err)?;
        let br = bd.build_conditional_branch(fits, fast, slow).map_err(err)?;
        self.set_weights(br, EXC_WEIGHT, 1)?;
        let bd = self.b();
        bd.position_at_end(fast);
        let hi = bd.build_left_shift(bits, c(3), "").map_err(err)?;
        let lo = bd.build_right_shift(bits, c(61), false, "").map_err(err)?;
        let rot = bd.build_or(hi, lo, "").map_err(err)?;
        let rot = bd.build_and(rot, c(!1), "").map_err(err)?;
        let rot = bd.build_or(rot, c(TAG_FLONUM), "").map_err(err)?;
        let tagged = bd
            .build_select(zero, c(FLONUM_ZERO), rot, "")
            .map_err(err)?
            .into_int_value();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(slow);
        let f = self.unit.runtime(RuntimeFn::BoxFloat);
        let bd = self.b();
        let boxed = bd.build_call(f, &[x.into()], "").map_err(err)?;
        let boxed = boxed
            .try_as_basic_value()
            .basic()
            .ok_or("box_float returned void")?;
        let boxed = bd
            .build_ptr_to_int(boxed.into_pointer_value(), i64t, "")
            .map_err(err)?;
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let phi = bd.build_phi(i64t, "").map_err(err)?;
        phi.add_incoming(&[(&tagged, fast), (&boxed, slow)]);
        Ok(phi.as_basic_value().into_int_value())
    }

    fn unbox_float(&mut self, v: IntValue<'ctx>) -> Result<FloatValue<'ctx>, String> {
        let ctx = self.unit.ctx;
        let (i64t, f64t) = (ctx.i64_type(), ctx.f64_type());
        let c = |n: u64| i64t.const_int(n, false);
        let (flonum, boxed) = (
            self.after("flonum")?,
            ctx.append_basic_block(self.func, "boxed"),
        );
        let join = ctx.append_basic_block(self.func, "float");
        let bd = self.b();
        let low = bd.build_and(v, c(FLONUM_MASK), "").map_err(err)?;
        let is_flonum = bd
            .build_int_compare(IntPredicate::EQ, low, c(TAG_FLONUM), "")
            .map_err(err)?;
        let br = bd
            .build_conditional_branch(is_flonum, flonum, boxed)
            .map_err(err)?;
        self.set_weights(br, EXC_WEIGHT, 1)?;
        let bd = self.b();
        bd.position_at_end(flonum);
        let sign = bd.build_right_shift(v, c(63), false, "").map_err(err)?;
        let two = bd.build_int_sub(c(2), sign, "").map_err(err)?;
        let body = bd.build_and(v, c(!FLONUM_MASK), "").map_err(err)?;
        let w = bd.build_or(two, body, "").map_err(err)?;
        let lo = bd.build_right_shift(w, c(3), false, "").map_err(err)?;
        let hi = bd.build_left_shift(w, c(61), "").map_err(err)?;
        let bits = bd.build_or(lo, hi, "").map_err(err)?;
        let zero = bd
            .build_int_compare(IntPredicate::EQ, v, c(FLONUM_ZERO), "")
            .map_err(err)?;
        let bits = bd
            .build_select(zero, c(0), bits, "")
            .map_err(err)?
            .into_int_value();
        let small = bd
            .build_bit_cast(bits, f64t, "")
            .map_err(err)?
            .into_float_value();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(boxed);
        let p = bd
            .build_int_to_ptr(v, self.unit.ptr().into_pointer_type(), "")
            .map_err(err)?;
        let at = self.field_ptr(p, offset_of!(RFloat, value))?;
        let bd = self.b();
        let big = bd.build_load(f64t, at, "").map_err(err)?;
        let (kind, empty) = self.unit.invariant_load;
        big.as_instruction_value()
            .ok_or("float load is not an instruction")?
            .set_metadata(empty, kind)
            .map_err(err)?;
        let big = big.into_float_value();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let phi = bd.build_phi(f64t, "").map_err(err)?;
        phi.add_incoming(&[(&small, flonum), (&big, boxed)]);
        Ok(phi.as_basic_value().into_float_value())
    }

    fn truthy(&self, v: Value) -> Result<IntValue<'ctx>, String> {
        let v = self.int(v)?;
        // Not a compare of the widened bool: its i1 is the condition itself.
        if let Some(i) = v
            .as_instruction()
            .filter(|i| i.get_opcode() == InstructionOpcode::ZExt)
            && let Some(BasicValueEnum::IntValue(c)) = i.get_operand(0).and_then(|o| o.value())
            && c.get_type().get_bit_width() == 1
        {
            return Ok(c);
        }
        self.b()
            .build_int_compare(IntPredicate::NE, v, v.get_type().const_zero(), "")
            .map_err(err)
    }

    fn call_vtable(&mut self, dst: Option<Value>, slot: u32, args: &[Value]) -> Result<(), String> {
        let (table, base) = self.unit.vtable(slot)?;
        let ctx = self.unit.ctx;
        let i64t = ctx.i64_type();
        let obj = self.get(*args.first().ok_or("a vtable call without self")?)?;
        let at = self.field_ptr(obj.into_pointer_value(), offset_of!(Header, class_id))?;
        let ptr = self.unit.ptr();
        let id = self.load_class_id(at)?;
        let bd = self.b();
        let id = bd.build_int_z_extend(id, i64t, "").map_err(err)?;
        let index = bd
            .build_int_sub(id, i64t.const_int(u64::from(base), false), "")
            .map_err(err)?;
        // SAFETY: a receiver's class is in the table's subtree, which the checker
        // resolved from the class hierarchy.
        let entry = unsafe { bd.build_in_bounds_gep(ptr, table.as_pointer_value(), &[index], "") }
            .map_err(err)?;
        let callee = bd
            .build_load(ptr, entry, "")
            .map_err(err)?
            .into_pointer_value();
        self.call_ptr(dst, callee, args)
    }

    // Not a call: `ARGV` is built before the program runs and never replaced.
    fn load_argv(&mut self, dst: Value) -> Result<(), String> {
        let ptr = self.unit.ptr();
        let argv = self.unit.argv_load();
        let v = self
            .b()
            .build_load(ptr, argv.global.as_pointer_value(), "")
            .map_err(err)?;
        let load = v.as_instruction_value().ok_or("argv is not a load")?;
        let (kind, empty) = self.unit.invariant_load;
        load.set_metadata(empty, kind).map_err(err)?;
        self.array_ptr_metadata(load, argv.array)?;
        self.set(dst, v);
        Ok(())
    }

    fn array_ptr_metadata(
        &self,
        load: InstructionValue<'ctx>,
        a: ArrayPtr<'ctx>,
    ) -> Result<(), String> {
        let (_, empty) = self.unit.invariant_load;
        load.set_metadata(empty, a.nonnull).map_err(err)?;
        load.set_metadata(a.align.1, a.align.0).map_err(err)?;
        load.set_metadata(a.deref.1, a.deref.0).map_err(err)?;
        Ok(())
    }

    fn object_slot_metadata(&self, load: InstructionValue<'ctx>) -> Result<(), String> {
        let ctx = self.unit.ctx;
        let (_, empty) = self.unit.invariant_load;
        let align = ctx.metadata_node(&[ctx.i64_type().const_int(8, false).into()]);
        load.set_metadata(empty, ctx.get_kind_id("noundef"))
            .map_err(err)?;
        load.set_metadata(align, ctx.get_kind_id("align"))
            .map_err(err)?;
        let size = ctx.i64_type().const_int(size_of::<Header>() as u64, false);
        let deref = ctx.metadata_node(&[size.into()]);
        load.set_metadata(deref, ctx.get_kind_id("dereferenceable_or_null"))
            .map_err(err)?;
        Ok(())
    }

    fn load_class_id(&self, at: PointerValue<'ctx>) -> Result<IntValue<'ctx>, String> {
        let ctx = self.unit.ctx;
        let id = self.b().build_load(ctx.i32_type(), at, "").map_err(err)?;
        let load = id.as_instruction_value().ok_or("class id is not a load")?;
        let (kind, empty) = self.unit.invariant_load;
        load.set_metadata(empty, kind).map_err(err)?;
        Ok(id.into_int_value())
    }

    fn call_ptr(
        &mut self,
        dst: Option<Value>,
        callee: PointerValue<'ctx>,
        args: &[Value],
    ) -> Result<(), String> {
        let params: SmallVec<[Repr; 4]> = args.iter().map(|&a| self.f.repr(a)).collect();
        let ret = dst.map(|d| self.f.repr(d));
        let fn_ty = self.unit.fn_type(&params, ret);
        let vals = self.args(args)?;
        let call = self
            .b()
            .build_indirect_call(fn_ty, callee, &vals, "")
            .map_err(err)?;
        call.add_attribute(AttributeLoc::Function, self.unit.nounwind);
        call.add_attribute(AttributeLoc::Function, self.unit.nomerge);
        if let Some(d) = dst {
            let v = call
                .try_as_basic_value()
                .basic()
                .ok_or_else(|| format!("{d} is the result of a void call"))?;
            self.set(d, v);
        }
        Ok(())
    }

    fn call(
        &mut self,
        f: FunctionValue<'ctx>,
        dst: Option<Value>,
        args: &[Value],
    ) -> Result<CallSiteValue<'ctx>, String> {
        let vals = self.args(args)?;
        let call = self.b().build_call(f, &vals, "").map_err(err)?;
        call.set_call_convention(f.get_call_conventions());
        if let Some(d) = dst {
            let v = call
                .try_as_basic_value()
                .basic()
                .ok_or_else(|| format!("{d} is the result of a void call"))?;
            self.set(d, v);
        }
        Ok(call)
    }

    fn clear_fields(&self, obj: Value, size: Value) -> Result<(), String> {
        let obj = self.get(obj)?.into_pointer_value();
        let at = self.field_ptr(obj, size_of::<Header>())?;
        let i64t = self.unit.ctx.i64_type();
        let header = i64t.const_int(size_of::<Header>() as u64, false);
        let size = self.int(size)?;
        let bd = self.b();
        let bytes = bd.build_int_nuw_sub(size, header, "").map_err(err)?;
        let zero = self.unit.ctx.i8_type().const_zero();
        bd.build_memset(at, align_of::<u64>() as u32, zero, bytes)
            .map_err(err)?;
        Ok(())
    }

    // Not on a Float or raw Integer: no bit pattern there is free to mark as excluded.
    fn mark_present(&self, dst: Value, inst: Option<InstructionValue<'ctx>>) -> Result<(), String> {
        let Some(inst) = inst.filter(|_| self.f.present.contains(&dst)) else {
            return Ok(());
        };
        let ctx = self.unit.ctx;
        let (kind, node) = match self.f.repr(dst) {
            Repr::Ptr => ("nonnull", ctx.metadata_node(&[])),
            Repr::Tagged => {
                let ty = ctx.i64_type();
                let nil = ty.const_int(TAG_NIL, false);
                let after = ty.const_int(TAG_NIL.wrapping_add(1), false);
                ("range", ctx.metadata_node(&[after.into(), nil.into()]))
            }
            Repr::I8 => {
                let ty = ctx.i8_type();
                (
                    "range",
                    ctx.metadata_node(&[ty.const_zero().into(), ty.const_int(2, false).into()]),
                )
            }
            _ => return Ok(()),
        };
        inst.set_metadata(node, ctx.get_kind_id(kind)).map_err(err)
    }

    fn narrow_known(&self, dst: Value, inst: Option<InstructionValue<'ctx>>) -> Result<(), String> {
        let (Some(&(lo, hi)), Some(inst)) = (self.f.known.get(&dst), inst) else {
            return Ok(());
        };
        if self.f.repr(dst) != Repr::Tagged {
            return Ok(());
        }
        let (Some(lo), Some(hi)) = (
            lo.checked_mul(2).and_then(|l| l.checked_add(1)),
            hi.checked_mul(2).and_then(|h| h.checked_add(2)),
        ) else {
            return Ok(());
        };
        let ctx = self.unit.ctx;
        let ty = ctx.i64_type();
        let bound = |v: i64| ty.const_int(v as u64, true).into();
        let range = match self.f.holey.contains(&dst) {
            // Not the fixnum words alone: the slot may hold 0, and LLVM
            // would drop the test for it.
            true if hi < 0 => ctx.metadata_node(&[bound(lo), bound(hi), bound(0), bound(1)]),
            true if lo > 1 => ctx.metadata_node(&[bound(0), bound(1), bound(lo), bound(hi)]),
            true if lo == 1 => ctx.metadata_node(&[bound(0), bound(hi)]),
            true if hi == 0 => ctx.metadata_node(&[bound(lo), bound(1)]),
            _ => ctx.metadata_node(&[bound(lo), bound(hi)]),
        };
        inst.set_metadata(range, ctx.get_kind_id("range"))
            .map_err(err)?;
        if inst.get_opcode() == InstructionOpcode::Load && !self.f.speculated.contains(&dst) {
            inst.set_metadata(self.unit.invariant_load.1, ctx.get_kind_id("noundef"))
                .map_err(err)?;
        }
        Ok(())
    }

    fn narrow_result(&self, func: RuntimeFn, call: CallSiteValue<'ctx>) -> Result<(), String> {
        let (Some((lo, hi)), Some(ret)) = (func.ret_range(), func.ret()) else {
            return Ok(());
        };
        let ty = (self.unit.ty(ret))
            .ok_or("a ranged result")?
            .into_int_type();
        let ctx = self.unit.ctx;
        let range = ctx.metadata_node(&[
            ty.const_int(lo as u64, true).into(),
            ty.const_int(hi as u64, true).into(),
        ]);
        let value = call.try_as_basic_value().basic();
        if let Some(inst) = value.and_then(|v| v.as_instruction_value()) {
            inst.set_metadata(range, ctx.get_kind_id("range"))
                .map_err(err)?;
        }
        Ok(())
    }

    fn int_ovf(
        &mut self,
        op: OverflowOp,
        dst: Value,
        a: Value,
        b: Value,
        on_ovf: BlockId,
    ) -> Result<(), String> {
        let (va, vb) = (a, b);
        let (a, b) = (self.int(a)?, self.int(b)?);
        let decl = self.unit.overflow_fn(op)?;
        let bd = self.b();
        let pair = bd
            .build_call(decl, &[a.into(), b.into()], "")
            .map_err(err)?
            .try_as_basic_value()
            .basic()
            .ok_or("overflow intrinsic returned void")?
            .into_struct_value();
        let v = bd.build_extract_value(pair, 0, "").map_err(err)?;
        let of = bd.build_extract_value(pair, 1, "").map_err(err)?;
        let w = v.into_int_value();
        // Not in a cold copy, a debug build, or `x + x`: no gain there.
        // Not `va != vb`: two retags of one value are `x + x` too.
        let hot = self.unit.release
            && !self.f.cont
            && a != b
            && !(a.is_const() && b.is_const())
            && self.preds.get(on_ovf.0 as usize) == Some(&1);
        let dies = |v: Value, x: IntValue<'ctx>| !x.is_const() && self.dies_at(v, on_ovf);
        let remat = match op {
            _ if !hot => None,
            // Not the operand that outlives the add: rebuilding it saves no register.
            OverflowOp::Add if dies(va, a) => Some((a, w, b, true)),
            OverflowOp::Add if dies(vb, b) => Some((b, w, a, true)),
            OverflowOp::Add => None,
            OverflowOp::Sub if dies(va, a) => Some((a, w, b, false)),
            OverflowOp::Sub if dies(vb, b) => Some((b, a, w, true)),
            OverflowOp::Sub => None,
            // Not Mul: the wrapped product does not determine its operands.
            OverflowOp::Mul => None,
        };
        if let Some((of, lhs, rhs, sub)) = remat {
            let at = self.b().get_current_debug_location();
            self.remat.insert(
                on_ovf.0,
                Remat {
                    of,
                    lhs,
                    rhs,
                    sub,
                    at,
                },
            );
        }
        self.branch_on_overflow(of.into_int_value(), on_ovf)?;
        self.set(dst, v);
        Ok(())
    }

    fn dies_at(&self, v: Value, on_ovf: BlockId) -> bool {
        if !self.hot_ovf || on_ovf.0 as usize == self.at {
            return false;
        }
        // Not eager: a function with no candidate never needs liveness.
        let live = self.live.get_or_init(|| {
            let order = self.f.reverse_postorder();
            FastLive::new(self.f, &order)
        });
        let root = live.root(v);
        let mut cache = self.last_read.borrow_mut();
        let last = match &mut *cache {
            Some((b, last)) if *b == self.at => last,
            slot => &mut slot.insert((self.at, self.last_reads(live))).1,
        };
        last.get(&root).is_none_or(|&p| p <= self.idx)
            && !(self.f.blocks[on_ovf.0 as usize].insts.iter())
                .flat_map(Inst::successors)
                .any(|(t, _)| live.live_in(t.0, root))
    }

    // Not a scan per query: quadratic in a block full of checks.
    fn last_reads(&self, live: &FastLive) -> FxHashMap<u32, usize> {
        let insts = &self.f.blocks[self.at].insts;
        let mut last: FxHashMap<u32, usize> = FxHashMap::default();
        for i in insts {
            if let Inst::IAddOvf { a, b, .. } | Inst::ISubOvf { a, b, .. } = i {
                last.insert(live.root(*a), 0);
                last.insert(live.root(*b), 0);
            }
        }
        let mut seen = FxHashSet::default();
        for (j, i) in insts.iter().enumerate().rev() {
            let roots = i
                .uses()
                .map(|u| live.root(u))
                .filter(|r| last.contains_key(r));
            let roots: SmallVec<[u32; 4]> = roots.collect();
            for r in roots {
                if seen.insert(r) {
                    last.insert(r, j);
                }
            }
            for (t, _) in i.successors() {
                for (&r, p) in last.iter_mut() {
                    if !seen.contains(&r) && live.live_in(t.0, r) {
                        *p = j;
                        seen.insert(r);
                    }
                }
            }
        }
        last.retain(|r, _| seen.contains(r));
        last
    }

    // Not the operand itself: a two-operand x86 `add` overwrites it, costing a `mov`.
    fn remat_operand(&mut self, block: u32) -> Result<(), String> {
        let Some(r) = self.remat.remove(&block) else {
            return Ok(());
        };
        let bd = self.b();
        match r.at {
            Some(at) => bd.set_current_debug_location(at),
            None => bd.unset_current_debug_location(),
        }
        let v = if r.sub {
            bd.build_int_sub(r.lhs, r.rhs, "").map_err(err)?
        } else {
            bd.build_int_add(r.lhs, r.rhs, "").map_err(err)?
        };
        self.swap = Some((r.of.into(), v.into()));
        Ok(())
    }

    fn assume_odd(&self, word: IntValue<'ctx>) -> Result<(), String> {
        let ty = word.get_type();
        let bd = self.b();
        let low = bd
            .build_and(word, ty.const_int(1, false), "")
            .map_err(err)?;
        let odd =
            (bd.build_int_compare(IntPredicate::NE, low, ty.const_zero(), "")).map_err(err)?;
        self.assume(odd)
    }

    fn branch_on_overflow(&mut self, of: IntValue<'ctx>, on_ovf: BlockId) -> Result<(), String> {
        let ovf = self.edge(on_ovf, &[])?;
        let here = self.b().get_insert_block().ok_or("no insert block")?;
        let cont = self.unit.ctx.insert_basic_block_after(here, "cont");
        let br = (self.b())
            .build_conditional_branch(of, ovf, cont)
            .map_err(err)?;
        if self.f.cold.contains(&on_ovf) {
            self.set_weights(br, 1, EXC_WEIGHT)?;
        }
        self.b().position_at_end(cont);
        Ok(())
    }

    // Not a select between both directions: the count is almost always in
    // the width, so one compare guards a plain shift and the rest goes cold.
    fn shift_checked(
        &mut self,
        a: IntValue<'ctx>,
        b: IntValue<'ctx>,
        left: bool,
        on_ovf: BlockId,
    ) -> Result<IntValue<'ctx>, String> {
        let i64t = self.unit.ctx.i64_type();
        let fits = left.then(|| a.get_sign_extended_constant()).flatten();
        let limit = match fits {
            Some(c) => fixnum_shl_max(c) + 1,
            None if left => 63,
            None => 64,
        };
        let (fast, slow) = (self.after("shift")?, self.after("shift.wide")?);
        let join = self.unit.ctx.insert_basic_block_after(slow, "shift.join");
        let bd = self.b();
        let in_width = bd
            .build_int_compare(IntPredicate::ULT, b, i64t.const_int(limit, false), "")
            .map_err(err)?;
        let br = bd
            .build_conditional_branch(in_width, fast, slow)
            .map_err(err)?;
        self.set_weights(br, EXC_WEIGHT, 1)?;
        self.b().position_at_end(fast);
        let near = match fits {
            Some(c) => {
                let v = self.b().build_left_shift(a, b, "").map_err(err)?;
                Self::no_wrap(v, c >= 0)?;
                v
            }
            None => self.shift_in_width(a, b, left, on_ovf)?,
        };
        let near_end = self.b().get_insert_block().ok_or("no insert block")?;
        self.b().build_unconditional_branch(join).map_err(err)?;
        self.b().position_at_end(slow);
        let far = self.shift_any(a, b, left, on_ovf)?;
        let far_end = self.b().get_insert_block().ok_or("no insert block")?;
        let bd = self.b();
        bd.build_unconditional_branch(join).map_err(err)?;
        bd.position_at_end(join);
        let phi = bd.build_phi(i64t, "").map_err(err)?;
        phi.add_incoming(&[(&near, near_end), (&far, far_end)]);
        Ok(phi.as_basic_value().into_int_value())
    }

    fn shift_any(
        &mut self,
        a: IntValue<'ctx>,
        b: IntValue<'ctx>,
        left: bool,
        on_ovf: BlockId,
    ) -> Result<IntValue<'ctx>, String> {
        let i64t = self.unit.ctx.i64_type();
        let bd = self.b();
        let zero = i64t.const_zero();
        let max = i64t.const_int(63, false);
        let left_max = i64t.const_int(62, false);
        let one = i64t.const_int(1, false);
        let b_neg = bd
            .build_int_compare(IntPredicate::SLT, b, zero, "")
            .map_err(err)?;
        let nonzero = bd
            .build_int_compare(IntPredicate::NE, a, zero, "")
            .map_err(err)?;
        // Not signed counts: -i64::MIN wraps to 2**63, which as
        // unsigned is past the width like the shift it stands for.
        let neg = bd.build_int_sub(zero, b, "").map_err(err)?;
        let clamp = |n, max| -> Result<IntValue<'_>, String> {
            let past = bd
                .build_int_compare(IntPredicate::UGT, n, max, "")
                .map_err(err)?;
            let v = bd.build_select(past, max, n, "").map_err(err)?;
            Ok(v.into_int_value())
        };
        let (v, of) = if left {
            let down_n = clamp(neg, max)?;
            let right = bd.build_right_shift(a, down_n, true, "").map_err(err)?;
            let pos = bd.build_not(b_neg, "").map_err(err)?;
            let of = bd.build_and(pos, nonzero, "").map_err(err)?;
            let v = bd.build_select(b_neg, right, a, "").map_err(err)?;
            (v.into_int_value(), of)
        } else {
            let up_n = clamp(neg, left_max)?;
            let shifted = bd.build_left_shift(a, up_n, "").map_err(err)?;
            let up_n1 = bd.build_int_nsw_add(up_n, one, "").map_err(err)?;
            if let Some(i) = up_n1.as_instruction() {
                i.set_no_unsigned_wrap_flag(true)
                    .map_err(|e| e.to_string())?;
            }
            let widened = bd.build_left_shift(a, up_n1, "").map_err(err)?;
            let back = bd
                .build_right_shift(widened, up_n1, true, "")
                .map_err(err)?;
            let lost = bd
                .build_int_compare(IntPredicate::NE, back, a, "")
                .map_err(err)?;
            let wide = bd
                .build_int_compare(IntPredicate::UGT, neg, left_max, "")
                .map_err(err)?;
            let wide_lost = bd.build_and(wide, nonzero, "").map_err(err)?;
            let lost = bd.build_or(lost, wide_lost, "").map_err(err)?;
            let of = bd.build_and(b_neg, lost, "").map_err(err)?;
            let sign = bd.build_right_shift(a, max, true, "").map_err(err)?;
            let v = bd.build_select(b_neg, shifted, sign, "").map_err(err)?;
            (v.into_int_value(), of)
        };
        self.branch_on_overflow(of, on_ovf)?;
        Ok(v)
    }

    fn shift_in_width(
        &mut self,
        a: IntValue<'ctx>,
        n: IntValue<'ctx>,
        left: bool,
        on_ovf: BlockId,
    ) -> Result<IntValue<'ctx>, String> {
        let bd = self.b();
        if !left {
            return bd.build_right_shift(a, n, true, "").map_err(err);
        }
        if let Some(c) = a.get_sign_extended_constant() {
            let shifted = bd.build_left_shift(a, n, "").map_err(err)?;
            Self::no_wrap(shifted, c >= 0)?;
            let max = n.get_type().const_int(fixnum_shl_max(c), false);
            let of = bd
                .build_int_compare(IntPredicate::UGT, n, max, "")
                .map_err(err)?;
            self.branch_on_overflow(of, on_ovf)?;
            return Ok(shifted);
        }
        // Not `shl` by n alone: the result is tagged next, so it must also fit
        // one bit narrower. n + 1 never reaches 64 here.
        let n1 = bd
            .build_int_nuw_add(n, n.get_type().const_int(1, false), "")
            .map_err(err)?;
        let up = bd.build_left_shift(a, n1, "").map_err(err)?;
        let back = bd.build_right_shift(up, n1, true, "").map_err(err)?;
        let of = bd
            .build_int_compare(IntPredicate::NE, back, a, "")
            .map_err(err)?;
        // Not a second variable shift: once tagged, `up >> 1` folds into `up`.
        let shifted = bd
            .build_right_shift(up, n.get_type().const_int(1, false), true, "")
            .map_err(err)?;
        if let Some(i) = shifted.as_instruction() {
            i.set_exact_flag(true).map_err(|e| e.to_string())?;
        }
        self.branch_on_overflow(of, on_ovf)?;
        Ok(shifted)
    }

    fn no_wrap(v: IntValue<'ctx>, unsigned: bool) -> Result<(), String> {
        if let Some(i) = v.as_instruction() {
            i.set_no_signed_wrap_flag(true).map_err(|e| e.to_string())?;
            if unsigned {
                i.set_no_unsigned_wrap_flag(true)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn assume(&self, cond: IntValue<'ctx>) -> Result<(), String> {
        let f = Intrinsic::find("llvm.assume")
            .and_then(|i| i.get_declaration(&self.unit.module, &[]))
            .ok_or("missing intrinsic llvm.assume")?;
        self.b().build_call(f, &[cond.into()], "").map_err(err)?;
        Ok(())
    }

    fn floor_adjust(&self, r: IntValue<'ctx>, b: IntValue<'ctx>) -> Result<IntValue<'ctx>, String> {
        let bd = self.b();
        let zero = r.get_type().const_zero();
        let nonzero = bd
            .build_int_compare(IntPredicate::NE, r, zero, "")
            .map_err(err)?;
        let signs = bd.build_xor(r, b, "").map_err(err)?;
        let differ = bd
            .build_int_compare(IntPredicate::SLT, signs, zero, "")
            .map_err(err)?;
        bd.build_and(nonzero, differ, "").map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir::FuncId;
    use smallvec::smallvec;

    #[test]
    fn fixnum_shl_max_is_the_largest_count_that_stays_fixnum() {
        let fits = |c: i64, n: u64| {
            let v = i128::from(c) << n;
            (-(1i128 << 62)..(1i128 << 62)).contains(&v)
        };
        for c in [
            0,
            1,
            -1,
            -2,
            3,
            -3,
            1 << 61,
            (1 << 62) - 1,
            -(1 << 62),
            -(1 << 61),
        ] {
            let max = fixnum_shl_max(c);
            assert!(c == 0 || max <= 62);
            if c != 0 {
                assert!(fits(c, max), "{c} << {max}");
                assert!(!fits(c, max + 1), "{c} << {}", max + 1);
            }
        }
    }

    // Not kept in memory by the production API: inkwell's buffer cannot outlive
    // the context, so the tests that inspect bytes read the file back.
    fn emit_bytes(
        opt: OptLevel,
        emit: impl FnOnce(&Codegen, &Path) -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("pleon-codegen-{n}-{}.o", std::process::id()));
        let result = emit(&Codegen::new(opt)?, &path).map(|()| std::fs::read(&path).unwrap());
        let _ = std::fs::remove_file(&path);
        result
    }

    fn emit_unit(funcs: &[Function], opt: OptLevel) -> Result<Vec<u8>, String> {
        emit_bytes(opt, |c, out| {
            c.emit_unit(
                funcs,
                &Shared::default(),
                &FxHashSet::default(),
                Artifact::Object,
                out,
            )
        })
    }

    fn emit_glue(inits: &[String], opt: OptLevel) -> Result<Vec<u8>, String> {
        emit_bytes(opt, |c, out| c.emit_glue(inits, &Program::default(), out))
    }

    #[test]
    fn symbols_are_unique_for_operator_methods() {
        assert_ne!(
            method_symbol("Point", "+", false),
            method_symbol("Point", "-", false)
        );
        assert_ne!(
            method_symbol("Point", "new", true),
            method_symbol("Point", "new", false)
        );
    }

    #[test]
    fn symbols_do_not_collide_across_escape_widths() {
        assert_ne!(unit_symbol("lib/a.rb"), unit_symbol("lib\u{2fa}.rb"));
    }

    #[test]
    fn symbols_do_not_collide_across_class_and_method_boundary() {
        assert_ne!(
            method_symbol("XI", "foo", false),
            method_symbol("X", "Ifoo", false)
        );
    }

    #[test]
    fn params_without_run_time_value_do_not_shift_arguments() {
        let mut callee = Function::new("callee");
        let (nil, x) = (callee.new_value(Repr::None), callee.new_value(Repr::I64));
        callee.blocks[0].params = smallvec![nil, x];
        callee.blocks[0].insts = vec![Inst::Return { value: None }];

        let mut caller = Function::new("caller");
        let arg = caller.new_value(Repr::I64);
        caller.blocks[0].insts = vec![
            Inst::ConstInt { dst: arg, val: 7 },
            Inst::CallStatic {
                dst: None,
                func: FuncId(0),
                args: smallvec![arg],
            },
            Inst::Return { value: None },
        ];
        assert!(emit_unit(&[callee, caller], OptLevel::Debug).is_ok());
    }

    #[test]
    fn block_params_without_run_time_value_take_no_argument() {
        let mut f = Function::new("f");
        let target = f.new_block();
        let (nil, x, arg) = (
            f.new_value(Repr::None),
            f.new_value(Repr::I64),
            f.new_value(Repr::I64),
        );
        f.block_mut(target).params = smallvec![nil, x];
        f.block_mut(target).insts = vec![Inst::Return { value: None }];
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: arg, val: 7 },
            Inst::Jump {
                target,
                args: smallvec![arg],
            },
        ];
        assert!(emit_unit(&[f], OptLevel::Debug).is_ok());
    }

    #[test]
    fn unit_initializer_must_match_the_signature_glue_calls() {
        let mut init = Function::new(unit_symbol("a.rb"));
        let p = init.new_value(Repr::I64);
        init.blocks[0].params = smallvec![p];
        init.blocks[0].insts = vec![Inst::Return { value: None }];
        assert!(emit_unit(&[init], OptLevel::Debug).is_err());

        let mut init = Function::new(unit_symbol("a.rb"));
        init.ret = Some(Repr::I64);
        let v = init.new_value(Repr::I64);
        init.blocks[0].insts = vec![
            Inst::ConstInt { dst: v, val: 0 },
            Inst::Return { value: Some(v) },
        ];
        assert!(emit_unit(&[init], OptLevel::Debug).is_err());

        assert!(emit_glue(&["init".to_string()], OptLevel::Debug).is_err());
    }

    #[test]
    fn elf_objects_do_not_ask_for_an_executable_stack() {
        use object::Object;
        let bytes = emit_unit(&[returning_nothing("f")], OptLevel::Debug).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let has_note = file.section_by_name(".note.GNU-stack").is_some();
        assert_eq!(has_note, file.format() == object::BinaryFormat::Elf);
    }

    fn returning_nothing(name: &str) -> Function {
        let mut f = Function::new(name);
        f.blocks[0].insts = vec![Inst::Return { value: None }];
        f
    }

    #[test]
    fn calls_are_recorded_for_backtraces() {
        use object::{Object, ObjectSection};
        let mut caller = Function::new("caller");
        caller.sites.push(crate::mir::Site {
            frames: Box::new([crate::mir::SiteFrame {
                file: "a.rb".into(),
                line: 3,
                label: "Object#caller".into(),
            }]),
            note: None,
        });
        caller.blocks[0].insts = vec![
            Inst::SetSite { site: SiteId(0) },
            Inst::CallStatic {
                dst: None,
                func: FuncId(0),
                args: smallvec![],
            },
            Inst::Return { value: None },
        ];
        let funcs = [returning_nothing("callee"), caller];
        let bytes = emit_unit(&funcs, OptLevel::Debug).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let name = match file.format() {
            object::BinaryFormat::MachO => "__pleon_bt",
            _ => "pleon_bt",
        };
        let entry = 3 * size_of::<usize>() as u64;
        assert_eq!(file.section_by_name(name).map(|s| s.size()), Some(entry));
    }

    #[test]
    fn calls_that_never_return_are_recorded_for_backtraces_in_release() {
        use object::{Object, ObjectSection};
        let mut raiser = Function::new("raiser");
        raiser.sites.push(crate::mir::Site {
            frames: Box::new([]),
            note: None,
        });
        let site = raiser.new_value(Repr::Raw);
        raiser.blocks[0].insts = vec![Inst::ConstSite {
            dst: site,
            site: crate::mir::SiteId(0),
        }];
        // Not a single raise: O3 would inline it, leaving no call to record.
        for n in 0..64 {
            let val = raiser.new_value(Repr::I64);
            raiser.blocks[0].insts.extend([
                Inst::ConstInt { dst: val, val: n },
                Inst::CallRuntime {
                    dst: None,
                    func: RuntimeFn::PutsI64,
                    args: smallvec![val],
                },
            ]);
        }
        raiser.blocks[0].insts.extend([
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::ZeroDivision,
                args: smallvec![site],
            },
            Inst::Unreachable,
        ]);
        let mut caller = Function::new("caller");
        caller.sites.push(crate::mir::Site {
            frames: Box::new([crate::mir::SiteFrame {
                file: "a.rb".into(),
                line: 3,
                label: "Object#caller".into(),
            }]),
            note: None,
        });
        caller.blocks[0].insts = vec![
            Inst::SetSite {
                site: crate::mir::SiteId(0),
            },
            Inst::CallStatic {
                dst: None,
                func: FuncId(0),
                args: smallvec![],
            },
            Inst::Unreachable,
        ];
        let exported = ["raiser", "caller"].map(String::from).into_iter().collect();
        let bytes = emit_bytes(OptLevel::Release, |c, out| {
            c.emit_unit(
                &[raiser, caller],
                &Shared::default(),
                &exported,
                Artifact::Object,
                out,
            )
        })
        .unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let name = match file.format() {
            object::BinaryFormat::MachO => "__pleon_bt",
            _ => "pleon_bt",
        };
        let entry = 3 * size_of::<usize>() as u64;
        assert_eq!(file.section_by_name(name).map(|s| s.size()), Some(entry));
    }

    #[test]
    fn blocks_are_translated_in_reverse_postorder() {
        let f = crate::mir::tests::defined_in_later_block_used_in_earlier_block();
        assert!(emit_unit(&[f], OptLevel::Debug).is_ok());
    }

    #[test]
    fn call_result_must_match_callee_return_type() {
        let mut callee = Function::new("callee");
        callee.ret = Some(Repr::I64);
        let v = callee.new_value(Repr::I64);
        callee.blocks[0].insts = vec![
            Inst::ConstInt { dst: v, val: 1 },
            Inst::Return { value: Some(v) },
        ];

        let mut caller = Function::new("caller");
        let d = caller.new_value(Repr::F64);
        caller.blocks[0].insts = vec![
            Inst::CallStatic {
                dst: Some(d),
                func: FuncId(0),
                args: smallvec![],
            },
            Inst::Return { value: None },
        ];
        let err = emit_unit(&[callee, caller], OptLevel::Debug).unwrap_err();
        assert!(err.contains("expected I64"), "{err}");
    }

    #[test]
    fn apple_arm64_is_scheduled_for_apple_cores() {
        let cpu = |t: &str| {
            let tm = target_machine(OptLevel::Release, &TargetTriple::create(t)).unwrap();
            tm.get_cpu().to_string_lossy().into_owned()
        };
        if cfg!(target_arch = "aarch64") {
            assert_eq!(cpu("arm64-apple-macosx11.0"), "apple-m1");
            assert_eq!(cpu("aarch64-apple-macosx11.0"), "apple-m1");
            assert_eq!(cpu("aarch64-unknown-linux-gnu"), "generic");
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn apple_arm64_does_not_run_the_machine_scheduler() {
        let ir = "@g = global i8 0\n\
                  define void @f() {\n  store i8 1, ptr @g\n  ret void\n}\n";
        let triple = TargetTriple::create("arm64-apple-macosx11.0");
        let tm = target_machine(OptLevel::Release, &triple).unwrap();
        let context = inkwell::context::Context::create();
        let buf =
            inkwell::memory_buffer::MemoryBuffer::create_from_memory_range_copy(ir.as_bytes(), "t");
        let module = context.create_module_from_ir(buf).unwrap();
        module.set_triple(&triple);
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        let asm = tm
            .write_to_memory_buffer(&module, inkwell::targets::FileType::Assembly)
            .unwrap();
        let asm = String::from_utf8_lossy(asm.as_slice()).into_owned();
        let adrp = asm.find("adrp").expect(&asm);
        let mov = asm.find("mov\tw").expect(&asm);
        assert!(adrp < mov, "{asm}");
    }

    #[test]
    fn macos_version_must_be_numeric() {
        assert!(is_macos_version("10.12"));
        assert!(is_macos_version("14"));
        assert!(is_macos_version("13.5.1"));
        assert!(!is_macos_version("11.0.0.1"));
        assert!(!is_macos_version(""));
        assert!(!is_macos_version("11-linux"));
    }

    #[test]
    fn duplicate_and_reserved_symbols_are_rejected() {
        let twice = [returning_nothing("f"), returning_nothing("f")];
        assert!(emit_unit(&twice, OptLevel::Debug).is_err());
        assert!(emit_unit(&[returning_nothing("main")], OptLevel::Debug).is_err());
        assert!(emit_unit(&[returning_nothing("pleon_rt_init")], OptLevel::Debug).is_err());
        let init = "init".to_string();
        assert!(emit_glue(&[init.clone(), init], OptLevel::Debug).is_err());
        for reserved in ["main", "pleon_rt_init", "pleon_rt_alloc"] {
            assert!(emit_glue(&[reserved.to_string()], OptLevel::Debug).is_err());
        }
    }

    #[test]
    fn malformed_deployment_target_is_an_error() {
        assert_eq!(macos_deployment_target(Some("14.2")), Ok("14.2"));
        assert!(macos_deployment_target(Some("sonoma")).is_err());
        assert!(macos_deployment_target(None).is_ok());
    }

    #[test]
    fn only_the_unit_initializer_is_visible_to_the_linker() {
        use object::{Object, ObjectSymbol};
        let init = unit_symbol("a.rb");
        let funcs = [returning_nothing(&init), returning_nothing("helper")];
        let bytes = emit_unit(&funcs, OptLevel::Debug).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let global: Vec<_> = (file.symbols())
            .filter(|s| s.is_global() && s.is_definition())
            .map(|s| s.name().unwrap().to_string())
            .collect();
        assert_eq!(global.len(), 1, "{global:?}");
        assert!(global[0].ends_with(&init), "{global:?}");
    }

    #[test]
    fn a_present_element_load_excludes_nil_by_its_representation() {
        let mut f = Function::new(method_symbol("Object", "present", false));
        let (arr, i) = (f.new_value(Repr::Ptr), f.new_value(Repr::I64));
        f.blocks[0].params = smallvec::smallvec![arr, i];
        for repr in [Repr::Ptr, Repr::I8, Repr::Tagged] {
            let dst = f.new_value(repr);
            f.present.insert(dst);
            f.blocks[0].insts.push(Inst::ArrayGet {
                dst,
                arr,
                index: i,
                data: None,
            });
        }
        f.blocks[0].insts.push(Inst::Return { value: None });
        let bytes = emit_bytes(OptLevel::Debug, |c, out| {
            c.emit_unit(
                &[f],
                &Shared::default(),
                &FxHashSet::default(),
                Artifact::Ir,
                out,
            )
        })
        .unwrap();
        let ir = String::from_utf8(bytes).unwrap();
        let marked = |ty: &str, kind: &str| {
            let at = format!("load {ty}, ptr");
            ir.lines().any(|l| l.contains(&at) && l.contains(kind))
        };
        assert!(marked("ptr", "!nonnull"), "{ir}");
        assert!(marked("i8", "!range"), "{ir}");
        assert!(marked("i64", "!range"), "{ir}");
    }

    #[test]
    fn runtime_declarations_tell_llvm_what_they_touch() {
        let mut f = Function::new(method_symbol("Object", "attrs", false));
        let (i, x, s) = (
            f.new_value(Repr::I64),
            f.new_value(Repr::F64),
            f.new_value(Repr::Ptr),
        );
        let raw = f.new_value(Repr::Raw);
        let call = |f: &mut Function, func: RuntimeFn, args: &[Value]| Inst::CallRuntime {
            dst: func.ret().map(|r| f.new_value(r)),
            func,
            args: args.iter().copied().collect(),
        };
        f.blocks[0].params = smallvec::smallvec![i, x, s, raw];
        f.sites.push(crate::mir::Site {
            frames: Box::new([]),
            note: None,
        });
        let site = f.new_value(Repr::Raw);
        let insts = vec![
            Inst::ConstSite {
                dst: site,
                site: crate::mir::SiteId(0),
            },
            call(&mut f, RuntimeFn::IntFloatCmp, &[i, x]),
            call(&mut f, RuntimeFn::StrEq, &[s, s]),
            call(&mut f, RuntimeFn::Alloc, &[i, i, raw]),
            call(&mut f, RuntimeFn::PutsI64, &[i]),
            call(&mut f, RuntimeFn::StrGetbyteFetch, &[s, i, site]),
            call(&mut f, RuntimeFn::HashFind, &[s, i]),
            call(&mut f, RuntimeFn::ArraySlot, &[s, i, i, site]),
            call(&mut f, RuntimeFn::StrConcat, &[s, s]),
            call(&mut f, RuntimeFn::ArrayGrow, &[s]),
            call(&mut f, RuntimeFn::PutsStr, &[s]),
            call(&mut f, RuntimeFn::ErrinfoGet, &[]),
            call(&mut f, RuntimeFn::StrBufNew, &[i]),
            call(&mut f, RuntimeFn::StrBufPushStr, &[raw, s]),
            call(&mut f, RuntimeFn::StrBufFinish, &[raw]),
            call(&mut f, RuntimeFn::StepError, &[i, site]),
            Inst::Unreachable,
        ];
        f.blocks[0].insts = insts;
        let bytes = emit_bytes(OptLevel::Debug, |c, out| {
            c.emit_unit(
                &[f],
                &Shared::default(),
                &FxHashSet::default(),
                Artifact::Ir,
                out,
            )
        })
        .unwrap();
        let ir = String::from_utf8(bytes).unwrap();
        let attrs = |name: &str| {
            let decl = ir
                .lines()
                .find(|l| l.starts_with("declare") && l.contains(name))
                .unwrap();
            let group = decl.rsplit('#').next().unwrap();
            let line = ir
                .lines()
                .find(|l| l.starts_with(&format!("attributes #{group} ")))
                .unwrap();
            (decl.to_string(), line.to_string())
        };
        let (_, cmp) = attrs("@pleon_rt_int_float_cmp");
        assert!(
            cmp.contains("memory(none)")
                && cmp.contains("willreturn")
                && cmp.contains("speculatable"),
            "{cmp}"
        );
        let (eq_decl, eq) = attrs("@pleon_rt_str_eq");
        assert!(
            eq.contains("memory(read)")
                && !eq.contains("target_mem")
                && eq.contains("nounwind")
                && !eq.contains("speculatable"),
            "{eq}"
        );
        assert!(
            eq_decl
                .contains("noundef i8 @pleon_rt_str_eq(ptr noundef nonnull, ptr noundef nonnull)"),
            "{eq_decl}"
        );
        let (alloc, alloc_attrs) = attrs("@pleon_rt_alloc");
        assert!(
            alloc.contains("noalias noundef nonnull align 8 ptr @pleon_rt_alloc"),
            "{alloc}"
        );
        assert!(!alloc_attrs.contains("memory("), "{alloc_attrs}");
        assert!(
            alloc_attrs.contains("allockind(\"alloc\")")
                && alloc_attrs.contains("allocsize(0)")
                && alloc_attrs.contains("\"alloc-family\"=\"pleon_gc\""),
            "{alloc_attrs}"
        );
        let after_alloc = ir
            .split("call ptr @pleon_rt_alloc(")
            .nth(1)
            .and_then(|rest| rest.lines().nth(3))
            .unwrap_or_default();
        assert!(after_alloc.contains("llvm.memset"), "{ir}");
        let (_, puts) = attrs("@pleon_rt_puts_i64");
        assert!(
            puts.contains("nounwind") && !puts.contains("willreturn"),
            "{puts}"
        );
        let (_, fetch) = attrs("@pleon_rt_str_getbyte_fetch");
        assert!(
            !fetch.contains("memory(") && !fetch.contains("willreturn"),
            "{fetch}"
        );
        let (slot, _) = attrs("@pleon_rt_array_slot");
        assert!(
            slot.contains("noundef nonnull align 8 dereferenceable(8) ptr @pleon_rt_array_slot"),
            "{slot}"
        );
        let (find_decl, find) = attrs("@pleon_rt_hash_find");
        assert!(
            find_decl.contains("noundef i64 @pleon_rt_hash_find"),
            "{find_decl}"
        );
        assert!(
            find.contains("memory(read") && !find.contains("write") && find.contains("willreturn"),
            "{find}"
        );
        let (_, step) = attrs("@pleon_rt_step_error");
        assert!(
            step.contains("noreturn") && step.contains("cold") && step.contains("nounwind"),
            "{step}"
        );
        let (_, errinfo) = attrs("@pleon_rt_errinfo_get");
        assert!(
            errinfo.contains("memory(read") && errinfo.contains("willreturn"),
            "{errinfo}"
        );
        let (_, strbuf_new) = attrs("@pleon_rt_strbuf_new");
        assert!(
            strbuf_new.contains("memory(inaccessiblemem: readwrite)")
                && !strbuf_new.contains("willreturn"),
            "{strbuf_new}"
        );
        let (push_decl, push) = attrs("@pleon_rt_strbuf_push_str");
        assert!(
            push.contains("memory(read, argmem: readwrite, inaccessiblemem: readwrite)")
                && !push.contains("willreturn")
                && push_decl.contains("captures(none)"),
            "{push_decl} {push}"
        );
        let (finish_decl, _) = attrs("@pleon_rt_strbuf_finish");
        assert!(!finish_decl.contains("captures("), "{finish_decl}");
        let (concat, _) = attrs("@pleon_rt_str_concat");
        assert!(concat.contains("noalias"), "{concat}");
        assert!(
            concat.contains(
                "noundef nonnull ptr @pleon_rt_str_concat(ptr noundef nonnull, ptr noundef nonnull)"
            ),
            "{concat}"
        );
        let (grow, _) = attrs("@pleon_rt_array_grow");
        assert!(
            grow.contains("noundef nonnull align 8 dereferenceable(8) ptr @pleon_rt_array_grow(ptr noundef nonnull)"),
            "{grow}"
        );
        let (puts_str, _) = attrs("@pleon_rt_puts_str");
        assert!(puts_str.contains("(ptr noundef nonnull)"), "{puts_str}");
    }

    #[test]
    fn exported_and_external_functions_are_visible_to_the_linker() {
        use object::{Object, ObjectSymbol};
        let callee = method_symbol("Object", "elsewhere", false);
        let mut caller = Function::new(method_symbol("Object", "here", false));
        caller.blocks[0].insts = vec![
            Inst::CallStatic {
                dst: None,
                func: mir::FuncId(1),
                args: smallvec::smallvec![],
            },
            Inst::Return { value: None },
        ];
        let decl = crate::types::MethodDecl::new(
            crate::types::FnSig {
                params: vec![],
                ret: crate::types::Ty::Nil,
            },
            crate::types::Params::default(),
            true,
            None,
            false,
            "s.rbs:1:1".into(),
        );
        let funcs = [caller, Function::external(&callee, false, &decl)];
        let exported = FxHashSet::from_iter([funcs[0].name.clone()]);
        let bytes = emit_bytes(OptLevel::Debug, |c, out| {
            c.emit_unit(&funcs, &Shared::default(), &exported, Artifact::Object, out)
        })
        .unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let named = |s: &object::Symbol<'_, '_>, name: &str| s.name().unwrap().ends_with(name);
        let symbols: Vec<_> = file.symbols().filter(|s| s.is_global()).collect();
        assert!(
            symbols
                .iter()
                .any(|s| s.is_definition() && named(s, &funcs[0].name))
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.is_undefined() && named(s, &callee))
        );
    }

    #[test]
    fn float_addition_is_emitted() {
        let mut f = Function::new("f");
        let [a, b, sum] = [(); 3].map(|_| f.new_value(Repr::F64));
        f.blocks[0].insts = vec![
            Inst::ConstFloat { dst: a, val: 1.5 },
            Inst::ConstFloat { dst: b, val: 2.0 },
            Inst::FBin {
                dst: sum,
                op: mir::FOp::Add,
                a,
                b,
                contract: false,
            },
            Inst::Return { value: None },
        ];
        assert!(emit_unit(&[f], OptLevel::Release).is_ok());
    }

    fn ivar_loads_after_a_store(tuple: bool, store_offset: u32) -> usize {
        let mut f = Function::new(method_symbol("Object", "ivars", false));
        let [p, q] = [(); 2].map(|_| f.new_value(Repr::Ptr));
        let [a, b, v, sum] = [(); 4].map(|_| f.new_value(Repr::F64));
        f.ret = Some(Repr::F64);
        f.blocks[0].params = smallvec![p, q, v];
        f.blocks[0].insts = vec![
            Inst::IvarGet {
                dst: a,
                obj: p,
                offset: 16,
            },
            if tuple {
                Inst::TupleSlotSet {
                    obj: q,
                    offset: store_offset,
                    val: v,
                }
            } else {
                Inst::IvarSet {
                    obj: q,
                    offset: store_offset,
                    val: v,
                }
            },
            Inst::IvarGet {
                dst: b,
                obj: p,
                offset: 16,
            },
            Inst::FBin {
                dst: sum,
                op: mir::FOp::Add,
                a,
                b,
                contract: false,
            },
            Inst::Return { value: Some(sum) },
        ];
        let bytes = emit_bytes(OptLevel::Release, |c, out| {
            let exported = FxHashSet::from_iter([f.name.to_string()]);
            c.emit_unit(&[f], &Shared::default(), &exported, Artifact::Ir, out)
        })
        .unwrap();
        String::from_utf8(bytes)
            .unwrap()
            .matches("load double")
            .count()
    }

    #[test]
    fn a_store_to_one_ivar_keeps_another_ivar_loaded() {
        assert_eq!(ivar_loads_after_a_store(false, 40), 1);
    }

    #[test]
    fn a_store_to_the_same_ivar_offset_reloads_it() {
        assert_eq!(ivar_loads_after_a_store(false, 16), 2);
    }

    #[test]
    fn a_tuple_store_keeps_an_ivar_loaded() {
        assert_eq!(ivar_loads_after_a_store(true, 16), 1);
    }

    #[test]
    fn unit_symbol_escapes_path() {
        assert_eq!(unit_symbol("lib/a.rb"), "_PLEONunit$lib$2f$a$2e$rb");
    }
}
