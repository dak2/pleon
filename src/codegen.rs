//! Code generation: MIR → Cranelift IR → object file.
//!
//! Each MIR function is translated independently (and can be generated in
//! parallel) with `cranelift-frontend`'s `FunctionBuilder`; MIR block
//! arguments map directly to Cranelift block parameters. One object file is
//! emitted per compilation unit via `cranelift-object`.
//!
//! Cranelift is wired in at M0.

/// Optimization level passed to Cranelift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptLevel {
    /// `opt_level=none` — fastest builds, used with incremental debug builds.
    Debug,
    /// `opt_level=speed`.
    Release,
}

/// Mangled symbol name for a Ruby method (`Class#name` / `Class.name`).
pub fn method_symbol(class: &str, method: &str, singleton: bool) -> String {
    let sep = if singleton { "S" } else { "I" };
    let escape = |s: &str| {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c.to_string()
                } else {
                    format!("${:x}", c as u32)
                }
            })
            .collect::<String>()
    };
    format!("_HRC{}{}{}", escape(class), sep, escape(method))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
