use std::collections::HashSet;
use std::fmt::Write;
use std::sync::OnceLock;

use cranelift_codegen::Context;
use cranelift_codegen::ir::{
    self, AbiParam, FuncRef, InstBuilder, Signature, TrapCode, UserFuncName, types,
};
use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use object::write::MachOBuildVersion;
use object::{BinaryFormat, SectionKind};
use smallvec::SmallVec;

use crate::mir::{self, BlockId, Function, Inst, RuntimeFn, Value};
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

const UNIT_PREFIX: &str = "_PLEONunit$";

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

pub fn emit_unit(funcs: &[Function], opt: OptLevel) -> Result<Vec<u8>, String> {
    mir::validate_unit(funcs)?;
    let mut unit = Unit::new("unit", opt)?;
    let ids = funcs
        .iter()
        .map(|f| unit.declare(f))
        .collect::<Result<Vec<_>, _>>()?;
    let mut ctx = unit.module.make_context();
    let mut fbc = FunctionBuilderContext::new();
    let mut scratch = FnScratch::default();
    for (f, &id) in funcs.iter().zip(&ids) {
        unit.define(f, id, &ids, &mut ctx, &mut fbc, &mut scratch)?;
        unit.module.clear_context(&mut ctx);
    }
    unit.finish()
}

pub fn emit_glue(unit_inits: &[String], opt: OptLevel) -> Result<Vec<u8>, String> {
    let mut unit = Unit::new("glue", opt)?;
    let ptr = unit.module.target_config().pointer_type();
    let mut sig = unit.module.make_signature();
    sig.params = vec![AbiParam::new(types::I32), AbiParam::new(ptr)];
    sig.returns = vec![AbiParam::new(types::I32)];
    let main = unit
        .module
        .declare_function("main", Linkage::Export, &sig)
        .map_err(err)?;
    let mut callees = vec![unit.runtime(RuntimeFn::Init)?];
    let shutdown = unit.runtime(RuntimeFn::Shutdown)?;
    let mut seen = HashSet::new();
    let void_sig = unit.module.make_signature();
    for name in unit_inits {
        if is_reserved(name) || !seen.insert(name) {
            return Err(format!("symbol {name} is reserved or declared twice"));
        }
        if !name.starts_with(UNIT_PREFIX) {
            return Err(format!("{name} is not a unit initializer symbol"));
        }
        let id = unit
            .module
            .declare_function(name, Linkage::Import, &void_sig)
            .map_err(err)?;
        callees.push(id);
    }
    let mut ctx = unit.module.make_context();
    ctx.func.signature = sig;
    let mut fbc = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    for id in callees {
        let f = unit.module.declare_func_in_func(id, b.func);
        b.ins().call(f, &[]);
    }
    let shutdown = unit.module.declare_func_in_func(shutdown, b.func);
    b.ins().call(shutdown, &[]);
    let zero = b.ins().iconst(types::I32, 0);
    b.ins().return_(&[zero]);
    b.seal_all_blocks();
    b.finalize();
    unit.module.define_function(main, &mut ctx).map_err(err)?;
    unit.finish()
}

fn is_reserved(symbol: &str) -> bool {
    symbol == "main" || symbol.starts_with("pleon_rt_")
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn isa(opt: OptLevel) -> Result<OwnedTargetIsa, String> {
    static CACHE: [OnceLock<Result<OwnedTargetIsa, String>>; 2] =
        [OnceLock::new(), OnceLock::new()];
    CACHE[opt as usize].get_or_init(|| build_isa(opt)).clone()
}

fn build_isa(opt: OptLevel) -> Result<OwnedTargetIsa, String> {
    let mut flags = settings::builder();
    let level = match opt {
        OptLevel::Debug => "none",
        OptLevel::Release => "speed",
    };
    flags.set("opt_level", level).map_err(err)?;
    flags.set("is_pic", "true").map_err(err)?;
    // Not the host CPU's features: binaries must run on other machines of the same arch.
    cranelift_native::builder_with_options(false)?
        .finish(settings::Flags::new(flags))
        .map_err(err)
}

fn ty(repr: Repr, ptr: ir::Type) -> Option<ir::Type> {
    Some(match repr {
        Repr::I64 | Repr::Tagged => types::I64,
        Repr::F64 => types::F64,
        Repr::I8 => types::I8,
        Repr::Ptr => ptr,
        Repr::None => return None,
    })
}

struct Unit {
    module: ObjectModule,
    ptr: ir::Type,
    runtime_ids: [Option<FuncId>; RuntimeFn::COUNT],
}

impl Unit {
    fn new(name: &str, opt: OptLevel) -> Result<Self, String> {
        let mut builder =
            ObjectBuilder::new(isa(opt)?, name, cranelift_module::default_libcall_names())
                .map_err(err)?;
        // Not one shared .text: `--gc-sections` can only drop whole sections.
        builder.per_function_section(true);
        let module = ObjectModule::new(builder);
        let ptr = module.target_config().pointer_type();
        Ok(Unit {
            module,
            ptr,
            runtime_ids: [None; RuntimeFn::COUNT],
        })
    }

    fn signature(&self, params: &[Repr], ret: Option<Repr>) -> Signature {
        let mut sig = self.module.make_signature();
        sig.params = params
            .iter()
            .filter_map(|&r| ty(r, self.ptr).map(AbiParam::new))
            .collect();
        sig.returns = ret
            .and_then(|r| ty(r, self.ptr))
            .map(AbiParam::new)
            .into_iter()
            .collect();
        sig
    }

    fn runtime(&mut self, rf: RuntimeFn) -> Result<FuncId, String> {
        if let Some(id) = self.runtime_ids[rf as usize] {
            return Ok(id);
        }
        let sig = self.signature(rf.params(), rf.ret());
        let id = self
            .module
            .declare_function(rf.symbol(), Linkage::Import, &sig)
            .map_err(err)?;
        self.runtime_ids[rf as usize] = Some(id);
        Ok(id)
    }

    fn declare(&mut self, f: &Function) -> Result<FuncId, String> {
        if is_reserved(&f.name) || self.module.get_name(&f.name).is_some() {
            return Err(format!("symbol {} is reserved or declared twice", f.name));
        }
        let params: Vec<Repr> = f.params().iter().map(|&p| f.repr(p)).collect();
        // Not checked in emit_glue: it only sees the symbol, and calls it as `fn()`.
        if f.name.starts_with(UNIT_PREFIX)
            && (params.iter().any(|&r| r != Repr::None) || f.ret.is_some_and(|r| r != Repr::None))
        {
            return Err(format!(
                "unit initializer {} must take and return nothing",
                f.name
            ));
        }
        let sig = self.signature(&params, f.ret);
        self.module
            .declare_function(&f.name, Linkage::Export, &sig)
            .map_err(err)
    }

    fn define(
        &mut self,
        f: &Function,
        id: FuncId,
        ids: &[FuncId],
        ctx: &mut Context,
        fbc: &mut FunctionBuilderContext,
        scratch: &mut FnScratch,
    ) -> Result<(), String> {
        let decl = self.module.declarations().get_function_decl(id);
        ctx.func.signature = decl.signature.clone();
        ctx.func.name = UserFuncName::user(0, id.as_u32());
        let b = FunctionBuilder::new(&mut ctx.func, fbc);
        let mut fx = FnCx {
            unit: self,
            f,
            b,
            ids,
            func_refs: std::mem::take(&mut scratch.func_refs),
            blocks: std::mem::take(&mut scratch.blocks),
            values: std::mem::take(&mut scratch.values),
        };
        fx.blocks.clear();
        fx.blocks.resize(f.blocks.len(), None);
        fx.values.clear();
        fx.values.resize(f.value_reprs.len(), None);
        fx.func_refs.clear();
        fx.translate()?;
        fx.b.seal_all_blocks();
        fx.b.finalize();
        scratch.func_refs = fx.func_refs;
        scratch.blocks = fx.blocks;
        scratch.values = fx.values;
        self.module.define_function(id, ctx).map_err(err)?;
        Ok(())
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        let mut product = self.module.finish();
        if product.object.format() == BinaryFormat::Elf {
            // Not left out: without it, ld assumes an executable stack.
            product
                .object
                .add_section(Vec::new(), b".note.GNU-stack".to_vec(), SectionKind::Other);
        }
        if cfg!(target_os = "macos") {
            // Not left out: without LC_BUILD_VERSION, ld warns on every object.
            let mut version = MachOBuildVersion::default();
            version.platform = object::macho::PLATFORM_MACOS;
            version.minos = macos_deployment_target();
            version.sdk = version.minos;
            product.object.set_macho_build_version(version);
        }
        product.emit().map_err(err)
    }
}

// Not a fixed 11.0: ld warns on every object built for a newer macOS than the
// one being linked for, and x86_64 links for an older one by default.
fn macos_deployment_target() -> u32 {
    let default = if cfg!(target_arch = "aarch64") {
        11 << 16
    } else {
        (10 << 16) | (12 << 8)
    };
    std::env::var("MACOSX_DEPLOYMENT_TARGET")
        .ok()
        .and_then(|v| macho_version(&v))
        .unwrap_or(default)
}

fn macho_version(s: &str) -> Option<u32> {
    let parts = s
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let (major, minor, patch) = match parts[..] {
        [major] => (major, 0, 0),
        [major, minor] => (major, minor, 0),
        [major, minor, patch] => (major, minor, patch),
        _ => return None,
    };
    (major <= 0xffff && minor <= 0xff && patch <= 0xff)
        .then_some((major << 16) | (minor << 8) | patch)
}

#[derive(Default)]
struct FnScratch {
    func_refs: Vec<Option<FuncRef>>,
    blocks: Vec<Option<ir::Block>>,
    values: Vec<Option<ir::Value>>,
}

struct FnCx<'a, 'b> {
    unit: &'a mut Unit,
    f: &'a Function,
    b: FunctionBuilder<'b>,
    ids: &'a [FuncId],
    func_refs: Vec<Option<FuncRef>>,
    blocks: Vec<Option<ir::Block>>,
    values: Vec<Option<ir::Value>>,
}

impl FnCx<'_, '_> {
    fn has_value(&self, v: Value) -> bool {
        ty(self.f.repr(v), self.unit.ptr).is_some()
    }

    fn get(&self, v: Value) -> Result<ir::Value, String> {
        self.values
            .get(v.0 as usize)
            .copied()
            .flatten()
            .ok_or_else(|| format!("{v} used before definition"))
    }

    fn block(&mut self, id: BlockId) -> ir::Block {
        let i = id.0 as usize;
        if let Some(b) = self.blocks[i] {
            return b;
        }
        let block = self.b.create_block();
        for &p in &self.f.blocks[i].params {
            if let Some(t) = ty(self.f.repr(p), self.unit.ptr) {
                let v = self.b.append_block_param(block, t);
                self.values[p.0 as usize] = Some(v);
            }
        }
        self.blocks[i] = Some(block);
        block
    }

    fn args(&self, args: &[Value]) -> Result<SmallVec<[ir::Value; 4]>, String> {
        args.iter()
            .filter(|&&a| self.has_value(a))
            .map(|&a| self.get(a))
            .collect()
    }

    fn block_args(&self, args: &[Value]) -> Result<SmallVec<[ir::BlockArg; 4]>, String> {
        args.iter()
            .filter(|&&a| self.has_value(a))
            .map(|&a| self.get(a).map(ir::BlockArg::Value))
            .collect()
    }

    // Not every block: unreachable ones are skipped, since only reachable code
    // is checked for dominance and Cranelift requires every created block to
    // be filled.
    fn translate(&mut self) -> Result<(), String> {
        let entry = self.b.create_block();
        self.b.append_block_params_for_function_params(entry);
        let f = self.f;
        let ptr = self.unit.ptr;
        let runtime_params = f.params().iter().filter(|&&p| ty(f.repr(p), ptr).is_some());
        for (&p, &v) in runtime_params.zip(self.b.block_params(entry)) {
            self.values[p.0 as usize] = Some(v);
        }
        self.blocks[0] = Some(entry);
        for i in self.f.reverse_postorder() {
            let block = self.block(BlockId(i as u32));
            self.b.switch_to_block(block);
            for inst in &self.f.blocks[i].insts {
                self.inst(inst)?;
            }
        }
        Ok(())
    }

    fn inst(&mut self, inst: &Inst) -> Result<(), String> {
        match inst {
            Inst::ConstInt { dst, val } => {
                let v = self.b.ins().iconst(types::I64, *val);
                self.values[dst.0 as usize] = Some(v);
            }
            Inst::ConstFloat { dst, val } => {
                let v = self.b.ins().f64const(*val);
                self.values[dst.0 as usize] = Some(v);
            }
            Inst::IAddOvf { dst, a, b, on_ovf } => self.int_ovf(Ovf::Add, *dst, *a, *b, *on_ovf)?,
            Inst::ISubOvf { dst, a, b, on_ovf } => self.int_ovf(Ovf::Sub, *dst, *a, *b, *on_ovf)?,
            Inst::IMulOvf { dst, a, b, on_ovf } => self.int_ovf(Ovf::Mul, *dst, *a, *b, *on_ovf)?,
            Inst::FAdd { dst, a, b } => {
                let (a, b) = (self.get(*a)?, self.get(*b)?);
                let v = self.b.ins().fadd(a, b);
                self.values[dst.0 as usize] = Some(v);
            }
            Inst::CallStatic { dst, func, args } => {
                let id = *self
                    .ids
                    .get(func.0 as usize)
                    .ok_or_else(|| format!("call to missing function f{}", func.0))?;
                self.call(id, *dst, args)?;
            }
            Inst::CallVtable { .. } => return Err("vtable calls are not supported yet".into()),
            Inst::CallRuntime { dst, func, args } => {
                let id = self.unit.runtime(*func)?;
                self.call(id, *dst, args)?;
            }
            Inst::Jump { target, args } => {
                let t = self.block(*target);
                let args = self.block_args(args)?;
                self.b.ins().jump(t, &args);
            }
            Inst::Branch { cond, then_, else_ } => {
                let c = self.get(*cond)?;
                let (t, e) = (self.block(then_.0), self.block(else_.0));
                let (ta, ea) = (self.block_args(&then_.1)?, self.block_args(&else_.1)?);
                self.b.ins().brif(c, t, &ta, e, &ea);
            }
            Inst::Return { value } => {
                let val = match value {
                    Some(v) if self.has_value(*v) => Some(self.get(*v)?),
                    _ => None,
                };
                self.b.ins().return_(val.as_slice());
            }
            Inst::Unreachable => {
                self.b.ins().trap(TrapCode::unwrap_user(1));
            }
        }
        Ok(())
    }

    fn call(&mut self, id: FuncId, dst: Option<Value>, args: &[Value]) -> Result<(), String> {
        let vals = self.args(args)?;
        let slot = id.as_u32() as usize;
        if self.func_refs.len() <= slot {
            self.func_refs.resize(slot + 1, None);
        }
        let fref = match self.func_refs[slot] {
            Some(fref) => fref,
            None => {
                let fref = self.unit.module.declare_func_in_func(id, self.b.func);
                self.func_refs[slot] = Some(fref);
                fref
            }
        };
        let call = self.b.ins().call(fref, &vals);
        if let Some(d) = dst {
            self.values[d.0 as usize] = Some(self.b.inst_results(call)[0]);
        }
        Ok(())
    }

    fn int_ovf(
        &mut self,
        op: Ovf,
        dst: Value,
        a: Value,
        b: Value,
        on_ovf: BlockId,
    ) -> Result<(), String> {
        let (a, b) = (self.get(a)?, self.get(b)?);
        let (sum, of) = match op {
            Ovf::Add => self.b.ins().sadd_overflow(a, b),
            Ovf::Sub => self.b.ins().ssub_overflow(a, b),
            Ovf::Mul => self.b.ins().smul_overflow(a, b),
        };
        let ovf = self.block(on_ovf);
        self.b.set_cold_block(ovf);
        let cont = self.b.create_block();
        self.b.ins().brif(of, ovf, &[], cont, &[]);
        self.b.switch_to_block(cont);
        self.values[dst.0 as usize] = Some(sum);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Ovf {
    Add,
    Sub,
    Mul,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir::{FuncId, Inst};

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
        callee.blocks[0].params = vec![nil, x];
        callee.blocks[0].insts = vec![Inst::Return { value: None }];

        let mut caller = Function::new("caller");
        let arg = caller.new_value(Repr::I64);
        caller.blocks[0].insts = vec![
            Inst::ConstInt { dst: arg, val: 7 },
            Inst::CallStatic {
                dst: None,
                func: FuncId(0),
                args: vec![arg],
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
        f.block_mut(target).params = vec![nil, x];
        f.block_mut(target).insts = vec![Inst::Return { value: None }];
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: arg, val: 7 },
            Inst::Jump {
                target,
                args: vec![arg],
            },
        ];
        assert!(emit_unit(&[f], OptLevel::Debug).is_ok());
    }

    #[test]
    fn unit_initializer_must_match_the_signature_glue_calls() {
        let mut init = Function::new(unit_symbol("a.rb"));
        let p = init.new_value(Repr::I64);
        init.blocks[0].params = vec![p];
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
        assert_eq!(has_note, file.format() == BinaryFormat::Elf);
    }

    fn returning_nothing(name: &str) -> Function {
        let mut f = Function::new(name);
        f.blocks[0].insts = vec![Inst::Return { value: None }];
        f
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
                args: vec![],
            },
            Inst::Return { value: None },
        ];
        let err = emit_unit(&[callee, caller], OptLevel::Debug).unwrap_err();
        assert!(err.contains("expected I64"), "{err}");
    }

    #[test]
    fn deployment_target_is_encoded_as_macho_version() {
        assert_eq!(macho_version("10.12"), Some((10 << 16) | (12 << 8)));
        assert_eq!(macho_version("14"), Some(14 << 16));
        assert_eq!(macho_version("13.5.1"), Some((13 << 16) | (5 << 8) | 1));
        assert_eq!(macho_version("10.256"), None);
        assert_eq!(macho_version("11.0.0.1"), None);
        assert_eq!(macho_version(""), None);
    }

    #[test]
    fn duplicate_and_reserved_symbols_are_rejected() {
        let twice = [returning_nothing("f"), returning_nothing("f")];
        assert!(emit_unit(&twice, OptLevel::Debug).is_err());
        assert!(emit_unit(&[returning_nothing("main")], OptLevel::Debug).is_err());
        assert!(emit_unit(&[returning_nothing("pleon_rt_init")], OptLevel::Debug).is_err());
        let init = "init".to_string();
        assert!(emit_glue(&[init.clone(), init], OptLevel::Debug).is_err());
        for reserved in ["main", "pleon_rt_init", "pleon_rt_integer_overflow"] {
            assert!(emit_glue(&[reserved.to_string()], OptLevel::Debug).is_err());
        }
    }

    #[test]
    fn unit_symbol_escapes_path() {
        assert_eq!(unit_symbol("lib/a.rb"), "_PLEONunit$lib$2f$a$2e$rb");
    }
}
