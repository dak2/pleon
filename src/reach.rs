use crate::check::NodeId;
use crate::diag::{Diagnostic, Severity};
use crate::front::SourceUnit;
use ruby_prism::{Node, Visit};
use rustc_hash::FxHashSet;
use smallvec::{SmallVec, smallvec};

// Not a call node in the source: Ruby calls these itself, from `new`,
// interpolation, `case`, `for`, a splat, a Hash key, a pattern or a
// conversion.
const IMPLICIT: &[&str] = &[
    "initialize",
    "initialize_copy",
    "initialize_dup",
    "initialize_clone",
    "inspect",
    "==",
    "!=",
    "!",
    "nil?",
    "eql?",
    "equal?",
    "hash",
    "<=>",
    "<",
    "<=",
    ">",
    ">=",
    "===",
    "=~",
    "each",
    "succ",
    "coerce",
    "call",
    "to_proc",
    "to_str",
    "to_ary",
    "to_a",
    "to_h",
    "to_hash",
    "to_int",
    "to_i",
    "to_f",
    "to_sym",
    "deconstruct",
    "deconstruct_keys",
    "method_missing",
    "respond_to?",
    "respond_to_missing?",
    "inherited",
    "included",
    "extended",
    "prepended",
    "method_added",
    "exception",
    "full_message",
    "backtrace",
];

pub struct Reach {
    pub names: FxHashSet<Vec<u8>>,
    pub unreached: Vec<Unreached>,
}

pub struct Unreached {
    path: std::rc::Rc<str>,
    start: u32,
    end: u32,
    name: String,
}

// Not a call graph: a method is reached when any code that runs names it,
// as a call or a Symbol. The checker rejects calls by a name it cannot see
// (C4), so a name nothing reachable mentions is never called.
pub fn reach(units: &[&SourceUnit<'_>], called: &FxHashSet<Vec<u8>>) -> Reach {
    let mut names = Names::default();
    let implicit = IMPLICIT.iter().chain(&crate::types::MESSAGE_METHODS);
    names.found.extend(implicit.map(|n| n.as_bytes().to_vec()));
    names.found.extend(called.iter().cloned());
    for (unit, source) in units.iter().enumerate() {
        names.unit = unit;
        names.prelude = source.prelude;
        names.visit(&source.ast.node());
    }
    loop {
        let mut grew = false;
        for (unit, node) in std::mem::take(&mut names.waiting) {
            let def = node.as_def_node().expect("only defs wait");
            if names.found.contains(def.name().as_slice()) {
                names.unit = unit;
                names.prelude = units[unit].prelude;
                ruby_prism::visit_def_node(&mut names, &def);
                grew = true;
            } else {
                names.waiting.push((unit, node));
            }
        }
        if !grew {
            break;
        }
    }
    let unreached = (names.waiting.iter())
        .map(|(unit, node)| {
            let def = node.as_def_node().expect("only defs wait");
            let at = NodeId::of(node);
            Unreached {
                path: std::rc::Rc::clone(&units[*unit].path),
                start: at.start,
                end: at.end,
                name: String::from_utf8_lossy(def.name().as_slice()).into_owned(),
            }
        })
        .collect();
    Reach {
        names: names.found,
        unreached,
    }
}

pub fn demote(
    units: &[&SourceUnit<'_>],
    unreached: &[Unreached],
    all: Vec<Diagnostic>,
    remaining: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    let same = |a: &Diagnostic, b: &Diagnostic| {
        (&a.path, a.line, a.column, &a.message) == (&b.path, b.line, b.column, &b.message)
    };
    let mut found = Vec::new();
    for mut group in grouped(all) {
        let head = &mut group[0];
        if head.severity != Severity::Error || remaining.iter().any(|r| same(r, head)) {
            continue;
        }
        let Some(offset) = head.offset else { continue };
        let def =
            (unreached.iter()).find(|d| d.path == head.path && d.start <= offset && offset < d.end);
        if let Some(def) = def {
            head.message = format!("{} (nothing calls `{}`)", head.message, def.name);
            head.severity = Severity::Warning;
            found.push(group);
        }
    }
    found.extend(grouped(remaining));
    found.sort_by_key(|d| {
        let unit = units.iter().position(|u| u.path == d[0].path);
        (unit, d[0].offset)
    });
    found.into_iter().flatten().collect()
}

type Group = SmallVec<[Diagnostic; 2]>;

// Not sorted or dropped one by one: a note stays after the diagnostic it
// explains.
fn grouped(diags: Vec<Diagnostic>) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for d in diags {
        match out.last_mut() {
            Some(explained) if d.severity == Severity::Note => explained.push(d),
            _ => out.push(smallvec![d]),
        }
    }
    out
}

pub fn sort_by_offset(diags: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut groups = grouped(diags);
    groups.sort_by_key(|d| d[0].offset.unwrap_or(u32::MAX));
    groups.into_iter().flatten().collect()
}

#[derive(Default)]
struct Names<'pr> {
    found: FxHashSet<Vec<u8>>,
    waiting: Vec<(usize, Node<'pr>)>,
    unit: usize,
    prelude: u32,
}

impl Names<'_> {
    fn add(&mut self, name: &[u8]) {
        if !self.found.contains(name) {
            self.found.insert(name.to_vec());
        }
    }
}

impl<'pr> Visit<'pr> for Names<'pr> {
    fn visit_def_node(&mut self, node: &ruby_prism::DefNode<'pr>) {
        // Not waiting for a prelude def: the checker calls it by a name the
        // program does not write, and its body calls the program's methods.
        if NodeId::of(&node.as_node()).start >= self.prelude {
            self.add(node.name().as_slice());
            ruby_prism::visit_def_node(self, node);
        } else {
            self.waiting.push((self.unit, node.as_node()));
        }
    }
    fn visit_call_node(&mut self, node: &ruby_prism::CallNode<'pr>) {
        self.add(node.name().as_slice());
        ruby_prism::visit_call_node(self, node);
    }
    fn visit_symbol_node(&mut self, node: &ruby_prism::SymbolNode<'pr>) {
        self.add(node.unescaped());
    }
    fn visit_call_operator_write_node(&mut self, node: &ruby_prism::CallOperatorWriteNode<'pr>) {
        self.add(node.read_name().as_slice());
        self.add(node.write_name().as_slice());
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_call_operator_write_node(self, node);
    }
    fn visit_call_or_write_node(&mut self, node: &ruby_prism::CallOrWriteNode<'pr>) {
        self.add(node.read_name().as_slice());
        self.add(node.write_name().as_slice());
        ruby_prism::visit_call_or_write_node(self, node);
    }
    fn visit_call_and_write_node(&mut self, node: &ruby_prism::CallAndWriteNode<'pr>) {
        self.add(node.read_name().as_slice());
        self.add(node.write_name().as_slice());
        ruby_prism::visit_call_and_write_node(self, node);
    }
    fn visit_index_operator_write_node(&mut self, node: &ruby_prism::IndexOperatorWriteNode<'pr>) {
        self.add(b"[]");
        self.add(b"[]=");
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_index_operator_write_node(self, node);
    }
    fn visit_index_or_write_node(&mut self, node: &ruby_prism::IndexOrWriteNode<'pr>) {
        self.add(b"[]");
        self.add(b"[]=");
        ruby_prism::visit_index_or_write_node(self, node);
    }
    fn visit_index_and_write_node(&mut self, node: &ruby_prism::IndexAndWriteNode<'pr>) {
        self.add(b"[]");
        self.add(b"[]=");
        ruby_prism::visit_index_and_write_node(self, node);
    }
    fn visit_index_target_node(&mut self, node: &ruby_prism::IndexTargetNode<'pr>) {
        self.add(b"[]=");
        ruby_prism::visit_index_target_node(self, node);
    }
    fn visit_call_target_node(&mut self, node: &ruby_prism::CallTargetNode<'pr>) {
        self.add(node.name().as_slice());
        ruby_prism::visit_call_target_node(self, node);
    }
    fn visit_local_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
    ) {
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_local_variable_operator_write_node(self, node);
    }
    fn visit_instance_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::InstanceVariableOperatorWriteNode<'pr>,
    ) {
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_instance_variable_operator_write_node(self, node);
    }
    fn visit_class_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::ClassVariableOperatorWriteNode<'pr>,
    ) {
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_class_variable_operator_write_node(self, node);
    }
    fn visit_global_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::GlobalVariableOperatorWriteNode<'pr>,
    ) {
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_global_variable_operator_write_node(self, node);
    }
    fn visit_constant_operator_write_node(
        &mut self,
        node: &ruby_prism::ConstantOperatorWriteNode<'pr>,
    ) {
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_constant_operator_write_node(self, node);
    }
    fn visit_constant_path_operator_write_node(
        &mut self,
        node: &ruby_prism::ConstantPathOperatorWriteNode<'pr>,
    ) {
        self.add(node.binary_operator().as_slice());
        ruby_prism::visit_constant_path_operator_write_node(self, node);
    }
}
