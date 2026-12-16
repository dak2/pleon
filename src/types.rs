use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use ruby_rbs::node::{
    AttrIvarName, AttributeKind, AttributeVisibility, MethodDefinitionKind, MethodDefinitionNode,
    Node as RbsNode, RBSLocationRange, TypeNameNode,
};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use crate::diag::Diagnostic;
use crate::front;

pub mod rbs_core;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClassId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InterfaceId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TyVarId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FnSig {
    pub params: Vec<Ty>,
    pub ret: Ty,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Nil,
    Symbol,
    Symbols(Box<[Box<str>]>),
    String,
    Instance(ClassId, Box<[Ty]>),
    Array(Box<Ty>),
    // Keys are Integer, Symbol or String; values are what an array holds.
    Hash(Box<(Ty, Ty)>),
    // Both ends are the element type; only Integer is supported.
    Range(Box<Ty>),
    // Not an Array: immutable and without identity, so copies are unobservable.
    Tuple(Box<[Ty]>),
    Union(Box<[Ty]>),
    Interface(InterfaceId, Box<[Ty]>),
    Proc(Arc<FnSig>),
    // Not a Proc: what the fiber yields or its block gives, as one tagged word.
    Fiber(Box<Ty>),
    // A class object: `C` or a subclass, as its run-time class ID.
    Class(ClassId),
    Var(TyVarId),
    Untyped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockSig {
    pub sig: FnSig,
    pub void: bool,
}

// `FnSig::params` holds required positionals, then optional ones, then
// keywords in this order; the optional ones also take one trailing i64
// mask whose bit `flag(i)` says whether the caller passed parameter `i`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params {
    pub required: usize,
    pub optional: usize,
    pub keywords: Rc<[Keyword]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyword {
    pub name: Rc<str>,
    pub required: bool,
}

impl Params {
    pub fn positional(n: usize) -> Self {
        Params {
            required: n,
            ..Params::default()
        }
    }

    pub fn is_positional(&self) -> bool {
        self.optional == 0 && self.keywords.is_empty()
    }

    pub fn len(&self) -> usize {
        self.required + self.optional + self.keywords.len()
    }

    pub fn keyword(&self, name: &[u8]) -> Option<usize> {
        let base = self.required + self.optional;
        let at = self.keywords.iter().position(|k| k.name.as_bytes() == name);
        at.map(|k| base + k)
    }

    // For each parameter, the index of the flag that says whether it was passed.
    pub fn flag_slots(&self) -> impl Iterator<Item = Option<usize>> + '_ {
        let (required, base) = (self.required, self.required + self.optional);
        let mut next = 0;
        (0..self.len()).map(move |i| {
            let flagged = i >= required && (i < base || !self.keywords[i - base].required);
            flagged.then(|| {
                next += 1;
                next - 1
            })
        })
    }

    pub const MAX_FLAGS: usize = 64;

    pub fn flags(&self) -> usize {
        self.optional + self.keywords.iter().filter(|k| !k.required).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodDecl {
    pub sig: Arc<FnSig>,
    pub params: Params,
    pub void: bool,
    pub block: Option<Rc<BlockSig>>,
    pub private: bool,
    pub site: Rc<str>,
    // A generic method's type parameters; its signature names them as `Ty::Var`.
    pub type_params: Rc<[TyVarId]>,
}

impl MethodDecl {
    pub fn new(
        sig: FnSig,
        params: Params,
        void: bool,
        block: Option<Rc<BlockSig>>,
        private: bool,
        site: Rc<str>,
    ) -> Self {
        debug_assert_eq!(params.len(), sig.params.len());
        MethodDecl {
            sig: Arc::new(sig),
            params,
            void,
            block,
            private,
            site,
            type_params: Rc::new([]),
        }
    }

    // Not `==` on signatures: each declaration names its own type parameters,
    // so equal generic signatures differ in which variables they use.
    pub fn same_sig(&self, other: &MethodDecl) -> bool {
        match (self.type_params.len(), other.type_params.len()) {
            (0, 0) => self.sig == other.sig,
            (a, b) if a != b => false,
            _ => *self.sig == other.renamed_sig(self),
        }
    }

    pub fn same_params(&self, other: &MethodDecl) -> bool {
        match (self.type_params.len(), other.type_params.len()) {
            (0, 0) => self.sig.params == other.sig.params,
            (a, b) if a != b => false,
            _ => self.sig.params == other.renamed_sig(self).params,
        }
    }

    fn renamed_sig(&self, to: &MethodDecl) -> FnSig {
        let map: Vec<(TyVarId, Ty)> = (self.type_params.iter().copied())
            .zip(to.type_params.iter().map(|&v| Ty::Var(v)))
            .collect();
        FnSig {
            params: self.sig.params.iter().map(|t| t.subst(&map)).collect(),
            ret: self.sig.ret.subst(&map),
        }
    }

    pub fn instantiate(&self, args: &[Ty]) -> MethodDecl {
        let map: Vec<(TyVarId, Ty)> = self
            .type_params
            .iter()
            .copied()
            .zip(args.iter().cloned())
            .collect();
        let sig = FnSig {
            params: self.sig.params.iter().map(|t| t.subst(&map)).collect(),
            ret: self.sig.ret.subst(&map),
        };
        let block = self.block.as_ref().map(|b| {
            Rc::new(BlockSig {
                sig: FnSig {
                    params: b.sig.params.iter().map(|t| t.subst(&map)).collect(),
                    ret: b.sig.ret.subst(&map),
                },
                void: b.void,
            })
        });
        MethodDecl {
            sig: Arc::new(sig),
            type_params: Rc::new([]),
            block,
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IvarDecl {
    pub name: Rc<[u8]>,
    pub ty: Ty,
    pub offset: Option<u32>,
}

#[derive(Debug)]
pub struct ClassDecl {
    pub name: Rc<str>,
    pub site: Rc<str>,
    // A module has no instances, ivars or superclass of its own; its
    // methods take the object of a class that includes it.
    pub module: bool,
    // An interface is a module no class includes: a class implements it by
    // declaring each of its methods alike.
    pub interface: bool,
    pub implementers: Vec<ClassId>,
    pub superclass: Option<ClassId>,
    // Modules in `include` order; a later one comes first in lookup.
    pub includes: Vec<ClassId>,
    // For a module, the classes that include it, directly or through a
    // superclass, in preorder.
    pub includers: Vec<ClassId>,
    // Inherited ivars first, so a subclass keeps its parent's offsets.
    pub ivars: Vec<IvarDecl>,
    pub own_ivars: usize,
    pub methods: FxHashMap<String, MethodDecl>,
    pub size: u32,
    pub pointers: std::sync::Arc<[u32]>,
    // Run-time class IDs in preorder: a class's subclasses are the IDs in
    // `runtime_id..subtree_end`.
    pub runtime_id: u32,
    pub subtree_end: u32,
    // Not defined by a unit: it comes from ruby/rbs.
    pub core: bool,
    pub meta: Option<ClassId>,
    pub singleton_of: Option<ClassId>,
    pub record: Option<front::Record>,
    // Not a Hash at run time: a record `{k: T}` is an object with an ivar per key.
    pub hash_record: bool,
}

impl ClassDecl {
    fn new(name: &str, site: Rc<str>) -> Self {
        ClassDecl {
            name: Rc::from(name),
            site,
            module: false,
            interface: false,
            implementers: Vec::new(),
            superclass: None,
            includes: Vec::new(),
            includers: Vec::new(),
            ivars: Vec::new(),
            own_ivars: 0,
            methods: FxHashMap::default(),
            size: 0,
            pointers: std::sync::Arc::from([]),
            runtime_id: 0,
            subtree_end: 0,
            core: false,
            meta: None,
            singleton_of: None,
            record: None,
            hash_record: false,
        }
    }

    pub(crate) fn inherit(&mut self, parent: Option<ClassId>) -> Result<(), String> {
        match (self.superclass, parent) {
            (Some(had), Some(p)) if had != p => Err(format!(
                "`{}` is declared with another superclass",
                self.name
            )),
            _ => {
                self.superclass = self.superclass.or(parent);
                Ok(())
            }
        }
    }

    pub fn ivar(&self, name: &[u8]) -> Option<&IvarDecl> {
        self.ivars.iter().find(|i| &*i.name == name)
    }
}

// A method that some subclass overrides, called through a table indexed by
// the receiver's class ID minus that of `class`, which declares it first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vtable {
    pub class: ClassId,
    pub method: Rc<str>,
}

pub type RecordField = (Rc<str>, Ty);

#[derive(Debug, Default)]
pub struct Env {
    pub object_methods: FxHashMap<String, MethodDecl>,
    pub classes: Vec<ClassDecl>,
    pub class_index: FxHashMap<String, ClassId>,
    records: FxHashMap<Box<[RecordField]>, ClassId>,
    pub preorder: Vec<ClassId>,
    pub core_complex: bool,
    pub vtables: Vec<Vtable>,
    vtable_slots: FxHashMap<ClassId, FxHashMap<Rc<str>, u32>>,
    // The names of generic methods' type parameters, by `TyVarId`.
    pub ty_vars: Vec<Rc<str>>,
    pub globals: FxHashMap<Rc<str>, (Ty, Ty)>,
    pub constants: FxHashMap<Rc<str>, Ty>,
    pub aliases: FxHashMap<Rc<str>, Ty>,
    declared_aliases: FxHashSet<Rc<str>>,
    failed_aliases: FxHashSet<Rc<str>>,
}

impl Env {
    pub fn each_ty(&self, mut f: impl FnMut(&Ty)) {
        let mut method = |m: &MethodDecl| {
            m.sig.params.iter().for_each(&mut f);
            f(&m.sig.ret);
            if let Some(b) = &m.block {
                b.sig.params.iter().for_each(&mut f);
                f(&b.sig.ret);
            }
        };
        for class in &self.classes {
            class.methods.values().for_each(&mut method);
        }
        self.object_methods.values().for_each(&mut method);
        for class in &self.classes {
            class.ivars.iter().for_each(|i| f(&i.ty));
        }
        self.globals.values().for_each(|(d, _)| f(d));
        self.constants.values().for_each(&mut f);
        self.aliases.values().for_each(&mut f);
    }

    pub fn class(&self, id: ClassId) -> &ClassDecl {
        &self.classes[id.0 as usize]
    }

    pub fn record_class(&self, fields: &[(Rc<str>, Ty)]) -> Option<ClassId> {
        self.records.get(fields).copied()
    }

    pub fn class_named(&self, name: &str) -> Option<ClassId> {
        self.class_index.get(name).copied()
    }

    // Not `A::B` as one name: Ruby finds `A` lexically, then `B` in it.
    pub fn class_path(&self, ns: &[Rc<str>], absolute: bool, path: &str) -> Option<ClassId> {
        if absolute || ns.is_empty() {
            return self.class_named(path);
        }
        let (head, rest) = path.split_once("::").unwrap_or((path, ""));
        let mut full = String::with_capacity(path.len() + 32);
        for n in ns.iter().rev() {
            full.clear();
            full.push_str(n);
            full.push_str("::");
            full.push_str(head);
            if self.class_index.contains_key(&full) {
                if !rest.is_empty() {
                    full.push_str("::");
                    full.push_str(rest);
                }
                return self.class_named(&full);
            }
        }
        self.class_named(path)
    }

    pub fn full_name(&self, ns: &[Rc<str>], absolute: bool, path: &str) -> String {
        if absolute {
            return path.to_string();
        }
        let (head, rest) = path
            .split_once("::")
            .map_or((path, None), |(h, r)| (h, Some(r)));
        let mut full = self
            .nested_name(ns, head)
            .unwrap_or_else(|| head.to_string());
        if let Some(rest) = rest {
            full.push_str("::");
            full.push_str(rest);
        }
        full
    }

    pub fn nested_name(&self, ns: &[Rc<str>], name: &str) -> Option<String> {
        let mut full = String::new();
        for n in ns.iter().rev() {
            full.clear();
            full.push_str(n);
            full.push_str("::");
            full.push_str(name);
            if self.class_index.contains_key(&full) {
                return Some(full);
            }
        }
        None
    }

    // Whether an instance of `a` is a `b`: `b` is `a`, one of its
    // superclasses, or a module one of them includes.
    pub fn is_subclass(&self, a: ClassId, b: ClassId) -> bool {
        let (ca, cb) = (self.class(a), self.class(b));
        if cb.interface {
            return a == b
                || !ca.module
                    && (cb.implementers)
                        .binary_search_by_key(&ca.runtime_id, |&i| self.class(i).runtime_id)
                        .is_ok();
        }
        if cb.module {
            return a == b || cb.includers.contains(&a);
        }
        !ca.module && (cb.runtime_id..cb.subtree_end).contains(&ca.runtime_id)
    }

    // Not a module: it has no instance whose class could be asked.
    pub fn common_class(&self, ty: &Ty) -> Option<ClassId> {
        let mut common: Option<ClassId> = None;
        for t in ty.members() {
            let Ty::Instance(c, _) = t else {
                return None;
            };
            // Not a record: Ruby says Hash, which its class can't stand for.
            if self.class(*c).module || self.class(*c).hash_record {
                return None;
            }
            common = Some(match common {
                None => *c,
                Some(mut up) => {
                    while !self.is_subclass(*c, up) {
                        up = self.class(up).superclass?;
                    }
                    up
                }
            });
        }
        common
    }

    // The classes whose instances are a `c`, in class ID order.
    pub fn family(&self, c: ClassId) -> &[ClassId] {
        let class = self.class(c);
        if class.interface {
            return &class.implementers;
        }
        if class.module {
            return &class.includers;
        }
        let first = (class.runtime_id - pleon_abi::FIRST_USER_CLASS) as usize;
        &self.preorder[first..first + (class.subtree_end - class.runtime_id) as usize]
    }

    // The class IDs a vtable owned by `c` covers: its subtree, or for a
    // module, every class, since includers are not one range.
    pub fn table_classes(&self, c: ClassId) -> &[ClassId] {
        let class = self.class(c);
        if class.module {
            return &self.preorder;
        }
        let first = (class.runtime_id - pleon_abi::FIRST_USER_CLASS) as usize;
        &self.preorder[first..first + (class.subtree_end - class.runtime_id) as usize]
    }

    pub fn ancestors(&self, c: ClassId) -> impl Iterator<Item = ClassId> + '_ {
        std::iter::successors(Some(c), |&c| self.class(c).superclass)
    }

    pub fn mro(&self, c: ClassId) -> impl Iterator<Item = ClassId> + '_ {
        self.ancestors(c).flat_map(move |a| {
            std::iter::once(a).chain(self.class(a).includes.iter().rev().copied())
        })
    }

    // Who defines `name` for instances of `c`: the first in its MRO.
    pub fn lookup(&self, c: ClassId, name: &str) -> Option<(ClassId, &MethodDecl)> {
        self.mro(c)
            .find_map(|a| self.class(a).methods.get(name).map(|m| (a, m)))
    }

    pub fn unbound(&self, c: ClassId, name: &str) -> Option<String> {
        let (owner, sig) = (self.ancestors(c))
            .filter(|&a| self.class(a).core)
            .find_map(|a| rbs_core::unbound(&self.class(a).name, name).map(|s| (a, s)))?;
        Some(format!(
            "`{}#{name}` is not supported by Pleon yet: {sig}",
            self.class(owner).name
        ))
    }

    // Whether a message of `c` (an exception) may come from user code: it, or
    // a class it may be, overrides one of `MESSAGE_METHODS`.
    pub fn overrides_message(&self, c: ClassId, exception: ClassId) -> bool {
        self.defines_message(c, exception)
            || MESSAGE_METHODS
                .iter()
                .any(|n| self.dispatch(c, n).is_some())
    }

    // Whether `c` itself finds a `MESSAGE_METHODS` definition outside `exception`.
    pub fn defines_message(&self, c: ClassId, exception: ClassId) -> bool {
        MESSAGE_METHODS
            .iter()
            .any(|n| self.lookup(c, n).is_none_or(|(o, _)| o != exception))
    }

    // Not a vtable when every class the receiver may be finds the same
    // definition: in the closed world the call has one target.
    pub fn dispatch(&self, recv: ClassId, name: &str) -> Option<u32> {
        let (owner, _) = self.lookup(recv, name)?;
        if self.class(recv).interface {
            return self.vtable_slots.get(&recv)?.get(name).copied();
        }
        let overridden = (self.family(recv).iter())
            .any(|&d| self.lookup(d, name).is_some_and(|(o, _)| o != owner));
        if !overridden {
            return None;
        }
        let first = self
            .ancestors(recv)
            .filter_map(|a| {
                std::iter::once(a)
                    .chain(self.class(a).includes.iter().rev().copied())
                    .find(|&x| self.class(x).methods.contains_key(name))
            })
            .last()?;
        self.vtable_slots.get(&first)?.get(name).copied()
    }

    // The classes and modules whose definitions of `name` a call on `recv`
    // may reach.
    pub fn impls(&self, recv: ClassId, name: &str) -> SmallVec<[ClassId; 4]> {
        let mut out: SmallVec<[ClassId; 4]> = SmallVec::new();
        for &d in self.family(recv) {
            if let Some((owner, _)) = self.lookup(d, name) {
                if !out.contains(&owner) {
                    out.push(owner);
                }
            }
        }
        out
    }

    // Not covariant in `Array[T]` (S1): element types must match exactly.
    pub fn fits(&self, got: &Ty, want: &Ty) -> bool {
        got == want
            || got.members().iter().all(|t| {
                want.members().iter().any(|w| match (t, w) {
                    (Ty::Instance(a, _), Ty::Instance(b, _)) | (Ty::Class(a), Ty::Class(b)) => {
                        self.is_subclass(*a, *b)
                    }
                    (Ty::Symbols(_), Ty::Symbol) => true,
                    (Ty::Symbols(a), Ty::Symbols(b)) => a.iter().all(|n| b.contains(n)),
                    _ => t == w,
                })
            })
    }

    // Not `Ty::union` alone: a member whose superclass is also a member adds nothing.
    pub fn union(&self, members: impl IntoIterator<Item = Ty>) -> Ty {
        let ty = Ty::union(members);
        let Ty::Union(m) = &ty else {
            return ty;
        };
        let covered = |t: &Ty| {
            m.iter().any(|w| match (t, w) {
                (Ty::Instance(a, _), Ty::Instance(b, _)) | (Ty::Class(a), Ty::Class(b)) => {
                    a != b && self.is_subclass(*a, *b)
                }
                _ => false,
            })
        };
        if !m.iter().any(covered) {
            return ty;
        }
        let kept: SmallVec<[Ty; 4]> = m.iter().filter(|t| !covered(t)).cloned().collect();
        Ty::union(kept)
    }

    // Not `Debug`: diagnostics name types as Ruby code spells them.
    pub fn ruby_name(&self, ty: &Ty) -> String {
        match ty {
            Ty::Int => "Integer".into(),
            Ty::Float => "Float".into(),
            Ty::Bool => "bool".into(),
            Ty::Nil => "nil".into(),
            Ty::Symbol => "Symbol".into(),
            Ty::Symbols(names) => {
                let names: Vec<String> = names.iter().map(|n| format!(":{n}")).collect();
                names.join(" | ")
            }
            Ty::String => "String".into(),
            Ty::Instance(c, _) => self.class(*c).name.to_string(),
            Ty::Class(c) => format!("singleton({})", self.class(*c).name),
            Ty::Array(elem) => format!("Array[{}]", self.ruby_name(elem)),
            Ty::Hash(kv) => format!("Hash[{}, {}]", self.ruby_name(&kv.0), self.ruby_name(&kv.1)),
            Ty::Range(elem) => format!("Range[{}]", self.ruby_name(elem)),
            Ty::Fiber(y) => format!("Fiber[{}]", self.ruby_name(y)),
            Ty::Tuple(elems) => {
                let names: Vec<_> = elems.iter().map(|t| self.ruby_name(t)).collect();
                format!("[{}]", names.join(", "))
            }
            Ty::Proc(sig) => {
                let params: Vec<_> = sig.params.iter().map(|p| self.ruby_name(p)).collect();
                format!("^({}) -> {}", params.join(", "), self.ruby_name(&sig.ret))
            }
            Ty::Union(members) => match &members[..] {
                [t, Ty::Nil] => format!("{}?", self.ruby_name(t)),
                _ => {
                    let names: Vec<_> = members.iter().map(|t| self.ruby_name(t)).collect();
                    names.join(" | ")
                }
            },
            Ty::Var(v) => self.ty_vars[v.0 as usize].to_string(),
            _ => "an object".into(),
        }
    }
}

// Not only the types `SigLoader::ty` resolves: user classes must not shadow core
// names that `Env::ruby_name` prints or that later milestones will type.
pub const BUILTIN_CLASSES: &[&str] = &[
    "Integer",
    "String",
    "Float",
    "Symbol",
    "NilClass",
    "TrueClass",
    "FalseClass",
    "Proc",
    "Array",
    "Hash",
    "Range",
    "Fiber",
    "Comparable",
    "Module",
    "Class",
    "BasicObject",
    "Kernel",
];

// Not packed by size: one 8-byte slot per ivar keeps every offset aligned.
pub const MESSAGE_METHODS: [&str; 2] = ["message", "to_s"];

const IVAR_SLOT: u32 = 8;

pub fn singleton_name(owner: &str) -> String {
    format!("#<Class:{owner}>")
}

pub fn singleton_owner(name: &str) -> Option<&str> {
    name.strip_prefix("#<Class:")?.strip_suffix('>')
}

pub fn load_sig_dir(dir: &Path) -> io::Result<(Env, Vec<Diagnostic>)> {
    Ok(load_env(&read_sig_dir(dir)?))
}

pub fn read_sig_dir(dir: &Path) -> io::Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    collect_rbs(dir, &mut files)?;
    files.sort();
    let mut sources = Vec::with_capacity(files.len());
    for f in files {
        let src = std::fs::read_to_string(&f)?;
        sources.push((f.display().to_string(), src));
    }
    Ok(sources)
}

fn collect_rbs(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let ty = entry.file_type()?;
        if ty.is_dir() || (ty.is_symlink() && path.is_dir()) {
            collect_rbs(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rbs") {
            out.push(path);
        }
    }
    Ok(())
}

const PRELUDE_RBS: &str = include_str!("core/prelude.rbs");
const COMPLEX_RBS: &str = include_str!("core/complex.rbs");

// Not resolved where it is used: an alias names one type for the whole
// program, so each is resolved once, in rounds while one names another.
fn load_aliases(
    parsed: &[(
        Rc<str>,
        &String,
        ruby_rbs::node::SignatureNode<'_>,
        Vec<usize>,
    )],
    env: &mut Env,
    diags: &mut Vec<Diagnostic>,
) {
    let mut pending: Vec<(
        String,
        &Rc<str>,
        &&String,
        ruby_rbs::node::TypeAliasNode<'_>,
    )> = Vec::new();
    for (path, src, sig, _) in parsed {
        for decl in sig.declarations().iter() {
            let RbsNode::TypeAlias(a) = decl else {
                continue;
            };
            let at = a.location().start() as usize;
            let (_, name) = written_name(&a.name());
            if name.contains("::") {
                diags.push(Diagnostic::error_at(
                    path,
                    src,
                    at,
                    "namespaced type aliases are not supported yet",
                ));
                continue;
            }
            env.declared_aliases.insert(Rc::from(name.as_str()));
            if a.type_params().iter().next().is_some() {
                env.failed_aliases.insert(Rc::from(name.as_str()));
                let msg = format!("`{name}`: type parameters are not supported yet");
                diags.push(Diagnostic::error_at(path, src, at, msg));
                continue;
            }
            if env.aliases.contains_key(name.as_str()) || pending.iter().any(|(n, ..)| *n == name) {
                diags.push(Diagnostic::error_at(
                    path,
                    src,
                    at,
                    format!("`{name}` is declared twice"),
                ));
                continue;
            }
            pending.push((name, path, src, a));
        }
    }
    loop {
        let before = pending.len();
        let mut failed = Vec::new();
        for (name, path, src, a) in pending {
            match resolve_mut(env, &[], &[], &a.type_()) {
                Ok(ty) => {
                    env.aliases.insert(Rc::from(name.as_str()), ty);
                }
                Err(e) => failed.push((name, path, src, a, e)),
            }
        }
        if failed.len() == before {
            report_stalled_aliases(env, diags, failed);
            return;
        }
        pending = failed
            .into_iter()
            .map(|(n, p, s, a, _)| (n, p, s, a))
            .collect();
    }
}

fn recursive_alias(name: &str) -> String {
    format!("recursive type alias `{name}` is not supported yet")
}

fn failed_alias(name: &str) -> String {
    format!("type alias `{name}` is invalid")
}

enum ErrorKind {
    Other,
    // Not an error of its own: the alias it names has reported the cause.
    NamesFailedAlias,
    RecursiveAlias(Rc<str>),
}

struct ResolveError {
    at: RBSLocationRange,
    msg: String,
    kind: ErrorKind,
}

impl ResolveError {
    fn new(at: RBSLocationRange, msg: String, kind: ErrorKind) -> Self {
        Self { at, msg, kind }
    }
}

impl From<(RBSLocationRange, String)> for ResolveError {
    fn from((at, msg): (RBSLocationRange, String)) -> Self {
        Self::new(at, msg, ErrorKind::Other)
    }
}

fn report_stalled_aliases(
    env: &mut Env,
    diags: &mut Vec<Diagnostic>,
    failed: Vec<(
        String,
        &Rc<str>,
        &&String,
        ruby_rbs::node::TypeAliasNode<'_>,
        ResolveError,
    )>,
) {
    let targets: Vec<Option<String>> = failed
        .iter()
        .map(|f| {
            let named = failed.iter().map(|o| &o.0);
            named
                .into_iter()
                .find(|n| matches!(&f.4.kind, ErrorKind::RecursiveAlias(r) if **r == ***n))
                .cloned()
        })
        .collect();
    let mut poisoned: FxHashSet<&str> = failed
        .iter()
        .zip(&targets)
        .filter(|(_, t)| t.is_none())
        .map(|(f, _)| f.0.as_str())
        .collect();
    loop {
        let before = poisoned.len();
        for (f, t) in failed.iter().zip(&targets) {
            if t.as_deref().is_some_and(|t| poisoned.contains(t)) {
                poisoned.insert(&f.0);
            }
        }
        if poisoned.len() == before {
            break;
        }
    }
    let cascades: Vec<bool> = targets
        .iter()
        .map(|t| t.as_deref().is_some_and(|t| poisoned.contains(t)))
        .collect();
    for ((name, path, src, _, e), cascade) in failed.into_iter().zip(cascades) {
        env.failed_aliases.insert(Rc::from(name.as_str()));
        if !cascade {
            diags.push(Diagnostic::error_at(
                path,
                src,
                e.at.start() as usize,
                e.msg,
            ));
        }
    }
}

pub fn load_env(sources: &[(String, String)]) -> (Env, Vec<Diagnostic>) {
    load_env_for(sources, false)
}

pub fn load_env_for(sources: &[(String, String)], uses_complex: bool) -> (Env, Vec<Diagnostic>) {
    let mut env = Env::default();
    let mut diags = Vec::new();
    let prelude = ("<prelude>".to_string(), PRELUDE_RBS.to_string());
    let complex = ("<complex>".to_string(), COMPLEX_RBS.to_string());
    let mut parsed = Vec::with_capacity(sources.len() + 2);
    for (path, src) in sources.iter().chain([&prelude, &complex]) {
        let path: Rc<str> = Rc::from(path.as_str());
        match ruby_rbs::node::parse(src) {
            Ok(sig) => {
                let line_starts: Vec<usize> = std::iter::once(0).chain(line_ends(src)).collect();
                parsed.push((path, src, sig, line_starts));
            }
            // Not at the error's position: the binding returns only the message.
            Err(msg) => diags.push(Diagnostic::error_at(&path, src, 0, msg)),
        }
    }
    env.core_complex = uses_complex
        && !(parsed.iter())
            .filter(|p| !std::ptr::eq(p.1, &complex.1))
            .any(|p| declares_complex(&p.2));
    if !env.core_complex {
        parsed.retain(|p| !std::ptr::eq(p.1, &complex.1));
    }
    // Not one pass: a signature may name a class declared later or in another file.
    for pass in [Pass::Names, Pass::Members] {
        // Not before the program's names: core classes take the IDs after them.
        if pass == Pass::Members {
            rbs_core::load(&mut env, &mut diags);
        }
        if pass == Pass::Members {
            load_aliases(&parsed, &mut env, &mut diags);
        }
        for (path, src, sig, line_starts) in &parsed {
            let mut cx = SigLoader {
                path,
                src,
                line_starts,
                env: &mut env,
                diags: &mut diags,
                vars: Vec::new(),
                ns: Vec::new(),
            };
            for decl in sig.declarations().iter() {
                cx.declaration(&decl, pass);
            }
        }
    }
    for class in &mut env.classes {
        record_init(class);
    }
    hierarchy(&mut env, &mut diags);
    for class in &mut env.classes {
        let mut next = size_of::<pleon_abi::Header>() as u32;
        let mut slot = 0;
        let mut pointers = Vec::new();
        for ivar in &mut class.ivars {
            let Some(repr) = ivar.ty.slot_repr() else {
                continue;
            };
            if matches!(repr, Repr::Ptr | Repr::Tagged) {
                pointers.push(slot);
            }
            ivar.offset = Some(next);
            next += IVAR_SLOT;
            slot += 1;
        }
        class.size = next;
        class.pointers = pointers.into();
    }
    (env, diags)
}

// Not required in RBS: `new` of a `Struct` or `Data` class takes each field
// in order, as its attributes declare them.
fn record_init(class: &mut ClassDecl) {
    if class.record.is_none() || class.methods.contains_key("initialize") {
        return;
    }
    let params: Vec<Ty> = class.ivars.iter().map(|i| i.ty.clone()).collect();
    let shape = Params::positional(params.len());
    let sig = FnSig {
        params,
        ret: Ty::Nil,
    };
    let site = Rc::clone(&class.site);
    let decl = MethodDecl::new(sig, shape, true, None, true, site);
    class.methods.insert("initialize".into(), decl);
}

// Not checked while loading: a superclass may be declared after its subclass.
fn hierarchy(env: &mut Env, diags: &mut Vec<Diagnostic>) {
    let n = env.classes.len();
    for c in 0..n {
        let mut at = env.classes[c].superclass;
        let mut steps = 0;
        while let Some(p) = at {
            steps += 1;
            if p.0 as usize == c || steps > n {
                let class = &env.classes[c];
                let msg = format!("`{}` inherits from itself", class.name);
                diags.push(at_site(&class.site, msg));
                env.classes[c].superclass = None;
                break;
            }
            at = env.classes[p.0 as usize].superclass;
        }
    }
    let mut children: Vec<SmallVec<[ClassId; 2]>> = vec![SmallVec::new(); n];
    for (c, class) in env.classes.iter().enumerate() {
        if let Some(p) = class.superclass {
            children[p.0 as usize].push(ClassId(c as u32));
        }
    }
    let mut stack: Vec<ClassId> = (0..n as u32)
        .rev()
        .map(ClassId)
        .filter(|&c| env.class(c).superclass.is_none() && !env.class(c).module)
        .collect();
    while let Some(c) = stack.pop() {
        env.classes[c.0 as usize].runtime_id =
            pleon_abi::FIRST_USER_CLASS + env.preorder.len() as u32;
        env.preorder.push(c);
        stack.extend(children[c.0 as usize].iter().rev().copied());
    }
    for k in (0..env.preorder.len()).rev() {
        let c = env.preorder[k].0 as usize;
        let end = (children[c].iter())
            .map(|d| env.classes[d.0 as usize].subtree_end)
            .max()
            .unwrap_or(env.classes[c].runtime_id + 1);
        env.classes[c].subtree_end = end;
    }
    for k in 0..env.preorder.len() {
        let c = env.preorder[k];
        let modules: SmallVec<[ClassId; 8]> = env.mro(c).filter(|&m| env.class(m).module).collect();
        for m in modules {
            let includers = &mut env.classes[m.0 as usize].includers;
            if !includers.contains(&c) {
                includers.push(c);
            }
        }
    }
    for k in 0..env.preorder.len() {
        let c = env.preorder[k];
        overrides(env, c, diags);
        let Some(p) = env.class(c).superclass else {
            continue;
        };
        let mut ivars = env.class(p).ivars.clone();
        let own_ivars = ivars.len();
        for ivar in std::mem::take(&mut env.classes[c.0 as usize].ivars) {
            match ivars.iter().find(|i| i.name == ivar.name) {
                Some(i) if i.ty != ivar.ty => {
                    let msg = format!(
                        "`{}` is declared in `{}` with another type",
                        String::from_utf8_lossy(&ivar.name),
                        env.class(p).name
                    );
                    diags.push(at_site(&env.class(c).site, msg));
                }
                Some(_) => {}
                None => ivars.push(ivar),
            }
        }
        let class = &mut env.classes[c.0 as usize];
        class.ivars = ivars;
        class.own_ivars = own_ivars;
    }
    implementers(env, diags);
    let mut vtables: Vec<Vtable> = Vec::new();
    for &c in &env.preorder {
        let class = env.class(c);
        let family = env.family(c);
        let mut names: Vec<&String> = class.methods.keys().collect();
        names.sort_unstable();
        for name in names {
            let inherited = class
                .superclass
                .is_some_and(|p| env.lookup(p, name).is_some());
            if inherited || name == "initialize" {
                continue;
            }
            let overridden = family
                .iter()
                .any(|&d| env.lookup(d, name).is_some_and(|(o, _)| o != c));
            if overridden {
                vtables.push(Vtable {
                    class: c,
                    method: Rc::from(name.as_str()),
                });
            }
        }
    }
    // Not only through an includer: a call on a module's `self` dispatches
    // on whichever class includes it.
    for (m, module) in env.classes.iter().enumerate().filter(|(_, c)| c.module) {
        let m = ClassId(m as u32);
        let family = env.family(m);
        let mut names: Vec<&String> = module.methods.keys().collect();
        names.sort_unstable();
        for name in names {
            let overridden = family
                .iter()
                .any(|&d| env.lookup(d, name).is_some_and(|(o, _)| o != m));
            if overridden || module.interface {
                vtables.push(Vtable {
                    class: m,
                    method: Rc::from(name.as_str()),
                });
            }
        }
    }
    let mut slots: FxHashMap<ClassId, FxHashMap<Rc<str>, u32>> = FxHashMap::default();
    for (slot, v) in vtables.iter().enumerate() {
        slots
            .entry(v.class)
            .or_default()
            .insert(Rc::clone(&v.method), slot as u32);
    }
    env.vtables = vtables;
    env.vtable_slots = slots;
}

// Not covariant returns or contravariant parameters: the vtable calls every
// implementation through one signature.
fn implementers(env: &mut Env, diags: &mut Vec<Diagnostic>) {
    for i in 0..env.classes.len() {
        let iface = &env.classes[i];
        if !iface.interface {
            continue;
        }
        let mut names: Vec<&String> = iface.methods.keys().collect();
        names.sort_unstable();
        for name in &names {
            let m = &iface.methods[*name];
            if m.block.is_some() {
                let msg = format!("`{}#{name}` cannot take a block yet", iface.name);
                diags.push(at_site(&m.site, msg));
            }
        }
        let alike = |a: &MethodDecl, b: &MethodDecl| {
            a.same_sig(b)
                && a.params == b.params
                && a.void == b.void
                && b.block.is_none()
                && !b.private
        };
        let satisfies = |c: ClassId, n: &&String| {
            let m = &iface.methods[*n];
            env.lookup(c, n).is_some_and(|(_, d)| alike(m, d))
        };
        let found: Vec<ClassId> = match names.split_first() {
            Some((first, rest)) => (env.preorder.iter().copied())
                .filter(|&c| satisfies(c, first) && rest.iter().all(|n| satisfies(c, n)))
                .collect(),
            None => env.preorder.clone(),
        };
        env.classes[i].implementers = found;
    }
}

// Not covariant returns or contravariant parameters: the vtable calls every
// override through one signature.
fn overrides(env: &Env, c: ClassId, diags: &mut Vec<Diagnostic>) {
    let class = env.class(c);
    let mut names: Vec<&String> = (class.includes.iter())
        .flat_map(|&m| env.class(m).methods.keys())
        .chain(class.methods.keys())
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        if name == "initialize" {
            continue;
        }
        // Every definition the name has from `c` up, nearest first.
        let mut chain = env
            .mro(c)
            .filter_map(|a| env.class(a).methods.get(name).map(|d| (a, d)));
        let Some((owner, decl)) = chain.next() else {
            continue;
        };
        for (base_owner, base) in chain {
            let blocked = decl.block.is_some() || base.block.is_some();
            let mismatch = !decl.same_sig(base)
                || decl.params != base.params
                || decl.void != base.void
                || decl.private != base.private;
            if !blocked && !mismatch {
                continue;
            }
            let label = format!("{}#{name}", env.class(owner).name);
            let over = format!("{}#{name}", env.class(base_owner).name);
            let msg = if blocked {
                format!(
                    "`{label}` overrides `{over}`, but overriding methods that take a block is not supported yet"
                )
            } else {
                format!(
                    "`{label}` overrides `{over}`, so it must be declared the same way as at {}",
                    base.site
                )
            };
            diags.push(at_site(&decl.site, msg));
            break;
        }
    }
}

fn at_site(site: &str, msg: String) -> Diagnostic {
    let mut parts = site.rsplitn(3, ':');
    let column = parts.next().and_then(|c| c.parse().ok()).unwrap_or(1);
    let line = parts.next().and_then(|l| l.parse().ok()).unwrap_or(1);
    let path: Rc<str> = Rc::from(parts.next().unwrap_or(site));
    Diagnostic::error(&path, line, column, msg)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    Names,
    Members,
}

fn line_ends(src: &str) -> impl Iterator<Item = usize> + '_ {
    src.bytes()
        .enumerate()
        .filter(|&(_, b)| b == b'\n')
        .map(|(i, _)| i + 1)
}

struct Attr<'a> {
    name: String,
    ty: RbsNode<'a>,
    at: usize,
    singleton: bool,
    ivar: AttrIvarName,
    visibility: AttributeVisibility,
    reader: bool,
    writer: bool,
}

// Not a trait over the three node types: ruby-rbs generates them as
// unrelated structs with the same accessors.
macro_rules! attr {
    ($a:expr, $reader:expr, $writer:expr) => {
        Attr {
            name: $a.name().as_str().to_string(),
            ty: $a.type_(),
            at: $a.location().start() as usize,
            singleton: $a.kind() == AttributeKind::Singleton,
            ivar: $a.ivar_name(),
            visibility: $a.visibility(),
            reader: $reader,
            writer: $writer,
        }
    };
}

struct SigLoader<'a> {
    path: &'a Rc<str>,
    src: &'a str,
    line_starts: &'a [usize],
    env: &'a mut Env,
    diags: &'a mut Vec<Diagnostic>,
    // The type parameters of the method being declared.
    vars: Vec<(Rc<str>, TyVarId)>,
    ns: Vec<Rc<str>>,
}

impl SigLoader<'_> {
    fn site(&self, at: usize) -> Rc<str> {
        let line = self.line_starts.partition_point(|&s| s <= at);
        let start = self.line_starts[line - 1];
        let column = self.src.as_bytes()[start..at]
            .iter()
            .filter(|&&b| b & 0xC0 != 0x80)
            .count()
            + 1;
        format!("{}:{line}:{column}", self.path).into()
    }

    fn global(&mut self, g: &ruby_rbs::node::GlobalNode<'_>) {
        let name: Rc<str> = Rc::from(g.name().as_str());
        let Some(ty) = self.ty(&g.type_()) else {
            return;
        };
        // Not `T` alone: Ruby starts every global as nil.
        let held = Ty::union([ty.clone(), Ty::Nil]);
        if held.untaggable() {
            let msg = format!(
                "`{name}`: {} globals are not supported yet",
                self.env.ruby_name(&ty)
            );
            self.error(g.location(), msg);
            return;
        }
        if self
            .env
            .globals
            .insert(Rc::clone(&name), (ty, held))
            .is_some()
        {
            self.error(g.location(), format!("`{name}` is declared twice"));
        }
    }

    // Not at the top level: a top-level constant is a local of the main
    // program, typed by what it is assigned.
    fn constant(&mut self, k: &ruby_rbs::node::ConstantNode<'_>, owner: Option<ClassId>) {
        if owner.is_none() {
            let msg = "constants can only be declared in a class or module yet";
            return self.error(k.location(), msg);
        }
        let (absolute, rel) = written_name(&k.name());
        let name: Rc<str> = Rc::from(front::qualify(self.ns.last(), absolute, &rel));
        let Some(ty) = self.ty(&k.type_()) else {
            return;
        };
        if ty.untaggable() || ty.has_var() {
            let msg = format!(
                "`{name}`: {} constants are not supported yet",
                self.env.ruby_name(&ty)
            );
            return self.error(k.location(), msg);
        }
        if self.env.constants.insert(Rc::clone(&name), ty).is_some() {
            self.error(k.location(), format!("`{name}` is declared twice"));
        }
    }

    fn error(&mut self, at: RBSLocationRange, message: impl Into<String>) {
        self.error_at(at.start() as usize, message);
    }

    fn error_at(&mut self, at: usize, message: impl Into<String>) {
        let d = Diagnostic::error_at(self.path, self.src, at, message);
        self.diags.push(d);
    }

    // Not an error on other declarations: nothing can refer to them yet.
    fn declaration(&mut self, decl: &RbsNode<'_>, pass: Pass) {
        if let RbsNode::Constant(k) = decl {
            if pass == Pass::Members {
                self.constant(k, None);
            }
            return;
        }
        if let RbsNode::Global(g) = decl {
            if pass == Pass::Members {
                self.global(g);
            }
            return;
        }
        let (kind, name, at, generic, members) = match decl {
            RbsNode::Class(c) => (
                "class",
                c.name(),
                c.location(),
                c.type_params().iter().next().is_some(),
                c.members(),
            ),
            RbsNode::Module(m) => (
                "module",
                m.name(),
                m.location(),
                m.type_params().iter().next().is_some() || m.self_types().iter().next().is_some(),
                m.members(),
            ),
            RbsNode::Interface(i) => (
                "interface",
                i.name(),
                i.location(),
                i.type_params().iter().next().is_some(),
                i.members(),
            ),
            _ => return,
        };
        let module = kind != "class";
        let interface = kind == "interface";
        let (absolute, rel) = written_name(&name);
        let name = front::qualify(self.ns.last(), absolute, &rel);
        if generic {
            if pass == Pass::Names {
                let msg = format!("`{name}`: type parameters and self types are not supported yet");
                self.error(at, msg);
            }
            return;
        }
        let owner = match name.as_str() {
            "Object" if !module => None,
            _ if BUILTIN_CLASSES.contains(&name.as_str()) || name == "Object" => {
                if pass == Pass::Names {
                    let msg = format!("reopening `{name}` is not supported");
                    self.error(at, msg);
                }
                return;
            }
            _ if pass == Pass::Names => {
                match self.env.class_named(&name) {
                    Some(c) if self.env.class(c).module != module => {
                        let msg = format!("`{name}` is declared as both a class and a module");
                        return self.error(at, msg);
                    }
                    Some(_) => {}
                    None => {
                        let id = ClassId(self.env.classes.len() as u32);
                        self.env.class_index.insert(name.clone(), id);
                        let mut class = ClassDecl::new(&name, self.site(at.start() as usize));
                        class.module = module;
                        class.interface = interface;
                        self.env.classes.push(class);
                    }
                }
                self.ns.push(Rc::from(name));
                for member in members.iter() {
                    if matches!(
                        member,
                        RbsNode::Class(_) | RbsNode::Module(_) | RbsNode::Interface(_)
                    ) {
                        self.declaration(&member, Pass::Names);
                    }
                }
                self.ns.pop();
                return;
            }
            _ => match self.env.class_named(&name) {
                Some(c) if self.env.class(c).module == module => Some(c),
                _ => return,
            },
        };
        if pass == Pass::Names {
            return;
        }
        if let RbsNode::Class(class) = decl {
            if let Some(sup) = class.super_class() {
                let Some(c) = owner else {
                    self.error(sup.location(), "`Object` cannot have a superclass");
                    return;
                };
                self.superclass(c, &sup);
            }
        }
        self.ns.push(Rc::from(name));
        self.members(members, owner);
        self.ns.pop();
    }

    fn superclass(&mut self, c: ClassId, sup: &ruby_rbs::node::ClassSuperNode<'_>) {
        // Not a class in the hierarchy: the fields are the class's own
        // attributes, and `Struct`'s own methods are not supported yet.
        let generic = sup.args().iter().next().is_some();
        let sup_name = type_name(self.env, &self.ns, &sup.name());
        let record = match sup_name.as_str() {
            "Struct" => Some(front::Record::Struct),
            "Data" if !generic => Some(front::Record::Data),
            _ => None,
        };
        if record.is_some() {
            self.env.classes[c.0 as usize].record = record;
            return;
        }
        if generic {
            return self.error(sup.location(), "generic superclasses are not supported yet");
        }
        let parent = match sup_name.as_str() {
            "Object" => None,
            name => match self.env.class_named(name) {
                Some(p) => Some(p),
                None => {
                    let msg = format!("superclass `{name}` must be a class declared in RBS");
                    return self.error(sup.location(), msg);
                }
            },
        };
        if let Err(msg) = self.env.classes[c.0 as usize].inherit(parent) {
            self.error(sup.location(), msg);
        }
    }

    fn members(&mut self, members: ruby_rbs::node::NodeList<'_>, owner: Option<ClassId>) {
        let mut private = false;
        let module = owner.is_some_and(|c| self.env.class(c).module);
        let interface = owner.is_some_and(|c| self.env.class(c).interface);
        for member in members.iter() {
            match member {
                // Not the private instance copy of `self?.`: only the module's
                // own method is declared, as `module_function` callers use.
                RbsNode::MethodDefinition(m)
                    if (m.kind() == MethodDefinitionKind::Singleton
                        || module && m.kind() == MethodDefinitionKind::SingletonInstance)
                        && !interface =>
                {
                    let Some(c) = owner else {
                        self.error(
                            m.location(),
                            "singleton methods of `Object` are not supported",
                        );
                        continue;
                    };
                    let meta = self.meta(c);
                    self.method(&m, Some(meta), private);
                }
                RbsNode::ClassInstanceVariable(v) if owner.is_some() && !interface => {
                    let meta = self.meta(owner.expect("guarded"));
                    let name: Rc<[u8]> = Rc::from(v.name().as_str().as_bytes());
                    let Some(ty) = self.ty(&v.type_()) else {
                        continue;
                    };
                    if let Err(msg) = self.declare_ivar(meta.0 as usize, name, ty) {
                        self.error(v.location(), msg);
                    }
                }
                RbsNode::MethodDefinition(m)
                    if m.kind() == MethodDefinitionKind::SingletonInstance =>
                {
                    self.error(m.location(), "`def self?.` is only supported in a module");
                }
                RbsNode::MethodDefinition(m) => self.method(&m, owner, private),
                RbsNode::Class(_) | RbsNode::Module(_) | RbsNode::Interface(_) if !interface => {
                    self.declaration(&member, Pass::Members);
                }
                RbsNode::TypeAlias(a) => {
                    let name = a.name().name();
                    self.env.failed_aliases.insert(Rc::from(name.as_str()));
                    let msg = "type aliases inside a class or module are not supported yet";
                    self.error(a.location(), msg);
                }
                other if interface => {
                    let msg = "interfaces can only declare methods yet";
                    self.error(location(&other), msg);
                }
                RbsNode::Constant(k) if !interface => self.constant(&k, owner),
                RbsNode::Private(_) => private = true,
                RbsNode::Public(_) => private = false,
                RbsNode::Include(i) if owner.is_some() && !module => {
                    self.include(owner.expect("matched"), &i);
                }
                RbsNode::Extend(e) => {
                    self.error(e.location(), "`extend` is not supported yet");
                }
                RbsNode::InstanceVariable(v) if module => {
                    self.error(
                        v.location(),
                        "modules cannot declare instance variables yet",
                    );
                }
                RbsNode::AttrReader(a) if module => {
                    self.error(a.location(), "modules cannot declare attributes yet");
                }
                RbsNode::AttrWriter(a) if module => {
                    self.error(a.location(), "modules cannot declare attributes yet");
                }
                RbsNode::AttrAccessor(a) if module => {
                    self.error(a.location(), "modules cannot declare attributes yet");
                }
                RbsNode::InstanceVariable(v) if owner.is_some() => {
                    let name: Rc<[u8]> = Rc::from(v.name().as_str().as_bytes());
                    let Some(ty) = self.ty(&v.type_()) else {
                        continue;
                    };
                    let class = owner.map_or(0, |c| c.0 as usize);
                    if let Err(msg) = self.declare_ivar(class, name, ty) {
                        self.error(v.location(), msg);
                    }
                }
                RbsNode::AttrReader(a) if owner.is_some() => {
                    let attr = attr!(a, true, false);
                    self.attribute(attr, owner, private);
                }
                RbsNode::AttrWriter(a) if owner.is_some() => {
                    let attr = attr!(a, false, true);
                    self.attribute(attr, owner, private);
                }
                RbsNode::AttrAccessor(a) if owner.is_some() => {
                    let attr = attr!(a, true, true);
                    self.attribute(attr, owner, private);
                }
                other => {
                    let class = owner.map_or("Object", |c| &*self.env.class(c).name);
                    let msg = format!("unsupported RBS member in `{class}`");
                    self.error(location(&other), msg);
                }
            }
        }
    }

    // Not a subclass of the owner's singleton class: singleton methods are
    // not inherited yet, so `self` in one is always the owner.
    fn meta(&mut self, c: ClassId) -> ClassId {
        if let Some(m) = self.env.class(c).meta {
            return m;
        }
        let owner = self.env.class(c);
        let name = singleton_name(&owner.name);
        let mut class = ClassDecl::new(&name, Rc::clone(&owner.site));
        class.singleton_of = Some(c);
        let m = ClassId(self.env.classes.len() as u32);
        self.env.class_index.insert(name, m);
        self.env.classes.push(class);
        self.env.classes[c.0 as usize].meta = Some(m);
        m
    }

    fn include(&mut self, c: ClassId, i: &ruby_rbs::node::IncludeNode<'_>) {
        if i.args().iter().next().is_some() {
            return self.error(i.location(), "generic modules are not supported yet");
        }
        let found = self
            .env
            .class_named(&type_name(self.env, &self.ns, &i.name()));
        let Some(m) = found.filter(|&m| self.env.class(m).module) else {
            return self.error(i.location(), "`include` takes a module declared in RBS");
        };
        if self.env.class(m).interface {
            let msg = format!(
                "`include` takes a module; `{}` is an interface",
                self.env.class(m).name
            );
            return self.error(i.location(), msg);
        }
        let class = &mut self.env.classes[c.0 as usize];
        if !class.includes.contains(&m) {
            class.includes.push(m);
        }
    }

    fn declare_ivar(&mut self, class: usize, name: Rc<[u8]>, ty: Ty) -> Result<(), String> {
        let class = &mut self.env.classes[class];
        match class.ivar(&name) {
            Some(i) if i.ty != ty => Err(format!(
                "`{}` is declared with another type",
                String::from_utf8_lossy(&name)
            )),
            Some(_) => Ok(()),
            None => {
                class.ivars.push(IvarDecl {
                    name,
                    ty,
                    offset: None,
                });
                Ok(())
            }
        }
    }

    fn attribute(&mut self, attr: Attr<'_>, owner: Option<ClassId>, private: bool) {
        let Some(c) = owner else {
            return;
        };
        let name = &attr.name;
        if attr.singleton || attr.ivar != AttrIvarName::Unspecified {
            let msg = format!("`{name}`: only instance attributes of `@{name}` are supported yet");
            self.error_at(attr.at, msg);
            return;
        }
        if !front::is_attribute_name(name.as_bytes()) {
            let msg = format!("`{name}` is not a valid attribute name");
            self.error_at(attr.at, msg);
            return;
        }
        let record = self.env.class(c).record;
        let wrong = match record {
            Some(front::Record::Data) if attr.writer => Some(("Data", "attr_reader")),
            Some(front::Record::Struct) if !attr.writer => Some(("Struct", "attr_accessor")),
            _ => None,
        };
        if let Some((sup, want)) = wrong {
            let msg = format!("`{name}`: a `{sup}` field must be declared as `{want}`");
            self.error_at(attr.at, msg);
            return;
        }
        let Some(ty) = self.ty(&attr.ty) else {
            return;
        };
        let private = match attr.visibility {
            AttributeVisibility::Unspecified => private,
            AttributeVisibility::Private => true,
            AttributeVisibility::Public => false,
        };
        let ivar: Rc<[u8]> = Rc::from(format!("@{name}").as_bytes());
        if let Err(msg) = self.declare_ivar(c.0 as usize, ivar, ty.clone()) {
            self.error_at(attr.at, msg);
            return;
        }
        let site = self.site(attr.at);
        let mut methods = SmallVec::<[(String, Vec<Ty>); 2]>::new();
        if attr.reader {
            methods.push((name.to_string(), Vec::new()));
        }
        if attr.writer {
            methods.push((format!("{name}="), vec![ty.clone()]));
        }
        for (method, params) in methods {
            let shape = Params::positional(params.len());
            let decl = MethodDecl::new(
                FnSig {
                    ret: ty.clone(),
                    params,
                },
                shape,
                false,
                None,
                private,
                Rc::clone(&site),
            );
            let methods = &mut self.env.classes[c.0 as usize].methods;
            let duplicate = match methods.entry(method) {
                Entry::Occupied(e) => Some(format!("`{}` is declared twice", e.key())),
                Entry::Vacant(e) => {
                    e.insert(decl);
                    None
                }
            };
            if let Some(msg) = duplicate {
                self.error_at(attr.at, msg);
            }
        }
    }

    fn method(&mut self, m: &MethodDefinitionNode<'_>, owner: Option<ClassId>, private: bool) {
        let name = m.name().as_str().to_string();
        let mut overloads = m.overloads().iter();
        let (Some(RbsNode::MethodDefinitionOverload(overload)), None) =
            (overloads.next(), overloads.next())
        else {
            self.error(
                m.location(),
                format!("`{name}`: overloads are not supported yet"),
            );
            return;
        };
        let RbsNode::MethodType(mt) = overload.method_type() else {
            unreachable!("an overload holds a method type");
        };
        let mut type_params = Vec::new();
        for p in mt.type_params().iter() {
            let RbsNode::TypeParam(p) = p else {
                unreachable!("a method's type params are TypeParams");
            };
            if p.upper_bound().is_some() || p.lower_bound().is_some() || p.default_type().is_some()
            {
                self.error(
                    p.location(),
                    "bounds and defaults of type parameters are not supported yet",
                );
                return;
            }
            let id = TyVarId(self.env.ty_vars.len() as u32);
            let name: Rc<str> = Rc::from(p.name().as_str());
            self.env.ty_vars.push(Rc::clone(&name));
            self.vars.push((name, id));
            type_params.push(id);
        }
        let decl = self.method_type(&mt);
        self.vars.clear();
        let Some((sig, params, void, block)) = decl else {
            return;
        };
        // Not public even when declared so: Ruby always makes `initialize` private.
        let private = private || (owner.is_some() && name == "initialize");
        let site = self.site(m.location().start() as usize);
        let mut decl = MethodDecl::new(sig, params, void, block, private, site);
        decl.type_params = type_params.into();
        let methods = match owner {
            None => &mut self.env.object_methods,
            Some(c) => &mut self.env.classes[c.0 as usize].methods,
        };
        if methods.insert(name.clone(), decl).is_some() {
            self.error(m.location(), format!("`{name}` is declared twice"));
        }
    }

    #[allow(clippy::type_complexity)]
    fn method_type(
        &mut self,
        mt: &ruby_rbs::node::MethodTypeNode<'_>,
    ) -> Option<(FnSig, Params, bool, Option<Rc<BlockSig>>)> {
        let block = match mt.block() {
            None => None,
            // Not `?{ ... }`: an optional block needs `block_given?`.
            Some(b) if !b.required() => {
                self.error(b.location(), "optional blocks are not supported yet");
                return None;
            }
            Some(b) if b.self_type().is_some() => {
                self.error(b.location(), "`self` bindings of blocks are not supported");
                return None;
            }
            Some(b) => {
                let (sig, _, void) = self.function(&b.type_(), b.location(), true)?;
                Some(Rc::new(BlockSig { sig, void }))
            }
        };
        let (sig, params, void) = self.function(&mt.type_(), mt.location(), false)?;
        Some((sig, params, void, block))
    }

    fn function(
        &mut self,
        ty: &RbsNode<'_>,
        at: RBSLocationRange,
        block: bool,
    ) -> Option<(FnSig, Params, bool)> {
        let RbsNode::FunctionType(f) = ty else {
            self.error(at, "`(?) -> T` is not allowed; declare the parameters");
            return None;
        };
        let has_optional = f.optional_positionals().iter().next().is_some()
            || f.required_keywords().iter().next().is_some()
            || f.optional_keywords().iter().next().is_some();
        if f.rest_positionals().is_some()
            || f.trailing_positionals().iter().next().is_some()
            || f.rest_keywords().is_some()
            || (block && has_optional)
        {
            let msg = if block {
                "only required block parameters are supported yet"
            } else {
                "only required, optional and keyword parameters are supported yet"
            };
            self.error(f.location(), msg);
            return None;
        }
        let mut params = Vec::new();
        let required = positional_types(f.required_positionals());
        let optional = positional_types(f.optional_positionals());
        let shape_required = required.len();
        let shape_optional = optional.len();
        for t in required.iter().chain(&optional) {
            params.push(self.ty(t));
        }
        let mut keywords = Vec::new();
        for (list, required) in [
            (f.required_keywords(), true),
            (f.optional_keywords(), false),
        ] {
            for (key, param) in list.iter() {
                let (RbsNode::Symbol(key), RbsNode::FunctionParam(param)) = (key, param) else {
                    unreachable!("a keyword is a symbol and a function param");
                };
                keywords.push(Keyword {
                    name: Rc::from(key.as_str()),
                    required,
                });
                params.push(self.ty(&param.type_()));
            }
        }
        let ret = f.return_type();
        let void = matches!(ret, RbsNode::VoidType(_));
        let ret = if void { Some(Ty::Nil) } else { self.ty(&ret) };
        let params_tys = params.into_iter().collect::<Option<Vec<_>>>()?;
        let shape = Params {
            required: shape_required,
            optional: shape_optional,
            keywords: keywords.into(),
        };
        if shape.flags() > Params::MAX_FLAGS {
            let msg = format!(
                "at most {} optional parameters are supported",
                Params::MAX_FLAGS
            );
            self.error(f.location(), msg);
            return None;
        }
        Some((
            FnSig {
                params: params_tys,
                ret: ret?,
            },
            shape,
            void,
        ))
    }

    fn ty(&mut self, node: &RbsNode<'_>) -> Option<Ty> {
        resolve_mut(self.env, &self.vars, &self.ns, node)
            .map_err(|e| {
                if !matches!(e.kind, ErrorKind::NamesFailedAlias) {
                    self.error(e.at, e.msg);
                }
            })
            .ok()
    }
}

fn positional_types<'a>(list: ruby_rbs::node::NodeList<'a>) -> Vec<RbsNode<'a>> {
    let types = list.iter().map(|p| match p {
        RbsNode::FunctionParam(p) => p.type_(),
        _ => unreachable!("a positional is a function param"),
    });
    types.collect()
}

fn is_type_variable_name(name: &str) -> bool {
    matches!(name.as_bytes(), [b'A'..=b'Z'])
}

pub fn annotation(
    env: &Env,
    vars: &[(Rc<str>, TyVarId)],
    ns: &[Rc<str>],
    text: &str,
) -> Result<Ty, String> {
    // Not a type parser of its own: ruby-rbs parses whole signatures only,
    // so the annotation becomes the body of a type alias, whose parameters
    // are what makes the method's type parameters variables.
    let names: Vec<&str> = vars.iter().map(|(n, _)| &**n).collect();
    let params = match names.is_empty() {
        true => String::new(),
        false => format!("[{}]", names.join(", ")),
    };
    let src = format!("type pleon_annotation{params} = {text}");
    let sig = ruby_rbs::node::parse(&src)
        .map_err(|msg| format!("invalid type annotation `{text}`: {msg}"))?;
    let decl = sig.declarations().iter().next();
    let Some(RbsNode::TypeAlias(alias)) = decl else {
        return Err(format!("`{text}` is not a type"));
    };
    resolve(env, vars, ns, &alias.type_()).map_err(|e| e.msg)
}

// Not `&mut Env` alone: an annotation is resolved while checking, where only
// record types the signatures declared exist.
trait Records {
    fn env(&self) -> &Env;
    fn record(&mut self, fields: Vec<(Rc<str>, Ty)>) -> Option<ClassId>;
}

pub fn record_name(env: &Env, fields: &[(Rc<str>, Ty)]) -> String {
    let plain = |k: &str| {
        let mut cs = k.chars();
        cs.next().is_some_and(|c| c.is_alphabetic() || c == '_')
            && cs.all(|c| c.is_alphanumeric() || c == '_')
    };
    let fields: Vec<String> = (fields.iter())
        .map(|(k, t)| match plain(k) {
            true => format!("{k}: {}", env.ruby_name(t)),
            false => format!("{k:?}: {}", env.ruby_name(t)),
        })
        .collect();
    format!("{{{}}}", fields.join(", "))
}

impl Records for &Env {
    fn env(&self) -> &Env {
        self
    }

    fn record(&mut self, fields: Vec<(Rc<str>, Ty)>) -> Option<ClassId> {
        self.record_class(&fields)
    }
}

impl Records for &mut Env {
    fn env(&self) -> &Env {
        self
    }

    fn record(&mut self, fields: Vec<(Rc<str>, Ty)>) -> Option<ClassId> {
        if let Some(c) = self.record_class(&fields) {
            return Some(c);
        }
        let name = record_name(self, &fields);
        let mut class = ClassDecl::new(&name, Rc::from("<record>"));
        class.hash_record = true;
        class.ivars = (fields.iter())
            .map(|(k, ty)| IvarDecl {
                name: Rc::from(format!("@{k}").as_bytes()),
                ty: ty.clone(),
                offset: None,
            })
            .collect();
        class.own_ivars = class.ivars.len();
        let c = ClassId(self.classes.len() as u32);
        // Not keyed by `name`: distinct shapes can print the same.
        self.records.insert(fields.into_boxed_slice(), c);
        self.classes.push(class);
        Some(c)
    }
}

fn resolve(
    env: &Env,
    vars: &[(Rc<str>, TyVarId)],
    ns: &[Rc<str>],
    node: &RbsNode<'_>,
) -> Result<Ty, ResolveError> {
    resolve_in(&mut &*env, vars, ns, node)
}

fn resolve_mut(
    env: &mut Env,
    vars: &[(Rc<str>, TyVarId)],
    ns: &[Rc<str>],
    node: &RbsNode<'_>,
) -> Result<Ty, ResolveError> {
    resolve_in(&mut &mut *env, vars, ns, node)
}

fn resolve_in<R: Records>(
    r: &mut R,
    vars: &[(Rc<str>, TyVarId)],
    ns: &[Rc<str>],
    node: &RbsNode<'_>,
) -> Result<Ty, ResolveError> {
    let unsupported = || {
        let msg = match node {
            // S3: `untyped` would let any value through unchecked.
            RbsNode::AnyType(_) => "`untyped` is not allowed; write the type",
            RbsNode::VoidType(_) => "`void` is only allowed as a return type",
            _ => {
                "unsupported type; only Integer, Float, String, bool, nil, Array[T] and declared classes are supported yet"
            }
        };
        Err((location(node), msg.to_string()).into())
    };
    match node {
        RbsNode::BoolType(_) => Ok(Ty::Bool),
        RbsNode::LiteralType(l) => match l.literal() {
            RbsNode::Symbol(sym) => Ok(Ty::Symbols(Box::new([sym.as_str().into()]))),
            _ => Err((
                location(node),
                "only Symbol literal types are supported".to_string(),
            )
                .into()),
        },
        RbsNode::NilType(_) => Ok(Ty::Nil),
        RbsNode::OptionalType(t) => {
            let t = resolve_in(r, vars, ns, &t.type_())?;
            union(r.env(), node, [t, Ty::Nil])
        }
        RbsNode::UnionType(u) => {
            let members = u.types().iter().map(|t| resolve_in(r, vars, ns, &t));
            let members = members.collect::<Result<Vec<_>, _>>()?;
            union(r.env(), node, members)
        }
        RbsNode::TupleType(t) => {
            let elems = (t.types().iter())
                .map(|e| resolve_in(r, vars, ns, &e))
                .collect::<Result<Box<[_]>, _>>()?;
            let ty = Ty::Tuple(elems);
            let Ty::Tuple(elems) = &ty else {
                unreachable!()
            };
            // Not an empty tuple or a slot without a layout: each element
            // lives in one word, as in an Array.
            if elems.is_empty()
                || elems
                    .iter()
                    .any(|e| e.array_elem_kind().is_none() || e.untaggable())
            {
                let msg = format!("`{}` is not supported", r.env().ruby_name(&ty));
                return Err((location(node), msg).into());
            }
            Ok(ty)
        }
        RbsNode::ClassInstanceType(t) => {
            let mut args = t.args().iter();
            let (first, second) = (args.next(), args.next());
            let name = type_name(r.env(), ns, &t.name());
            match (Some(name.as_str()), first, second) {
                (Some("Integer"), None, _) => Ok(Ty::Int),
                (Some("Float"), None, _) => Ok(Ty::Float),
                (Some("String"), None, _) => Ok(Ty::String),
                (Some("Symbol"), None, _) => Ok(Ty::Symbol),
                (Some("Array"), Some(elem), None) => {
                    let elem = resolve_in(r, vars, ns, &elem)?;
                    // Not `Array[nil]`: its elements would have no slot to live in.
                    if elem.array_elem_kind().is_none() {
                        let msg = format!("`Array[{}]` is not supported", r.env().ruby_name(&elem));
                        return Err((location(node), msg).into());
                    }
                    Ok(Ty::Array(Box::new(elem)))
                }
                (Some("Range"), Some(elem), None) => match resolve_in(r, vars, ns, &elem)? {
                    Ty::Int => Ok(Ty::Range(Box::new(Ty::Int))),
                    other => {
                        let msg = format!(
                            "`Range[{}]` is not supported, only `Range[Integer]`",
                            r.env().ruby_name(&other)
                        );
                        Err((location(node), msg).into())
                    }
                },
                (Some("Fiber"), Some(y), None) => {
                    let y = resolve_in(r, vars, ns, &y)?;
                    // Not any type: the runtime passes one tagged word.
                    if y.value_repr() != Some(Repr::Tagged) {
                        let msg = format!(
                            "`Fiber[{}]` is not supported; a fiber yields an Integer or a union",
                            r.env().ruby_name(&y)
                        );
                        return Err((location(node), msg).into());
                    }
                    Ok(Ty::Fiber(Box::new(y)))
                }
                (Some("Hash"), Some(key), Some(value)) if args.next().is_none() => {
                    let (key, value) = (
                        resolve_in(r, vars, ns, &key)?,
                        resolve_in(r, vars, ns, &value)?,
                    );
                    Ty::hash(key, value).map_err(|ty| {
                        let msg = format!("`{}` is not supported", r.env().ruby_name(&ty));
                        (location(node), msg).into()
                    })
                }
                (Some(name), None, _) => match r.env().class_named(name) {
                    Some(c) => Ok(Ty::Instance(c, Box::new([]))),
                    None if is_type_variable_name(name) => {
                        let msg = format!("`{name}` is not a type parameter of this method");
                        Err((location(node), msg).into())
                    }
                    None => unsupported(),
                },
                _ => unsupported(),
            }
        }
        RbsNode::ProcType(p) => {
            let at = p.location();
            if p.block().is_some() || p.self_type().is_some() {
                let msg = "procs that take a block or bind `self` are not supported yet";
                return Err((at, String::from(msg)).into());
            }
            let RbsNode::FunctionType(f) = p.type_() else {
                let msg = "`^(?) -> T` is not allowed; declare the parameters";
                return Err((at, msg.to_string()).into());
            };
            let only_required = f.optional_positionals().iter().next().is_none()
                && f.rest_positionals().is_none()
                && f.trailing_positionals().iter().next().is_none()
                && f.required_keywords().iter().next().is_none()
                && f.optional_keywords().iter().next().is_none()
                && f.rest_keywords().is_none();
            if !only_required {
                return Err((
                    at,
                    "only required proc parameters are supported yet".to_string(),
                )
                    .into());
            }
            let params = positional_types(f.required_positionals())
                .iter()
                .map(|t| resolve_in(r, vars, ns, t))
                .collect::<Result<Vec<_>, _>>()?;
            // Not a type of its own: a `void` proc gives nil to its caller.
            let ret = match f.return_type() {
                RbsNode::VoidType(_) => Ty::Nil,
                ret => resolve_in(r, vars, ns, &ret)?,
            };
            Ok(Ty::Proc(Arc::new(FnSig { params, ret })))
        }
        RbsNode::AliasType(a) if a.args().iter().next().is_none() => {
            let tn = a.name();
            let name = tn.name();
            let name = name.as_str();
            let ty = match tn.namespace().path().iter().next() {
                None => r.env().aliases.get(name),
                Some(_) => None,
            };
            match ty {
                Some(ty) => Ok(ty.clone()),
                None if r.env().failed_aliases.contains(name) => Err(ResolveError::new(
                    location(node),
                    failed_alias(name),
                    ErrorKind::NamesFailedAlias,
                )),
                None if r.env().declared_aliases.contains(name) => Err(ResolveError::new(
                    location(node),
                    recursive_alias(name),
                    ErrorKind::RecursiveAlias(Rc::from(name)),
                )),
                None => {
                    let msg = format!("unknown type alias `{name}`");
                    Err((location(node), msg).into())
                }
            }
        }
        RbsNode::RecordType(rec) => {
            let mut fields: Vec<(Rc<str>, Ty)> = Vec::new();
            for (key, field) in rec.all_fields().iter() {
                let RbsNode::RecordFieldType(field) = field else {
                    unreachable!("a record field is a field type");
                };
                let RbsNode::Symbol(key) = key else {
                    let msg = "only Symbol record keys are supported".to_string();
                    return Err((location(node), msg).into());
                };
                if !field.required() {
                    let msg = "optional record fields are not supported yet".to_string();
                    return Err((location(node), msg).into());
                }
                let ty = resolve_in(r, vars, ns, &field.type_())?;
                // Not generic: one record class has one layout.
                if ty.has_var() {
                    let msg = "a type variable in a record field is not supported".to_string();
                    return Err((location(node), msg).into());
                }
                // Not any type: a field is an ivar slot.
                if ty.slot_repr().is_none() {
                    let msg = format!("`{}` is not supported in a record", r.env().ruby_name(&ty));
                    return Err((location(node), msg).into());
                }
                fields.push((Rc::from(key.as_str()), ty));
            }
            if fields.is_empty() {
                return Err((
                    location(node),
                    "an empty record type is not supported".to_string(),
                )
                    .into());
            }
            match r.record(fields) {
                Some(c) => Ok(Ty::Instance(c, Box::new([]))),
                None => {
                    let msg = "declare this record type in an RBS signature first";
                    Err((location(node), msg.to_string()).into())
                }
            }
        }
        RbsNode::VariableType(v) => {
            let name = v.name();
            match vars.iter().find(|(n, _)| **n == *name.as_str()) {
                Some(&(_, id)) => Ok(Ty::Var(id)),
                None => unsupported(),
            }
        }
        RbsNode::InterfaceType(t) if t.args().iter().next().is_none() => {
            let c = r.env().class_named(&type_name(r.env(), ns, &t.name()));
            match c.filter(|&c| r.env().class(c).interface) {
                Some(c) => Ok(Ty::Instance(c, Box::new([]))),
                None => unsupported(),
            }
        }
        _ => unsupported(),
    }
}

fn union(
    env: &Env,
    node: &RbsNode<'_>,
    members: impl IntoIterator<Item = Ty>,
) -> Result<Ty, ResolveError> {
    let ty = Ty::union(members);
    // Not a union with a type parameter as a member: its layout would vary per
    // instantiation. An Array or a Hash holding one is a pointer either way,
    // and with only nil beside it no instance can make two arrays a union.
    let nilable_container = matches!(
        ty.members(),
        [Ty::Nil, Ty::Array(_) | Ty::Hash(_)] | [Ty::Array(_) | Ty::Hash(_), Ty::Nil]
    );
    let by_members =
        (ty.members().iter()).any(|t| t.has_var() && !matches!(t, Ty::Array(_) | Ty::Hash(_)));
    if by_members || ty.has_var() && ty.members().len() > 1 && !nilable_container {
        let msg = format!("`{}` is not supported yet", env.ruby_name(&ty));
        return Err((location(node), msg).into());
    }
    // Not two arrays: a tagged value tells only that it holds some array, not
    // which element type.
    if let Ty::Union(m) = &ty {
        // Not a member without a boxed form: the union could not hold it.
        if m.iter()
            .any(|t| *t != Ty::Int && t.slot_repr().is_some_and(|r| Boxed::of(r).is_none()))
        {
            let msg = format!("`{}` is not supported", env.ruby_name(&ty));
            return Err((location(node), msg).into());
        }
        if ty.untaggable() {
            let msg = format!("`{}` is not supported", env.ruby_name(&ty));
            return Err((location(node), msg).into());
        }
    }
    Ok(ty)
}

fn written_name(name: &TypeNameNode<'_>) -> (bool, String) {
    let ns = name.namespace();
    let mut out = String::new();
    for p in ns.path().iter() {
        if let RbsNode::Symbol(s) = p {
            out.push_str(s.as_str());
            out.push_str("::");
        }
    }
    out.push_str(name.name().as_str());
    (ns.absolute(), out)
}

fn declares_complex(sig: &ruby_rbs::node::SignatureNode<'_>) -> bool {
    sig.declarations().iter().any(|decl| {
        let name = match &decl {
            RbsNode::Class(c) => c.name(),
            RbsNode::Module(m) => m.name(),
            RbsNode::ClassAlias(a) => a.new_name(),
            RbsNode::ModuleAlias(a) => a.new_name(),
            RbsNode::Constant(k) => k.name(),
            _ => return false,
        };
        written_name(&name).1 == "Complex"
    })
}

fn type_name(env: &Env, ns: &[Rc<str>], name: &TypeNameNode<'_>) -> String {
    let (absolute, rel) = written_name(name);
    if absolute || ns.is_empty() {
        return rel;
    }
    env.full_name(ns, absolute, &rel)
}

fn location(node: &RbsNode<'_>) -> RBSLocationRange {
    macro_rules! loc {
        ($($v:ident),*) => {
            match node {
                $(RbsNode::$v(n) => n.location(),)*
                _ => unreachable!("no location for this RBS node"),
            }
        };
    }
    loc!(
        AnyType,
        VoidType,
        BoolType,
        NilType,
        ClassInstanceType,
        UnionType,
        OptionalType,
        TopType,
        BottomType,
        SelfType,
        InstanceType,
        ClassType,
        LiteralType,
        TupleType,
        RecordType,
        ProcType,
        InterfaceType,
        IntersectionType,
        AliasType,
        ClassSingletonType,
        VariableType,
        AttrReader,
        AttrWriter,
        AttrAccessor,
        InstanceVariable,
        Include,
        Extend,
        Prepend,
        Alias,
        ClassInstanceVariable,
        ClassVariable,
        Class,
        Module,
        Interface,
        Constant,
        ClassAlias,
        ModuleAlias,
        TypeAlias,
        Global,
        MethodDefinition,
        Use
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Repr {
    I64,
    F64,
    I8,
    Ptr,
    Raw,
    Tagged,
    None,
    // Not a pointer: a tuple in a local, param or return is one register per
    // element. The id names its field reprs in `TupleRepr::fields`.
    Tuple(TupleRepr),
}

#[derive(Clone, Copy)]
pub struct TupleRepr(&'static Fields);

// Not a bare slice: a reference to it is one word, which keeps `Repr` small.
pub struct Fields(Box<[Repr]>);

// Not derived: interned fields are equal exactly when they share an address.
impl PartialEq for TupleRepr {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl Eq for TupleRepr {}

impl std::hash::Hash for TupleRepr {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::ptr::from_ref(self.0).hash(state);
    }
}

impl std::fmt::Debug for TupleRepr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.0.iter()).finish()
    }
}

// Not per function: reprs compare by address, so equal fields must share one slice.
static TUPLE_REPRS: std::sync::Mutex<Option<FxHashMap<&'static [Repr], &'static Fields>>> =
    std::sync::Mutex::new(None);

impl TupleRepr {
    pub fn of(fields: &[Repr]) -> TupleRepr {
        let mut guard = TUPLE_REPRS.lock().expect("tuple reprs");
        let all = guard.get_or_insert_with(Default::default);
        if let Some(&interned) = all.get(fields) {
            return TupleRepr(interned);
        }
        let leaked: &'static Fields = Box::leak(Box::new(Fields(fields.into())));
        all.insert(&leaked.0, leaked);
        TupleRepr(leaked)
    }

    pub fn fields(self) -> &'static [Repr] {
        &self.0.0
    }
}

const _: () = assert!(std::mem::size_of::<Repr>() <= 16);

impl Repr {
    // Not 1 for a tuple: each of its pointer fields takes a root slot.
    pub fn pointers(self) -> usize {
        match self {
            Repr::Ptr | Repr::Tagged => 1,
            Repr::Tuple(t) => t.fields().iter().map(|r| r.pointers()).sum(),
            _ => 0,
        }
    }
}

const _: () = assert!(std::mem::size_of::<Ty>() <= 24);

// What `Inst::Box` tags; a nullable pointer is a `Ptr` too, since nil is 0 in both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boxed {
    Int,
    Bool,
    Ptr,
    Float,
}

impl Boxed {
    pub fn repr(self) -> Repr {
        match self {
            Boxed::Int => Repr::I64,
            Boxed::Bool => Repr::I8,
            Boxed::Ptr => Repr::Ptr,
            Boxed::Float => Repr::F64,
        }
    }

    pub fn of(repr: Repr) -> Option<Boxed> {
        [Boxed::Int, Boxed::Bool, Boxed::Ptr, Boxed::Float]
            .into_iter()
            .find(|b| b.repr() == repr)
    }

    pub fn name(self) -> &'static str {
        match self {
            Boxed::Int => "int",
            Boxed::Bool => "bool",
            Boxed::Ptr => "ptr",
            Boxed::Float => "float",
        }
    }
}

impl Ty {
    pub fn depth(&self) -> usize {
        let deepest = |args: &[Ty]| args.iter().map(Ty::depth).max().unwrap_or(0);
        match self {
            Ty::Instance(_, args) | Ty::Interface(_, args) | Ty::Tuple(args) => 1 + deepest(args),
            Ty::Union(members) => deepest(members),
            Ty::Array(elem) | Ty::Fiber(elem) => 1 + elem.depth(),
            Ty::Hash(kv) => 1 + kv.0.depth().max(kv.1.depth()),
            Ty::Proc(sig) => 1 + deepest(&sig.params).max(sig.ret.depth()),
            _ => 0,
        }
    }

    pub fn mentions_int(&self) -> bool {
        match self {
            Ty::Int => true,
            Ty::Instance(_, args) | Ty::Interface(_, args) | Ty::Union(args) | Ty::Tuple(args) => {
                args.iter().any(Ty::mentions_int)
            }
            Ty::Array(elem) | Ty::Range(elem) | Ty::Fiber(elem) => elem.mentions_int(),
            Ty::Hash(kv) => kv.0.mentions_int() || kv.1.mentions_int(),
            Ty::Proc(sig) => sig.params.iter().any(Ty::mentions_int) || sig.ret.mentions_int(),
            _ => false,
        }
    }

    pub fn has_var(&self) -> bool {
        match self {
            Ty::Var(_) => true,
            Ty::Instance(_, args) | Ty::Interface(_, args) | Ty::Union(args) | Ty::Tuple(args) => {
                args.iter().any(Ty::has_var)
            }
            Ty::Array(elem) | Ty::Fiber(elem) => elem.has_var(),
            Ty::Hash(kv) => kv.0.has_var() || kv.1.has_var(),
            Ty::Proc(sig) => sig.params.iter().any(Ty::has_var) || sig.ret.has_var(),
            _ => false,
        }
    }

    pub fn subst(&self, map: &[(TyVarId, Ty)]) -> Ty {
        let each = |args: &[Ty]| args.iter().map(|t| t.subst(map)).collect();
        match self {
            Ty::Var(v) => match map.iter().find(|(k, _)| k == v) {
                Some((_, t)) => t.clone(),
                None => self.clone(),
            },
            Ty::Instance(c, args) => Ty::Instance(*c, each(args)),
            Ty::Interface(i, args) => Ty::Interface(*i, each(args)),
            Ty::Union(args) => Ty::union(args.iter().map(|t| t.subst(map))),
            Ty::Tuple(elems) => Ty::Tuple(each(elems)),
            Ty::Array(elem) => Ty::Array(Box::new(elem.subst(map))),
            Ty::Fiber(y) => Ty::Fiber(Box::new(y.subst(map))),
            Ty::Hash(kv) => Ty::Hash(Box::new((kv.0.subst(map), kv.1.subst(map)))),
            Ty::Proc(sig) => Ty::Proc(Arc::new(FnSig {
                params: sig.params.iter().map(|t| t.subst(map)).collect(),
                ret: sig.ret.subst(map),
            })),
            _ => self.clone(),
        }
    }

    pub fn repr(&self) -> Repr {
        match self {
            Ty::Int => Repr::Tagged,
            Ty::Class(_) => Repr::I64,
            Ty::Float => Repr::F64,
            Ty::Bool => Repr::I8,
            Ty::Nil => Repr::None,
            Ty::Symbol
            | Ty::Symbols(_)
            | Ty::String
            | Ty::Instance(..)
            | Ty::Array(_)
            | Ty::Hash(_)
            | Ty::Range(_)
            | Ty::Tuple(_)
            | Ty::Proc(_)
            | Ty::Fiber(_) => Repr::Ptr,
            Ty::Union(members) if is_nilable_object(members) => Repr::Ptr,
            Ty::Union(_) | Ty::Interface(..) | Ty::Untyped => Repr::Tagged,
            Ty::Var(_) => unreachable!("type variables are erased by monomorphization"),
        }
    }

    pub fn array_elem_kind(&self) -> Option<u32> {
        use pleon_abi::{ELEM_ARRAY, ELEM_BOOL, ELEM_FLOAT, ELEM_OBJECT, ELEM_STRING, ELEM_TAGGED};
        match self {
            Ty::Int => Some(ELEM_TAGGED),
            Ty::Float => Some(ELEM_FLOAT),
            Ty::Bool => Some(ELEM_BOOL),
            // Not an element kind of its own: a symbol is a static string.
            Ty::String | Ty::Symbol | Ty::Symbols(_) => Some(ELEM_STRING),
            Ty::Array(_) => Some(ELEM_ARRAY),
            Ty::Instance(..)
            | Ty::Hash(_)
            | Ty::Range(_)
            | Ty::Proc(_)
            | Ty::Tuple(_)
            | Ty::Fiber(_) => Some(ELEM_OBJECT),
            Ty::Union(_) => Some(ELEM_TAGGED),
            // Not a layout: only instances are lowered, with their own types.
            Ty::Var(_) => Some(ELEM_OBJECT),
            _ => None,
        }
    }

    // Not any key: only these have a hash and equality the runtime knows.
    pub fn hash(key: Ty, value: Ty) -> Result<Ty, Ty> {
        let ok = key.hashable() && value.array_elem_kind().is_some();
        let ty = Ty::Hash(Box::new((key, value)));
        if ok { Ok(ty) } else { Err(ty) }
    }

    // Not a Float in a tuple key: `eql?` on floats is not bitwise.
    pub fn hashable(&self) -> bool {
        match self {
            Ty::Int | Ty::Symbol | Ty::Symbols(_) | Ty::String => true,
            Ty::Tuple(elems) => elems.iter().all(|e| {
                matches!(
                    e,
                    Ty::Int | Ty::Symbol | Ty::Symbols(_) | Ty::String | Ty::Bool
                ) || matches!(e, Ty::Tuple(_)) && e.hashable()
            }),
            _ => self.value_key(),
        }
    }

    // Not a String member: a String key is copied and frozen on insert, and
    // only `KEY_STRING` does that.
    fn value_key(&self) -> bool {
        match self {
            Ty::Proc(_) => true,
            Ty::Array(e) => e.value_elem(),
            Ty::Union(m) if !self.untaggable() => m.iter().all(|t| {
                matches!(
                    t,
                    Ty::Nil | Ty::Int | Ty::Bool | Ty::Symbol | Ty::Symbols(_)
                ) || t.value_key()
                    || matches!(t, Ty::Tuple(_)) && t.hashable()
            }),
            _ => false,
        }
    }

    // Not a Float: `0.0.eql?(-0.0)` holds, so its bits are no hash.
    fn value_elem(&self) -> bool {
        match self {
            Ty::Int | Ty::Bool | Ty::Nil | Ty::Symbol | Ty::Symbols(_) | Ty::String => true,
            Ty::Union(m) => m.iter().all(Ty::value_elem),
            Ty::Tuple(_) => self.hashable(),
            t => t.value_key(),
        }
    }

    pub fn key_kind(&self) -> u32 {
        match self {
            Ty::Symbol | Ty::Symbols(_) => pleon_abi::KEY_SYMBOL,
            Ty::String => pleon_abi::KEY_STRING,
            Ty::Tuple(_) => pleon_abi::KEY_TUPLE,
            Ty::Int => pleon_abi::KEY_INTEGER,
            _ => pleon_abi::KEY_VALUE,
        }
    }

    // Not `repr` for nil: nil takes no slot at all.
    pub fn slot_repr(&self) -> Option<Repr> {
        Some(self.repr()).filter(|&r| r != Repr::None)
    }

    // Not `repr`: that is the one word an array, hash, ivar or union slot
    // holds, and a tuple there is a heap object.
    pub fn value_repr(&self) -> Option<Repr> {
        match self {
            Ty::Tuple(_) if BOXED_TUPLES.with_borrow(|b| b.contains(self)) => Some(Repr::Ptr),
            Ty::Tuple(elems) => {
                let fields: SmallVec<[Repr; 4]> =
                    elems.iter().map(Ty::value_repr).collect::<Option<_>>()?;
                Some(Repr::Tuple(TupleRepr::of(&fields)))
            }
            _ => Some(self.repr()).filter(|&r| r != Repr::None),
        }
    }

    // Not in written order: sorted and deduplicated, so equal unions compare equal.
    pub fn union(members: impl IntoIterator<Item = Ty>) -> Ty {
        let mut flat: SmallVec<[Ty; 4]> = SmallVec::new();
        for t in members {
            match t {
                Ty::Union(inner) => flat.extend(inner),
                t => flat.push(t),
            }
        }
        merge_symbols(&mut flat);
        flat.sort_by_key(Ty::rank);
        // Not `dedup`: members of one rank, like two type parameters, need not
        // be adjacent.
        let mut i = 1;
        while i < flat.len() {
            match flat[..i].contains(&flat[i]) {
                true => drop(flat.remove(i)),
                false => i += 1,
            }
        }
        match flat.len() {
            1 => flat.pop().expect("one member"),
            _ => Ty::Union(flat.into_iter().collect()),
        }
    }

    // Not derived `Ord`: nil sorts last so `T | nil` prints as `T?`.
    fn rank(&self) -> (u8, u32) {
        match self {
            Ty::Int => (0, 0),
            Ty::Float => (1, 0),
            Ty::Bool => (2, 0),
            Ty::Symbol => (3, 0),
            Ty::Symbols(_) => (3, 1),
            Ty::String => (4, 0),
            Ty::Array(_) => (5, 0),
            Ty::Hash(_) => (5, 1),
            Ty::Range(_) => (5, 2),
            Ty::Tuple(_) => (5, 3),
            Ty::Fiber(_) => (5, 4),
            Ty::Instance(c, _) => (6, c.0),
            Ty::Class(c) => (7, c.0),
            Ty::Nil => (u8::MAX, 0),
            _ => (7, u32::MAX),
        }
    }

    pub fn members(&self) -> &[Ty] {
        match self {
            Ty::Union(m) => m,
            t => std::slice::from_ref(t),
        }
    }

    // Not a tagged value: two arrays would be told apart only by element
    // type, and a Float is told apart only from an Integer or, with an Integer
    // beside it, from nil.
    // Not a tagged value: a class value is an I64 ID, so beside an Integer or
    // another class value it would carry the same tag.
    // Not judged for a member with a type parameter: its layout is known only
    // once the method is instantiated, and that pass checks the union again.
    pub fn untaggable(&self) -> bool {
        let Ty::Union(m) = self else {
            return false;
        };
        let (mut arrays, mut hashes, mut procs, mut tuples) = (0, 0, 0, 0);
        for t in m.iter().filter(|t| !t.has_var()) {
            match t {
                Ty::Array(_) => arrays += 1,
                Ty::Hash(_) => hashes += 1,
                Ty::Proc(_) => procs += 1,
                Ty::Tuple(_) => tuples += 1,
                _ => {}
            }
            if arrays > 1
                || hashes > 1
                || matches!(t, Ty::Class(_)) && m.iter().any(|o| o != t && *o != Ty::Nil)
                || procs > 1
                || tuples > 1
                // Not a member beside others: nothing but `nil?` takes a
                // fiber apart from them yet.
                || matches!(t, Ty::Fiber(_)) && m.iter().any(|o| o != t && *o != Ty::Nil)
                || *t != Ty::Int && t.slot_repr().is_some_and(|r| Boxed::of(r).is_none())
                // Not Float with any member but Integer, or nil beside an
                // Integer: only numeric calls and the nil test take the union
                // apart, and `Float | nil` alone has no tag to tell them by.
                || *t == Ty::Float
                    && (m.iter().any(|o| !matches!(o, Ty::Int | Ty::Float | Ty::Nil))
                        || m.contains(&Ty::Nil) && !m.contains(&Ty::Int))
            {
                return true;
            }
        }
        false
    }

    pub fn is_symbol(&self) -> bool {
        matches!(self, Ty::Symbol | Ty::Symbols(_))
    }

    pub fn holds_symbol(&self, name: &str) -> bool {
        self.members()
            .iter()
            .any(|m| matches!(m, Ty::Symbols(n) if n.iter().any(|n| **n == *name)))
    }

    pub fn has_symbol_set(&self) -> bool {
        match self {
            Ty::Symbols(_) => true,
            Ty::Union(m) => m.iter().any(Ty::has_symbol_set),
            Ty::Array(e) => e.has_symbol_set(),
            Ty::Hash(kv) => kv.0.has_symbol_set() || kv.1.has_symbol_set(),
            Ty::Tuple(ts) => ts.iter().any(Ty::has_symbol_set),
            _ => false,
        }
    }

    // Not a row of its own: `:a | :b` takes what any Symbol does.
    pub fn erased(&self) -> Cow<'_, Ty> {
        match self {
            Ty::Symbols(_) => Cow::Owned(Ty::Symbol),
            Ty::Union(m) if m.iter().any(|t| matches!(t, Ty::Symbols(_))) => {
                let erased = m.iter().map(|t| match t {
                    Ty::Symbols(_) => Ty::Symbol,
                    t => t.clone(),
                });
                Cow::Owned(Ty::union(erased))
            }
            t => Cow::Borrowed(t),
        }
    }

    pub fn into_erased(self) -> Ty {
        match self {
            Ty::Symbols(_) => Ty::Symbol,
            Ty::Union(ref m) if m.iter().any(|t| matches!(t, Ty::Symbols(_))) => {
                self.erased().into_owned()
            }
            t => t,
        }
    }

    pub fn has_nil(&self) -> bool {
        self.members().contains(&Ty::Nil)
    }

    // Not covariant in `Array[T]` (S1): element types must match exactly.
    pub fn fits(&self, want: &Ty) -> bool {
        self == want
            || (matches!(want, Ty::Union(_))
                && self.members().iter().all(|t| want.members().contains(t)))
    }
}

// Not two members: `:a | :b` is one set of names, and beside `Symbol` it adds nothing.
fn merge_symbols(flat: &mut SmallVec<[Ty; 4]>) {
    let sets = flat.iter().filter(|t| matches!(t, Ty::Symbols(_))).count();
    if sets == 0 {
        return;
    }
    if flat.contains(&Ty::Symbol) {
        flat.retain(|t| !matches!(t, Ty::Symbols(_)));
        return;
    }
    if sets == 1 {
        return;
    }
    let mut names: Vec<Box<str>> = flat
        .iter()
        .filter_map(|t| match t {
            Ty::Symbols(n) => Some(n.iter().cloned()),
            _ => None,
        })
        .flatten()
        .collect();
    flat.retain(|t| !matches!(t, Ty::Symbols(_)));
    names.sort();
    names.dedup();
    flat.push(Ty::Symbols(names.into()));
}

fn is_nilable_object(members: &[Ty]) -> bool {
    members.len() == 2
        && members.contains(&Ty::Nil)
        && members
            .iter()
            .any(|t| t != &Ty::Nil && t.repr() == Repr::Ptr)
}

// Not a value of registers: a tuple type the program writes into with `[]=`
// is one object with an identity, as a Ruby Array is, so every value of it
// is the box.
std::thread_local! {
    static BOXED_TUPLES: std::cell::RefCell<rustc_hash::FxHashSet<Ty>> = const {
        std::cell::RefCell::new(rustc_hash::FxHashSet::with_hasher(rustc_hash::FxBuildHasher))
    };
}

pub struct BoxedTuples(rustc_hash::FxHashSet<Ty>);

impl BoxedTuples {
    pub fn set(tys: &rustc_hash::FxHashSet<Ty>) -> Self {
        BoxedTuples(BOXED_TUPLES.replace(tys.clone()))
    }
}

impl Drop for BoxedTuples {
    fn drop(&mut self) {
        BOXED_TUPLES.set(std::mem::take(&mut self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(src: &str) -> (Env, Vec<String>) {
        let (env, diags) = load_env(&[("s.rbs".into(), src.into())]);
        (env, diags.iter().map(|d| d.to_string()).collect())
    }

    fn decl(vars: &[u32], params: Vec<Ty>, ret: Ty) -> MethodDecl {
        let n = params.len();
        let mut d = MethodDecl::new(
            FnSig { params, ret },
            Params::positional(n),
            false,
            None,
            false,
            Rc::from(""),
        );
        d.type_params = vars.iter().map(|&v| TyVarId(v)).collect();
        d
    }

    #[test]
    fn same_sig_ignores_names_of_type_parameters() {
        let a = decl(&[0], vec![Ty::Var(TyVarId(0))], Ty::Var(TyVarId(0)));
        let b = decl(&[1], vec![Ty::Var(TyVarId(1))], Ty::Var(TyVarId(1)));
        let c = decl(&[1], vec![Ty::Var(TyVarId(1))], Ty::Int);
        let plain = decl(&[], vec![Ty::Int], Ty::Int);
        assert!(a.same_sig(&b) && a.same_params(&b));
        assert!(!a.same_sig(&c) && a.same_params(&c));
        assert!(!a.same_sig(&plain) && !a.same_params(&plain));
        assert!(plain.same_sig(&plain.clone()));
    }

    #[test]
    fn loads_object_methods() {
        let (env, diags) = load(
            "class Object\n  private\n  def f: (Integer a, bool b) -> Integer\n  def g: () -> void\nend\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let f = &env.object_methods["f"];
        assert_eq!(f.sig.params, [Ty::Int, Ty::Bool]);
        assert_eq!((f.sig.ret.clone(), f.void), (Ty::Int, false));
        assert_eq!(&*f.site, "s.rbs:3:3");
        assert!(env.object_methods["g"].void);
    }

    #[test]
    fn rejects_unknown_type_alias() {
        let (env, diags) = load("class Object\n  def f: (missing x) -> Integer\nend\n");
        assert!(!env.object_methods.contains_key("f"));
        assert_eq!(diags, ["s.rbs:2:11: error: unknown type alias `missing`"]);
    }

    #[test]
    fn rejects_mutually_recursive_type_aliases() {
        let (_, diags) = load("type a = b\ntype b = a\n");
        assert_eq!(
            diags,
            [
                "s.rbs:1:10: error: recursive type alias `b` is not supported yet",
                "s.rbs:2:10: error: recursive type alias `a` is not supported yet",
            ]
        );
    }

    #[test]
    fn rejects_self_referential_type_alias() {
        let (_, diags) = load("type a = a\n");
        assert_eq!(
            diags,
            ["s.rbs:1:10: error: recursive type alias `a` is not supported yet"]
        );
    }

    #[test]
    fn rejects_recursive_type_alias_through_a_generic() {
        let (_, diags) = load("type json = Integer | Array[json]\n");
        assert_eq!(
            diags,
            ["s.rbs:1:29: error: recursive type alias `json` is not supported yet"]
        );
    }

    #[test]
    fn rejects_generic_type_alias() {
        let (_, diags) = load("type g[T] = Array[T]\n");
        assert_eq!(
            diags,
            ["s.rbs:1:1: error: `g`: type parameters are not supported yet"]
        );
    }

    #[test]
    fn rejects_repeated_type_alias() {
        let (env, diags) = load("type n = Integer\ntype n = String\n");
        assert_eq!(env.aliases.get("n"), Some(&Ty::Int));
        assert_eq!(diags, ["s.rbs:2:1: error: `n` is declared twice"]);
    }

    #[test]
    fn reports_one_error_for_aliases_that_name_a_failed_one() {
        let (env, diags) = load(
            "type a = untyped\ntype b = a\ntype c = b\nclass Object\n  def f: (c x) -> Integer\nend\n",
        );
        assert!(!env.object_methods.contains_key("f"));
        assert_eq!(
            diags,
            ["s.rbs:1:10: error: `untyped` is not allowed; write the type"]
        );
    }

    #[test]
    fn rejects_type_alias_inside_a_class() {
        let (_, diags) = load("class Foo\n  type t = Integer\n  def f: () -> t\nend\n");
        assert_eq!(
            diags,
            ["s.rbs:2:3: error: type aliases inside a class or module are not supported yet"]
        );
    }

    #[test]
    fn interns_one_class_per_record_shape() {
        let (env, diags) = load(
            "type r = { a: Integer, b: String }\nclass Object\n  def f: ({ a: Integer, b: String }) -> r\n  def g: ({ b: String, a: Integer }) -> void\n  def h: ({ ?a: Integer }) -> void\nend\n",
        );
        assert_eq!(
            diags,
            ["s.rbs:5:11: error: optional record fields are not supported yet"]
        );
        let f = &env.object_methods["f"].sig;
        assert_eq!(f.params[0], f.ret);
        let g = &env.object_methods["g"].sig;
        assert_ne!(g.params[0], f.ret);
        let Ty::Instance(c, _) = &f.ret else {
            panic!("a record is an instance")
        };
        let class = env.class(*c);
        assert!(class.hash_record && &*class.name == "{a: Integer, b: String}");
        assert_eq!(class.ivars.len(), 2);
    }

    #[test]
    fn rejects_unsupported_record_fields() {
        let (_, diags) = load(
            "class Object\n  def f: [T] ({ value: T }) -> T\n  def g: ({ \"name\" => String }) -> void\nend\n",
        );
        assert_eq!(
            diags,
            [
                "s.rbs:2:15: error: a type variable in a record field is not supported",
                "s.rbs:3:11: error: only Symbol record keys are supported",
            ]
        );
    }

    #[test]
    fn interns_records_by_shape_not_name() {
        let (env, diags) = load(
            "class Object\n  def f: ({ a: Integer, b: String, c: Float }) -> void\n  def g: ({ :\"a: Integer, b\" => String, c: Float }) -> void\nend\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let (f, g) = (&env.object_methods["f"].sig, &env.object_methods["g"].sig);
        assert_ne!(f.params[0], g.params[0]);
        let Ty::Instance(c, _) = &g.params[0] else {
            panic!("a record is an instance")
        };
        assert_eq!(
            &*env.class(*c).name,
            "{\"a: Integer, b\": String, c: Float}"
        );
    }

    #[test]
    fn rejects_untyped_and_unsupported_types() {
        let (env, diags) =
            load("class Object\n  def f: (untyped) -> Integer\n  def g: () -> Regexp\nend\n");
        assert!(!env.object_methods.contains_key("f") && !env.object_methods.contains_key("g"));
        assert_eq!(
            diags,
            [
                "s.rbs:2:11: error: `untyped` is not allowed; write the type",
                "s.rbs:3:16: error: unsupported type; only Integer, Float, String, bool, nil, Array[T] and declared classes are supported yet",
            ]
        );
    }

    #[test]
    fn a_generic_array_joins_a_union_only_with_nil() {
        let (_, diags) = load(
            "class Object\n  def f: [E] (Array[E] a) -> Array[E]?\n  def g: [E] (Array[E] a, Array[Integer] b) -> (Array[E] | Array[Integer])\nend\n",
        );
        assert_eq!(
            diags,
            ["s.rbs:3:49: error: `Array[E] | Array[Integer]` is not supported yet"]
        );
    }

    #[test]
    fn resolves_array_types_and_annotations() {
        let (env, diags) = load(
            "class Object\n  def f: (Array[Array[String]]) -> Array[bool]\n  def g: () -> Array[nil]\n  def h: () -> Array\nend\n",
        );
        let f = &env.object_methods["f"];
        let strings = Ty::Array(Box::new(Ty::String));
        assert_eq!(f.sig.params, [Ty::Array(Box::new(strings))]);
        assert_eq!(f.sig.ret, Ty::Array(Box::new(Ty::Bool)));
        assert_eq!(
            diags,
            [
                "s.rbs:3:16: error: `Array[nil]` is not supported",
                "s.rbs:4:16: error: unsupported type; only Integer, Float, String, bool, nil, Array[T] and declared classes are supported yet",
            ]
        );
        assert_eq!(
            annotation(&env, &[], &[], "Array[Integer]"),
            Ok(Ty::Array(Box::new(Ty::Int)))
        );
        assert!(annotation(&env, &[], &[], "Array[").is_err());
        assert!(annotation(&env, &[], &[], "untyped").is_err());
    }

    #[test]
    fn rejects_overloads_and_rest_params() {
        let (_, diags) = load(
            "class Object\n  def f: (Integer) -> Integer | (bool) -> bool\n  def g: (*Integer) -> nil\nend\n",
        );
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert!(diags[0].contains("overloads"));
        assert!(diags[1].contains("optional and keyword"));
    }

    #[test]
    fn loads_optional_and_keyword_params_in_order() {
        let (env, diags) =
            load("class Object\n  def f: (Integer, ?Float, ?b: bool, k: String) -> nil\nend\n");
        assert!(diags.is_empty(), "{diags:?}");
        let f = &env.object_methods["f"];
        assert_eq!(f.sig.params, [Ty::Int, Ty::Float, Ty::String, Ty::Bool]);
        let p = &f.params;
        assert_eq!((p.required, p.optional, p.len(), p.flags()), (1, 1, 4, 2));
        assert_eq!((p.keyword(b"k"), p.keyword(b"b")), (Some(2), Some(3)));
        let flags: Vec<_> = p.flag_slots().collect();
        assert_eq!(flags, [None, Some(0), None, Some(1)]);
    }

    #[test]
    fn loads_required_blocks_only() {
        let (env, diags) = load(
            "class Object\n  def f: () { (Integer, String) -> bool } -> void\n  def g: () ?{ () -> void } -> void\n  def h: () { (?Integer) -> void } -> void\n  def i: () { (?) -> void } -> void\nend\n",
        );
        let block = env.object_methods["f"]
            .block
            .as_deref()
            .expect("f takes a block");
        assert_eq!(block.sig.params, [Ty::Int, Ty::String]);
        assert_eq!((block.sig.ret.clone(), block.void), (Ty::Bool, false));
        assert_eq!(diags.len(), 3, "{diags:?}");
        assert!(diags[0].contains("optional blocks"));
        assert!(diags[1].contains("required block parameters"));
        assert!(diags[2].contains("(?) -> T"));
    }

    #[test]
    fn loads_classes_with_forward_references_and_layout() {
        let (env, diags) = load(
            "class Line\n  @from: Point\n  @closed: bool\n  @none: nil\n  def length: () -> Integer\n  private\n  def helper: (Point p) -> void\nend\nclass Point\nend\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let line = env.class(env.class_named("Line").unwrap());
        let point = env.class_named("Point").unwrap();
        assert_eq!(line.ivars[0].ty, Ty::Instance(point, Box::new([])));
        let offsets: Vec<_> = line.ivars.iter().map(|i| i.offset).collect();
        assert_eq!(offsets, [Some(16), Some(24), None]);
        assert_eq!(line.size, 32);
        assert!(!line.methods["length"].private);
        assert!(line.methods["helper"].private);
    }

    #[test]
    fn subclasses_extend_the_parent_layout_and_take_preorder_ids() {
        let (env, diags) = load(
            "class B < A\n  @y: String\nend\nclass A\n  @x: Integer\nend\nclass C < A\nend\nclass D < B\nend\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let id = |n: &str| env.class_named(n).unwrap();
        let (a, b, c, d) = (id("A"), id("B"), id("C"), id("D"));
        let names: Vec<_> = env.preorder.iter().map(|&k| &*env.class(k).name).collect();
        assert_eq!(names[..4], ["A", "B", "D", "C"]);
        assert!(env.is_subclass(d, a) && env.is_subclass(b, b) && !env.is_subclass(c, b));
        let offsets: Vec<_> = env
            .class(d)
            .ivars
            .iter()
            .map(|i| (&*i.name, i.offset))
            .collect();
        assert_eq!(offsets, [(&b"@x"[..], Some(16)), (&b"@y"[..], Some(24))]);
        assert_eq!(env.class(b).own_ivars, 1);
        assert_eq!(&*env.class(d).pointers, [0, 1]);
    }

    #[test]
    fn overridden_methods_get_a_vtable_and_must_match() {
        let (env, diags) = load(
            "class A\n  def f: () -> Integer\n  def g: () -> Integer\n  def h: () -> Integer\nend\nclass B < A\n  def f: () -> Integer\n  def g: () -> String\nend\nclass C < B\n  def h: () -> Integer\nend\n",
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0].contains("`B#g` overrides `A#g`"), "{diags:?}");
        let id = |n: &str| env.class_named(n).unwrap();
        let methods: Vec<_> = env
            .vtables
            .iter()
            .map(|v| (&*env.class(v.class).name, &*v.method))
            .collect();
        assert_eq!(methods, [("A", "f"), ("A", "g"), ("A", "h")]);
        assert_eq!(env.dispatch(id("A"), "f"), Some(0));
        assert_eq!(env.dispatch(id("B"), "f"), None);
        assert_eq!(env.dispatch(id("B"), "h"), Some(2));
        assert_eq!(&env.impls(id("A"), "h")[..], [id("A"), id("C")]);
    }

    #[test]
    fn modules_come_between_a_class_and_its_superclass() {
        let (env, diags) = load(
            "module M\n  def f: () -> Integer\n  def g: () -> Integer\nend\nmodule N\n  def f: () -> Integer\nend\nclass A\n  def g: () -> Integer\nend\nclass B < A\n  include M\n  include N\nend\nclass C\n  include M\n  def f: () -> Integer\nend\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let id = |n: &str| env.class_named(n).unwrap();
        let owner = |c: &str, m: &str| env.lookup(id(c), m).map(|(o, _)| &*env.class(o).name);
        assert_eq!(
            (owner("B", "f"), owner("B", "g"), owner("C", "f")),
            (Some("N"), Some("M"), Some("C"))
        );
        assert!(env.is_subclass(id("B"), id("M")) && !env.is_subclass(id("A"), id("M")));
        assert_eq!(env.family(id("M")), [id("B"), id("C")]);
        assert!(env.preorder.iter().all(|&c| !env.class(c).module));
        assert!(env.dispatch(id("M"), "f").is_some());
        assert_eq!(env.dispatch(id("B"), "f"), None);
    }

    #[test]
    fn rejects_bad_module_members() {
        let (_, diags) = load(
            "module M\n  @x: Integer\n  attr_reader y: Integer\nend\nclass A\n  include A\n  extend M\nend\nclass M\nend\n",
        );
        assert_eq!(diags.len(), 5, "{diags:?}");
        assert!(diags[0].contains("both a class and a module"), "{diags:?}");
        assert!(diags[1].contains("instance variables"), "{diags:?}");
        assert!(diags[2].contains("attributes"), "{diags:?}");
        assert!(diags[3].contains("takes a module"), "{diags:?}");
        assert!(diags[4].contains("`extend` is not supported"), "{diags:?}");
    }

    #[test]
    fn classes_implement_interfaces_by_declaring_their_methods_alike() {
        let (env, diags) = load(
            "interface _I\n  def f: (Integer x) -> String\nend\nclass A\n  def f: (Integer x) -> String\nend\nclass B < A\nend\nclass C\n  def f: () -> String\nend\nclass D\n  private\n  def f: (Integer x) -> String\nend\nclass Object\n  def g: (_I i) -> void\nend\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let id = |n| env.class_named(n).unwrap();
        let i = id("_I");
        assert_eq!(env.class(i).implementers, [id("A"), id("B")]);
        assert!(!env.is_subclass(id("C"), i) && !env.is_subclass(id("D"), i));
        assert_eq!(env.dispatch(i, "f"), Some(0));
        let g = &env.object_methods["g"];
        assert_eq!(g.sig.params, [Ty::Instance(i, Box::new([]))]);
    }

    #[test]
    fn hashes_take_integer_symbol_or_string_keys() {
        let (env, diags) = load(
            "class Object\n  def f: (Hash[Symbol, Array[Integer]] h) -> Hash[String, bool]\n  def g: (Hash[Float, Integer] h) -> void\n  def h: (Hash[Integer, Integer?] h) -> void\nend\n",
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(
            diags[0].contains("`Hash[Float, Integer]` is not supported"),
            "{diags:?}"
        );
        let f = &env.object_methods["f"];
        let ints = Ty::Array(Box::new(Ty::Int));
        assert_eq!(f.sig.params, [Ty::Hash(Box::new((Ty::Symbol, ints)))]);
        assert_eq!(f.sig.ret, Ty::Hash(Box::new((Ty::String, Ty::Bool))));
    }

    #[test]
    fn procs_take_required_parameters() {
        let (env, diags) = load(
            "class Object\n  def f: (^(Integer, String) -> bool g) -> ^() -> void\n  def h: (^(?Integer) -> void g) -> void\nend\n",
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(
            diags[0].contains("only required proc parameters"),
            "{diags:?}"
        );
        let f = &env.object_methods["f"];
        let g = FnSig {
            params: vec![Ty::Int, Ty::String],
            ret: Ty::Bool,
        };
        assert_eq!(f.sig.params, [Ty::Proc(Arc::new(g))]);
        assert_eq!(
            env.ruby_name(&f.sig.params[0]),
            "^(Integer, String) -> bool"
        );
        let void = FnSig {
            params: vec![],
            ret: Ty::Nil,
        };
        assert_eq!(f.sig.ret, Ty::Proc(Arc::new(void)));
    }

    #[test]
    fn ranges_hold_integers_only() {
        let (env, diags) = load(
            "class Object\n  def f: (Range[Integer] r) -> Range[Integer]?\n  def g: (Range[Float] r) -> void\nend\n",
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(
            diags[0].contains("`Range[Float]` is not supported"),
            "{diags:?}"
        );
        let f = &env.object_methods["f"];
        let range = Ty::Range(Box::new(Ty::Int));
        assert_eq!(f.sig.ret, Ty::union([range.clone(), Ty::Nil]));
        assert_eq!(f.sig.params, [range]);
    }

    #[test]
    fn rejects_bad_interfaces() {
        let (_, diags) = load(
            "interface _I[T]\nend\ninterface _J\n  include _K\n  def f: () { () -> void } -> void\nend\ninterface _K\nend\n",
        );
        assert_eq!(diags.len(), 3, "{diags:?}");
        assert!(diags[0].contains("type parameters"), "{diags:?}");
        assert!(diags[1].contains("can only declare methods"), "{diags:?}");
        assert!(diags[2].contains("`_J#f` cannot take a block"), "{diags:?}");
    }

    #[test]
    fn interfaces_are_not_included() {
        let (env, diags) = load(
            "interface _I
  def f: () -> String
end
class A
  include _I
  def f: () -> String
end
",
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(
            diags[0].contains("`include` takes a module; `_I` is an interface"),
            "{diags:?}"
        );
        assert!(env.class(env.class_named("A").unwrap()).includes.is_empty());
    }

    #[test]
    fn methods_taking_a_block_do_not_implement_blockless_interface_methods() {
        let (env, diags) = load(
            "interface _I
  def f: () -> Integer
end
class A
  def f: () { () -> void } -> Integer
end
class B
  def f: () -> Integer
end
",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let i = env.class_named("_I").unwrap();
        assert_eq!(env.class(i).implementers, [env.class_named("B").unwrap()]);
    }

    #[test]
    fn loads_generic_methods() {
        let (env, diags) = load(
            "class Object\n  def id: [T] (T x) -> T\n  def wrap: [T] (Array[T] xs) -> Array[T]\n  def opt: [T] (T x) -> T?\n  def bound: [T < Integer] (T x) -> T\n  def blk: [T] (T x) { (T) -> void } -> T\nend\n",
        );
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert!(diags[0].contains("`T?` is not supported yet"), "{diags:?}");
        assert!(diags[1].contains("bounds and defaults"), "{diags:?}");
        assert!(env.object_methods["blk"].block.is_some());
        let id = &env.object_methods["id"];
        let t = Ty::Var(id.type_params[0]);
        assert_eq!(id.sig.params, vec![t.clone()]);
        assert_eq!(id.instantiate(&[Ty::Int]).sig.ret, Ty::Int);
        let wrap = env.object_methods["wrap"].instantiate(&[Ty::String]);
        assert_eq!(wrap.sig.ret, Ty::Array(Box::new(Ty::String)));
        assert_eq!(env.ruby_name(&t), "T");
    }

    #[test]
    fn rejects_bad_superclasses() {
        let (_, diags) = load(
            "class A < A\nend\nclass B < Nope\nend\nclass C < Array[Integer]\nend\nclass D\n  @x: Integer\nend\nclass E < D\n  @x: String\nend\nclass F < D\nend\nclass F < E\nend\n",
        );
        assert_eq!(diags.len(), 5, "{diags:?}");
        assert!(
            diags[0].contains("must be a class declared in RBS"),
            "{diags:?}"
        );
        assert!(diags[1].contains("generic superclasses"), "{diags:?}");
        assert!(diags[2].contains("another superclass"), "{diags:?}");
        assert!(diags[3].contains("inherits from itself"), "{diags:?}");
        assert!(
            diags[4].contains("declared in `D` with another type"),
            "{diags:?}"
        );
    }

    #[test]
    fn subtyping_follows_superclasses() {
        let (env, _) = load("class A\nend\nclass B < A\nend\n");
        let ty = |n: &str| Ty::Instance(env.class_named(n).unwrap(), Box::new([]));
        let (a, b) = (ty("A"), ty("B"));
        assert!(env.fits(&b, &a) && !env.fits(&a, &b));
        assert!(env.fits(&b, &Ty::union([a.clone(), Ty::Nil])));
        assert_eq!(env.union([a.clone(), b.clone()]), a);
        assert!(!env.fits(&Ty::Array(Box::new(b)), &Ty::Array(Box::new(a))));
    }

    // Not `A::B` as one name: `A` is found lexically first, as in Ruby, so the
    // nearer `A` without a `B` hides the outer one that has it.
    #[test]
    fn relative_paths_find_their_head_lexically() {
        let src = "module X\n  module A\n    class B\n    end\n  end\n  module Y\n    module A\n    end\n    def self.f: () -> A::B\n    def self.g: () -> ::X::A::B\n  end\nend\n";
        let (env, diags) = load(src);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0].starts_with("s.rbs:9:"), "{diags:?}");
        assert!(env.class_named("X::A::B").is_some());
    }

    #[test]
    fn a_fiber_yields_a_tagged_word() {
        let (env, diags) = load("class A\n  @f: Fiber[Integer?]\n  @g: Fiber[bool]\nend\n");
        assert_eq!(
            diags,
            [
                "s.rbs:3:7: error: `Fiber[bool]` is not supported; a fiber yields an Integer or a union"
            ]
        );
        let a = env.class(env.class_named("A").unwrap());
        let f = &a.ivar(b"@f").unwrap().ty;
        assert_eq!(env.ruby_name(f), "Fiber[Integer?]");
    }

    #[test]
    fn rejects_reopening_builtin_classes() {
        for name in BUILTIN_CLASSES {
            let (env, diags) = load(&format!("class {name}\nend\n"));
            assert_eq!(
                diags,
                [format!(
                    "s.rbs:1:1: error: reopening `{name}` is not supported"
                )]
            );
            assert!(env.class_named(name).is_none());
        }
    }

    #[test]
    fn attributes_declare_ivars_and_methods() {
        let (env, diags) = load(
            "class P\n  attr_reader x: Integer\n  @y: Integer\n  attr_accessor y: Integer\n  private attr_writer z: String\n  attr_reader w(@v): Integer\nend\n",
        );
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0].contains("only instance attributes"), "{diags:?}");
        let p = env.class(env.class_named("P").unwrap());
        let ivars: Vec<_> = p.ivars.iter().map(|i| &*i.name).collect();
        assert_eq!(ivars, [&b"@x"[..], b"@y", b"@z"]);
        assert_eq!(p.methods["x"].sig.params, []);
        assert_eq!(p.methods["y="].sig.params, [Ty::Int]);
        assert!(p.methods["z="].private && !p.methods.contains_key("z"));
    }

    #[test]
    fn ivar_and_attribute_agree_in_either_order() {
        let (_, diags) = load(
            "class P\n  attr_reader x: Integer\n  @x: Integer\n  @y: Integer\n  attr_accessor y: Integer\nend\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        for src in [
            "class P\n  attr_reader x: Integer\n  @x: String\nend\n",
            "class P\n  @x: String\n  attr_reader x: Integer\nend\n",
        ] {
            let (_, diags) = load(src);
            assert_eq!(diags.len(), 1, "{diags:?}");
            assert!(diags[0].contains("declared with another type"), "{diags:?}");
        }
    }

    #[test]
    fn rejects_attribute_names_that_are_not_ivar_names() {
        let (_, diags) = load("class P\n  attr_reader empty?: bool\nend\n");
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0].contains("not a valid attribute name"), "{diags:?}");
    }

    #[test]
    fn rejects_unknown_classes_in_signatures() {
        let (_, diags) = load("class A\n  def f: () -> B\nend\n");
        assert_eq!(diags.len(), 1, "{diags:?}");
    }

    #[test]
    fn reports_syntax_errors() {
        let (_, diags) = load("class Object\n  def f: (\nend\n");
        assert_eq!(diags.len(), 1);
    }

    #[test]
    fn scalar_types_are_unboxed() {
        assert_eq!(Ty::Int.repr(), Repr::Tagged);
        assert_eq!(Ty::Float.repr(), Repr::F64);
    }

    #[test]
    fn nilable_object_is_a_nullable_pointer() {
        let point = Ty::Instance(ClassId(1), Box::new([]));
        assert_eq!(Ty::Union(Box::new([point, Ty::Nil])).repr(), Repr::Ptr);
    }

    #[test]
    fn resolves_optional_and_union_types() {
        let (env, diags) = load(
            "class P\nend\nclass Object\n  def f: (Integer?, P | nil, String | Integer | nil) -> (Integer | Integer)\n  def g: (Array[Integer] | Array[String]) -> void\n  def h: (Array[Integer?]) -> Array[String | Integer]\nend\n",
        );
        let p = Ty::Instance(env.class_named("P").unwrap(), Box::new([]));
        let f = &env.object_methods["f"];
        assert_eq!(
            f.sig.params,
            [
                Ty::Union(Box::new([Ty::Int, Ty::Nil])),
                Ty::Union(Box::new([p, Ty::Nil])),
                Ty::Union(Box::new([Ty::Int, Ty::String, Ty::Nil])),
            ]
        );
        assert_eq!(f.sig.ret, Ty::Int);
        let names: Vec<_> = f.sig.params.iter().map(|t| env.ruby_name(t)).collect();
        assert_eq!(names, ["Integer?", "P?", "Integer | String | nil"]);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0].contains("`Array[Integer] | Array[String]` is not supported"));
        let h = &env.object_methods["h"];
        let opt = Ty::union([Ty::Int, Ty::Nil]);
        assert_eq!(h.sig.params, [Ty::Array(Box::new(opt))]);
    }

    #[test]
    fn a_member_fits_its_union_but_not_the_reverse() {
        let opt = Ty::union([Ty::Nil, Ty::Int]);
        let wide = Ty::union([Ty::String, opt.clone()]);
        assert!(Ty::Int.fits(&opt) && Ty::Nil.fits(&opt) && opt.fits(&wide));
        assert!(!opt.fits(&Ty::Int) && !wide.fits(&opt));
        let ints = Ty::Array(Box::new(Ty::Int));
        assert!(!ints.fits(&Ty::Array(Box::new(opt))));
    }

    #[test]
    fn nilable_ivars_take_pointer_slots() {
        let (env, diags) =
            load("class P\n  @a: Integer?\n  @b: P?\n  @c: Integer\n  @d: bool | String\nend\n");
        assert!(diags.is_empty(), "{diags:?}");
        let p = env.class(env.class_named("P").unwrap());
        assert_eq!(&*p.pointers, [0, 1, 2, 3]);
    }

    #[test]
    fn general_union_is_tagged() {
        assert_eq!(
            Ty::Union(Box::new([Ty::Int, Ty::String])).repr(),
            Repr::Tagged
        );
    }
}
