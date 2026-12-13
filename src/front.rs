use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::fmt::{self, Write};
use std::rc::Rc;

use ruby_prism::{
    BlockNode, CallNode, ClassNode, DefNode, IntegerNode, KeywordHashNode, Location, Node,
    NodeList, StatementsNode, Visit,
};

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use crate::check;
use crate::diag::{Diagnostic, Severity};

// Not converted to an own AST: later stages walk Prism's and key the type
// table by its nodes.
pub struct SourceUnit<'a> {
    pub path: Rc<str>,
    source: &'a [u8],
    lines: OnceCell<LineIndex>,
    annotations: OnceCell<Vec<(u32, u32)>>,
    pub ast: ruby_prism::ParseResult<'a>,
    pub prelude: u32,
    complex: bool,
    original: &'a [u8],
    pub wants_array_ops: std::cell::Cell<bool>,
    pub dead_arms: DeadArms,
}

// Not on the checker: dropped bodies must outlive it, as each retry checks
// afresh.
#[derive(Default)]
pub struct DeadArms {
    dropped: RefCell<FxHashSet<check::NodeId>>,
    kept: Cell<bool>,
    failed: RefCell<Vec<check::NodeId>>,
    all: Cell<bool>,
    skipped: RefCell<Skipped>,
}

type Skipped = FxHashMap<check::NodeId, (u32, &'static str)>;

pub struct DeadMark {
    kept: bool,
    failed: usize,
    skipped: Skipped,
}

impl DeadArms {
    // Not carried over: a check given up before `drop_more` leaves them stale.
    pub fn reset(&self) {
        self.kept.set(false);
        self.failed.take();
        self.skipped.take();
    }

    // Not a list: each instance of a generic method skips the body again.
    pub fn skip(&self, id: check::NodeId, body_at: u32, condition: &'static str) {
        self.skipped.borrow_mut().insert(id, (body_at, condition));
    }

    pub fn keep(&self, id: check::NodeId) -> bool {
        let keep = !self.all.get() && !self.dropped.borrow().contains(&id);
        self.kept.set(self.kept.get() || keep);
        keep
    }

    pub fn fail(&self, id: check::NodeId) {
        self.failed.borrow_mut().push(id);
    }

    pub fn mark(&self) -> DeadMark {
        DeadMark {
            kept: self.kept.get(),
            failed: self.failed.borrow().len(),
            skipped: self.skipped.borrow().clone(),
        }
    }

    pub fn rewind(&self, mark: DeadMark) {
        self.kept.set(mark.kept);
        self.failed.borrow_mut().truncate(mark.failed);
        self.skipped.replace(mark.skipped);
    }

    pub fn drop_more(units: &[&Self]) -> bool {
        let mut more = false;
        let mut kept = false;
        for u in units {
            for id in u.failed.take() {
                more |= u.dropped.borrow_mut().insert(id);
            }
            kept |= u.kept.take();
        }
        // Not only the failed ones: a local a dead body assigns first, or a
        // generic call only it makes, fails elsewhere.
        if !more && kept {
            units.iter().for_each(|u| u.all.set(true));
        }
        more || kept
    }
}

impl SourceUnit<'_> {
    pub fn error(&self, node: &Node<'_>, message: impl Into<String>) -> Diagnostic {
        self.error_at(&node.location(), message)
    }

    pub fn error_at(&self, loc: &Location<'_>, message: impl Into<String>) -> Diagnostic {
        self.error_offset(loc.start(), message)
    }

    pub fn error_offset(&self, at: u32, message: impl Into<String>) -> Diagnostic {
        let lines = self.lines.get_or_init(|| LineIndex::new(self.source));
        let (line, column) = line_column(self.source, lines, at);
        Diagnostic {
            offset: Some(at),
            ..Diagnostic::error(&self.path, line, column, message)
        }
    }

    pub fn skipped_notes(&self) -> Vec<Diagnostic> {
        let skipped = self.dead_arms.skipped.borrow();
        let mut skipped: Vec<_> = skipped.values().copied().collect();
        skipped.sort_unstable();
        (skipped.into_iter())
            .map(|(at, condition)| Diagnostic {
                severity: Severity::Note,
                ..self.error_offset(
                    at,
                    format!("body never runs (condition is {condition}); not checked"),
                )
            })
            .collect()
    }

    pub fn annotation(&self, end: u32) -> Option<(&str, u32)> {
        let annotations = self.annotations.get_or_init(|| {
            self.ast
                .comments()
                .map(|c| c.location())
                .filter(|l| self.source[l.start() as usize..].starts_with(b"#:"))
                .map(|l| (l.start(), l.end()))
                .collect()
        });
        let i = annotations.partition_point(|&(start, _)| start < end);
        let &(start, stop) = annotations.get(i)?;
        let gap = &self.source[end as usize..start as usize];
        if !gap.iter().all(|&b| b == b' ' || b == b'\t') {
            return None;
        }
        let text = std::str::from_utf8(&self.source[start as usize + 2..stop as usize]).ok()?;
        Some((text.trim(), start))
    }

    pub fn source(&self) -> &[u8] {
        self.source
    }

    pub fn line_of(&self, at: u32) -> u32 {
        self.line_starts().partition_point(|&s| s <= at) as u32
    }

    pub fn line_starts(&self) -> &[u32] {
        &self
            .lines
            .get_or_init(|| LineIndex::new(self.source))
            .starts
    }

    pub fn statements(&self) -> NodeList<'_> {
        let program = self.ast.node();
        let program = program
            .as_program_node()
            .expect("Prism always returns a ProgramNode");
        program.statements().body()
    }
}

struct LineIndex {
    starts: Vec<u32>,
}

impl LineIndex {
    fn new(source: &[u8]) -> Self {
        let newlines = source.iter().enumerate().filter(|&(_, &b)| b == b'\n');
        let starts = std::iter::once(0)
            .chain(newlines.map(|(i, _)| i as u32 + 1))
            .collect();
        LineIndex { starts }
    }
}

fn line_column(source: &[u8], lines: &LineIndex, at: u32) -> (u32, u32) {
    let offset = (at as usize).min(source.len());
    let line = lines.starts.partition_point(|&s| s as usize <= offset) - 1;
    let line_start = lines.starts[line] as usize;
    let is_utf8_continuation = |b: &u8| b & 0xC0 == 0x80;
    let column = source[line_start..offset]
        .iter()
        .filter(|b| !is_utf8_continuation(b))
        .count()
        + 1;
    (line as u32 + 1, column as u32)
}

pub fn parse<'a>(path: &str, source: &'a [u8]) -> Result<SourceUnit<'a>, Vec<Diagnostic>> {
    parse_with(path, source, false, false)
}

pub fn with_array_ops<'a>(unit: &SourceUnit<'a>) -> Result<SourceUnit<'a>, Vec<Diagnostic>> {
    parse_with(&unit.path, unit.original, true, unit.complex)
}

pub fn with_complex<'a>(unit: &SourceUnit<'a>) -> Result<SourceUnit<'a>, Vec<Diagnostic>> {
    parse_with(&unit.path, unit.original, false, true)
}

fn parse_with<'a>(
    path: &str,
    source: &'a [u8],
    array_ops: bool,
    complex: bool,
) -> Result<SourceUnit<'a>, Vec<Diagnostic>> {
    let unit = parse_only(path, source)?;
    let Some(prelude) = prelude_for(&unit, array_ops, complex) else {
        return Ok(unit);
    };
    // Not before the program: a def keeps the lines and offsets of the
    // program's own nodes as written. Not after `__END__`: that is data.
    let at = unit
        .ast
        .data_loc()
        .map_or(source.len(), |l| l.start() as usize);
    let mut joined = Vec::with_capacity(source.len() + prelude.len() + 1);
    joined.extend_from_slice(&source[..at]);
    if !joined.ends_with(b"\n") {
        joined.push(b'\n');
    }
    let start = joined.len() as u32;
    joined.extend_from_slice(prelude.as_bytes());
    joined.extend_from_slice(&source[at..]);
    // Not freed: the AST borrows the source until the process exits.
    let joined: &'static [u8] = Box::leak(joined.into_boxed_slice());
    let mut unit = parse_only(path, joined)?;
    unit.prelude = start;
    unit.original = source;
    unit.complex = complex;
    Ok(unit)
}

fn parse_only<'a>(path: &str, source: &'a [u8]) -> Result<SourceUnit<'a>, Vec<Diagnostic>> {
    let path: Rc<str> = Rc::from(path);
    let lines = OnceCell::new();
    let ast = ruby_prism::parse(source);
    let message =
        |d: &ruby_prism::Diagnostic<'_>| String::from_utf8_lossy(d.message()).into_owned();
    let errors: Vec<_> = ast
        .errors()
        .map(|e| {
            let index = lines.get_or_init(|| LineIndex::new(source));
            let (line, column) = line_column(source, index, e.location().start());
            Diagnostic::error(&path, line, column, message(&e))
        })
        .collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(SourceUnit {
        path,
        source,
        lines,
        annotations: OnceCell::new(),
        ast,
        prelude: source.len() as u32,
        original: source,
        complex: false,
        wants_array_ops: std::cell::Cell::new(false),
        dead_arms: DeadArms::default(),
    })
}

const PRELUDE: &str = include_str!("core/prelude.rb");
const COMPLEX: &str = include_str!("core/complex.rb");

const PRELUDE_METHODS: &[(&str, bool, usize, &str)] = &[
    ("count", false, 1, "__array_count_of"),
    ("count", true, 0, "__array_count_by"),
    ("sum", false, 0, "__array_sum"),
    ("sum", true, 0, "__array_sum_by"),
    ("any?", true, 0, "__array_any?"),
    ("all?", true, 0, "__array_all?"),
    ("none?", true, 0, "__array_none?"),
    ("find_index", true, 0, "__array_find_index"),
    ("sort_by", true, 0, "__array_sort_by"),
    ("include?", false, 1, "__array_include?"),
    ("fill", false, 1, "__array_fill"),
    ("concat", false, 1, "__array_concat"),
    ("replace", false, 1, "__array_replace"),
    ("+", false, 1, "__array_plus"),
    ("*", false, 1, "__array_times"),
    ("reverse", false, 0, "__array_reverse"),
    ("rotate!", false, 1, "__array_rotate!"),
    ("join", false, 1, "__array_join"),
    ("join", false, 0, "__array_join0"),
    ("[]", false, 2, "__array_slice"),
    ("slice", false, 2, "__array_slice"),
    ("slice!", false, 2, "__array_slice!"),
    ("[]=", false, 3, "__array_splice"),
    ("reduce", true, 1, "__array_reduce"),
    ("inject", true, 1, "__array_reduce"),
    // Not Ruby's quicksort: Pleon's sort is always stable, which matches CRuby on glibc.
    ("sort!", true, 0, "__array_sort_with!"),
    // Not a receiver: `__kernel_` defs take none.
    ("loop", true, 0, "__kernel_loop"),
    ("sort", false, 0, "__array_sort"),
    ("transpose", false, 0, "__array_transpose"),
    ("[]", false, 1, "__array_range"),
    ("[]", false, 1, "__array_range_excl"),
    ("hex", false, 0, "__str_hex"),
    ("flat_map", true, 0, "__array_flat_map"),
    ("uniq", true, 0, "__array_uniq_by"),
    // Not Array's def: a tuple keeps its size, so a duplicate cannot be removed.
    ("uniq!", true, 0, "__tuple_uniq_by!"),
    // Not Array's defs: a Range yields its Integers without building an Array.
    ("all?", true, 0, "__range_all?"),
    ("any?", true, 0, "__range_any?"),
    ("none?", true, 0, "__range_none?"),
];

// Not found by parsing each def: the few that call another prelude def name it here.
const PRELUDE_DEPS: &[(&str, &str)] = &[
    ("__array_uniq_by", "__array_include?"),
    ("__tuple_uniq_by!", "__array_uniq_by"),
    ("__tuple_uniq_by!", "__array_include?"),
];

pub fn prelude_receiver(def: &str) -> &'static str {
    if def.starts_with("__str_") {
        "String"
    } else if def.starts_with("__kernel_") {
        "Kernel"
    } else if def.starts_with("__range_") {
        "Range"
    } else if def.starts_with("__tuple_") {
        "Tuple"
    } else {
        "Array"
    }
}

pub fn is_reserved(name: &str) -> bool {
    ["__array_", "__str_", "__kernel_", "__range_", "__tuple_"]
        .iter()
        .any(|p| name.starts_with(p))
}

// Not a Range object: `a[b..e]` passes its endpoints to the def, so the call allocates nothing.
pub fn range_index_def(arg: &Node<'_>) -> Option<&'static str> {
    let range = arg.as_range_node()?;
    (range.left().is_some() && range.right().is_some()).then(|| match range.is_exclude_end() {
        true => "__array_range_excl",
        false => "__array_range",
    })
}

pub fn range_index_args<'pr>(arg: Node<'pr>) -> SmallVec<[Node<'pr>; 2]> {
    match arg.as_range_node() {
        Some(r) => (r.left().into_iter().chain(r.right())).collect(),
        None => smallvec::smallvec![arg],
    }
}

pub fn prelude_method(name: &str, block: bool, args: usize, class: &str) -> Option<&'static str> {
    (PRELUDE_METHODS.iter())
        // Not the name first: the counts reject most entries without a memcmp.
        .find(|m| m.2 == args && m.1 == block && m.0 == name && prelude_receiver(m.3) == class)
        .map(|m| m.3)
}

pub fn prelude_label(label: &str) -> Option<String> {
    let def = label.strip_prefix("Object#")?;
    let def = def.split('[').next().unwrap_or(def);
    let name = PRELUDE_METHODS.iter().find(|m| m.3 == def)?.0;
    // Not "Tuple": Ruby sees a tuple as an Array.
    let class = match prelude_receiver(def) {
        "Tuple" => "Array",
        c => c,
    };
    Some(format!("{class}#{name}"))
}

// Not the whole prelude: only the defs of methods the unit calls by name,
// so a unit that calls none parses and lowers as before.
fn prelude_for(unit: &SourceUnit<'_>, array_ops: bool, complex: bool) -> Option<String> {
    struct Calls<'pr>(
        rustc_hash::FxHashSet<(&'pr [u8], bool, usize)>,
        rustc_hash::FxHashSet<&'static str>,
        rustc_hash::FxHashSet<&'static str>,
    );
    impl<'pr> Visit<'pr> for Calls<'pr> {
        fn visit_call_node(&mut self, node: &CallNode<'pr>) {
            let args = node.arguments().map_or(0, |a| a.arguments().len());
            let name = node.name().as_slice();
            // Not every `+` and `*`: Integer arithmetic would pull in the defs.
            // Not a type test: the checker asks for them when an Array
            // that is not a literal wants one.
            let array_op = matches!(name, b"+" | b"*");
            // Not every `x[i]`: only a Range index wants its def, by `..` or `...`.
            let index = name == b"[]" && args == 1;
            let wanted = match array_op {
                true => node.receiver().is_some_and(|r| r.as_array_node().is_some()),
                false => !index,
            };
            if wanted {
                self.0.insert((name, node.block().is_some(), args));
            }
            if index
                && let Some(def) =
                    (node.arguments()).and_then(|a| range_index_def(&a.arguments().iter().next()?))
            {
                self.2.insert(def);
            }
            // Not a call node of its own: `&:hex` calls `hex` on each value.
            // Not every symbol: only a prelude name, kept as the table's own `&str`.
            if let Some(sym) = (node.block().and_then(|b| b.as_block_argument_node()))
                .and_then(|b| b.expression()?.as_symbol_node())
            {
                let sym = sym.unescaped();
                if let Some(m) =
                    (PRELUDE_METHODS.iter()).find(|m| m.2 == 0 && !m.1 && m.0.as_bytes() == sym)
                {
                    self.1.insert(m.0);
                }
            }
            ruby_prism::visit_call_node(self, node);
        }
    }
    let mut calls = Calls(Default::default(), Default::default(), Default::default());
    calls.visit(&unit.ast.node());
    let mut out = String::new();
    if complex {
        out.push_str(COMPLEX);
    }
    let defs = || {
        (PRELUDE.split_inclusive("\nend\n").map(str::trim_start)).map(|def| {
            let name = def
                .strip_prefix("def ")
                .and_then(|d| d.split(['(', '\n']).next());
            (def, name)
        })
    };
    let called = |name: Option<&str>| {
        (PRELUDE_METHODS.iter()).any(|&(m, block, args, d)| {
            Some(d) == name
                && (calls.2.contains(d)
                    || calls.0.contains(&(m.as_bytes(), block, args))
                    || (!block && args == 0 && calls.1.contains(m))
                    || array_ops && matches!(m, "+" | "*"))
        })
    };
    // Not a parse of each def: the few defs that call another def name it here.
    let deps: SmallVec<[&str; 4]> = (PRELUDE_DEPS.iter())
        .filter(|&&(from, _)| called(Some(from)))
        .map(|&(_, to)| to)
        .collect();
    for (def, name) in defs() {
        if called(name) || name.is_some_and(|n| deps.contains(&n)) {
            out.push_str(def);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn is_complex(path: &Node<'_>) -> bool {
    constant_path(path).is_some_and(|(_, name)| name == "Complex")
}

pub fn names_complex(unit: &SourceUnit<'_>) -> bool {
    struct Names(bool);
    impl<'pr> Visit<'pr> for Names {
        fn visit_constant_read_node(&mut self, node: &ruby_prism::ConstantReadNode<'pr>) {
            self.0 |= is_complex(&node.as_node());
        }
        fn visit_constant_path_node(&mut self, node: &ruby_prism::ConstantPathNode<'pr>) {
            self.0 |= is_complex(&node.as_node());
            ruby_prism::visit_constant_path_node(self, node);
        }
    }
    let mut names = Names(false);
    names.visit(&unit.ast.node());
    names.0
}

pub fn defines_complex(unit: &SourceUnit<'_>) -> bool {
    let statements = unit.statements();
    let assigns = |name: &[u8]| name == b"Complex";
    definitions(statements.iter())
        .iter()
        .any(|d| d.def.name == "Complex")
        || statements.iter().any(|s| {
            s.as_constant_write_node()
                .is_some_and(|w| assigns(w.name().as_slice()))
                || (s.as_constant_path_write_node())
                    .is_some_and(|w| is_complex(&w.target().as_node()))
                || s.as_multi_write_node().is_some_and(|m| {
                    (m.lefts().iter()).any(|t| {
                        t.as_constant_target_node()
                            .is_some_and(|c| assigns(c.name().as_slice()))
                    })
                })
        })
}

pub fn validate(unit: &SourceUnit<'_>) -> Vec<Diagnostic> {
    let mut v = Validator {
        unit,
        diags: Vec::new(),
        in_def: false,
        in_default: false,
        in_class: false,
        in_body_code: false,
        lambdas: 0,
        jump: Jump::None,
        block_param: None,
        rescue: false,
    };
    let mut leading = true;
    for stmt in &unit.statements() {
        leading = leading && require_path(&stmt).is_some();
        if leading {
            continue;
        }
        if let Some(def) = stmt.as_def_node() {
            v.def(&stmt, &def);
        } else if let Some(Method::Block(_, block)) = Method::of(&stmt) {
            v.block_method(&block);
        } else if let Some(class) = stmt.as_class_node() {
            v.class(&stmt, &class);
        } else if let Some(module) = stmt.as_module_node() {
            v.module(&stmt, &module);
        } else if let Some((record, call)) =
            (stmt.as_constant_write_node()).and_then(|w| record_call(&w.value()))
        {
            v.record(&stmt, record, &call);
        } else if let Some(w) = stmt.as_constant_write_node() {
            v.expr(&w.value());
        } else {
            v.stmt(&stmt);
        }
    }
    v.diags
}

// Not anywhere in the file: requires run before the file's own code, so the
// glue unit can initialize files in dependency order.
pub fn require_path<'pr>(stmt: &Node<'pr>) -> Option<&'pr [u8]> {
    require_call(stmt).map(|r| r.path)
}

#[derive(Clone, Copy)]
pub struct Require<'pr> {
    pub path: &'pr [u8],
    // Not the same search: `require_relative` starts at the file's directory,
    // `require` at each of the manifest's require paths.
    pub relative: bool,
    pub at: u32,
}

fn require_call<'pr>(stmt: &Node<'pr>) -> Option<Require<'pr>> {
    let call = stmt.as_call_node()?;
    let relative = match call.name().as_slice() {
        b"require_relative" => true,
        b"require" => false,
        _ => return None,
    };
    if call.receiver().is_some() || call.block().is_some() {
        return None;
    }
    let args = call.arguments()?.arguments();
    let s = args.first()?.as_string_node().filter(|_| args.len() == 1)?;
    let raw = s.content_loc().as_slice();
    // Not `unescaped`: it borrows the node, and escapes in a path are rare.
    (raw == s.unescaped()).then_some(Require {
        path: raw,
        relative,
        at: stmt.location().start(),
    })
}

pub fn requires<'pr>(unit: &'pr SourceUnit<'_>) -> Vec<Require<'pr>> {
    unit.statements()
        .iter()
        .map_while(|s| require_call(&s))
        .collect()
}

// Not a ClassNode accessor: Prism gives the body as a generic node.
pub fn class_body<'pr>(class: &ClassNode<'pr>) -> impl Iterator<Item = Node<'pr>> {
    let body = class.body().and_then(|b| b.as_statements_node());
    body.into_iter().flat_map(|b| b.body().iter())
}

pub struct Definition<'pr> {
    pub name: Cow<'pr, str>,
    pub module: bool,
    body: Option<Node<'pr>>,
    pub record: Option<(Record, CallNode<'pr>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record {
    Struct,
    Data,
}

impl Record {
    pub fn call(self) -> &'static str {
        match self {
            Record::Struct => "Struct.new",
            Record::Data => "Data.define",
        }
    }
}

pub fn record_call<'pr>(value: &Node<'pr>) -> Option<(Record, CallNode<'pr>)> {
    let call = value.as_call_node()?;
    let receiver = call.receiver()?;
    let record = match (
        receiver.as_constant_read_node()?.name().as_slice(),
        call.name().as_slice(),
    ) {
        (b"Struct", b"new") => Record::Struct,
        (b"Data", b"define") => Record::Data,
        _ => return None,
    };
    Some((record, call))
}

// Not a declaration: a statement the class or module body runs once, where
// it is defined.
pub fn body_code(stmt: &Node<'_>) -> bool {
    !(is_definition(stmt)
        || stmt.as_constant_write_node().is_some()
        || Method::of(stmt).is_some()
        || attribute(stmt).is_some()
        || include_name(stmt).is_some()
        || scope_switch(stmt).is_some()
        || module_function_with_arguments(stmt))
}

pub fn constants_only(stmt: &Node<'_>) -> bool {
    stmt.as_multi_write_node().is_some_and(|m| {
        let rest = m.rest().and_then(|r| r.as_splat_node()?.expression());
        (m.lefts().iter())
            .chain(rest)
            .chain(m.rights().iter())
            .all(|t| t.as_constant_target_node().is_some())
    })
}

fn literal_ivar_write(stmt: &Node<'_>) -> bool {
    stmt.as_instance_variable_write_node().is_some_and(|w| {
        let v = w.value();
        v.as_integer_node().is_some()
            || v.as_float_node().is_some()
            || v.as_string_node().is_some()
            || v.as_symbol_node().is_some()
            || v.as_nil_node().is_some()
            || v.as_true_node().is_some()
            || v.as_false_node().is_some()
    })
}

fn runs_code(stmt: &Node<'_>) -> bool {
    match Definition::of(stmt) {
        Some(def) => def.body().any(|s| runs_code(&s)),
        None => body_code(stmt) && !constants_only(stmt) && !literal_ivar_write(stmt),
    }
}

pub fn is_definition(stmt: &Node<'_>) -> bool {
    stmt.as_class_node().is_some()
        || stmt.as_module_node().is_some()
        || (stmt.as_constant_write_node()).is_some_and(|w| record_call(&w.value()).is_some())
}

impl<'pr> Definition<'pr> {
    pub fn of(stmt: &Node<'pr>) -> Option<Self> {
        if let Some(w) = stmt.as_constant_write_node() {
            let (record, call) = record_call(&w.value())?;
            return Some(Definition {
                name: String::from_utf8_lossy(w.name().as_slice()),
                module: false,
                body: None,
                record: Some((record, call)),
            });
        }
        let (name, module, body) = match (stmt.as_class_node(), stmt.as_module_node()) {
            (Some(c), _) => (c.name(), false, c.body()),
            (_, Some(m)) => (m.name(), true, m.body()),
            _ => return None,
        };
        Some(Definition {
            name: String::from_utf8_lossy(name.as_slice()),
            module,
            body,
            record: None,
        })
    }

    pub fn fields(&self) -> SmallVec<[Node<'pr>; 4]> {
        let call = self.record.as_ref().map(|(_, call)| call);
        let args = call.and_then(|c| c.arguments());
        args.map(|a| a.arguments().iter().collect())
            .unwrap_or_default()
    }

    // Not a module with methods: only one holding definitions and constants
    // may be opened again, since no method can run before a later opening.
    pub fn namespace_only(&self) -> bool {
        self.module
            && self
                .body()
                .all(|s| is_definition(&s) || s.as_constant_write_node().is_some())
    }

    pub fn body(&self) -> impl Iterator<Item = Node<'pr>> + '_ {
        let body = self.body.as_ref().and_then(|b| b.as_statements_node());
        body.into_iter().flat_map(|b| b.body().iter())
    }

    pub fn members(&self) -> impl Iterator<Item = (Node<'pr>, Scope)> + '_ {
        let mut scope = Scope::Public;
        self.body().map(move |stmt| {
            scope = scope_switch(&stmt).unwrap_or(scope);
            (stmt, scope)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Public,
    Private,
    ModuleFunction,
}

fn bare_call<'a>(stmt: &'a Node<'_>) -> Option<CallNode<'a>> {
    let call = stmt.as_call_node()?;
    let bare = call.receiver().is_none() && call.arguments().is_none() && call.block().is_none();
    bare.then_some(call)
}

pub fn scope_switch(stmt: &Node<'_>) -> Option<Scope> {
    match bare_call(stmt)?.name().as_slice() {
        b"module_function" => Some(Scope::ModuleFunction),
        _ => visibility(stmt),
    }
}

// Not `module_function :name`: only the bare form is supported yet.
pub fn module_function_with_arguments(stmt: &Node<'_>) -> bool {
    stmt.as_call_node().is_some_and(|c| {
        c.receiver().is_none()
            && c.name().as_slice() == b"module_function"
            && (c.arguments().is_some() || c.block().is_some())
    })
}

pub struct Nested<'pr> {
    pub stmt: Node<'pr>,
    pub def: Definition<'pr>,
    pub nesting: Rc<[Rc<str>]>,
}

pub fn definitions<'pr>(stmts: impl IntoIterator<Item = Node<'pr>>) -> Vec<Nested<'pr>> {
    let mut out = Vec::new();
    for stmt in stmts {
        nested_in(stmt, &[], &mut out);
    }
    out
}

// The full name of a class or module written as `written` inside `outer`:
// a definition is not searched for, so `A::B` in `O` is `O::A::B`.
pub fn qualify(outer: Option<&Rc<str>>, absolute: bool, written: &str) -> String {
    match outer {
        Some(o) if !absolute => format!("{o}::{written}"),
        _ => written.to_string(),
    }
}

fn nested_in<'pr>(stmt: Node<'pr>, outer: &[Rc<str>], out: &mut Vec<Nested<'pr>>) {
    let Some(mut def) = Definition::of(&stmt) else {
        return;
    };
    let written = match (stmt.as_class_node(), stmt.as_module_node()) {
        (Some(c), _) => constant_path(&c.constant_path()).map(|(a, w)| (a, w.into_owned())),
        (_, Some(m)) => constant_path(&m.constant_path()).map(|(a, w)| (a, w.into_owned())),
        _ => Some((false, def.name.clone().into_owned())),
    };
    let Some((absolute, written)) = written else {
        return;
    };
    let full: Rc<str> = qualify(outer.last(), absolute, &written).into();
    def.name = Cow::Owned(full.to_string());
    let nesting: Rc<[Rc<str>]> = outer.iter().cloned().chain([full]).collect();
    let body: SmallVec<[Node<'pr>; 8]> = def.body().filter(is_definition).collect();
    out.push(Nested {
        stmt,
        def,
        nesting: Rc::clone(&nesting),
    });
    for b in body {
        nested_in(b, &nesting, out);
    }
}

// The module of an `include M` in a class body.
pub fn include_name<'pr>(stmt: &Node<'pr>) -> Option<Node<'pr>> {
    let call = stmt.as_call_node()?;
    if call.receiver().is_some() || call.block().is_some() || call.name().as_slice() != b"include" {
        return None;
    }
    let args = call.arguments()?.arguments();
    let (Some(arg), 1) = (args.first(), args.len()) else {
        return None;
    };
    is_constant_ref(&arg).then_some(arg)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accessors {
    pub reader: bool,
    pub writer: bool,
}

pub fn attribute(stmt: &Node<'_>) -> Option<(&'static str, Accessors)> {
    let call = stmt.as_call_node().filter(|c| c.receiver().is_none())?;
    let (reader, writer, name) = match call.name().as_slice() {
        b"attr_reader" => (true, false, "attr_reader"),
        b"attr_writer" => (false, true, "attr_writer"),
        b"attr_accessor" => (true, true, "attr_accessor"),
        _ => return None,
    };
    Some((name, Accessors { reader, writer }))
}

pub fn attribute_names<'pr>(stmt: &Node<'pr>) -> Option<SmallVec<[Node<'pr>; 2]>> {
    let call = stmt.as_call_node()?;
    if call.block().is_some() {
        return None;
    }
    let args: SmallVec<[Node<'pr>; 2]> = call.arguments()?.arguments().iter().collect();
    let symbols = args.iter().all(|a| {
        a.as_symbol_node()
            .is_some_and(|s| is_attribute_name(s.unescaped()))
    });
    symbols.then_some(args)
}

pub fn is_attribute_name(name: &[u8]) -> bool {
    name.first().is_some_and(|c| !c.is_ascii_digit())
        && name.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_')
}

// Not `private def ...` or `private :name`: only the bare form, which
// applies to the defs that follow.
pub fn visibility(stmt: &Node<'_>) -> Option<Scope> {
    match bare_call(stmt)?.name().as_slice() {
        b"private" => Some(Scope::Private),
        b"public" => Some(Scope::Public),
        _ => None,
    }
}

pub fn class_name(class: &ClassNode<'_>) -> String {
    String::from_utf8_lossy(class.name().as_slice()).into_owned()
}

pub fn superclass_name(class: &ClassNode<'_>) -> Option<(bool, String)> {
    constant_path(&class.superclass()?).map(|(a, p)| (a, p.into_owned()))
}

const IVAR_OUTSIDE: &str = "instance variables are only supported in a class's methods";

struct Validator<'a, 'u> {
    unit: &'a SourceUnit<'u>,
    diags: Vec<Diagnostic>,
    in_def: bool,
    in_default: bool,
    in_class: bool,
    in_body_code: bool,
    // Lambdas around the node, and what `next` and `break` there leave.
    lambdas: u32,
    jump: Jump,
    // The name of the method's `&blk` parameter, `&` when anonymous.
    block_param: Option<&'u [u8]>,
    // Inside a `rescue` clause, where `retry` may run the `begin` again.
    rescue: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Jump {
    None,
    Loop,
    Lambda,
    Method,
}

impl<'u> Validator<'_, 'u> {
    fn error(&mut self, node: &Node<'_>, message: impl Into<String>) {
        self.diags.push(self.unit.error(node, message));
    }

    fn error_at(&mut self, loc: &Location<'_>, message: impl Into<String>) {
        self.diags.push(self.unit.error_at(loc, message));
    }

    // Not `class` in any position: one inside a branch or a method would
    // define a class at run time (C1).
    fn class(&mut self, node: &Node<'_>, class: &ClassNode<'u>) {
        if constant_path(&class.constant_path()).is_none() {
            return self.error(node, "a class name must be a constant path");
        }
        if let Some(sup) = class.superclass().filter(|s| constant_path(s).is_none()) {
            return self.error(&sup, "a superclass must be a class name");
        }
        if let Some(body) = class.body().filter(|b| b.as_statements_node().is_none()) {
            return self.error(&body, format!("unsupported syntax: {}", kind(&body)));
        }
        let outer = std::mem::replace(&mut self.in_class, true);
        let mut ran = false;
        for stmt in class_body(class) {
            if let Some(runs) = self.nested_definition(&stmt) {
                ran |= runs;
            } else if let Some(w) = stmt.as_constant_write_node() {
                self.body_constant(&stmt, &w, ran);
            } else if let Some(def) = stmt.as_def_node() {
                self.def(&stmt, &def);
            } else if let Some(Method::Block(_, block)) = Method::of(&stmt) {
                self.block_method(&block);
            } else if let Some((name, _)) = attribute(&stmt) {
                if attribute_names(&stmt).is_none() {
                    self.error(&stmt, format!("`{name}` takes only Symbol literals"));
                }
            } else if body_code(&stmt) {
                self.body_code(&stmt, &mut ran);
            }
        }
        self.in_class = outer;
    }

    // Not code that runs first: `A, B = ...` assigns constants, and a literal
    // reads none.
    fn body_code(&mut self, stmt: &Node<'u>, ran: &mut bool) {
        *ran |= runs_code(stmt);
        // Not class-body rules: the code is validated as top-level code is.
        self.in_class = false;
        self.in_body_code = true;
        self.stmt(stmt);
        self.in_body_code = false;
        self.in_class = true;
    }

    fn nested_definition(&mut self, stmt: &Node<'u>) -> Option<bool> {
        if let Some(class) = stmt.as_class_node() {
            self.class(stmt, &class);
        } else if let Some(module) = stmt.as_module_node() {
            self.module(stmt, &module);
        } else if let Some((record, call)) =
            (stmt.as_constant_write_node()).and_then(|w| record_call(&w.value()))
        {
            self.record(stmt, record, &call);
        } else {
            return None;
        }
        Some(runs_code(stmt))
    }

    fn record(&mut self, node: &Node<'_>, record: Record, call: &CallNode<'_>) {
        let what = record.call();
        if call.block().is_some() {
            return self.error(node, format!("a block for `{what}` is not supported yet"));
        }
        let args = call.arguments().map(|a| a.arguments());
        for arg in args.iter().flat_map(|a| a.iter()) {
            if !arg
                .as_symbol_node()
                .is_some_and(|s| is_attribute_name(s.unescaped()))
            {
                return self.error(&arg, format!("`{what}` takes only Symbol literals yet"));
            }
        }
    }

    // Not after code the body runs: a method it calls could read the
    // constant before the assignment, where Ruby raises NameError.
    fn body_constant(&mut self, node: &Node<'_>, w: &ruby_prism::ConstantWriteNode<'_>, ran: bool) {
        if ran {
            return self.error(
                node,
                "a constant must be assigned before the code a class body runs yet",
            );
        }
        // Not a class-body call: the value is checked to be literal arithmetic.
        self.in_class = false;
        self.expr(&w.value());
        self.in_class = true;
    }

    fn module(&mut self, node: &Node<'u>, module: &ruby_prism::ModuleNode<'_>) {
        if constant_path(&module.constant_path()).is_none() {
            return self.error(node, "a module name must be a constant path");
        }
        if let Some(body) = module.body().filter(|b| b.as_statements_node().is_none()) {
            return self.error(&body, format!("unsupported syntax: {}", kind(&body)));
        }
        let def = Definition::of(node).expect("a module");
        let outer = std::mem::replace(&mut self.in_class, true);
        let mut ran = false;
        for stmt in def.body() {
            if let Some(runs) = self.nested_definition(&stmt) {
                ran |= runs;
            } else if let Some(w) = stmt.as_constant_write_node() {
                self.body_constant(&stmt, &w, ran);
            } else if let Some(d) = stmt.as_def_node() {
                self.def(&stmt, &d);
            } else if let Some(Method::Block(_, block)) = Method::of(&stmt) {
                self.block_method(&block);
            } else if module_function_with_arguments(&stmt) {
                self.error(&stmt, "only bare `module_function` is supported yet");
            } else if attribute(&stmt).is_some() || include_name(&stmt).is_some() {
                self.error(
                    &stmt,
                    "`attr_*` and `include` in a module body are not supported yet",
                );
            } else if body_code(&stmt) {
                self.body_code(&stmt, &mut ran);
            }
        }
        self.in_class = outer;
    }

    // Not `def` in any position: one inside a branch or a method would
    // define methods at run time (C1).
    fn def(&mut self, node: &Node<'_>, def: &DefNode<'u>) {
        if let Some(r) = def.receiver() {
            if r.as_self_node().is_none() || !self.in_class {
                return self.error(
                    node,
                    "only `def self.` in a class or module body is supported yet",
                );
            }
        }
        if let Some(p) = def.parameters() {
            let supported = p.rest().is_none()
                && p.posts().iter().next().is_none()
                && p.keyword_rest().is_none()
                && p.block()
                    .is_none_or(|b| b.as_block_parameter_node().is_some())
                && p.requireds()
                    .iter()
                    .all(|r| r.as_required_parameter_node().is_some());
            if !supported {
                return self.error(
                    node,
                    "only required, optional, keyword and block parameters are supported yet",
                );
            }
        }
        let body = def.body();
        if let Some(b) = body
            .as_ref()
            .filter(|b| b.as_statements_node().is_none() && b.as_begin_node().is_none())
        {
            return self.error(b, format!("unsupported syntax: {}", kind(b)));
        }
        self.in_def = true;
        let rescue = std::mem::take(&mut self.rescue);
        self.block_param = block_param(def);
        // Not `yield` in a default: a method with a block is inlined at each
        // call, before its block is bound.
        self.in_default = true;
        for p in def_params(def) {
            if let Some(value) = p.default {
                let mut writes = LocalWrite(None);
                writes.visit(&value);
                if let Some(at) = writes.0 {
                    self.error_at(&at, "assignment in a default value is not supported yet");
                }
                self.expr(&value);
            }
        }
        self.in_default = false;
        match body.as_ref().and_then(|b| b.as_begin_node()) {
            Some(begin) => self.begin(&begin),
            None => self.statements(body.and_then(|b| b.as_statements_node())),
        }
        self.rescue = rescue;
        self.in_def = false;
        self.block_param = None;
    }

    fn block_method(&mut self, block: &BlockNode<'_>) {
        let node = block.as_node();
        if let Some(p) = block.parameters() {
            let Some(p) = p.as_block_parameters_node() else {
                let msg =
                    "numbered and `it` parameters are not supported in a `define_method` block yet";
                return self.error(&node, msg);
            };
            if p.locals().iter().next().is_some() || !only_required(&p) {
                let msg = "only required parameters are supported in a `define_method` block yet";
                return self.error(&node, msg);
            }
        }
        let mut yields = Yields(None);
        let mut outer = OuterLocals { depth: 0, at: None };
        if let Some(body) = block.body() {
            yields.visit(&body);
            outer.visit(&body);
        }
        if let Some(at) = yields.0 {
            return self.error_at(&at, "`yield` in a `define_method` block is not supported");
        }
        if let Some(at) = outer.at {
            let msg = "a `define_method` block cannot use the surrounding locals yet";
            return self.error_at(&at, msg);
        }
        let body = block.body();
        if let Some(b) = body
            .as_ref()
            .filter(|b| b.as_statements_node().is_none() && b.as_begin_node().is_none())
        {
            return self.error(b, format!("unsupported syntax: {}", kind(b)));
        }
        self.in_def = true;
        let jump = std::mem::replace(&mut self.jump, Jump::Method);
        let rescue = std::mem::take(&mut self.rescue);
        match body.as_ref().and_then(|b| b.as_begin_node()) {
            Some(begin) => self.begin(&begin),
            None => self.statements(body.and_then(|b| b.as_statements_node())),
        }
        self.rescue = rescue;
        self.jump = jump;
        self.in_def = false;
    }

    fn is_block_param(&self, name: &[u8]) -> bool {
        self.block_param == Some(name)
    }

    // Not a value: the block of an inlined method exists only at its calls,
    // so it can be called or passed on but not kept.
    fn use_block_param(&mut self, node: &Node<'_>) {
        if self.lambdas > 0 {
            self.error(node, "a lambda cannot use the method's block");
        } else if self.in_default {
            self.error(
                node,
                "the method's block in a default value is not supported",
            );
        }
    }

    // Not `return`, `next` or `break` as an expression: its value would feed
    // one that never completes.
    fn stmt(&mut self, node: &Node<'_>) {
        let (word, args) = if let Some(ret) = node.as_return_node() {
            if !self.in_def && self.lambdas == 0 {
                return self.error(node, "`return` outside a method is not supported");
            }
            ("return", ret.arguments())
        } else if let Some(n) = node.as_next_node() {
            ("next", n.arguments())
        } else if let Some(b) = node.as_break_node() {
            ("break", b.arguments())
        } else {
            return self.expr(node);
        };
        if word != "return" && self.jump == Jump::Lambda {
            let msg = format!("`{word}` in a lambda is not supported yet; use `return`");
            return self.error(node, msg);
        }
        if word != "return" && self.jump == Jump::Method {
            let msg =
                format!("`{word}` in a `define_method` block is not supported yet; use `return`");
            return self.error(node, msg);
        }
        let args = args.map(|a| a.arguments());
        let mut args = args.iter().flat_map(NodeList::iter);
        match (args.next(), args.next()) {
            (None, _) => {}
            (Some(arg), None) if arg.as_splat_node().is_none() => self.expr(&arg),
            // Not for `next` or `break` yet: only a method returns several values.
            (Some(first), Some(second)) if word == "return" => {
                for arg in [first, second].into_iter().chain(args) {
                    match arg.as_splat_node() {
                        Some(_) => {
                            return self.error(&arg, "a splat in `return` is not supported yet");
                        }
                        None => self.expr(&arg),
                    }
                }
            }
            _ => self.error(node, format!("`{word}` takes at most one value")),
        }
    }

    fn statements(&mut self, stmts: Option<StatementsNode<'_>>) {
        for n in stmts.iter().flat_map(|s| s.body().iter()) {
            self.stmt(&n);
        }
    }

    // Not every pattern yet: no find pattern, `Const(...)` or `**rest`.
    fn pattern(&mut self, node: &Node<'_>) {
        if node.as_local_variable_target_node().is_some() || node.as_constant_read_node().is_some()
        {
        } else if let Some(n) = node.as_capture_pattern_node() {
            self.pattern(&n.value());
        } else if let Some(n) = node.as_alternation_pattern_node() {
            self.pattern(&n.left());
            self.pattern(&n.right());
        } else if let Some(n) = node.as_pinned_variable_node() {
            self.expr(&n.variable());
        } else if let Some(n) = node.as_pinned_expression_node() {
            self.expr(&n.expression());
        } else if let Some(n) = node.as_array_pattern_node() {
            if let Some(c) = n.constant() {
                return self.error(&c, "`Const[...]` patterns are not supported yet");
            }
            for p in n.requireds().iter().chain(n.posts().iter()) {
                self.pattern(&p);
            }
            match n.rest() {
                Some(r) if r.as_splat_node().is_some() => {}
                Some(r) => self.error(
                    &r,
                    "a trailing comma in an array pattern is not supported yet",
                ),
                None => {}
            }
        } else if let Some(n) = node.as_hash_pattern_node() {
            if let Some(c) = n.constant() {
                return self.error(&c, "`Const(...)` patterns are not supported yet");
            }
            for e in &n.elements() {
                let Some(assoc) = e.as_assoc_node() else {
                    return self.error(&e, "this hash pattern is not supported yet");
                };
                if assoc.key().as_symbol_node().is_none() {
                    return self.error(&assoc.key(), "hash pattern keys must be symbols");
                }
                if assoc.value().as_implicit_node().is_none() {
                    self.pattern(&assoc.value());
                }
            }
            match n.rest() {
                Some(r) if r.as_no_keywords_parameter_node().is_some() => {}
                Some(r) => self.error(&r, "`**rest` in a hash pattern is not supported yet"),
                None => {}
            }
        } else if node.as_find_pattern_node().is_some() {
            self.error(node, "find patterns are not supported yet")
        } else if node.as_integer_node().is_some()
            || node.as_float_node().is_some()
            || node.as_string_node().is_some()
            || node.as_symbol_node().is_some()
            || node.as_nil_node().is_some()
            || node.as_true_node().is_some()
            || node.as_false_node().is_some()
            || node.as_range_node().is_some()
        {
            self.expr(node);
        } else {
            self.error(node, "this pattern is not supported yet")
        }
    }

    fn expr(&mut self, node: &Node<'_>) {
        if let Some(d) = node.as_defined_node() {
            if constant_path(&d.value()).is_none() {
                self.error(
                    node,
                    "`defined?` of anything but a constant is not supported yet",
                );
            }
            return;
        }
        if node.as_constant_path_node().is_some()
            && (process_clock(node).is_some() || math_const(node).is_some())
        {
            return;
        }
        if node.as_integer_node().is_some()
            || node.as_true_node().is_some()
            || node.as_false_node().is_some()
            || node.as_nil_node().is_some()
            || node.as_float_node().is_some()
        {
        } else if let Some(r) = node.as_local_variable_read_node() {
            if self.is_block_param(r.name().as_slice()) {
                let msg = format!(
                    "`{}` is the method's block; only calling it and passing it with `&` are supported yet",
                    String::from_utf8_lossy(r.name().as_slice())
                );
                self.error(node, msg);
            }
        } else if let Some(string) = node.as_string_node() {
            if std::str::from_utf8(string.unescaped()).is_err() {
                self.error(node, "string literal must be valid UTF-8");
            }
        } else if let Some(sym) = node.as_symbol_node() {
            if std::str::from_utf8(sym.unescaped()).is_err() {
                self.error(node, "symbol literal must be valid UTF-8");
            }
        } else if let Some(string) = node.as_interpolated_string_node() {
            for part in &string.parts() {
                match part.as_embedded_statements_node() {
                    Some(e) => match e.statements().map(|s| s.body()) {
                        None => {}
                        Some(body) if body.len() == 1 => self.expr(&body.first().expect("one")),
                        _ => self.error(&part, "interpolation must hold exactly one expression"),
                    },
                    None => self.expr(&part),
                }
            }
        } else if let Some(array) = node.as_array_node() {
            let lone = array.elements().len() == 1
                && array
                    .elements()
                    .iter()
                    .all(|e| e.as_splat_node().is_some_and(|s| s.expression().is_some()));
            if array.is_contains_splat() && !lone {
                return self.error(
                    node,
                    "a splat in an array literal must be its only element yet",
                );
            }
            for e in &array.elements() {
                match e.as_splat_node().and_then(|s| s.expression()) {
                    Some(inner) => self.expr(&inner),
                    None => self.expr(&e),
                }
            }
        } else if let Some(hash) = node.as_hash_node() {
            for e in &hash.elements() {
                let Some(assoc) = e.as_assoc_node() else {
                    self.error(&e, "splats in hash literals are not supported yet");
                    continue;
                };
                self.expr(&assoc.key());
                self.expr(&assoc_value(&assoc));
            }
        } else if let Some(lambda) = node.as_lambda_node() {
            self.lambda(node, &lambda);
        } else if let Some(range) = node.as_range_node() {
            match (range.left(), range.right()) {
                (Some(l), Some(r)) => {
                    self.expr(&l);
                    self.expr(&r);
                }
                _ => self.error(node, "beginless and endless ranges are not supported yet"),
            }
        } else if let Some(paren) = node.as_parentheses_node() {
            match paren.body().and_then(|b| b.as_statements_node()) {
                Some(stmts) if stmts.body().len() > 1 => {
                    for s in stmts.body().iter() {
                        self.expr(&s);
                    }
                }
                _ => match inner(&paren) {
                    Some(inner) => self.expr(&inner),
                    None => self.error(node, "empty parentheses are not supported yet"),
                },
            }
        } else if let Some(w) = node.as_local_variable_write_node() {
            if self.is_block_param(w.name().as_slice()) {
                return self.error(node, "assigning the method's block is not supported");
            }
            self.expr(&w.value());
        } else if let Some(w) = node.as_multi_write_node() {
            self.targets(w.lefts(), w.rest(), w.rights());
            self.expr(&w.value());
        } else if let Some(w) = node.as_local_variable_operator_write_node() {
            if self.is_block_param(w.name().as_slice()) {
                return self.error(node, "assigning the method's block is not supported");
            }
            self.operator_write(node, w.binary_operator().as_slice(), &w.value());
        } else if let Some(w) = node.as_index_operator_write_node() {
            let index = IndexWrite {
                receiver: w.receiver(),
                args: w.arguments(),
                block: w.block(),
                safe: w.is_safe_navigation(),
            };
            if self.index_write(node, index) {
                self.operator_write(node, w.binary_operator().as_slice(), &w.value());
            }
        } else if let Some(w) = node.as_index_or_write_node() {
            let index = IndexWrite {
                receiver: w.receiver(),
                args: w.arguments(),
                block: w.block(),
                safe: w.is_safe_navigation(),
            };
            if self.index_write(node, index) {
                self.expr(&w.value());
            }
        } else if let Some(w) = node.as_call_operator_write_node() {
            match w.receiver() {
                Some(r) if !w.is_safe_navigation() => self.expr(&r),
                _ => return self.error(node, "`.x op=` needs a receiver and no `&.` yet"),
            }
            self.operator_write(node, w.binary_operator().as_slice(), &w.value());
        } else if let Some(w) = node.as_instance_variable_or_write_node() {
            if self.in_method(node, IVAR_OUTSIDE) {
                self.expr(&w.value());
            }
        } else if node.as_instance_variable_read_node().is_some() {
            self.in_method(node, IVAR_OUTSIDE);
        } else if let Some(w) = node.as_instance_variable_write_node() {
            if self.in_method(node, IVAR_OUTSIDE) {
                self.expr(&w.value());
            }
        } else if let Some(w) = node.as_instance_variable_operator_write_node() {
            if self.in_method(node, IVAR_OUTSIDE) {
                self.operator_write(node, w.binary_operator().as_slice(), &w.value());
            }
        } else if node.as_self_node().is_some() {
            self.in_method(node, "`self` is only supported in a class's methods");
        } else if let Some(n) = node.as_and_node() {
            self.expr(&n.left());
            self.expr(&n.right());
        } else if let Some(n) = node.as_or_node() {
            self.expr(&n.left());
            self.expr(&n.right());
        } else if let Some(n) = node.as_if_node() {
            self.expr(&n.predicate());
            self.statements(n.statements());
            if let Some(s) = n.subsequent() {
                match s.as_else_node() {
                    Some(e) => self.statements(e.statements()),
                    None => self.expr(&s),
                }
            }
        } else if let Some(n) = node.as_case_node() {
            if let Some(p) = n.predicate() {
                self.expr(&p);
            }
            for w in &n.conditions() {
                let w = w.as_when_node().expect("a `case` holds `when`s");
                for c in &w.conditions() {
                    if c.as_splat_node().is_some() {
                        self.error(&c, "splats in `when` are not supported yet");
                    } else if c.as_constant_read_node().is_some() && n.predicate().is_some() {
                        // Not a constant read: the checker takes a class name
                        // here as a class test, wherever the `case` is.
                    } else {
                        self.expr(&c);
                    }
                }
                self.statements(w.statements());
            }
            self.statements(n.else_clause().and_then(|e| e.statements()));
        } else if let Some(n) = node.as_case_match_node() {
            if let Some(p) = n.predicate() {
                self.expr(&p);
            }
            for arm in &n.conditions() {
                let arm = arm.as_in_node().expect("a `case` holds `in`s");
                let (pattern, guard) = guarded(arm.pattern());
                self.pattern(&pattern);
                if let Some((g, _)) = guard {
                    self.expr(&g);
                }
                self.statements(arm.statements());
            }
            self.statements(n.else_clause().and_then(|e| e.statements()));
        } else if let Some(n) = node.as_match_required_node() {
            self.expr(&n.value());
            self.pattern(&n.pattern());
        } else if let Some(n) = node.as_match_predicate_node() {
            self.expr(&n.value());
            self.pattern(&n.pattern());
        } else if let Some(n) = node.as_unless_node() {
            self.expr(&n.predicate());
            self.statements(n.statements());
            self.statements(n.else_clause().and_then(|e| e.statements()));
        } else if let Some(n) = node.as_while_node() {
            self.loop_(&n.predicate(), n.statements());
        } else if let Some(n) = node.as_until_node() {
            self.loop_(&n.predicate(), n.statements());
        } else if let Some(begin) = node.as_begin_node() {
            self.begin(&begin);
        } else if let Some(n) = node.as_rescue_modifier_node() {
            self.expr(&n.expression());
            self.expr(&n.rescue_expression());
        } else if node.as_global_variable_read_node().is_some() {
        } else if let Some(w) = node.as_global_variable_write_node() {
            self.expr(&w.value());
        } else if node.as_global_variable_operator_write_node().is_some()
            || node.as_global_variable_or_write_node().is_some()
            || node.as_global_variable_and_write_node().is_some()
        {
            self.error(
                node,
                "assigning a global with an operator is not supported yet",
            );
        } else if node.as_retry_node().is_some() {
            if !self.rescue {
                self.error(node, "`retry` is only supported in a `rescue` clause");
            }
        } else if let Some(call) = node.as_call_node() {
            self.call(node, &call);
        } else if let Some(y) = node.as_yield_node() {
            if !self.in_def {
                return self.error(node, "`yield` outside a method is not supported");
            }
            if self.lambdas > 0 {
                return self.error(node, "`yield` in a lambda is not supported");
            }
            if self.in_default {
                return self.error(node, "`yield` in a default value is not supported");
            }
            let args = y.arguments();
            let positional = args.as_ref().is_none_or(|a| {
                !a.is_contains_splat() && !a.is_contains_keywords() && !a.is_contains_forwarding()
            });
            if !positional {
                return self.error(node, "`yield` takes only positional arguments");
            }
            for a in args.iter().flat_map(|a| a.arguments().iter()) {
                self.expr(&a);
            }
        } else if node.as_super_node().is_some() || node.as_forwarding_super_node().is_some() {
            self.super_(node);
        } else if node.as_def_node().is_some() {
            self.error(
                node,
                "`def` is only supported at the top level or in a class or module body",
            );
        } else if node.as_class_node().is_some() {
            self.error(
                node,
                "`class` is only supported at the top level or in a class or module body",
            );
        } else if node.as_module_node().is_some() {
            self.error(
                node,
                "`module` is only supported at the top level or in a class or module body",
            );
        } else if node.as_constant_path_node().is_some() && constant_path(node).is_none() {
            self.error(node, "only constant names are supported around `::` yet");
        } else if node.as_constant_read_node().is_some() || node.as_constant_path_node().is_some() {
            // Not in a lambda or class body: a constant lives with the top-level
            // locals, and a method reads only a literal one, as an immediate.
            if self.lambdas > 0 || self.in_class && !self.in_def {
                self.error(node, "constants can only be read in top-level code yet");
            }
        } else if node.as_constant_write_node().is_some() {
            self.error(
                node,
                "constants can only be assigned by a top-level statement yet",
            );
        } else {
            self.error(node, format!("unsupported syntax: {}", kind(node)));
        }
    }

    fn targets(&mut self, lefts: NodeList<'_>, rest: Option<Node<'_>>, rights: NodeList<'_>) {
        for t in &lefts {
            self.target(&t);
        }
        if let Some(r) = rest.as_ref().and_then(|r| r.as_splat_node()) {
            if let Some(e) = r.expression() {
                self.target(&e);
            }
        }
        for t in &rights {
            self.target(&t);
        }
    }

    fn target(&mut self, node: &Node<'_>) {
        if let Some(t) = node.as_local_variable_target_node() {
            if self.is_block_param(t.name().as_slice()) {
                self.error(node, "assigning the method's block is not supported");
            }
        } else if node.as_instance_variable_target_node().is_some() {
            self.in_method(node, IVAR_OUTSIDE);
        } else if let Some(t) = node.as_multi_target_node() {
            self.targets(t.lefts(), t.rest(), t.rights());
        } else if let Some(t) = node.as_index_target_node() {
            let args = t.arguments().map(|a| a.arguments());
            let one = args.as_ref().is_some_and(|a| a.len() == 1)
                && args.iter().flat_map(NodeList::iter).all(|a| {
                    a.as_splat_node().is_none()
                        && a.as_keyword_hash_node().is_none()
                        && a.as_block_argument_node().is_none()
                });
            if t.block().is_some() || !one {
                return self.error(
                    node,
                    "`[]=` in a multiple assignment takes exactly one index",
                );
            }
            self.expr(&t.receiver());
            for a in args.iter().flat_map(NodeList::iter) {
                self.expr(&a);
            }
        } else if let Some(t) = node.as_call_target_node() {
            if t.is_safe_navigation() {
                return self.error(node, "`&.` in a multiple assignment is not supported");
            }
            self.expr(&t.receiver());
        } else if node.as_constant_target_node().is_some() {
            if !(self.in_body_code && !self.in_def && self.lambdas == 0) {
                self.error(
                    node,
                    "constants in a multiple assignment are only supported in a class or module body yet",
                );
            }
        } else {
            self.error(node, format!("unsupported syntax: {}", kind(node)));
        }
    }

    fn outside_top_level(&self) -> bool {
        self.in_def || self.in_class || self.lambdas > 0
    }

    fn super_(&mut self, node: &Node<'_>) {
        if !self.in_method(node, "`super` is only supported in a class's methods") {
            return;
        }
        let (args, block) = match node.as_super_node() {
            Some(s) => (s.arguments(), s.block()),
            None => {
                let s = node.as_forwarding_super_node().expect("matched");
                (None, s.block().map(|b| b.as_node()))
            }
        };
        if block.is_some() {
            return self.error(node, "`super` with a block is not supported yet");
        }
        if self.lambdas > 0 {
            return self.error(node, "`super` in a lambda is not supported yet");
        }
        let plain = args
            .as_ref()
            .is_none_or(|a| !a.is_contains_splat() && !a.is_contains_forwarding());
        if !plain {
            return self.error(node, "`super` takes only positional and keyword arguments");
        }
        let all: SmallVec<[Node<'_>; 4]> = args.iter().flat_map(|a| a.arguments().iter()).collect();
        if let (_, Some(kw)) = split_args(&all) {
            if let Some(bad) = kw.elements().iter().find(|e| keyword_arg(e).is_none()) {
                return self.error(
                    &bad,
                    "only `name: value` keyword arguments are supported yet",
                );
            }
        }
        for a in flatten_args(all) {
            self.expr(&a);
        }
    }

    // Not at the top level: `main` has no declared instance variables.
    fn in_method(&mut self, node: &Node<'_>, message: &str) -> bool {
        let ok = self.in_class && self.in_def || self.in_body_code;
        if !ok {
            self.error(node, message);
        }
        ok
    }

    fn index_write(
        &mut self,
        node: &Node<'_>,
        IndexWrite {
            receiver,
            args,
            block,
            safe,
        }: IndexWrite<'_>,
    ) -> bool {
        let args = args.map(|a| a.arguments());
        let one = args.as_ref().is_some_and(|a| a.len() == 1)
            && args.iter().flat_map(NodeList::iter).all(|a| {
                a.as_splat_node().is_none()
                    && a.as_keyword_hash_node().is_none()
                    && a.as_block_argument_node().is_none()
            });
        if safe || block.is_some() || !one {
            self.error(node, "`[]` with an operator takes exactly one index");
            return false;
        }
        match receiver {
            Some(r) => self.expr(&r),
            None => {
                self.error(node, "`[]` needs a receiver");
                return false;
            }
        }
        for a in args.iter().flat_map(NodeList::iter) {
            self.expr(&a);
        }
        true
    }

    fn operator_write(&mut self, node: &Node<'_>, op: &[u8], value: &Node<'_>) {
        let op = String::from_utf8_lossy(op);
        if check::arity(&op) == Some((true, 1)) {
            self.expr(value);
        } else {
            self.error(node, format!("unsupported method call `{op}`"));
        }
    }

    fn loop_(&mut self, predicate: &Node<'_>, body: Option<StatementsNode<'_>>) {
        self.expr(predicate);
        let outer = std::mem::replace(&mut self.jump, Jump::Loop);
        self.statements(body);
        self.jump = outer;
    }

    fn begin(&mut self, begin: &ruby_prism::BeginNode<'_>) {
        self.statements(begin.statements());
        let mut clause = begin.rescue_clause();
        while let Some(r) = clause {
            for e in &r.exceptions() {
                if class_ref(&e).is_none() {
                    self.error(&e, "`rescue` takes only exception class names yet");
                }
            }
            if let Some(target) = r.reference() {
                let local = target.as_local_variable_target_node();
                match local {
                    Some(l) if self.is_block_param(l.name().as_slice()) => {
                        self.error(&target, "assigning the method's block is not supported");
                    }
                    Some(_) => {}
                    None => self.error(&target, "`rescue =>` takes only a local variable yet"),
                }
            }
            let outer = std::mem::replace(&mut self.rescue, true);
            self.statements(r.statements());
            self.rescue = outer;
            clause = r.subsequent();
        }
        self.statements(begin.else_clause().and_then(|e| e.statements()));
        self.statements(begin.ensure_clause().and_then(|e| e.statements()));
    }

    fn call(&mut self, node: &Node<'_>, call: &CallNode<'_>) {
        let name = String::from_utf8_lossy(call.name().as_slice());
        let at = call.message_loc().unwrap_or_else(|| node.location());
        if stream_write(call).is_some() || is_clock_gettime(call) {
            if call.block().is_some() {
                return self.error_at(&at, format!("`{name}` does not take a block"));
            }
            for a in call.arguments().iter().flat_map(|a| a.arguments().iter()) {
                self.expr(&a);
            }
            return;
        }
        // Not on any receiver: `ROM.load` is a user's method, only Kernel's loads code.
        if let Some(c) = forbidden_call(&name).filter(|&c| {
            c != Constraint::NoRuntimeLoading
                || call
                    .receiver()
                    .is_none_or(|r| constant_path(&r).is_some_and(|(_, p)| p == "Kernel"))
        }) {
            return self.error_at(&at, format!("{}: `{name}` is not allowed", c.code()));
        }
        if receiver_less(call) && matches!(&*name, "require_relative" | "require") {
            let msg =
                format!("`{name}` is only supported at the top of a file, with a string literal");
            return self.error_at(&at, msg);
        }
        let arguments = call.arguments();
        let args = arguments.as_ref().map(|a| a.arguments());
        let receiver = call.receiver();
        // Not any expression: the checker takes the method names from a
        // Symbol literal, or from the type of a local.
        if is_dynamic_dispatch(&name)
            && args.as_ref().and_then(NodeList::first).is_none_or(|a| {
                a.as_symbol_node().is_none() && a.as_local_variable_read_node().is_none()
            })
        {
            return self.error_at(
                &at,
                format!(
                    "{}: `{name}` needs a Symbol literal or a local as its first argument",
                    Constraint::StaticDispatchOnly.code()
                ),
            );
        }
        if is_dynamic_dispatch(&name) && call.block().is_some() {
            return self.error_at(&at, format!("`{name}` with a block is not supported yet"));
        }
        let class_receiver = class_call(call) || math_fn(call).is_some();
        let constant_receiver = receiver
            .as_ref()
            .is_some_and(|r| r.as_constant_read_node().is_some());
        // Not in a method: the checker tells a class from a literal constant.
        if constant_receiver
            && !class_receiver
            && (self.lambdas > 0 || self.in_class && !self.in_def)
        {
            return self.error_at(
                &at,
                "only `new` and `Math.sqrt` are supported on a class yet",
            );
        }
        // Not checked here: whether a call names a declared method, or the
        // arity of one with a receiver, is up to the checker, which has the
        // RBS and the receiver's type.
        let argc = match check::arity(&name) {
            Some((true, _)) if receiver.is_some() => None,
            // Not an error here: a user method of that name may take the call.
            Some((true, _)) if receiver.is_none() => None,
            Some((false, argc)) if receiver.is_none() => Some(argc),
            // Not Kernel's: an IO's `puts` and `print`, checked against the receiver.
            Some((false, _))
                if matches!(&*name, "puts" | "print")
                    && receiver
                        .as_ref()
                        .is_some_and(|r| r.as_self_node().is_none()) =>
            {
                None
            }
            Some((needs_receiver, _)) => {
                let need = if needs_receiver {
                    "needs"
                } else {
                    "cannot have"
                };
                return self.error_at(&at, format!("`{name}` {need} a receiver"));
            }
            None if receiver.is_none() => None,
            None if name == "+@" => {
                return self.error_at(&at, "unary `+` is only supported on integer literals");
            }
            None => None,
        };
        if call.is_safe_navigation() {
            return self.error_at(&at, "safe navigation `&.` is not supported");
        }
        let plain = arguments
            .as_ref()
            .is_none_or(|a| !a.is_contains_splat() && !a.is_contains_forwarding());
        if !plain {
            return self.error_at(
                &at,
                format!("`{name}` takes only positional and keyword arguments"),
            );
        }
        let trailing = arguments.as_ref().filter(|a| a.is_contains_keywords());
        let trailing = trailing.and_then(|a| a.arguments().iter().last());
        if let Some(kw) = trailing.and_then(|n| n.as_keyword_hash_node()) {
            if let Some(bad) = kw.elements().iter().find(|e| keyword_arg(e).is_none()) {
                return self.error(
                    &bad,
                    "only `name: value` keyword arguments are supported yet",
                );
            }
        }
        if let Some(argc) = argc.filter(|&n| n != args.as_ref().map_or(0, NodeList::len)) {
            let what = if argc == 1 {
                "exactly one argument"
            } else {
                "no arguments"
            };
            return self.error_at(&at, format!("`{name}` takes {what}"));
        }
        let blk = self.block_param;
        if blk.is_some_and(|b| block_call(call, b)) {
            self.use_block_param(node);
        } else if let Some(r) = receiver.as_ref().filter(|_| !class_receiver) {
            self.expr(r);
        }
        // Not an expression: the class of `is_a?` is a name, not a value.
        let class_arg = is_a_class(call).is_some();
        // Not an expression either: `raise Klass` names the class to build.
        let raised = is_raise(call);
        for (i, a) in arg_values(call).enumerate() {
            let named = raised && i == 0 && a.as_constant_read_node().is_some();
            if !class_arg && !named {
                self.expr(&a);
            }
        }
        let Some(block) = call.block() else {
            return;
        };
        if let Some(b) = block.as_block_node() {
            return self.block(&block, &b);
        }
        let pass = block
            .as_block_argument_node()
            .expect("a call's block is a literal or `&`");
        match pass.expression() {
            None => self.use_block_param(&block),
            Some(e) if e.as_symbol_node().is_some() => self.expr(&e),
            Some(e)
                if e.as_local_variable_read_node()
                    .is_some_and(|r| self.is_block_param(r.name().as_slice())) =>
            {
                self.use_block_param(&block)
            }
            Some(e) => self.expr(&e),
        }
    }

    fn block(&mut self, node: &Node<'_>, block: &BlockNode<'_>) {
        if let Some(p) = block
            .parameters()
            .filter(|p| p.as_numbered_parameters_node().is_none())
        {
            let Some(p) = p.as_block_parameters_node() else {
                return self.error(&p, "`it` is not supported yet");
            };
            if p.locals().iter().next().is_some() {
                return self.error(node, "block-local variables are not supported yet");
            }
            if !only_required(&p) {
                return self.error(node, "only required block parameters are supported yet");
            }
            if let Some(name) = required_params(block.parameters())
                .into_iter()
                .find(|n| self.is_block_param(n))
            {
                let msg = format!(
                    "the block parameter `{}` shadows the method's block",
                    String::from_utf8_lossy(name)
                );
                return self.error(node, msg);
            }
        }
        let outer = std::mem::replace(&mut self.jump, Jump::Loop);
        // Not in a block: its body may run as a closure, outside the `begin`.
        let rescue = std::mem::take(&mut self.rescue);
        self.body(block.body());
        self.rescue = rescue;
        self.jump = outer;
    }

    fn body(&mut self, body: Option<Node<'_>>) {
        match body {
            None => {}
            Some(b) => match (b.as_statements_node(), b.as_begin_node()) {
                (Some(s), _) => self.statements(Some(s)),
                (_, Some(begin)) => self.begin(&begin),
                _ => self.error(&b, format!("unsupported syntax: {}", kind(&b))),
            },
        }
    }

    fn lambda(&mut self, node: &Node<'_>, lambda: &ruby_prism::LambdaNode<'_>) {
        if let Some(p) = lambda.parameters() {
            let ok = p
                .as_block_parameters_node()
                .is_some_and(|p| p.locals().iter().next().is_none() && only_required(&p));
            if !ok {
                return self.error(node, "only required lambda parameters are supported yet");
            }
        }
        let shadows = lambda_params(lambda).iter().any(|n| self.is_block_param(n));
        let blk = if shadows {
            self.block_param.take()
        } else {
            None
        };
        self.lambdas += 1;
        let outer = std::mem::replace(&mut self.jump, Jump::Lambda);
        let rescue = std::mem::take(&mut self.rescue);
        self.body(lambda.body());
        self.rescue = rescue;
        self.jump = outer;
        self.lambdas -= 1;
        if shadows {
            self.block_param = blk;
        }
    }
}

fn only_required(p: &ruby_prism::BlockParametersNode<'_>) -> bool {
    p.parameters().is_none_or(|params| {
        params.optionals().iter().next().is_none()
            && params.rest().is_none()
            && params.posts().iter().next().is_none()
            && params.keywords().iter().next().is_none()
            && params.keyword_rest().is_none()
            && params.block().is_none()
            && params
                .requireds()
                .iter()
                .all(|r| r.as_required_parameter_node().is_some())
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    Required,
    Optional,
    Keyword,
}

pub struct Param<'pr> {
    pub name: &'pr [u8],
    pub kind: ParamKind,
    pub default: Option<Node<'pr>>,
}

// In the order Ruby binds them: required, optional, then keywords.
pub fn def_params<'pr>(def: &DefNode<'pr>) -> SmallVec<[Param<'pr>; 4]> {
    let mut out = SmallVec::new();
    let Some(p) = def.parameters() else {
        return out;
    };
    for r in &p.requireds() {
        let r = r.as_required_parameter_node().expect("validated parameter");
        out.push(Param {
            name: r.name().as_slice(),
            kind: ParamKind::Required,
            default: None,
        });
    }
    for o in &p.optionals() {
        let o = o
            .as_optional_parameter_node()
            .expect("an optional parameter");
        out.push(Param {
            name: o.name().as_slice(),
            kind: ParamKind::Optional,
            default: Some(o.value()),
        });
    }
    for k in &p.keywords() {
        let (name, default) = match (
            k.as_required_keyword_parameter_node(),
            k.as_optional_keyword_parameter_node(),
        ) {
            (Some(k), _) => (k.name().as_slice(), None),
            (_, Some(k)) => (k.name().as_slice(), Some(k.value())),
            _ => unreachable!("a keyword parameter"),
        };
        out.push(Param {
            name,
            kind: ParamKind::Keyword,
            default,
        });
    }
    out
}

// Splits a call's arguments into positionals and the `k: v` pairs Prism
// gathers into a trailing hash.
pub fn split_args<'a, 'pr>(
    args: &'a [Node<'pr>],
) -> (&'a [Node<'pr>], Option<KeywordHashNode<'pr>>) {
    match args.split_last() {
        Some((last, rest)) => match last.as_keyword_hash_node() {
            Some(kw) => (rest, Some(kw)),
            None => (args, None),
        },
        None => (args, None),
    }
}

// Not a lookup in the Env: `math_const` and `process_clock` read these by
// their written path, so `defined?` of them has none to ask.
pub fn core_constant(path: &str) -> bool {
    matches!(
        path,
        "Math::PI"
            | "Math::E"
            | "Process::CLOCK_REALTIME"
            | "Process::CLOCK_MONOTONIC"
            | "Process::CLOCK_PROCESS_CPUTIME_ID"
    )
}

// Not `"k": v` with escapes: the name is the key's source text, which
// `unescaped` would not match.
pub fn keyword_arg<'pr>(element: &Node<'pr>) -> Option<(&'pr [u8], Node<'pr>)> {
    let assoc = element.as_assoc_node()?;
    let key = assoc.key().as_symbol_node()?;
    let name = key.content_loc().as_slice();
    (name == key.unescaped()).then(|| (name, assoc_value(&assoc)))
}

// Not the implicit node itself: Prism wraps in it the read `x:` stands for,
// and it shares its location with the key.
pub fn assoc_value<'pr>(assoc: &ruby_prism::AssocNode<'pr>) -> Node<'pr> {
    let value = assoc.value();
    value.as_implicit_node().map_or(value, |i| i.value())
}

pub fn keyword_args<'pr>(kw: &KeywordHashNode<'pr>) -> SmallVec<[(&'pr [u8], Node<'pr>); 2]> {
    let pairs = kw
        .elements()
        .iter()
        .map(|e| keyword_arg(&e).expect("validated keyword"));
    pairs.collect()
}

pub fn guarded<'pr>(node: Node<'pr>) -> (Node<'pr>, Option<(Node<'pr>, bool)>) {
    let inner = |s: Option<StatementsNode<'pr>>| -> Node<'pr> {
        s.and_then(|s| s.body().iter().next())
            .expect("a guarded pattern")
    };
    if let Some(n) = node.as_if_node() {
        return (inner(n.statements()), Some((n.predicate(), false)));
    }
    if let Some(n) = node.as_unless_node() {
        return (inner(n.statements()), Some((n.predicate(), true)));
    }
    (node, None)
}

// The values a call passes, in the order they run: positionals, then keywords.
pub fn arg_values<'pr>(call: &CallNode<'pr>) -> impl Iterator<Item = Node<'pr>> {
    flatten_args(
        call.arguments()
            .into_iter()
            .flat_map(|a| a.arguments().iter()),
    )
}

pub fn flatten_args<'pr>(
    args: impl IntoIterator<Item = Node<'pr>>,
) -> impl Iterator<Item = Node<'pr>> {
    args.into_iter()
        .flat_map(|a| match a.as_keyword_hash_node() {
            Some(kw) => Values::Keywords(kw.elements().iter()),
            None => Values::One(Some(a)),
        })
}

enum Values<'pr, K> {
    One(Option<Node<'pr>>),
    Keywords(K),
}

impl<'pr, K: Iterator<Item = Node<'pr>>> Iterator for Values<'pr, K> {
    type Item = Node<'pr>;

    fn next(&mut self) -> Option<Node<'pr>> {
        match self {
            Values::One(n) => n.take(),
            Values::Keywords(k) => k
                .next()
                .map(|e| keyword_arg(&e).expect("validated keyword").1),
        }
    }
}

// The arguments of `super(...)` as written; `None` for a bare `super`,
// which passes the method's own parameters.
pub fn super_args<'pr>(node: &Node<'pr>) -> Option<SmallVec<[Node<'pr>; 4]>> {
    let s = node.as_super_node()?;
    Some(
        s.arguments()
            .iter()
            .flat_map(|a| a.arguments().iter())
            .collect(),
    )
}

pub fn block_params<'pr>(block: &BlockNode<'pr>) -> SmallVec<[&'pr [u8]; 2]> {
    required_params(block.parameters())
}

// Not a scope check: any local read, write or operator write of a name in
// the block counts, so a shadowing inner block only keeps a read it may skip.
// Not one walk per name: all of them are looked up in a single pass.
pub fn block_mentions_all(block: &BlockNode<'_>, names: &[&[u8]]) -> SmallVec<[bool; 4]> {
    struct Find<'a>(&'a [&'a [u8]], SmallVec<[bool; 4]>);
    impl Find<'_> {
        fn hit(&mut self, name: &[u8]) {
            for (n, seen) in self.0.iter().zip(self.1.iter_mut()) {
                *seen |= *n == name;
            }
        }
    }
    impl<'pr> Visit<'pr> for Find<'_> {
        fn visit_local_variable_read_node(&mut self, n: &ruby_prism::LocalVariableReadNode<'pr>) {
            self.hit(n.name().as_slice());
        }
        fn visit_local_variable_operator_write_node(
            &mut self,
            n: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
        ) {
            self.hit(n.name().as_slice());
            ruby_prism::visit_local_variable_operator_write_node(self, n);
        }
        fn visit_local_variable_or_write_node(
            &mut self,
            n: &ruby_prism::LocalVariableOrWriteNode<'pr>,
        ) {
            self.hit(n.name().as_slice());
            ruby_prism::visit_local_variable_or_write_node(self, n);
        }
        fn visit_local_variable_and_write_node(
            &mut self,
            n: &ruby_prism::LocalVariableAndWriteNode<'pr>,
        ) {
            self.hit(n.name().as_slice());
            ruby_prism::visit_local_variable_and_write_node(self, n);
        }
    }
    let mut f = Find(names, smallvec::smallvec![false; names.len()]);
    if let Some(body) = block_body(block) {
        f.visit(&body);
    }
    f.1
}

// Not every program: only one that calls `to_sym` needs the table, so the
// glue of the rest stays as it was.
pub fn symbol_names<'a, 'u: 'a>(
    units: impl Iterator<Item = &'a SourceUnit<'u>> + Clone,
) -> Vec<Box<[u8]>> {
    struct Find(rustc_hash::FxHashSet<Box<[u8]>>, bool);
    impl<'pr> Visit<'pr> for Find {
        fn visit_symbol_node(&mut self, node: &ruby_prism::SymbolNode<'pr>) {
            // Not only a call: `map(&:to_sym)` names the method as a symbol.
            self.1 |= matches!(node.unescaped(), b"to_sym" | b"intern");
            let name = node.unescaped();
            if !self.0.contains(name) {
                self.0.insert(name.into());
            }
        }
        fn visit_call_node(&mut self, node: &CallNode<'pr>) {
            self.1 |= matches!(node.name().as_slice(), b"to_sym" | b"intern");
            ruby_prism::visit_call_node(self, node);
        }
    }
    let mut find = Find(Default::default(), false);
    for unit in units {
        find.visit(&unit.ast.node());
    }
    if !find.1 {
        return Vec::new();
    }
    let mut names: Vec<Box<[u8]>> = find.0.into_iter().collect();
    names.sort_unstable();
    names
}

// Not every constant receiver: other calls on one call its value.
// Not per method: a raise anywhere may reach a `rescue` anywhere, so every
// unit pays for the checks once the program has one.
pub fn has_rescue(unit: &SourceUnit<'_>) -> bool {
    struct Find(bool);
    impl<'pr> Visit<'pr> for Find {
        fn visit_begin_node(&mut self, node: &ruby_prism::BeginNode<'pr>) {
            self.0 |= node.rescue_clause().is_some() || node.ensure_clause().is_some();
            ruby_prism::visit_begin_node(self, node);
        }
        fn visit_rescue_modifier_node(&mut self, _: &ruby_prism::RescueModifierNode<'pr>) {
            self.0 = true;
        }
    }
    let mut find = Find(false);
    find.visit(&unit.ast.node());
    find.0
}

// Whether a `retry` in `begin`'s own `rescue` clauses runs it again.
pub fn retries(begin: &ruby_prism::BeginNode<'_>) -> bool {
    struct Find(bool);
    impl<'pr> Visit<'pr> for Find {
        fn visit_retry_node(&mut self, _: &ruby_prism::RetryNode<'pr>) {
            self.0 = true;
        }
        // Not the clauses of a nested `begin`: its `retry` runs that one.
        fn visit_begin_node(&mut self, node: &ruby_prism::BeginNode<'pr>) {
            if let Some(s) = node.statements() {
                self.visit_statements_node(&s);
            }
            if let Some(e) = node.else_clause() {
                self.visit_else_node(&e);
            }
            if let Some(e) = node.ensure_clause() {
                self.visit_ensure_node(&e);
            }
        }
    }
    let mut find = Find(false);
    let mut clause = begin.rescue_clause();
    while let Some(r) = clause {
        if let Some(s) = r.statements() {
            find.visit_statements_node(&s);
        }
        clause = r.subsequent();
    }
    find.0
}

pub fn is_raise(call: &CallNode<'_>) -> bool {
    call.name().as_slice() == b"raise" && call.receiver().is_none() && call.block().is_none()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    // `exit`: raises SystemExit, so `ensure` runs.
    Raise,
    // `exit!`: ends the process at once.
    Now,
    Abort,
}

pub fn exit_call(call: &CallNode<'_>) -> Option<Exit> {
    let exit = match call.name().as_slice() {
        b"exit" => Exit::Raise,
        b"exit!" => Exit::Now,
        b"abort" => Exit::Abort,
        _ => return None,
    };
    (call.receiver().is_none() && call.block().is_none()).then_some(exit)
}

pub fn highlight_arg<'pr>(arg: &Node<'pr>) -> Option<Node<'pr>> {
    let hash = arg.as_keyword_hash_node()?;
    let mut elements = hash.elements().iter();
    let (name, value) = keyword_arg(&elements.next()?)?;
    (elements.next().is_none() && name == b"highlight").then_some(value)
}

pub fn file_call(call: &CallNode<'_>) -> Option<&'static str> {
    let receiver = call.receiver()?;
    if receiver.as_constant_read_node()?.name().as_slice() != b"File" {
        return None;
    }
    Some(match call.name().as_slice() {
        b"open" => "open",
        b"new" => "new",
        b"delete" => "delete",
        b"binread" => "binread",
        b"binwrite" => "binwrite",
        b"readable?" => "readable?",
        b"basename" => "basename",
        b"expand_path" => "expand_path",
        _ => return None,
    })
}

// Not `Fiber.new` without its block: the block is what the fiber runs.
pub fn fiber_call(call: &CallNode<'_>) -> Option<&'static str> {
    let receiver = call.receiver()?;
    if receiver.as_constant_read_node()?.name().as_slice() != b"Fiber" {
        return None;
    }
    Some(match call.name().as_slice() {
        b"new" => "new",
        b"yield" => "yield",
        _ => return None,
    })
}

pub fn class_call(call: &CallNode<'_>) -> bool {
    call.name().as_slice() == b"new" && call.receiver().is_some_and(|r| is_constant_ref(&r))
}

pub fn is_constant_ref(node: &Node<'_>) -> bool {
    node.as_constant_read_node().is_some()
        || (node.as_constant_path_node().is_some() && constant_path(node).is_some())
}

pub enum Method<'pr> {
    Def(DefNode<'pr>),
    Block(CallNode<'pr>, BlockNode<'pr>),
}

impl<'pr> Method<'pr> {
    pub fn of(node: &Node<'pr>) -> Option<Self> {
        if let Some(def) = node.as_def_node() {
            return Some(Method::Def(def));
        }
        let call = node.as_call_node()?;
        if call.name().as_slice() != b"define_method" || call.receiver().is_some() {
            return None;
        }
        let block = call.block()?.as_block_node()?;
        let args = call.arguments()?.arguments();
        let (Some(name), 1) = (args.first(), args.len()) else {
            return None;
        };
        // Not `unescaped`: it borrows the node, and a quoted name is rare.
        let sym = name.as_symbol_node()?;
        let raw = sym.content_loc();
        (raw.as_slice() == sym.unescaped()).then_some(Method::Block(call, block))
    }

    pub fn is_singleton(&self, scope: Scope) -> bool {
        self.singleton() || scope == Scope::ModuleFunction
    }

    pub fn name(&self) -> &'pr [u8] {
        match self {
            Method::Def(d) => d.name().as_slice(),
            Method::Block(call, _) => {
                let args = call.arguments().expect("checked in `of`").arguments();
                let sym = args.first().expect("checked in `of`");
                let sym = sym.as_symbol_node().expect("checked in `of`");
                sym.content_loc().as_slice()
            }
        }
    }

    pub fn node(&self) -> Node<'pr> {
        match self {
            Method::Def(d) => d.as_node(),
            Method::Block(call, _) => call.as_node(),
        }
    }

    pub fn singleton(&self) -> bool {
        matches!(self, Method::Def(d) if d.receiver().is_some())
    }

    pub fn params(&self) -> SmallVec<[Param<'pr>; 4]> {
        match self {
            Method::Def(d) => def_params(d),
            Method::Block(_, b) => (block_params(b).into_iter())
                .map(|name| Param {
                    name,
                    kind: ParamKind::Required,
                    default: None,
                })
                .collect(),
        }
    }

    pub fn parameters(&self) -> Option<Node<'pr>> {
        match self {
            Method::Def(d) => d.parameters().map(|p| p.as_node()),
            Method::Block(_, b) => b.parameters(),
        }
    }

    pub fn body(&self) -> Option<Node<'pr>> {
        match self {
            Method::Def(d) => d.body(),
            Method::Block(_, b) => b.body(),
        }
    }

    // Not a block's: `&blk` in a `define_method` block is not supported.
    pub fn block_param(&self) -> Option<&'pr [u8]> {
        match self {
            Method::Def(d) => block_param(d),
            Method::Block(..) => None,
        }
    }
}

struct OuterLocals<'pr> {
    depth: u32,
    at: Option<Location<'pr>>,
}

impl OuterLocals<'_> {
    fn check<'pr>(at: &mut Option<Location<'pr>>, depth: u32, own: u32, loc: Location<'pr>) {
        if depth > own {
            at.get_or_insert(loc);
        }
    }
}

impl<'pr> Visit<'pr> for OuterLocals<'pr> {
    fn visit_block_node(&mut self, node: &BlockNode<'pr>) {
        self.depth += 1;
        ruby_prism::visit_block_node(self, node);
        self.depth -= 1;
    }

    fn visit_lambda_node(&mut self, node: &ruby_prism::LambdaNode<'pr>) {
        self.depth += 1;
        ruby_prism::visit_lambda_node(self, node);
        self.depth -= 1;
    }

    fn visit_local_variable_read_node(&mut self, n: &ruby_prism::LocalVariableReadNode<'pr>) {
        Self::check(&mut self.at, n.depth(), self.depth, n.location());
    }

    fn visit_local_variable_write_node(&mut self, n: &ruby_prism::LocalVariableWriteNode<'pr>) {
        Self::check(&mut self.at, n.depth(), self.depth, n.location());
        ruby_prism::visit_local_variable_write_node(self, n);
    }

    fn visit_local_variable_target_node(&mut self, n: &ruby_prism::LocalVariableTargetNode<'pr>) {
        Self::check(&mut self.at, n.depth(), self.depth, n.location());
    }

    fn visit_local_variable_and_write_node(
        &mut self,
        n: &ruby_prism::LocalVariableAndWriteNode<'pr>,
    ) {
        Self::check(&mut self.at, n.depth(), self.depth, n.location());
        ruby_prism::visit_local_variable_and_write_node(self, n);
    }

    fn visit_local_variable_or_write_node(
        &mut self,
        n: &ruby_prism::LocalVariableOrWriteNode<'pr>,
    ) {
        Self::check(&mut self.at, n.depth(), self.depth, n.location());
        ruby_prism::visit_local_variable_or_write_node(self, n);
    }

    fn visit_local_variable_operator_write_node(
        &mut self,
        n: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
    ) {
        Self::check(&mut self.at, n.depth(), self.depth, n.location());
        ruby_prism::visit_local_variable_operator_write_node(self, n);
    }
}

struct Yields<'pr>(Option<Location<'pr>>);

impl<'pr> Visit<'pr> for Yields<'pr> {
    fn visit_yield_node(&mut self, node: &ruby_prism::YieldNode<'pr>) {
        self.0.get_or_insert(node.location());
    }
}

// `&` for an anonymous block parameter.
pub fn block_param<'pr>(def: &DefNode<'pr>) -> Option<&'pr [u8]> {
    let b = def.parameters()?.block()?.as_block_parameter_node()?;
    Some(b.name().map_or(b"&", |n| n.as_slice()))
}

// `blk.call(...)`, `blk.(...)`, `blk.yield(...)` or `blk[...]` on the
// method's block parameter `blk`.
pub fn block_call(call: &CallNode<'_>, blk: &[u8]) -> bool {
    call.block().is_none()
        && matches!(call.name().as_slice(), b"call" | b"yield" | b"[]")
        && call
            .receiver()
            .and_then(|r| r.as_local_variable_read_node())
            .is_some_and(|r| r.name().as_slice() == blk)
}

// What a call passes as its block.
pub enum BlockPass<'pr> {
    Literal(BlockNode<'pr>),
    // The method's own block, passed on with `&blk` or `&`.
    Outer,
    // `&:name`: calls `name` on the yielded value.
    Symbol(Node<'pr>),
    // `&f` for a Proc `f`.
    Proc(Node<'pr>),
}

pub fn block_pass<'pr>(call: &CallNode<'pr>, blk: Option<&[u8]>) -> Option<BlockPass<'pr>> {
    let block = call.block()?;
    if let Some(b) = block.as_block_node() {
        return Some(BlockPass::Literal(b));
    }
    let pass = block.as_block_argument_node()?;
    Some(match pass.expression() {
        None => BlockPass::Outer,
        Some(e) if e.as_symbol_node().is_some() => BlockPass::Symbol(e),
        Some(e)
            if blk.is_some()
                && e.as_local_variable_read_node()
                    .is_some_and(|r| Some(r.name().as_slice()) == blk) =>
        {
            BlockPass::Outer
        }
        Some(e) => BlockPass::Proc(e),
    })
}

pub fn lambda_params<'pr>(lambda: &ruby_prism::LambdaNode<'pr>) -> SmallVec<[&'pr [u8]; 2]> {
    required_params(lambda.parameters())
}

static NUMBERED: [&[u8]; 9] = [
    b"_1", b"_2", b"_3", b"_4", b"_5", b"_6", b"_7", b"_8", b"_9",
];

fn required_params<'pr>(params: Option<Node<'pr>>) -> SmallVec<[&'pr [u8]; 2]> {
    if let Some(n) = params
        .as_ref()
        .and_then(|p| p.as_numbered_parameters_node())
    {
        return NUMBERED[..usize::from(n.maximum())]
            .iter()
            .copied()
            .collect();
    }
    let params = params.and_then(|p| p.as_block_parameters_node());
    let params = params.and_then(|p| p.parameters());
    params
        .iter()
        .flat_map(|p| p.requireds().iter())
        .map(|r| {
            r.as_required_parameter_node()
                .expect("validated block parameter")
                .name()
                .as_slice()
        })
        .collect()
}

// Not `arguments()` of each node: Prism gives `return`, `next` and `break`
// unrelated types with the same shape.
pub fn jump_value<'pr>(node: &Node<'pr>) -> Option<Node<'pr>> {
    let args = if let Some(r) = node.as_return_node() {
        r.arguments()
    } else if let Some(n) = node.as_next_node() {
        n.arguments()
    } else {
        node.as_break_node()?.arguments()
    };
    args.and_then(|a| a.arguments().first())
}

// A `do ... rescue ... end` body is a `begin`.
pub fn block_body<'pr>(block: &BlockNode<'pr>) -> Option<Node<'pr>> {
    block.body()
}

pub fn last<'pr>(paren: &ruby_prism::ParenthesesNode<'pr>) -> Option<Node<'pr>> {
    let body = paren.body()?;
    match body.as_statements_node() {
        Some(stmts) => stmts.body().iter().last(),
        None => Some(body),
    }
}

pub fn inner<'pr>(paren: &ruby_prism::ParenthesesNode<'pr>) -> Option<Node<'pr>> {
    let body = paren.body()?;
    let Some(stmts) = body.as_statements_node() else {
        return Some(body);
    };
    let list = stmts.body();
    if list.len() == 1 { list.first() } else { None }
}

pub struct Targets<'pr> {
    pub lefts: SmallVec<[Node<'pr>; 4]>,
    pub rest: Option<(Node<'pr>, Option<Node<'pr>>)>,
    pub rights: SmallVec<[Node<'pr>; 2]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Left(usize),
    Rest,
    Right(usize),
    Drop,
}

impl<'pr> Targets<'pr> {
    fn new(lefts: NodeList<'pr>, rest: Option<Node<'pr>>, rights: NodeList<'pr>) -> Self {
        let rest = rest.and_then(|r| {
            let splat = r.as_splat_node()?;
            Some((r, splat.expression()))
        });
        Targets {
            lefts: lefts.iter().collect(),
            rest,
            rights: rights.iter().collect(),
        }
    }

    pub fn of_write(w: &ruby_prism::MultiWriteNode<'pr>) -> Self {
        Targets::new(w.lefts(), w.rest(), w.rights())
    }

    pub fn nested(node: &Node<'pr>) -> Option<Self> {
        let t = node.as_multi_target_node()?;
        Some(Targets::new(t.lefts(), t.rest(), t.rights()))
    }

    pub fn slot(&self, i: usize, n: usize) -> Slot {
        let (l, r) = (self.lefts.len(), self.rights.len());
        if i < l {
            return Slot::Left(i);
        }
        if self.rest.is_none() {
            return Slot::Drop;
        }
        let k = n.saturating_sub(l + r);
        if i < l + k {
            Slot::Rest
        } else {
            Slot::Right(i - l - k)
        }
    }
}

pub fn literal_list<'pr>(node: &Node<'pr>) -> Option<ruby_prism::ArrayNode<'pr>> {
    node.as_array_node().filter(|a| !a.is_contains_splat())
}

pub fn negated<'pr>(node: &Node<'pr>) -> Option<Node<'pr>> {
    let call = node.as_call_node()?;
    let plain = call.arguments().is_none() && call.block().is_none();
    (plain && call.name().as_slice() == b"!").then(|| call.receiver())?
}

pub fn is_a_class(call: &CallNode<'_>) -> Option<String> {
    if !matches!(call.name().as_slice(), b"is_a?" | b"kind_of?") || call.block().is_some() {
        return None;
    }
    let args = call.arguments()?.arguments();
    match args.len() {
        1 => written_constant(&args.first()?),
        _ => None,
    }
}

pub fn integer_decimal(node: &IntegerNode<'_>) -> String {
    let value = node.value();
    let (negative, digits) = value.to_u32_digits();
    let mut digits = digits.to_vec();
    let mut chunks = Vec::new();
    while digits.iter().any(|&d| d != 0) {
        let mut rem = 0u64;
        for d in digits.iter_mut().rev() {
            let cur = (rem << 32) | u64::from(*d);
            *d = (cur / 1_000_000_000) as u32;
            rem = cur % 1_000_000_000;
        }
        chunks.push(rem);
    }
    let mut out = String::from(if negative { "-" } else { "" });
    match chunks.split_last() {
        None => out.push('0'),
        Some((top, rest)) => {
            out.push_str(&top.to_string());
            for c in rest.iter().rev() {
                out.push_str(&format!("{c:09}"));
            }
        }
    }
    out
}

pub fn integer_value(node: &IntegerNode<'_>) -> Option<i64> {
    let value = node.value();
    let (negative, digits) = value.to_u32_digits();
    if digits.len() > 2 {
        return None;
    }
    let magnitude = digits
        .iter()
        .rev()
        .fold(0i128, |acc, &d| (acc << 32) | i128::from(d));
    i64::try_from(if negative { -magnitude } else { magnitude }).ok()
}

struct LeadingIdent(String);

impl fmt::Write for LeadingIdent {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            if !c.is_ascii_alphanumeric() {
                return Err(fmt::Error);
            }
            self.0.push(c);
        }
        Ok(())
    }
}

// Not a ruby-prism API: it has none for the node type name, so read it off the
// front of Debug and abort there, because Debug would walk the whole subtree.
fn kind(node: &Node<'_>) -> String {
    let mut ident = LeadingIdent(String::new());
    let _ = write!(ident, "{node:?}");
    ident.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Constraint {
    FixedClassStructure,
    NoStringEval,
    NoRuntimeMethodDefinition,
    StaticDispatchOnly,
    NoRuntimeLoading,
    ReadOnlyReflection,
}

impl Constraint {
    pub fn code(self) -> &'static str {
        match self {
            Constraint::FixedClassStructure => "C1",
            Constraint::NoStringEval => "C2",
            Constraint::NoRuntimeMethodDefinition => "C3",
            Constraint::StaticDispatchOnly => "C4",
            Constraint::NoRuntimeLoading => "C5",
            Constraint::ReadOnlyReflection => "C6",
        }
    }
}

struct IndexWrite<'pr> {
    receiver: Option<Node<'pr>>,
    args: Option<ruby_prism::ArgumentsNode<'pr>>,
    block: Option<ruby_prism::BlockArgumentNode<'pr>>,
    safe: bool,
}

pub fn forbidden_call(name: &str) -> Option<Constraint> {
    match name {
        "eval" | "instance_eval" | "class_eval" | "module_eval" => Some(Constraint::NoStringEval),
        "define_method"
        | "remove_method"
        | "undef_method"
        | "method_missing"
        | "respond_to_missing?" => Some(Constraint::NoRuntimeMethodDefinition),
        "load" | "autoload" => Some(Constraint::NoRuntimeLoading),
        "instance_variable_get" | "instance_variable_set" => Some(Constraint::ReadOnlyReflection),
        _ => None,
    }
}

pub fn class_ref(node: &Node<'_>) -> Option<String> {
    constant_path(node).map(|(_, path)| path.into_owned())
}

pub fn written_constant(node: &Node<'_>) -> Option<String> {
    match constant_path(node)? {
        (true, path) => Some(format!("::{path}")),
        (false, path) => Some(path.into_owned()),
    }
}

pub fn constant_path<'a>(node: &'a Node<'_>) -> Option<(bool, Cow<'a, str>)> {
    if let Some(c) = node.as_constant_read_node() {
        return Some((false, String::from_utf8_lossy(c.name().as_slice())));
    }
    let path = node.as_constant_path_node()?;
    let name = String::from_utf8_lossy(path.name()?.as_slice());
    let Some(parent) = path.parent() else {
        return Some((true, Cow::Owned(name.into_owned())));
    };
    let (absolute, mut out) = constant_path(&parent)?;
    let out = out.to_mut();
    out.push_str("::");
    out.push_str(&name);
    Some((absolute, Cow::Owned(std::mem::take(out))))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Text(Vec<u8>),
    // `%d` or `%i`.
    Int,
    // `%s`.
    Str,
}

// Not run-time formatting: a literal format splits into prints at compile time.
pub fn printf_pieces(format: &[u8]) -> Result<Vec<Piece>, String> {
    let mut out = Vec::new();
    let mut text = Vec::new();
    let mut bytes = format.iter();
    while let Some(&b) = bytes.next() {
        if b != b'%' {
            text.push(b);
            continue;
        }
        let piece = match bytes.next() {
            Some(b'%') => {
                text.push(b'%');
                continue;
            }
            Some(b'd' | b'i') => Piece::Int,
            Some(b's') => Piece::Str,
            Some(_) => {
                let at = format.len() - bytes.as_slice().len() - 1;
                let c = String::from_utf8_lossy(&format[at..]).chars().next();
                return Err(format!(
                    "`printf` format `%{}` is not supported yet",
                    c.unwrap_or(char::REPLACEMENT_CHARACTER)
                ));
            }
            None => return Err("`printf` format ends with `%`".to_string()),
        };
        if !text.is_empty() {
            out.push(Piece::Text(std::mem::take(&mut text)));
        }
        out.push(piece);
    }
    if !text.is_empty() {
        out.push(Piece::Text(text));
    }
    Ok(out)
}

pub fn math_const(node: &Node<'_>) -> Option<f64> {
    let path = node.as_constant_path_node()?;
    let parent = path.parent()?;
    if parent.as_constant_read_node()?.name().as_slice() != b"Math" {
        return None;
    }
    Some(match path.name()?.as_slice() {
        b"PI" => core::f64::consts::PI,
        b"E" => core::f64::consts::E,
        _ => return None,
    })
}

// Not the target's clock ID: `pleon_rt_clock_id` maps this to it.
pub fn process_clock(node: &Node<'_>) -> Option<i64> {
    let path = node.as_constant_path_node()?;
    let parent = path.parent()?;
    let parent = parent.as_constant_read_node()?;
    if parent.name().as_slice() != b"Process" {
        return None;
    }
    Some(match path.name()?.as_slice() {
        b"CLOCK_REALTIME" => 0,
        b"CLOCK_MONOTONIC" => 1,
        b"CLOCK_PROCESS_CPUTIME_ID" => 2,
        _ => return None,
    })
}

// Not any Array: `[a, b].max` is one instruction in CRuby and builds no
// Array, and a literal with an element and no splat is never empty.
pub fn literal_extreme(call: &CallNode<'_>) -> Option<bool> {
    let max = match call.name().as_slice() {
        b"max" => true,
        b"min" => false,
        _ => return None,
    };
    let array = call.receiver()?.as_array_node()?;
    let elements = array.elements();
    let plain = !elements.is_empty() && elements.iter().all(|e| e.as_splat_node().is_none());
    (plain && call.arguments().is_none() && call.block().is_none() && !call.is_safe_navigation())
        .then_some(max)
}

// Not a Range value: `n[b..e]` takes the ends of a literal, so no Range is built.
pub fn bit_range<'pr>(arg: &Node<'pr>) -> Option<ruby_prism::RangeNode<'pr>> {
    match arg.as_parentheses_node() {
        Some(paren) => bit_range(&inner(&paren)?),
        None => arg
            .as_range_node()
            .filter(|r| r.left().is_some() && r.right().is_some()),
    }
}

pub fn is_clock_gettime(call: &CallNode<'_>) -> bool {
    call.name().as_slice() == b"clock_gettime"
        && call
            .receiver()
            .and_then(|r| r.as_constant_read_node())
            .is_some_and(|c| c.name().as_slice() == b"Process")
}

pub fn stream_write(call: &CallNode<'_>) -> Option<(i64, bool)> {
    let fd = match call
        .receiver()?
        .as_global_variable_read_node()?
        .name()
        .as_slice()
    {
        b"$stdout" => 1,
        b"$stderr" => 2,
        _ => return None,
    };
    match call.name().as_slice() {
        b"puts" => Some((fd, true)),
        b"print" => Some((fd, false)),
        _ => None,
    }
}

pub static MATH_FNS: [&str; 20] = [
    "sqrt", "cbrt", "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "asinh",
    "acosh", "atanh", "exp", "log", "log2", "log10", "atan2", "hypot",
];
pub const MATH_UNARY: usize = 18;

pub static MATH_LABELS: [&str; 20] = [
    "Math.sqrt",
    "Math.cbrt",
    "Math.sin",
    "Math.cos",
    "Math.tan",
    "Math.asin",
    "Math.acos",
    "Math.atan",
    "Math.sinh",
    "Math.cosh",
    "Math.tanh",
    "Math.asinh",
    "Math.acosh",
    "Math.atanh",
    "Math.exp",
    "Math.log",
    "Math.log2",
    "Math.log10",
    "Math.atan2",
    "Math.hypot",
];

pub fn math_fn(call: &CallNode<'_>) -> Option<usize> {
    let math = call
        .receiver()
        .and_then(|r| r.as_constant_read_node())
        .is_some_and(|c| c.name().as_slice() == b"Math");
    let name = call.name();
    let name = name.as_slice();
    math.then(|| MATH_FNS.iter().position(|f| f.as_bytes() == name))
        .flatten()
}

fn receiver_less(call: &CallNode<'_>) -> bool {
    call.receiver().is_none()
}

pub fn is_dynamic_dispatch(name: &str) -> bool {
    matches!(name, "send" | "public_send" | "__send__")
}

// Not a local slot per default: the body would read a local that only the
// path which evaluates the default has assigned.
struct LocalWrite<'pr>(Option<Location<'pr>>);

impl<'pr> Visit<'pr> for LocalWrite<'pr> {
    fn visit_local_variable_write_node(&mut self, node: &ruby_prism::LocalVariableWriteNode<'pr>) {
        self.0.get_or_insert_with(|| node.location());
        ruby_prism::visit_local_variable_write_node(self, node);
    }

    fn visit_local_variable_operator_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOperatorWriteNode<'pr>,
    ) {
        self.0.get_or_insert_with(|| node.location());
        ruby_prism::visit_local_variable_operator_write_node(self, node);
    }

    fn visit_local_variable_or_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableOrWriteNode<'pr>,
    ) {
        self.0.get_or_insert_with(|| node.location());
        ruby_prism::visit_local_variable_or_write_node(self, node);
    }

    fn visit_local_variable_and_write_node(
        &mut self,
        node: &ruby_prism::LocalVariableAndWriteNode<'pr>,
    ) {
        self.0.get_or_insert_with(|| node.location());
        ruby_prism::visit_local_variable_and_write_node(self, node);
    }

    fn visit_local_variable_target_node(
        &mut self,
        node: &ruby_prism::LocalVariableTargetNode<'pr>,
    ) {
        self.0.get_or_insert_with(|| node.location());
    }
}

pub fn leaves_block<'pr>(body: &Node<'pr>) -> Option<Node<'pr>> {
    struct Find<'pr> {
        found: Option<Node<'pr>>,
        inner: u32,
    }
    impl<'pr> Find<'pr> {
        fn within(&mut self, visit: impl FnOnce(&mut Self)) {
            self.inner += 1;
            visit(self);
            self.inner -= 1;
        }
    }
    impl<'pr> Visit<'pr> for Find<'pr> {
        fn visit_break_node(&mut self, node: &ruby_prism::BreakNode<'pr>) {
            if self.inner == 0 {
                self.found.get_or_insert(node.as_node());
            }
        }
        fn visit_return_node(&mut self, node: &ruby_prism::ReturnNode<'pr>) {
            self.found.get_or_insert(node.as_node());
        }
        fn visit_block_node(&mut self, node: &BlockNode<'pr>) {
            self.within(|f| ruby_prism::visit_block_node(f, node));
        }
        fn visit_while_node(&mut self, node: &ruby_prism::WhileNode<'pr>) {
            self.within(|f| ruby_prism::visit_while_node(f, node));
        }
        fn visit_until_node(&mut self, node: &ruby_prism::UntilNode<'pr>) {
            self.within(|f| ruby_prism::visit_until_node(f, node));
        }
        fn visit_for_node(&mut self, node: &ruby_prism::ForNode<'pr>) {
            self.within(|f| ruby_prism::visit_for_node(f, node));
        }
        fn visit_lambda_node(&mut self, _: &ruby_prism::LambdaNode<'pr>) {}
        fn visit_def_node(&mut self, _: &DefNode<'pr>) {}
    }
    let mut find = Find {
        found: None,
        inner: 0,
    };
    find.visit(body);
    find.found
}

pub fn frozen_value<'pr>(value: &Node<'pr>) -> Option<Node<'pr>> {
    let call = value.as_call_node()?;
    let bare =
        call.name().as_slice() == b"freeze" && call.arguments().is_none() && call.block().is_none();
    bare.then(|| call.receiver()).flatten()
}

// Not every `.freeze` in a constant's value: anywhere else the frozen Array could still be written before it reaches the constant.
pub fn frozen_positions(value: &Node<'_>, out: &mut Vec<check::NodeId>) {
    let Some(recv) = frozen_value(value) else {
        return;
    };
    if !fresh_value(&recv) {
        return;
    }
    out.push(check::NodeId::of(value));
    elements_frozen(&recv, out);
}

fn elements_frozen(array: &Node<'_>, out: &mut Vec<check::NodeId>) {
    let Some(array) = array.as_array_node() else {
        return;
    };
    for e in array.elements().iter() {
        let Some(inner) = frozen_value(&e).filter(|r| r.as_array_node().is_some()) else {
            continue;
        };
        out.push(check::NodeId::of(&e));
        elements_frozen(&inner, out);
    }
}

// Not a mapped literal only: an ivar's freeze is shallow, so any new Array has no other reference yet.
pub fn fresh_array(node: &Node<'_>) -> bool {
    node.as_array_node().is_some()
        || node.as_call_node().is_some_and(|c| {
            matches!(c.name().as_slice(), b"map" | b"select" | b"filter")
                && c.block().is_some()
                && c.receiver().is_some()
        })
}

// Not any expression: a literal, or a new Array mapped from one, has no other reference that could write it after `freeze`.
pub fn fresh_value(node: &Node<'_>) -> bool {
    if node.as_array_node().is_some() || node.as_hash_node().is_some() {
        return true;
    }
    let Some(call) = node.as_call_node() else {
        return false;
    };
    matches!(call.name().as_slice(), b"map" | b"select" | b"filter")
        && call.block().is_some()
        && call.receiver().is_some_and(|r| fresh_value(&r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expect;

    fn diagnose(path: &str, src: &str) -> String {
        let diags = match parse(path, src.as_bytes()) {
            Ok(mut unit) => {
                let sig = std::path::Path::new("tests/diagnostics/sig");
                let sigs = crate::types::read_sig_dir(sig).unwrap();
                let complex = names_complex(&unit) && !defines_complex(&unit);
                let (env, diags) = crate::types::load_env_for(&sigs, complex);
                assert!(diags.is_empty(), "{diags:?}");
                if env.core_complex {
                    unit = with_complex(&unit).unwrap();
                }
                crate::check::diagnose_with_core(&unit, &env)
            }
            Err(diags) => diags,
        };
        diags.iter().map(|d| format!("{d}\n")).collect()
    }

    #[test]
    fn literal_values() {
        let unit = parse("a.rb", b"-9223372036854775808").unwrap();
        let stmt = unit.statements().first().unwrap();
        assert_eq!(
            integer_value(&stmt.as_integer_node().unwrap()),
            Some(i64::MIN)
        );
    }

    #[test]
    fn node_kind_is_the_leading_type_name() {
        let unit = parse("a.rb", b"2.5\n7").unwrap();
        let kinds: Vec<_> = unit.statements().iter().map(|n| kind(&n)).collect();
        assert_eq!(kinds, ["FloatNode", "IntegerNode"]);
    }

    #[test]
    fn diagnostics_match_expected() {
        let failures: Vec<_> = expect::files("tests/diagnostics", "rb")
            .iter()
            .filter_map(|rb| {
                let src = std::fs::read_to_string(rb).unwrap();
                // Not checked here: following requires is the CLI's, and
                // tests/cli.rs runs these through it.
                if parse("", src.as_bytes()).is_ok_and(|u| !requires(&u).is_empty()) {
                    return None;
                }
                let actual = diagnose(&expect::rel(rb), &src);
                expect::assert_expect(&rb.with_extension("stderr"), &actual).err()
            })
            .collect();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn eval_is_rejected() {
        assert_eq!(forbidden_call("eval").map(Constraint::code), Some("C2"));
    }

    #[test]
    fn ordinary_calls_pass() {
        assert_eq!(forbidden_call("puts"), None);
    }
}
