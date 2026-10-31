use std::cell::OnceCell;
use std::fmt::{self, Write};
use std::rc::Rc;

use ruby_prism::{CallNode, DefNode, IntegerNode, Location, Node, NodeList, StatementsNode};

use crate::check;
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
    let mut v = Validator {
        unit,
        diags: Vec::new(),
        in_def: false,
    };
    for stmt in &unit.statements() {
        match stmt.as_def_node() {
            Some(def) => v.def(&stmt, &def),
            None => v.stmt(&stmt),
        }
    }
    v.diags
}

struct Validator<'a, 'u> {
    unit: &'a SourceUnit<'u>,
    diags: Vec<Diagnostic>,
    in_def: bool,
}

impl Validator<'_, '_> {
    fn error(&mut self, node: &Node<'_>, message: impl Into<String>) {
        self.diags.push(self.unit.error(node, message));
    }

    fn error_at(&mut self, loc: &Location<'_>, message: impl Into<String>) {
        self.diags.push(self.unit.error_at(loc, message));
    }

    // Not `def` in any position: one inside a branch or a method would
    // define methods at run time (C1).
    fn def(&mut self, node: &Node<'_>, def: &DefNode<'_>) {
        if def.receiver().is_some() {
            return self.error(node, "singleton methods are not supported yet");
        }
        if let Some(p) = def.parameters() {
            let only_required = p.optionals().iter().next().is_none()
                && p.rest().is_none()
                && p.posts().iter().next().is_none()
                && p.keywords().iter().next().is_none()
                && p.keyword_rest().is_none()
                && p.block().is_none()
                && p.requireds()
                    .iter()
                    .all(|r| r.as_required_parameter_node().is_some());
            if !only_required {
                return self.error(
                    node,
                    "only required positional parameters are supported yet",
                );
            }
        }
        let body = match def.body() {
            None => None,
            Some(b) => match b.as_statements_node() {
                Some(s) => Some(s),
                None => return self.error(&b, format!("unsupported syntax: {}", kind(&b))),
            },
        };
        self.in_def = true;
        self.statements(body);
        self.in_def = false;
    }

    // Not `return` as an expression: its value would feed one that never completes.
    fn stmt(&mut self, node: &Node<'_>) {
        let Some(ret) = node.as_return_node() else {
            return self.expr(node);
        };
        if !self.in_def {
            return self.error(node, "`return` outside a method is not supported");
        }
        let args = ret.arguments().map(|a| a.arguments());
        let mut args = args.iter().flat_map(NodeList::iter);
        match (args.next(), args.next()) {
            (None, _) => {}
            (Some(arg), None) if arg.as_splat_node().is_none() => self.expr(&arg),
            _ => self.error(node, "`return` takes at most one value"),
        }
    }

    fn statements(&mut self, stmts: Option<StatementsNode<'_>>) {
        for n in stmts.iter().flat_map(|s| s.body().iter()) {
            self.stmt(&n);
        }
    }

    fn expr(&mut self, node: &Node<'_>) {
        if let Some(int) = node.as_integer_node() {
            if integer_value(&int).is_none() {
                self.error(node, "integer literal does not fit in 64 bits");
            }
        } else if node.as_true_node().is_some()
            || node.as_false_node().is_some()
            || node.as_nil_node().is_some()
            || node.as_local_variable_read_node().is_some()
        {
        } else if let Some(string) = node.as_string_node() {
            if std::str::from_utf8(string.unescaped()).is_err() {
                self.error(node, "string literal must be valid UTF-8");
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
        } else if let Some(paren) = node.as_parentheses_node() {
            match inner(&paren) {
                Some(inner) => self.expr(&inner),
                None => self.error(node, "parentheses must hold exactly one expression"),
            }
        } else if let Some(w) = node.as_local_variable_write_node() {
            self.expr(&w.value());
        } else if let Some(w) = node.as_local_variable_operator_write_node() {
            let op = String::from_utf8_lossy(w.binary_operator().as_slice());
            if check::arity(&op) == Some((true, 1)) {
                self.expr(&w.value());
            } else {
                self.error(node, format!("unsupported method call `{op}`"));
            }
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
        } else if let Some(n) = node.as_unless_node() {
            self.expr(&n.predicate());
            self.statements(n.statements());
            self.statements(n.else_clause().and_then(|e| e.statements()));
        } else if let Some(n) = node.as_while_node() {
            self.loop_(node, n.is_begin_modifier(), &n.predicate(), n.statements());
        } else if let Some(n) = node.as_until_node() {
            self.loop_(node, n.is_begin_modifier(), &n.predicate(), n.statements());
        } else if let Some(call) = node.as_call_node() {
            self.call(node, &call);
        } else if node.as_def_node().is_some() {
            self.error(node, "`def` is only supported at the top level");
        } else {
            self.error(node, format!("unsupported syntax: {}", kind(node)));
        }
    }

    fn loop_(
        &mut self,
        node: &Node<'_>,
        begin_modifier: bool,
        predicate: &Node<'_>,
        body: Option<StatementsNode<'_>>,
    ) {
        if begin_modifier {
            return self.error(node, "unsupported syntax: `begin ... end while`");
        }
        self.expr(predicate);
        self.statements(body);
    }

    fn call(&mut self, node: &Node<'_>, call: &CallNode<'_>) {
        let name = String::from_utf8_lossy(call.name().as_slice());
        let at = call.message_loc().unwrap_or_else(|| node.location());
        if let Some(c) = forbidden_call(&name) {
            return self.error_at(&at, format!("{}: `{name}` is not allowed", c.code()));
        }
        let arguments = call.arguments();
        let args = arguments.as_ref().map(|a| a.arguments());
        let receiver = call.receiver();
        if is_dynamic_dispatch(&name)
            && args
                .as_ref()
                .and_then(NodeList::first)
                .is_none_or(|a| a.as_symbol_node().is_none())
        {
            return self.error_at(
                &at,
                format!(
                    "{}: `{name}` needs a Symbol literal as its first argument",
                    Constraint::StaticDispatchOnly.code()
                ),
            );
        }
        // Not checked here: whether a receiverless call names a declared
        // method is up to the checker, which has the RBS.
        let argc = match check::arity(&name) {
            Some((true, argc)) if receiver.is_some() => Some(argc),
            Some((false, argc)) if receiver.is_none() => Some(argc),
            Some((needs_receiver, _)) => {
                let need = if needs_receiver {
                    "needs"
                } else {
                    "cannot have"
                };
                return self.error_at(&at, format!("`{name}` {need} a receiver"));
            }
            None if receiver.is_none() && !is_dynamic_dispatch(&name) => None,
            None if name == "+@" => {
                return self.error_at(&at, "unary `+` is only supported on integer literals");
            }
            None => return self.error_at(&at, format!("unsupported method call `{name}`")),
        };
        if call.block().is_some() {
            return self.error_at(&at, "blocks are not supported");
        }
        if call.is_safe_navigation() {
            return self.error_at(&at, "safe navigation `&.` is not supported");
        }
        let positional = arguments.as_ref().is_none_or(|a| {
            !a.is_contains_splat() && !a.is_contains_keywords() && !a.is_contains_forwarding()
        });
        if !positional {
            return self.error_at(&at, format!("`{name}` takes only positional arguments"));
        }
        if let Some(argc) = argc.filter(|&n| n != args.as_ref().map_or(0, NodeList::len)) {
            let what = if argc == 1 {
                "exactly one argument"
            } else {
                "no arguments"
            };
            return self.error_at(&at, format!("`{name}` takes {what}"));
        }
        if let Some(r) = &receiver {
            self.expr(r);
        }
        for a in args.iter().flat_map(NodeList::iter) {
            self.expr(&a);
        }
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
            Ok(unit) => {
                let sig = std::path::Path::new("tests/diagnostics/sig");
                let (env, diags) = crate::types::load_sig_dir(sig).unwrap();
                assert!(diags.is_empty(), "{diags:?}");
                crate::check::check_unit(&unit, &env)
                    .err()
                    .unwrap_or_default()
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
