//! Internal type representation for Hercynite.
//!
//! Types come from two places: the RBS declarations in `sig/` and `core/*.rbs`
//! ("declared types", shared across the whole program), and local inference
//! inside a method body ("local types", closed per method). Method bodies are
//! checked against declarations without looking at other files' code, which is
//! what makes per-file compilation and incremental builds possible.

/// Identifies a class or module in the closed world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClassId(pub u32);

/// Identifies an RBS interface (`_Foo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InterfaceId(pub u32);

/// A generic type variable; erased by monomorphization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TyVarId(pub u32);

/// A method or block signature.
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
    String,
    /// Instance of a class, with type arguments (e.g. `Array[Integer]`).
    Instance(ClassId, Vec<Ty>),
    /// Normalized union without duplicates.
    Union(Vec<Ty>),
    Interface(InterfaceId, Vec<Ty>),
    Proc(Box<FnSig>),
    Var(TyVarId),
    /// Only allowed under explicit opt-in.
    Untyped,
}

/// How a value of a given type is represented at run time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repr {
    /// 64-bit integer (overflow is checked).
    I64,
    /// 64-bit float.
    F64,
    /// 8-bit boolean.
    I8,
    /// Pointer to a heap object; `0` means `nil` for `T?`.
    Ptr,
    /// 64-bit tagged value (unions, interfaces, `untyped`).
    Tagged,
    /// No run-time value (e.g. `nil` alone).
    None,
}

impl Ty {
    /// The run-time representation chosen for this type.
    ///
    /// Generic instances are monomorphized, so their element types do not
    /// affect the representation of the container pointer itself.
    pub fn repr(&self) -> Repr {
        match self {
            Ty::Int => Repr::I64,
            Ty::Float => Repr::F64,
            Ty::Bool => Repr::I8,
            Ty::Nil => Repr::None,
            Ty::Symbol | Ty::String | Ty::Instance(..) | Ty::Proc(_) => Repr::Ptr,
            Ty::Union(members) if is_nilable_object(members) => Repr::Ptr,
            Ty::Union(_) | Ty::Interface(..) | Ty::Untyped => Repr::Tagged,
            Ty::Var(_) => unreachable!("type variables are erased by monomorphization"),
        }
    }
}

/// `C | nil` where `C` is a heap object type is represented as a nullable pointer.
fn is_nilable_object(members: &[Ty]) -> bool {
    members.len() == 2
        && members.contains(&Ty::Nil)
        && members
            .iter()
            .any(|t| t != &Ty::Nil && t.repr() == Repr::Ptr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_types_are_unboxed() {
        assert_eq!(Ty::Int.repr(), Repr::I64);
        assert_eq!(Ty::Float.repr(), Repr::F64);
    }

    #[test]
    fn nilable_object_is_a_nullable_pointer() {
        let point = Ty::Instance(ClassId(1), vec![]);
        assert_eq!(Ty::Union(vec![point, Ty::Nil]).repr(), Repr::Ptr);
    }

    #[test]
    fn general_union_is_tagged() {
        assert_eq!(Ty::Union(vec![Ty::Int, Ty::String]).repr(), Repr::Tagged);
    }
}
