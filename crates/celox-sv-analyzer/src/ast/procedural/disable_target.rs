//! Binding the name of a procedural disable (IEEE 1800-2023 9.6.2, 23.8).
use super::*;
use celox_sv_syntax::{BodyItemKind, Declarations, StatementKind, TokenRange, UnitKind};

/// The simple spelling of the target, including the special keyword `fork`.
/// Both the external-block discovery pass and the statement must select
/// the same declaration.
pub(super) fn resolve(native: &Declarations, tokens: TokenRange) -> Result<&str, AnalyzerError> {
    let mut words = native
        .token_slice()
        .range(tokens.range())
        .filter(|token| !token.is_trivia())
        .skip(1);
    let malformed = || {
        AnalyzerError::Parse(
            "expected a single target in disable statement (IEEE 1800-2023 9.6.2)".into(),
        )
    };
    let first = words.next().ok_or_else(malformed)?;
    let separator = words.next().ok_or_else(malformed)?;
    if separator.text == ";" && first.identifier().is_some() {
        return Ok(first.text);
    }
    if !matches!(separator.text, "." | "::" | "[") {
        return Err(malformed());
    }
    let mut rest = words.clone();
    if separator.text == "."
        && let (Some(name), Some(end)) = (rest.next(), rest.next())
        && end.text == ";"
        && let (Some(module), Some(label)) = (first.identifier(), name.identifier())
        && module_block(native, tokens, module, label)
    {
        return Ok(name.text);
    }
    let path: String = [first, separator]
        .into_iter()
        .chain(words)
        .take_while(|token| token.text != ";")
        .map(|token| token.text)
        .collect();
    Err(unsupported(format!(
        "hierarchical disable statement targeting `{path}`"
    )))
}

/// `module_name.label` can use the module's simple-name block machinery
/// when it identifies one block, that block is visible at
/// module scope, and a nearer scope cannot shadow the module name (23.8).
fn module_block(native: &Declarations, tokens: TokenRange, module: &str, label: &str) -> bool {
    let Some(unit) = classes::enclosing_unit(native, tokens) else {
        return false;
    };
    if unit.kind != UnitKind::Module || unit.name.value() != module {
        return false;
    }
    if !scope::module_name_unshadowed(native, unit) {
        return false;
    }
    let within = |range: TokenRange| unit.body.start <= range.start && range.end <= unit.body.end;
    if native
        .statements
        .iter()
        .filter(|s| within(s.tokens))
        .filter_map(|s| s.block_name())
        .filter(|name| name.value() == label)
        .count()
        != 1
    {
        return false;
    }
    let mut pending: Vec<_> = unit
        .items
        .iter()
        .filter_map(|id| match native.body_item(*id).kind {
            BodyItemKind::Procedure(id) => Some(native.procedure(id).body),
            _ => None,
        })
        .collect();
    while let Some(id) = pending.pop() {
        let statement = native.statement(id);
        if let Some(name) = statement.block_name() {
            if name.value() == label {
                return true;
            }
        } else {
            // A declaration creates an unnamed, hierarchically
            // inaccessible scope even in an unnamed begin/end (9.3.4).
            match &statement.kind {
                StatementKind::Block { items, .. }
                    if !items.iter().any(|id| {
                        matches!(native.statement(*id).kind, StatementKind::Declaration(_))
                    }) =>
                {
                    pending.extend(items);
                }
                // Unlike for and foreach headers, these controls cannot
                // declare a loop variable with its own scope (12.7).
                StatementKind::Loop {
                    kind:
                        celox_sv_syntax::LoopSyntax::Repeat(_)
                        | celox_sv_syntax::LoopSyntax::While(_)
                        | celox_sv_syntax::LoopSyntax::DoWhile(_)
                        | celox_sv_syntax::LoopSyntax::Forever,
                    body,
                }
                | StatementKind::Timing { body, .. } => pending.push(*body),
                _ => {}
            }
        }
    }
    false
}
