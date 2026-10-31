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
    String,
    Instance(ClassId, Vec<Ty>),
    Union(Vec<Ty>),
    Interface(InterfaceId, Vec<Ty>),
    Proc(Box<FnSig>),
    Var(TyVarId),
    Untyped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repr {
    I64,
    F64,
    I8,
    Ptr,
    Tagged,
    None,
}

impl Ty {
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
