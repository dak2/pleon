use std::cell::OnceCell;
use std::fmt::{self, Write};
use std::rc::Rc;

use ruby_prism::{CallNode, IntegerNode, Location, Node, NodeList, StatementsNode};

use crate::diag::Diagnostic;

// Not converted to an own AST: later stages walk Prism's and key the type
// table by its nodes.
pub struct SourceUnit<'a> {
    pub path: Rc<str>,
    source: &'a [u8],
    lines: OnceCell<LineIndex>,
    pub ast: ruby_prism::ParseResult<'a>,
}

impl SourceUnit<'_> {
    pub fn error(&self, node: &Node<'_>, message: impl Into<String>) -> Diagnostic {
        self.error_at(&node.location(), message)
    }

    pub fn error_at(&self, loc: &Location<'_>, message: impl Into<String>) -> Diagnostic {
        let lines = self.lines.get_or_init(|| LineIndex::new(self.source));
        let (line, column) = line_column(self.source, lines, loc);
        Diagnostic::error(&self.path, line, column, message)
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

fn line_column(source: &[u8], lines: &LineIndex, loc: &Location<'_>) -> (u32, u32) {
    let offset = (loc.start() as usize).min(source.len());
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
    let path: Rc<str> = Rc::from(path);
    let lines = OnceCell::new();
    let ast = ruby_prism::parse(source);
    let message =
        |d: &ruby_prism::Diagnostic<'_>| String::from_utf8_lossy(d.message()).into_owned();
    let errors: Vec<_> = ast
        .errors()
        .map(|e| {
            let index = lines.get_or_init(|| LineIndex::new(source));
            let (line, column) = line_column(source, index, &e.location());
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
        ast,
    })
}

pub fn validate(unit: &SourceUnit<'_>) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for stmt in &unit.statements() {
        validate_expr(unit, &stmt, &mut diags);
    }
    diags
}

fn validate_expr(unit: &SourceUnit<'_>, node: &Node<'_>, diags: &mut Vec<Diagnostic>) {
    let mut each = |n: &Node<'_>| validate_expr(unit, n, diags);
    if let Some(int) = node.as_integer_node() {
        if integer_value(&int).is_none() {
            diags.push(unit.error(node, "integer literal does not fit in 64 bits"));
        }
    } else if node.as_true_node().is_some()
        || node.as_false_node().is_some()
        || node.as_nil_node().is_some()
        || node.as_local_variable_read_node().is_some()
    {
    } else if let Some(paren) = node.as_parentheses_node() {
        match inner(&paren) {
            Some(inner) => each(&inner),
            None => diags.push(unit.error(node, "parentheses must hold exactly one expression")),
        }
    } else if let Some(w) = node.as_local_variable_write_node() {
        each(&w.value());
    } else if let Some(w) = node.as_local_variable_operator_write_node() {
        let op = String::from_utf8_lossy(w.binary_operator().as_slice());
        if arity(&op) == Some((true, 1)) {
            each(&w.value());
        } else {
            diags.push(unit.error(node, format!("unsupported method call `{op}`")));
        }
    } else if let Some(n) = node.as_and_node() {
        each(&n.left());
        each(&n.right());
    } else if let Some(n) = node.as_or_node() {
        each(&n.left());
        each(&n.right());
    } else if let Some(n) = node.as_if_node() {
        each(&n.predicate());
        statements(n.statements(), &mut each);
        if let Some(s) = n.subsequent() {
            match s.as_else_node() {
                Some(e) => statements(e.statements(), &mut each),
                None => each(&s),
            }
        }
    } else if let Some(n) = node.as_unless_node() {
        each(&n.predicate());
        statements(n.statements(), &mut each);
        statements(n.else_clause().and_then(|e| e.statements()), &mut each);
    } else if let Some(n) = node.as_while_node() {
        loop_(
            unit,
            node,
            n.is_begin_modifier(),
            &n.predicate(),
            n.statements(),
            diags,
        );
    } else if let Some(n) = node.as_until_node() {
        loop_(
            unit,
            node,
            n.is_begin_modifier(),
            &n.predicate(),
            n.statements(),
            diags,
        );
    } else if let Some(call) = node.as_call_node() {
        validate_call(unit, node, &call, diags);
    } else {
        diags.push(unit.error(node, format!("unsupported syntax: {}", kind(node))));
    }
}

fn statements<'pr>(stmts: Option<StatementsNode<'pr>>, each: &mut impl FnMut(&Node<'pr>)) {
    for n in stmts.iter().flat_map(|s| s.body().iter()) {
        each(&n);
    }
}

fn loop_(
    unit: &SourceUnit<'_>,
    node: &Node<'_>,
    begin_modifier: bool,
    predicate: &Node<'_>,
    body: Option<StatementsNode<'_>>,
    diags: &mut Vec<Diagnostic>,
) {
    if begin_modifier {
        diags.push(unit.error(node, "unsupported syntax: `begin ... end while`"));
        return;
    }
    validate_expr(unit, predicate, diags);
    statements(body, &mut |n| validate_expr(unit, n, diags));
}

fn validate_call(
    unit: &SourceUnit<'_>,
    node: &Node<'_>,
    call: &CallNode<'_>,
    diags: &mut Vec<Diagnostic>,
) {
    let name = String::from_utf8_lossy(call.name().as_slice());
    let at = call.message_loc().unwrap_or_else(|| node.location());
    let mut reject = |message: String| diags.push(unit.error_at(&at, message));

    if let Some(c) = forbidden_call(&name) {
        return reject(format!("{}: `{name}` is not allowed", c.code()));
    }
    let args = call.arguments().map(|a| a.arguments());
    let receiver = call.receiver();
    if is_dynamic_dispatch(&name) {
        let symbol_first = args
            .as_ref()
            .and_then(|a| a.first())
            .is_some_and(|a| a.as_symbol_node().is_some());
        if !symbol_first {
            return reject(format!(
                "{}: `{name}` needs a Symbol literal as its first argument",
                Constraint::StaticDispatchOnly.code()
            ));
        }
    }
    let Some((needs_receiver, argc)) = arity(&name) else {
        return reject(match &*name {
            "+@" => "unary `+` is only supported on integer literals".to_string(),
            _ => format!("unsupported method call `{name}`"),
        });
    };
    if needs_receiver != receiver.is_some() {
        let need = if needs_receiver {
            "needs"
        } else {
            "cannot have"
        };
        return reject(format!("`{name}` {need} a receiver"));
    }
    if call.block().is_some() {
        return reject("blocks are not supported".to_string());
    }
    if call.is_safe_navigation() {
        return reject("safe navigation `&.` is not supported".to_string());
    }
    if args.as_ref().map_or(0, NodeList::len) != argc {
        let what = if argc == 1 {
            "exactly one argument"
        } else {
            "no arguments"
        };
        return reject(format!("`{name}` takes {what}"));
    }
    if let Some(receiver) = &receiver {
        validate_expr(unit, receiver, diags);
    }
    for arg in args.iter().flat_map(NodeList::iter) {
        validate_expr(unit, &arg, diags);
    }
}

fn arity(name: &str) -> Option<(bool, usize)> {
    match name {
        "+" | "-" | "*" | "/" | "%" | "<" | "<=" | ">" | ">=" | "==" | "!=" => Some((true, 1)),
        "-@" | "!" => Some((true, 0)),
        "puts" => Some((false, 1)),
        _ => None,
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

pub fn is_dynamic_dispatch(name: &str) -> bool {
    matches!(name, "send" | "public_send" | "__send__")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expect;

    fn diagnose(path: &str, src: &str) -> String {
        let diags = match parse(path, src.as_bytes()) {
            Ok(unit) => crate::check::check_unit(&unit).err().unwrap_or_default(),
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
