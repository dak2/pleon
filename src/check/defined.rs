// Not nil for a name Pleon cannot place: `defined?` of a constant is settled
// while checking, so an answer it cannot give is an error.

use std::rc::Rc;

use ruby_prism::{Node, Visit};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use super::{Checker, Key, NodeId};
use crate::front;
use crate::types::{self, ClassId};

pub(super) enum Defined {
    Present,
    Absent,
    Unsupported(String),
}

enum Holder {
    Class(ClassId),
    // Not a class of the Env: `Math` and the others Pleon reads by name.
    Core(&'static str),
    Value,
}

// Not an answer by itself: the walk ends at the first name that is absent or
// not placeable.
type Walk<T> = Result<T, Defined>;

const MODELED: &[&str] = &["Object", "Math", "Process", "Struct", "Data", "ARGV"];

// Not nil: CRuby has these, and Pleon does not model them.
const UNMODELED: &[&str] = &[
    "ARGF",
    "Binding",
    "Complex",
    "Dir",
    "ENV",
    "Encoding",
    "Enumerable",
    "Enumerator",
    "File",
    "FileTest",
    "GC",
    "IO",
    "Marshal",
    "Method",
    "Monitor",
    "Mutex",
    "ObjectSpace",
    "Queue",
    "Ractor",
    "Random",
    "Rational",
    "Regexp",
    "RUBY_COPYRIGHT",
    "RUBY_DESCRIPTION",
    "RUBY_ENGINE",
    "RUBY_PATCHLEVEL",
    "RUBY_PLATFORM",
    "RUBY_RELEASE_DATE",
    "RUBY_REVISION",
    "RUBY_VERSION",
    "STDERR",
    "STDIN",
    "STDOUT",
    "Set",
    "Signal",
    "StringIO",
    "Thread",
    "Time",
    "TOPLEVEL_BINDING",
    "UnboundMethod",
    "Warning",
];

// Not "constant": these name another Ruby implementation or CRuby's own
// internals, which a native binary lacks, as `defined?(RubyVM::YJIT)` asks.
const IMPLEMENTATION: &[&str] = &[
    "JRUBY_VERSION",
    "JRuby",
    "Opal",
    "Rubinius",
    "RubyVM",
    "TruffleRuby",
];

// Not every core class: the others hold no constants, so a name under them is
// absent.
const HOLDING: &[&str] = &[
    "Data", "Dir", "Encoding", "File", "Float", "IO", "Process", "Random", "Regexp", "Struct",
    "Time",
];

type TopSites = FxHashMap<Rc<[u8]>, SmallVec<[(u32, bool); 1]>>;

#[derive(Default)]
// Not read from the locals alone: a method, a block and a lambda also ask where
// an assignment is. A top-level site tells if it is a statement of its own.
pub(super) struct Sites {
    pub in_class: FxHashMap<(ClassId, Rc<[u8]>), u32>,
    pub top: TopSites,
}

struct TopWrites<'a> {
    direct: &'a FxHashSet<u32>,
    sites: &'a mut TopSites,
}

impl TopWrites<'_> {
    fn note(&mut self, name: &[u8], at: u32) {
        let direct = self.direct.contains(&at);
        self.sites
            .entry(Rc::from(name))
            .or_default()
            .push((at, direct));
    }
}

impl<'pr> Visit<'pr> for TopWrites<'_> {
    fn visit_constant_write_node(&mut self, node: &ruby_prism::ConstantWriteNode<'pr>) {
        if front::record_call(&node.value()).is_none() {
            self.note(node.name().as_slice(), node.location().start());
        }
        ruby_prism::visit_constant_write_node(self, node);
    }

    fn visit_constant_target_node(&mut self, node: &ruby_prism::ConstantTargetNode<'pr>) {
        self.note(node.name().as_slice(), node.location().start());
    }

    fn visit_constant_or_write_node(&mut self, node: &ruby_prism::ConstantOrWriteNode<'pr>) {
        self.note(node.name().as_slice(), node.location().start());
        ruby_prism::visit_constant_or_write_node(self, node);
    }

    fn visit_constant_and_write_node(&mut self, node: &ruby_prism::ConstantAndWriteNode<'pr>) {
        self.note(node.name().as_slice(), node.location().start());
        ruby_prism::visit_constant_and_write_node(self, node);
    }

    fn visit_constant_operator_write_node(
        &mut self,
        node: &ruby_prism::ConstantOperatorWriteNode<'pr>,
    ) {
        self.note(node.name().as_slice(), node.location().start());
        ruby_prism::visit_constant_operator_write_node(self, node);
    }

    // Not entered: what a definition assigns is its own, and a `def` cannot
    // assign a constant.
    fn visit_class_node(&mut self, _: &ruby_prism::ClassNode<'pr>) {}

    fn visit_module_node(&mut self, _: &ruby_prism::ModuleNode<'pr>) {}

    fn visit_singleton_class_node(&mut self, _: &ruby_prism::SingletonClassNode<'pr>) {}

    fn visit_def_node(&mut self, _: &ruby_prism::DefNode<'pr>) {}
}

impl Checker<'_, '_> {
    pub(super) fn constant_sites(&self) -> Sites {
        let mut sites = Sites::default();
        let stmts = self.unit.statements();
        for nested in front::definitions(stmts.iter()) {
            let Some(c) = self.env.class_named(&nested.def.name) else {
                continue;
            };
            for w in nested.def.body() {
                if let Some(m) = w.as_multi_write_node() {
                    let rest = m.rest().and_then(|r| r.as_splat_node()?.expression());
                    let targets = (m.lefts().iter()).chain(rest).chain(m.rights().iter());
                    for t in targets.filter_map(|t| t.as_constant_target_node()) {
                        let at = NodeId::of(&t.as_node()).start;
                        sites
                            .in_class
                            .entry((c, Rc::from(t.name().as_slice())))
                            .or_insert(at);
                    }
                } else if let Some(cw) = w.as_constant_write_node()
                    && !front::is_definition(&w)
                {
                    let at = NodeId::of(&w).start;
                    sites
                        .in_class
                        .entry((c, Rc::from(cw.name().as_slice())))
                        .or_insert(at);
                }
            }
        }
        let direct: FxHashSet<u32> = (stmts.iter())
            .filter(|s| s.as_constant_write_node().is_some() && !front::is_definition(s))
            .map(|s| NodeId::of(&s).start)
            .collect();
        let mut top = TopWrites {
            direct: &direct,
            sites: &mut sites.top,
        };
        for stmt in stmts.iter() {
            top.visit(&stmt);
        }
        sites
    }

    pub(super) fn defined_const(&mut self, node: &Node<'_>) -> Defined {
        let (absolute, path) = front::constant_path(node).expect("a validated constant path");
        let mut names = path.split("::");
        let first = names.next().expect("a constant has a name");
        let mut at = match self.first_constant(first, absolute, node) {
            Ok(h) => h,
            Err(answer) => return answer,
        };
        for name in names {
            at = match self.scoped_constant(&at, name, node) {
                Ok(h) => h,
                Err(answer) => return answer,
            };
        }
        Defined::Present
    }

    // Not the top level first: Ruby looks in the enclosing definitions, then
    // the ancestors of the innermost.
    fn first_constant(&mut self, name: &str, absolute: bool, node: &Node<'_>) -> Walk<Holder> {
        let env = self.env;
        if !absolute {
            let nesting = Rc::clone(&self.nesting);
            for scope in nesting.iter().rev() {
                let Some(c) = env.class_named(scope) else {
                    continue;
                };
                if let Some(h) = self.member(c, name, node)? {
                    return Ok(h);
                }
            }
            let inner = nesting.last().and_then(|s| env.class_named(s));
            for a in inner.into_iter().flat_map(|c| env.mro(c).skip(1)) {
                if let Some(h) = self.member(a, name, node)? {
                    return Ok(h);
                }
            }
        }
        self.top_constant(name, node)
    }

    // Not the constants of `Object`: a scoped name does not reach them.
    fn scoped_constant(&mut self, at: &Holder, name: &str, node: &Node<'_>) -> Walk<Holder> {
        let env = self.env;
        match at {
            Holder::Value => Err(Defined::Absent),
            Holder::Core("Object") => self.top_constant(name, node),
            Holder::Core(class) => {
                if let Some(d) = env.class_named(&format!("{class}::{name}")) {
                    return match self.class_state(d, node) {
                        Defined::Present => Ok(Holder::Class(d)),
                        other => Err(other),
                    };
                }
                if front::core_constant(&format!("{class}::{name}")) {
                    return Ok(Holder::Value);
                }
                if !HOLDING.contains(class) {
                    return Err(Defined::Absent);
                }
                let why = format!("Pleon does not know the constants of `{class}` yet");
                Err(Defined::Unsupported(why))
            }
            Holder::Class(c) if &*env.class(*c).name == "Object" => self.top_constant(name, node),
            Holder::Class(c) => {
                for a in env.mro(*c).take_while(|&a| &*env.class(a).name != "Object") {
                    if let Some(h) = self.member(a, name, node)? {
                        return Ok(h);
                    }
                }
                Err(Defined::Absent)
            }
        }
    }

    // Not the ancestors' constants: the callers walk them in Ruby's order.
    fn member(&mut self, c: ClassId, name: &str, node: &Node<'_>) -> Walk<Option<Holder>> {
        let env = self.env;
        let decl = env.class(c);
        let full = format!("{}::{name}", decl.name);
        let mine = self.classes.contains_key(&c);
        if let Some(d) = env.class_named(&full) {
            return match self.class_state(d, node) {
                Defined::Present => Ok(Some(Holder::Class(d))),
                Defined::Absent => Ok(None),
                other => Err(other),
            };
        }
        if let Some(&at) = self.sites.in_class.get(&(c, Rc::from(name.as_bytes()))) {
            return match self.order(at, node) {
                Defined::Present => Ok(Some(Holder::Value)),
                Defined::Absent => Ok(None),
                other => Err(other),
            };
        }
        if env.constants.contains_key(full.as_str()) {
            // Not present: RBS only declares it, and a class defined once has
            // no other body to assign it.
            if decl.core {
                return Ok(Some(Holder::Value));
            }
            if mine && !self.namespaces.contains(&c) {
                return Ok(None);
            }
            let why =
                format!("`{full}` is declared in RBS, and Pleon cannot see where it is assigned");
            return Err(Defined::Unsupported(why));
        }
        if decl.core {
            if HOLDING.contains(&&*decl.name) {
                let why = format!("Pleon does not know the constants of `{}` yet", decl.name);
                return Err(Defined::Unsupported(why));
            }
            return Ok(None);
        }
        if !mine && self.defined(&Key::Class(Rc::clone(&decl.name))) {
            let why = format!(
                "Pleon cannot see the constants that `{}`, defined in another file, assigns",
                decl.name
            );
            return Err(Defined::Unsupported(why));
        }
        Ok(None)
    }

    fn top_constant(&mut self, name: &str, node: &Node<'_>) -> Walk<Holder> {
        if let Some(d) = self.env.class_named(name) {
            return match self.class_state(d, node) {
                Defined::Present => Ok(Holder::Class(d)),
                other => Err(other),
            };
        }
        match self.top_value(name, node) {
            Defined::Present => return Ok(Holder::Value),
            Defined::Unsupported(why) => return Err(Defined::Unsupported(why)),
            Defined::Absent => {}
        }
        let modeled = MODELED.iter().chain(types::BUILTIN_CLASSES);
        if let Some(&modeled) = modeled.into_iter().find(|&&m| m == name) {
            return Ok(Holder::Core(modeled));
        }
        if IMPLEMENTATION.contains(&name) {
            return Err(Defined::Absent);
        }
        if UNMODELED.contains(&name) {
            let why = format!("Pleon does not provide `{name}` yet");
            return Err(Defined::Unsupported(why));
        }
        Err(Defined::Absent)
    }

    // Not one answer everywhere: a top-level constant is a local of the
    // top-level code, and a method reads only the ones assigned before any
    // code that calls it.
    fn top_value(&self, name: &str, node: &Node<'_>) -> Defined {
        let key: &[u8] = name.as_bytes();
        let here = NodeId::of(node).start;
        let elsewhere = self
            .constants
            .and_then(|c| c.get(key))
            .filter(|&&u| u != self.index);
        let sites = self.sites.top.get(key);
        if self.current.is_none() && !self.in_body {
            if let Some(&i) = self.locals.index.get(key) {
                if !self.locals.defined.get(i).copied().unwrap_or(false) {
                    let why = format!("`{name}` may or may not be assigned here");
                    return Defined::Unsupported(why);
                }
                if matches!(self.locals.types[i], Some(crate::types::Ty::Class(_))) {
                    let why =
                        format!("`{name}` holds a class, whose constants are not tracked yet");
                    return Defined::Unsupported(why);
                }
                return Defined::Present;
            }
            if elsewhere.is_some() {
                let why = format!(
                    "`{name}` is assigned in another file; constants are not shared between files yet"
                );
                return Defined::Unsupported(why);
            }
            // Not absent when a write may run first: a block or lambda is not
            // run in order, and a write inside a branch or loop is not known
            // to come later.
            return match sites {
                None => Defined::Absent,
                Some(s) if self.method.is_none() && s.iter().all(|&(at, d)| d && at > here) => {
                    Defined::Absent
                }
                Some(_) => {
                    Defined::Unsupported(format!("`{name}` may be assigned before this runs"))
                }
            };
        }
        let name_key: Rc<[u8]> = Rc::from(key);
        let readable = self.current.is_some()
            && (self.literals.contains_key(&name_key)
                || self.arrays.contains_key(&name_key)
                || self.objects.contains_key(&name_key));
        if readable {
            return Defined::Present;
        }
        if elsewhere.is_some() || sites.is_some() {
            let why = format!(
                "`{name}` is a top-level constant that code outside the top level cannot read yet"
            );
            return Defined::Unsupported(why);
        }
        Defined::Absent
    }

    // Not decided by the Env alone: it also holds classes that only RBS
    // declares, which no Ruby code ever defined.
    fn class_state(&mut self, d: ClassId, node: &Node<'_>) -> Defined {
        let env = self.env;
        let decl = env.class(d);
        if decl.core {
            return Defined::Present;
        }
        if let Some(&(_, start)) = self.classes.get(&d) {
            return self.order(start, node);
        }
        let key = Key::Class(Rc::clone(&decl.name));
        if !self.defined(&key) {
            return Defined::Absent;
        }
        self.import(node, key, &decl.site);
        Defined::Present
    }

    // Not source order inside a method: it runs after the definitions above
    // it, as `ordered` takes it.
    fn order(&self, at: u32, node: &Node<'_>) -> Defined {
        if self.current.is_some() || at < NodeId::of(node).start {
            return Defined::Present;
        }
        if self.method.is_some() {
            let why = "a block or lambda here may run after it is defined".to_string();
            return Defined::Unsupported(why);
        }
        Defined::Absent
    }
}
