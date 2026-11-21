use std::fmt::Write as _;
use std::rc::Rc;

use ruby_rbs::node::{MethodDefinitionKind, Node as RbsNode};

use super::{ClassDecl, ClassId, Env, Pass, SigLoader, line_ends};
use crate::diag::Diagnostic;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/rbs_core.rs"));
}
use generated::{DECLS, FILES};

pub const DIR: &str = "<rbs-core>";

// Not every exception ruby/rbs declares: these are the ones a program can
// name, in the order that fixes their class IDs.
pub const EXCEPTIONS: [&str; 40] = [
    "Exception",
    "NoMemoryError",
    "ScriptError",
    "LoadError",
    "NotImplementedError",
    "SyntaxError",
    "SecurityError",
    "SignalException",
    "Interrupt",
    "SystemExit",
    "SystemStackError",
    "StandardError",
    "ArgumentError",
    "Math::DomainError",
    "UncaughtThrowError",
    "EncodingError",
    "FiberError",
    "IOError",
    "EOFError",
    "IndexError",
    "KeyError",
    "StopIteration",
    "ClosedQueueError",
    "LocalJumpError",
    "NameError",
    "NoMethodError",
    "RangeError",
    "FloatDomainError",
    "RegexpError",
    "RuntimeError",
    "FrozenError",
    "ThreadError",
    "TypeError",
    "ZeroDivisionError",
    "NoMatchingPatternError",
    "NoMatchingPatternKeyError",
    "SystemCallError",
    "Errno::ENOENT",
    "Errno::EACCES",
    "Errno::EISDIR",
];

// Not exceptions, but loaded like them: the runtime makes and reads these.
const IO_CLASSES: [&str; 2] = ["IO", "File"];

// Not declared by ruby/rbs: the fields the runtime reads, in slot order, so
// their offsets are `exc::MESSAGE_OFFSET` and the rest.
const HIDDEN: &[(&str, &[(&str, &str)])] = &[
    (
        "Exception",
        &[
            ("@message", "String?"),
            ("@__backtrace", "Array[Integer]?"),
            ("@__cause", "Exception?"),
        ],
    ),
    ("SystemExit", &[("@status", "Integer")]),
    ("IO", &[("@__io", "Integer")]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Impl {
    Runtime,
    // Not typed from `sig`: the checker types it, within `sig`.
    Special,
}

// Not an overload index: indices move when ruby/rbs adds an overload.
pub struct Binding {
    pub method: &'static str,
    pub sig: &'static str,
    pub imp: Impl,
}

const fn bind(method: &'static str, sig: &'static str, imp: Impl) -> Binding {
    Binding { method, sig, imp }
}

pub const BINDINGS: &[Binding] = &[
    bind(
        "Exception#initialize",
        "(?String? message) -> void",
        Impl::Runtime,
    ),
    bind("Exception#to_s", "() -> String", Impl::Runtime),
    bind("Exception#message", "() -> String", Impl::Runtime),
    bind("Exception#cause", "() -> Exception?", Impl::Special),
    bind("Exception#backtrace", "() -> Array[String]?", Impl::Special),
    bind(
        "Exception#full_message",
        "(?highlight: bool) -> String",
        Impl::Special,
    ),
    bind("Exception#inspect", "() -> String", Impl::Special),
    bind(
        "SystemExit#initialize",
        "(?String message) -> void",
        Impl::Runtime,
    ),
    bind("SystemExit#status", "() -> Integer", Impl::Runtime),
    bind("SystemExit#success?", "() -> bool", Impl::Runtime),
];

pub fn runtime_methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    (BINDINGS.iter())
        .filter(|b| b.imp == Impl::Runtime)
        .map(|b| b.method.split_once('#').expect("Class#method"))
}

struct Decl {
    file: usize,
    text: &'static str,
    line: u32,
    superclass: &'static str,
}

impl Decl {
    fn site(&self, offset: usize) -> Rc<str> {
        let before = &self.text.as_bytes()[..offset];
        let start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let line = self.line + before.iter().filter(|&&b| b == b'\n').count() as u32;
        let column = before[start..]
            .iter()
            .filter(|&&b| b & 0xC0 != 0x80)
            .count()
            + 1;
        format!("{DIR}/{}:{line}:{column}", FILES[self.file].0).into()
    }

    fn indent(&self) -> usize {
        self.text.len() - self.text.trim_start().len()
    }

    // Not parsed: a member starts its own line, so a text search finds it.
    fn method_at(&self, method: &str) -> Option<usize> {
        let mut at = 0;
        for line in self.text.split_inclusive('\n') {
            let trimmed = line.trim_start();
            let declares = (trimmed.strip_prefix("def "))
                .and_then(|r| r.strip_prefix(method))
                .is_some_and(|r| r.starts_with(':'));
            if declares {
                return Some(at + line.len() - trimmed.len());
            }
            at += line.len();
        }
        None
    }
}

fn decls(name: &str) -> impl Iterator<Item = Decl> {
    let first = DECLS.partition_point(|d| d.0 < name);
    DECLS[first..].iter().take_while(move |d| d.0 == name).map(
        |&(_, file, start, end, line, superclass)| Decl {
            file: file as usize,
            text: &FILES[file as usize].1[start as usize..end as usize],
            line,
            superclass,
        },
    )
}

// Not parsed: the index already holds each class's superclass, and method
// types are read only for an error that names one.
pub(super) fn load(env: &mut Env, diags: &mut Vec<Diagnostic>) {
    for &name in EXCEPTIONS.iter().chain(&IO_CLASSES) {
        if let Some(c) = env.class_named(name) {
            env.classes[c.0 as usize].core = true;
            continue;
        }
        let decl = decls(name).next().expect("vendor/rbs declares it");
        let id = ClassId(env.classes.len() as u32);
        env.class_index.insert(name.to_string(), id);
        let mut class = ClassDecl::new(name, decl.site(decl.indent()));
        class.core = true;
        env.classes.push(class);
    }
    for &name in EXCEPTIONS.iter().chain(&IO_CLASSES) {
        let c = env.class_named(name).expect("declared above");
        let Some(sup) = decls(name).map(|d| d.superclass).find(|s| !s.is_empty()) else {
            continue;
        };
        // Not only the top level: `Math::DomainError < X` may mean `Math::X`.
        let nested = name
            .rsplit_once("::")
            .map(|(outer, _)| format!("{outer}::{sup}"));
        let parent = (nested.and_then(|n| env.class_named(&n))).or_else(|| env.class_named(sup));
        let class = &mut env.classes[c.0 as usize];
        if let Err(msg) = class.inherit(parent) {
            diags.push(super::at_site(&class.site, msg));
        }
    }
    bindings(env, diags);
}

fn bound(class: &str, method: &str) -> bool {
    let key = (class, method);
    BINDINGS
        .iter()
        .any(|b| b.method.split_once('#') == Some(key))
}

// Not kept from loading: only an error reads it.
pub fn unbound(class: &str, method: &str) -> Option<String> {
    if bound(class, method) {
        return None;
    }
    decls(class).find_map(|d| {
        d.method_at(method)?;
        let sig = ruby_rbs::node::parse(d.text).ok()?;
        let RbsNode::Class(c) = sig.declarations().iter().next()? else {
            return None;
        };
        c.members().iter().find_map(|member| {
            let RbsNode::MethodDefinition(m) = member else {
                return None;
            };
            if m.kind() != MethodDefinitionKind::Instance || m.name().as_str() != method {
                return None;
            }
            let sigs: Vec<String> = (m.overloads().iter())
                .filter_map(|o| match o {
                    RbsNode::MethodDefinitionOverload(o) => Some(o.method_type()),
                    _ => None,
                })
                .map(|t| {
                    let at = RbsNode::location(&t);
                    let text = &d.text[at.start() as usize..at.end() as usize];
                    text.split_whitespace().collect::<Vec<_>>().join(" ")
                })
                .collect();
            Some(sigs.join(" | "))
        })
    })
}

fn method_site(class: &str, method: &str) -> Option<Rc<str>> {
    decls(class).find_map(|d| d.method_at(method).map(|at| d.site(at)))
}

fn section<'a>(
    by_class: &'a mut Vec<(&'static str, String)>,
    class: &'static str,
) -> &'a mut String {
    let at = match by_class.iter().position(|(c, _)| *c == class) {
        Some(at) => at,
        None => {
            by_class.push((class, String::new()));
            by_class.len() - 1
        }
    };
    &mut by_class[at].1
}

// Not a declaration of its own: the hidden fields and `Runtime` bindings
// become RBS text, read like a user's.
fn bindings(env: &mut Env, diags: &mut Vec<Diagnostic>) {
    let mut by_class: Vec<(&str, String)> = Vec::new();
    for &(class, fields) in HIDDEN {
        for (name, ty) in fields {
            writeln!(section(&mut by_class, class), "  {name}: {ty}").unwrap();
        }
    }
    for b in BINDINGS.iter().filter(|b| b.imp == Impl::Runtime) {
        let (class, method) = b.method.split_once('#').expect("Class#method");
        writeln!(section(&mut by_class, class), "  def {method}: {}", b.sig).unwrap();
    }
    let mut src = String::new();
    for (c, body) in &by_class {
        write!(src, "class {c}\n{body}end\n").unwrap();
    }
    let path: Rc<str> = Rc::from("<pleon-core>");
    let sig = ruby_rbs::node::parse(&src).expect("bindings parse");
    let line_starts: Vec<usize> = std::iter::once(0).chain(line_ends(&src)).collect();
    let mut cx = SigLoader {
        path: &path,
        src: &src,
        line_starts: &line_starts,
        env,
        diags,
        vars: Vec::new(),
        ns: Vec::new(),
    };
    for decl in sig.declarations().iter() {
        cx.declaration(&decl, Pass::Members);
    }
    for b in BINDINGS.iter().filter(|b| b.imp == Impl::Runtime) {
        let (class, method) = b.method.split_once('#').expect("Class#method");
        let site = method_site(class, method).expect("vendor/rbs declares the binding");
        let c = env.class_named(class).expect("a core class");
        if let Some(decl) = env.classes[c.0 as usize].methods.get_mut(method) {
            decl.site = site;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Ty, load_env};
    use ruby_rbs::node::NodeList;

    fn env() -> Env {
        let (env, diags) = load_env(&[]);
        assert!(diags.is_empty(), "{diags:?}");
        env
    }

    #[test]
    fn hidden_fields_sit_where_the_runtime_reads_them() {
        use pleon_abi::exc::{BACKTRACE_OFFSET, CAUSE_OFFSET, MESSAGE_OFFSET, STATUS_OFFSET};
        let env = env();
        let at = |class: &str, ivar: &[u8]| {
            let c = env.class(env.class_named(class).unwrap());
            c.ivar(ivar).and_then(|i| i.offset)
        };
        assert_eq!(at("Exception", b"@message"), Some(MESSAGE_OFFSET));
        assert_eq!(at("Exception", b"@__backtrace"), Some(BACKTRACE_OFFSET));
        assert_eq!(at("Exception", b"@__cause"), Some(CAUSE_OFFSET));
        assert_eq!(at("SystemExit", b"@status"), Some(STATUS_OFFSET));
        assert_eq!(at("File", b"@__io"), Some(pleon_abi::IO_STATE_OFFSET));
    }

    #[test]
    fn every_exception_and_its_ancestors_are_loaded() {
        let env = env();
        for name in EXCEPTIONS.iter().chain(&pleon_abi::EXC_KINDS) {
            let c = env.class_named(name).unwrap_or_else(|| panic!("{name}"));
            assert!(env.class(c).core, "{name}");
            if *name != "Exception" {
                assert!(
                    env.class(c).superclass.is_some(),
                    "{name} has no superclass"
                );
            }
        }
        let domain = env.class_named("Math::DomainError").unwrap();
        let standard = env.class_named("StandardError").unwrap();
        assert_eq!(env.class(domain).superclass, Some(standard));
        assert!(env.class(domain).site.starts_with("<rbs-core>/math.rbs:"));
    }

    #[test]
    fn unbound_methods_keep_their_rbs_signature() {
        let env = env();
        let key_error = env.class_named("KeyError").unwrap();
        assert_eq!(
            env.unbound(key_error, "detailed_message").as_deref(),
            Some(
                "`Exception#detailed_message` is not supported by Pleon yet: \
                 (?highlight: bool?, **untyped ignored) -> String"
            )
        );
        assert_eq!(
            unbound("SystemExit", "initialize"),
            None,
            "bound methods are not reported"
        );
        assert_eq!(unbound("Exception", "no_such_method"), None);
        let sites = &env.class(env.class_named("Exception").unwrap()).methods;
        assert!(
            sites["message"]
                .site
                .starts_with("<rbs-core>/exception.rbs:")
        );
    }

    #[test]
    fn runtime_bindings_link_to_the_runtime_exports() {
        let symbols: Vec<String> = runtime_methods()
            .map(|(class, method)| crate::codegen::method_symbol(class, method, false))
            .collect();
        assert_eq!(
            symbols,
            [
                "_PLEONException.I.initialize",
                "_PLEONException.I.to_s",
                "_PLEONException.I.message",
                "_PLEONSystemExit.I.initialize",
                "_PLEONSystemExit.I.status",
                "_PLEONSystemExit.I.success$3f$",
            ]
        );
    }

    #[test]
    fn bindings_narrow_their_rbs_overloads() {
        let env = env();
        for b in BINDINGS {
            let (class, method) = b.method.split_once('#').unwrap();
            let decls: Vec<Decl> = decls(class).collect();
            assert!(!decls.is_empty(), "{class} is not in vendor/rbs");
            let overloads: Vec<String> = decls
                .iter()
                .flat_map(|d| overload_texts(d.text, method))
                .collect();
            assert!(!overloads.is_empty(), "{} is not in vendor/rbs", b.method);
            assert!(
                narrows(&env, b.sig, &overloads),
                "{}: {} does not narrow {}",
                b.method,
                b.sig,
                overloads.join(" | ")
            );
        }
    }

    fn overload_texts(decl: &str, method: &str) -> Vec<String> {
        let sig = ruby_rbs::node::parse(decl).unwrap();
        let mut out = Vec::new();
        for d in sig.declarations().iter() {
            let RbsNode::Class(c) = d else { continue };
            for m in c.members().iter() {
                let RbsNode::MethodDefinition(m) = m else {
                    continue;
                };
                if m.kind() != MethodDefinitionKind::Instance || m.name().as_str() != method {
                    continue;
                }
                for o in m.overloads().iter() {
                    let RbsNode::MethodDefinitionOverload(o) = o else {
                        continue;
                    };
                    let at = ruby_rbs::node::Node::location(&o.method_type());
                    out.push(decl[at.start() as usize..at.end() as usize].to_string());
                }
            }
        }
        out
    }

    // Not one overload for all arities: `?String` may narrow `() | (string)`.
    fn narrows(env: &Env, bind: &str, rbs: &[String]) -> bool {
        let bind = Shape::of(env, bind).expect("binding parses");
        let rbs: Vec<RbsShape> = rbs.iter().filter_map(|o| Shape::of_rbs(env, o)).collect();
        (bind.required..=bind.required + bind.optional).all(|n| {
            rbs.iter().any(|o| {
                (o.required..=o.required + o.optional).contains(&n)
                    && (bind.params[..n].iter().zip(&o.params)).all(|(t, ot)| covers(env, ot, t))
                    && (bind.keywords.iter()).all(|(k, t)| {
                        (o.keywords.iter()).any(|(ok, ot)| ok == k && covers(env, ot, t))
                    })
                    && (bind.void || covers(env, &o.ret, &bind.ret))
                    && (!o.void || bind.void)
            })
        })
    }

    // Not a `Ty`: `None` stands for a member that takes any value (`_ToS`, `untyped`).
    type Members = Vec<Option<Ty>>;

    struct Shape {
        required: usize,
        optional: usize,
        params: Vec<Ty>,
        keywords: Vec<(String, Ty)>,
        ret: Ty,
        void: bool,
    }

    struct RbsShape {
        required: usize,
        optional: usize,
        params: Vec<Members>,
        keywords: Vec<(String, Members)>,
        ret: Members,
        void: bool,
    }

    fn covers(env: &Env, rbs: &Members, t: &Ty) -> bool {
        (t.members().iter()).all(|m| {
            rbs.iter()
                .any(|r| r.as_ref().is_none_or(|r| env.fits(m, r)))
        })
    }

    fn with_function_type<R>(
        text: &str,
        read: impl FnOnce(&ruby_rbs::node::FunctionTypeNode<'_>) -> Option<R>,
    ) -> Option<R> {
        let src = format!("class X\n  def m: {text}\nend\n");
        let sig = ruby_rbs::node::parse(&src).ok()?;
        let RbsNode::Class(c) = sig.declarations().iter().next()? else {
            return None;
        };
        let RbsNode::MethodDefinition(m) = c.members().iter().next()? else {
            return None;
        };
        let RbsNode::MethodDefinitionOverload(o) = m.overloads().iter().next()? else {
            return None;
        };
        let RbsNode::MethodType(mt) = o.method_type() else {
            return None;
        };
        let RbsNode::FunctionType(f) = mt.type_() else {
            return None;
        };
        read(&f)
    }

    impl Shape {
        fn of(env: &Env, text: &str) -> Option<Shape> {
            with_function_type(text, |f| {
                let ty = |n: &RbsNode<'_>| crate::types::resolve(env, &[], &[], n).ok();
                let pos = |l: NodeList<'_>| -> Option<Vec<Ty>> {
                    l.iter()
                        .map(|p| match p {
                            RbsNode::FunctionParam(p) => ty(&p.type_()),
                            _ => None,
                        })
                        .collect()
                };
                let required = pos(f.required_positionals())?;
                let optional = pos(f.optional_positionals())?;
                let mut keywords = Vec::new();
                for (k, p) in f
                    .optional_keywords()
                    .iter()
                    .chain(f.required_keywords().iter())
                {
                    let (RbsNode::Symbol(k), RbsNode::FunctionParam(p)) = (k, p) else {
                        return None;
                    };
                    keywords.push((k.as_str().to_string(), ty(&p.type_())?));
                }
                let void = matches!(f.return_type(), RbsNode::VoidType(_));
                let ret = if void { Ty::Nil } else { ty(&f.return_type())? };
                Some(Shape {
                    required: required.len(),
                    optional: optional.len(),
                    params: required.into_iter().chain(optional).collect(),
                    keywords,
                    ret,
                    void,
                })
            })
        }

        fn of_rbs(env: &Env, text: &str) -> Option<RbsShape> {
            with_function_type(text, |f| {
                let pos = |l: NodeList<'_>| -> Vec<Members> {
                    l.iter()
                        .map(|p| match p {
                            RbsNode::FunctionParam(p) => members(env, &p.type_()),
                            _ => Vec::new(),
                        })
                        .collect()
                };
                let required = pos(f.required_positionals());
                let optional = pos(f.optional_positionals());
                let mut keywords = Vec::new();
                for (k, p) in f
                    .optional_keywords()
                    .iter()
                    .chain(f.required_keywords().iter())
                {
                    if let (RbsNode::Symbol(k), RbsNode::FunctionParam(p)) = (k, p) {
                        keywords.push((k.as_str().to_string(), members(env, &p.type_())));
                    }
                }
                let void = matches!(f.return_type(), RbsNode::VoidType(_));
                Some(RbsShape {
                    required: required.len(),
                    optional: optional.len(),
                    params: required.into_iter().chain(optional).collect(),
                    keywords,
                    ret: members(env, &f.return_type()),
                    void,
                })
            })
        }
    }

    // Not every alias: those core uses where a Pleon type stands for it.
    fn members(env: &Env, node: &RbsNode<'_>) -> Members {
        match node {
            RbsNode::UnionType(u) => u.types().iter().flat_map(|t| members(env, &t)).collect(),
            RbsNode::OptionalType(o) => {
                let mut m = members(env, &o.type_());
                m.push(Some(Ty::Nil));
                m
            }
            RbsNode::AnyType(_) | RbsNode::TopType(_) => vec![None],
            RbsNode::InterfaceType(i) if i.name().name().as_str() == "_ToS" => vec![None],
            RbsNode::AliasType(a) => match a.name().name().as_str() {
                "string" => vec![Some(Ty::String)],
                "int" => vec![Some(Ty::Int)],
                "float" => vec![Some(Ty::Float)],
                "boolish" => vec![None],
                _ => Vec::new(),
            },
            other => crate::types::resolve(env, &[], &[], other)
                .ok()
                .into_iter()
                .map(Some)
                .collect(),
        }
    }

    #[test]
    fn narrowing_rejects_a_wider_binding() {
        let env = env();
        let rbs = ["(?string msg) -> void".to_string()];
        assert!(!narrows(&env, "(?Integer msg) -> void", &rbs));
        assert!(narrows(&env, "(?String msg) -> void", &rbs));
        let ret = ["() -> String".to_string()];
        assert!(!narrows(&env, "() -> String?", &ret));
    }

    #[test]
    fn decls_are_indexed_by_name() {
        let d: Vec<Decl> = decls("ZeroDivisionError").collect();
        assert_eq!(d.len(), 1);
        assert!(
            d[0].text
                .starts_with("class ZeroDivisionError < StandardError")
        );
        assert!(d[0].site(0).starts_with("<rbs-core>/errors.rbs:"));
    }
}
