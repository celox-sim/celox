//! Recoverable source diagnostics.

use super::*;
use crate::procedural::SourceSpan;

/// A non-fatal source diagnostic, independent of constant evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnalyzerWarning {
    /// Design element `element` takes the default time unit (`unit`) or
    /// precision (`precision`) while others declare theirs (IEEE 1800-2023
    /// 3.14.2.3).
    MixedTimescale {
        element: String,
        unit: bool,
        precision: bool,
    },
    /// A later declaration of module `name` was ignored for the first one.
    DuplicateModule { name: String },
    /// `const ref` on a module or program port extends the port grammar (23.2.2).
    ConstRefPort { site: Option<SourceSpan> },
    /// `$size` on an interface array is a compatibility extension to 20.7.
    InterfaceArrayQuery { site: Option<SourceSpan> },
    /// Omitted interface array selections are an extension to 23.6.
    InterfaceArrayParameter {
        path: String,
        element: String,
        site: Option<SourceSpan>,
    },
    /// A locator called as a statement without an explicit void cast (13.4.1).
    UnusedLocatorResult { site: Option<SourceSpan> },
    /// An ignored `$exit` in a function outside a program (IEEE 1800-2023 24.7).
    ExitOutsideProgram { site: Option<SourceSpan> },
    /// A static variable whose declaration specifies an initialization value
    /// without the `static` keyword (IEEE 1800-2023 6.21).
    ImplicitStaticInitializer {
        name: String,
        site: Option<SourceSpan>,
    },
    /// A packed integral value or unbased fill assigned to a fixed unpacked array (7.6).
    PackedToUnpackedAssignment { site: Option<SourceSpan> },
    /// A force or release on a variable selection or unpacked array element (10.6.2).
    NonstandardForceTarget { site: Option<SourceSpan> },
    /// A block without a controlling generate construct (27.3).
    StandaloneGenerateBlock { site: Option<SourceSpan> },
    /// SV3.1a packed-data compatibility (IEEE 1800-2023 35.5.4, H.14).
    LegacyDpi { site: Option<SourceSpan> },
    /// An integer literal used as a bounded operand of `$isunbounded` (20.6.3).
    IsunboundedLiteral { site: Option<SourceSpan> },
    /// The vendor alias of the standard formatting function (21.3.3).
    PsprintfAlias { site: Option<SourceSpan> },
    /// The vendor query for the initialization RNG seed.
    InitialRandomSeedQuery { site: Option<SourceSpan> },
    /// A call of `$set_coverage_db_name` or `$load_coverage_db` (`task`),
    /// which saves or loads nothing: there is no coverage database (IEEE
    /// 1800-2023 19.9).
    NoCoverageDatabase {
        task: &'static str,
        site: Option<SourceSpan>,
    },
    /// A value or a range of bin `bin` of coverpoint `item` of covergroup
    /// `covergroup` that takes no part in the bin, or only a part of which
    /// does, as `detail` says: the type of the coverpoint has not all of
    /// its values (IEEE 1800-2023 19.5.7).
    CovergroupBinValue {
        covergroup: String,
        item: String,
        bin: String,
        detail: String,
        site: Option<SourceSpan>,
    },
}

pub(crate) fn append(
    warnings: &mut Vec<AnalyzerWarning>,
    found: impl IntoIterator<Item = AnalyzerWarning>,
) {
    for warning in found {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
}

/// Function diagnostics belong to declarations, including functions whose
/// bodies disappear during constant evaluation. Native token ownership keeps
/// nested opaque program bodies separate from surrounding function scopes.
fn functions(tree: &SyntaxTree, range: celox_sv_syntax::TokenRange) -> Vec<AnalyzerWarning> {
    use celox_sv_syntax::{ExprKind, SubroutineKind, UnitKind};
    let native = tree.declarations();
    let programs: Vec<_> = native
        .all_units()
        .filter(|unit| unit.kind == UnitKind::Program)
        .map(|unit| unit.tokens)
        .collect();
    let spans = tree.spans();
    let functions: Vec<_> = spans
        .subroutines
        .within(&[range])
        .into_iter()
        .map(|index| &native.subroutines[index])
        .filter(|function| {
            function.kind == SubroutineKind::Function
                && range.start <= function.tokens.start
                && function.tokens.end <= range.end
        })
        .map(|function| function.tokens)
        .collect();
    let called_names = &validation::Facts::of(tree).callee_spans;
    let mut warnings = Vec::new();
    for id in spans.expressions.within(&functions) {
        let expression = native.expression(id);
        let tokens = expression.tokens;
        if !functions
            .iter()
            .any(|range| range.start <= tokens.start && tokens.end <= range.end)
            || programs
                .iter()
                .any(|range| range.start <= tokens.start && tokens.end <= range.end)
        {
            continue;
        }
        let name = match &expression.kind {
            ExprKind::Call {
                expression: callee, ..
            } => {
                let ExprKind::Name(name) = &native.expression(*callee).kind else {
                    continue;
                };
                name
            }
            ExprKind::Name(name) if !called_names.contains(&(tokens.start, tokens.end)) => name,
            _ => continue,
        };
        if name.spelling == "$exit" {
            append(
                &mut warnings,
                [AnalyzerWarning::ExitOutsideProgram {
                    site: super::procedural::source_span(tokens, tree),
                }],
            );
        }
    }
    warnings
}

/// The names of the coverage database tasks (IEEE 1800-2023 19.9).
pub(crate) const COVERAGE_DATABASE_TASKS: [&str; 2] =
    ["$set_coverage_db_name", "$load_coverage_db"];

/// The calls of the coverage database tasks in `range` (IEEE 1800-2023
/// 19.9), which have no database to name or load.
fn coverage_databases(
    tree: &SyntaxTree,
    range: celox_sv_syntax::TokenRange,
) -> Vec<AnalyzerWarning> {
    let mut warnings = Vec::new();
    for (tokens, task) in &tree.spans().coverage_database_tasks {
        if range.start <= tokens.start && tokens.end <= range.end {
            append(
                &mut warnings,
                [AnalyzerWarning::NoCoverageDatabase {
                    task: COVERAGE_DATABASE_TASKS[*task],
                    site: super::procedural::source_span(*tokens, tree),
                }],
            );
        }
    }
    warnings
}

/// Diagnose legacy DPI declarations and system functions even in unused
/// code. Read the spelling before the parser canonicalizes `$psprintf`.
/// Only `$isunbounded` needs its native call operands.
fn token_warnings(
    tree: &SyntaxTree,
    range: celox_sv_syntax::TokenRange,
) -> impl Iterator<Item = AnalyzerWarning> + '_ {
    use celox_sv_syntax::{ExprKind, TokenKind, TokenRange};
    let native = tree.declarations();
    let mut previous = ("", 0);
    native
        .token_slice()
        .range(range.range())
        .enumerate()
        .filter_map(move |(offset, token)| {
            if token.is_trivia() {
                return None;
            }
            // A native callback adapter replaces its original import.
            // The attribute begins at the original specifier's column.
            let start = range.start + offset;
            let (prior, index) = std::mem::replace(&mut previous, (token.text, start));
            let legacy = match (prior, token.text) {
                ("import" | "export", "\"DPI\"") => Some(start),
                ("(*", "celox_dpi_legacy") => Some(index),
                _ => None,
            };
            if let Some(start) = legacy {
                let site = procedural::source_span(
                    TokenRange {
                        start,
                        end: start + 1,
                    },
                    tree,
                );
                return Some(AnalyzerWarning::LegacyDpi { site });
            }
            if token.kind != TokenKind::SystemIdentifier {
                return None;
            }
            let word = TokenRange {
                start,
                end: start + 1,
            };
            match token.text {
                "$psprintf" => Some(AnalyzerWarning::PsprintfAlias {
                    site: procedural::source_span(word, tree),
                }),
                "$get_initial_random_seed" => Some(AnalyzerWarning::InitialRandomSeedQuery {
                    site: procedural::source_span(word, tree),
                }),
                "$isunbounded" => tree
                    .spans()
                    .expressions
                    .within(&[word])
                    .into_iter()
                    .find_map(|id| {
                        let node = native.expression(id);
                        let ExprKind::Call {
                            expression,
                            arguments,
                        } = &node.kind
                        else {
                            return None;
                        };
                        let callee = native.expression(*expression);
                        let [argument] = arguments.as_slice() else {
                            return None;
                        };
                        (callee.tokens == word
                            && node.tokens.end <= range.end
                            && argument.name.is_none()
                            && parameters::isunbounded_literal(argument.value?, native))
                        .then(|| AnalyzerWarning::IsunboundedLiteral {
                            site: procedural::source_span(node.tokens, tree),
                        })
                    }),
                _ => None,
            }
        })
}

/// Diagnose only explicit design port qualifiers. ANSI ports can inherit
/// the previous port's direction, and multiple non-ANSI names can share
/// one declaration. Anchor the warning to the keywords in either style.
fn const_ref_ports<'a>(
    tree: &'a SyntaxTree,
    unit: &'a celox_sv_syntax::Unit,
) -> impl Iterator<Item = AnalyzerWarning> + 'a {
    use celox_sv_syntax::{Direction, TokenRange};
    unit.ports.iter().filter_map(move |port| {
        if !unit.kind.is_module_like() || !port.constant || port.direction != Some(Direction::Ref) {
            return None;
        }
        let mut words = tree
            .declarations()
            .token_slice()
            .range(port.tokens.range())
            .enumerate()
            .filter(|(_, token)| !token.is_trivia());
        let (start, _) = words.find(|(_, token)| token.text == "const")?;
        let (end, token) = words.next()?;
        (token.text == "ref").then(|| AnalyzerWarning::ConstRefPort {
            site: procedural::source_span(
                TokenRange {
                    start: port.tokens.start + start,
                    end: port.tokens.start + end + 1,
                },
                tree,
            ),
        })
    })
}

pub(crate) fn components(tree: &SyntaxTree) -> HashMap<String, Vec<AnalyzerWarning>> {
    let mut warnings = HashMap::default();
    for unit in tree.declarations().all_units() {
        if matches!(
            unit.kind,
            celox_sv_syntax::UnitKind::Module
                | celox_sv_syntax::UnitKind::Program
                | celox_sv_syntax::UnitKind::Interface
        ) {
            let warnings = warnings
                .entry(tree.module_key(unit).to_owned())
                .or_default();
            append(warnings, const_ref_ports(tree, unit));
            append(warnings, functions(tree, unit.tokens));
            append(warnings, coverage_databases(tree, unit.tokens));
            append(warnings, token_warnings(tree, unit.tokens));
        }
    }
    warnings
}

pub(crate) fn packages(tree: &SyntaxTree) -> Vec<AnalyzerWarning> {
    let native = tree.declarations();
    let mut warnings = Vec::new();
    for unit in native
        .all_units()
        .filter(|unit| unit.kind == celox_sv_syntax::UnitKind::Package)
    {
        append(&mut warnings, functions(tree, unit.tokens));
        append(&mut warnings, coverage_databases(tree, unit.tokens));
        append(&mut warnings, token_warnings(tree, unit.tokens));
    }
    for item in &native.source_items {
        if matches!(item.kind, celox_sv_syntax::SourceItemKind::Declaration(_)) {
            append(&mut warnings, token_warnings(tree, item.tokens));
        }
    }
    // Compilation-unit functions have no enclosing design unit.
    for function in &native.subroutines {
        if !native.all_units().any(|unit| {
            unit.tokens.start <= function.tokens.start && function.tokens.end <= unit.tokens.end
        }) {
            append(&mut warnings, functions(tree, function.tokens));
            append(&mut warnings, coverage_databases(tree, function.tokens));
        }
    }
    warnings
}

/// Declaration warnings for a complete compilation unit.
pub(crate) fn source(tree: &SyntaxTree) -> Vec<AnalyzerWarning> {
    let range = celox_sv_syntax::TokenRange {
        start: 0,
        end: tree.declarations().token_slice().len(),
    };
    let mut warnings = functions(tree, range);
    for unit in tree.declarations().all_units() {
        append(&mut warnings, const_ref_ports(tree, unit));
    }
    append(&mut warnings, coverage_databases(tree, range));
    append(&mut warnings, token_warnings(tree, range));
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn const_ref_port_sites_are_per_declaration() {
        let code = "module M((* keep *) const /* read */ ref int a, b, const ref int c);
            function automatic int read(const ref int x);
                return x;
            endfunction
        endmodule
        module N(x,y); const ref int x, y; endmodule
        interface I(const ref int x); endinterface
        program P(const ref int x); endprogram";
        let tree = crate::source_tree::parse_source(code, Path::new("ports.sv")).unwrap();
        let sites = |found: &[AnalyzerWarning]| {
            found
                .iter()
                .filter_map(|warning| match warning {
                    AnalyzerWarning::ConstRefPort { site: Some(site) } => {
                        Some(&code[site.start..site.end])
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let by_name = components(&tree);
        assert_eq!(sites(&by_name["M"]), ["const /* read */ ref", "const ref"]);
        assert!(sites(&by_name["I"]).is_empty());
        for name in ["N", "P"] {
            assert_eq!(sites(&by_name[name]), ["const ref"], "{name}");
        }
        assert_eq!(sites(&source(&tree)).len(), 4);
    }
}
