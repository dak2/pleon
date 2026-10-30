//! Front end: loads `.rb` sources, follows the require graph at compile time,
//! and rejects code that breaks the closed-world constraints.
//!
//! Parsing is done with Prism (the `ruby-prism` crate) — wired in at M0.

/// Closed-world constraints from the requirements document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Constraint {
    /// C1: classes, modules and methods are fixed at compile time.
    FixedClassStructure,
    /// C2: no `eval` / `instance_eval(String)` / `class_eval(String)`.
    NoStringEval,
    /// C3: no `define_method`, `remove_method`, `method_missing`, ...
    NoRuntimeMethodDefinition,
    /// C4: `send` only with a Symbol literal.
    StaticDispatchOnly,
    /// C5: `require` resolved at compile time; no `load` / `autoload`.
    NoRuntimeLoading,
    /// C6: read-only reflection.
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

/// Method names whose call always violates a constraint.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_is_rejected() {
        assert_eq!(forbidden_call("eval").map(Constraint::code), Some("C2"));
    }

    #[test]
    fn ordinary_calls_pass() {
        assert_eq!(forbidden_call("puts"), None);
    }
}
