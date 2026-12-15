//! How diagnostics spell semantic types.
use super::*;

impl TyTable {
    /// Type `id` as a diagnostic writes it: its element type, then each
    /// unpacked dimension, slowest varying first, as an element count or
    /// the kind of a variable-size dimension (`logic signed [7:0] [2][$]`).
    pub fn spell(&self, id: TyId) -> String {
        let mut dims = String::new();
        let mut id = id;
        while let TyData::Array { kind, element } = self.data(id) {
            match kind {
                ArrayKind::Fixed(range) => {
                    dims.push_str(&format!("[{}]", range.size()));
                }
                ArrayKind::Dynamic => dims.push_str("[]"),
                ArrayKind::Queue { bound: None } => dims.push_str("[$]"),
                ArrayKind::Queue { bound: Some(bound) } => {
                    dims.push_str(&format!("[$:{bound}]"));
                }
                ArrayKind::Associative { key: None } => dims.push_str("[*]"),
                ArrayKind::Associative { key: Some(key) } => {
                    dims.push_str(&format!("[{}]", self.spell(*key)));
                }
            }
            id = *element;
        }
        let element = self.spell_element(id);
        if dims.is_empty() {
            element
        } else {
            format!("{element} {dims}")
        }
    }

    fn spell_element(&self, id: TyId) -> String {
        match self.data(id) {
            TyData::Packed(packed) => match &packed.element {
                PackedElement::Enum { decl, array_dims } => {
                    let name = format!("enum {}", self.spell_decl(decl));
                    match array_dims {
                        0 => name,
                        _ => format!("{name} [{}:0]", packed.bits() - 1),
                    }
                }
                // A packed aggregate is spelled by its bits.
                PackedElement::Bits | PackedElement::Aggregate(_) => {
                    let mut name = if packed.four_state { "logic" } else { "bit" }.to_owned();
                    if packed.signed {
                        name.push_str(" signed");
                    }
                    let bits = packed.bits();
                    if bits > 1 {
                        name.push_str(&format!(" [{}:0]", bits - 1));
                    }
                    name
                }
            },
            TyData::Real => "real".into(),
            TyData::Shortreal => "shortreal".into(),
            TyData::String => "string".into(),
            TyData::Null => "null".into(),
            TyData::Chandle => "chandle".into(),
            TyData::Class(Decl::Class(decl))
                if self.decl(*decl).name.as_ref() == super::super::events::CLASS =>
            {
                "event".into()
            }
            TyData::Class(decl) => format!("class {}", self.spell_decl(decl)),
            TyData::VirtualInterface { interface, modport } => match modport {
                Some(modport) => format!("virtual {}.{modport}", self.spell_decl(interface)),
                None => format!("virtual {}", self.spell_decl(interface)),
            },
            TyData::UnpackedUnion(decl) => format!("union {}", self.spell_decl(decl)),
            TyData::UnpackedStruct(decl) => format!("struct {}", self.spell_decl(decl)),
            TyData::Array { .. } => self.spell(id),
        }
    }
}

impl TyTable {
    /// The name of a declaration as diagnostics write it, without its
    /// elaborated scope.
    fn spell_decl(&self, decl: &Decl) -> String {
        match decl {
            Decl::Named(decl) | Decl::Aggregate { decl, .. } => self.decl(*decl).name.to_string(),
            Decl::Class(decl) => self.decl(*decl).name.to_string(),
            // A specialization of a parameterized interface is written with
            // the values of its parameters (25.9).
            Decl::Interface(decl) => {
                let data = self.decl(*decl);
                match data.arguments.as_deref() {
                    Some(arguments) => format!(
                        "{}#({})",
                        data.name,
                        arguments
                            .iter()
                            .map(|argument| match argument {
                                ClassArgument::Value(Some(value)) => value.to_string(),
                                ClassArgument::Value(None) => "?".into(),
                                ClassArgument::Type(ty) => self.spell(*ty),
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    None => data.name.to_string(),
                }
            }
            Decl::AnonymousEnum {
                domain: Some(domain),
                ..
            } => format!(
                "{{{}}}",
                domain
                    .members
                    .iter()
                    .map(|member| format!("{}={}", member.name, domain.value_of(member)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Decl::AnonymousEnum { domain: None, .. } => "enum".into(),
        }
    }
}
