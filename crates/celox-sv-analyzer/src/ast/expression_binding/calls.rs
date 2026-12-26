use super::*;
pub(super) fn callee_name(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<String>> {
    Ok(
        direct::bound_callable_name(tree, session, id, native, dimensions)?
            .filter(|_| !direct::is_system_callee(id, native)),
    )
}

pub(in crate::ast) fn statement_root(
    root: ExprId,
    discarded: bool,
    native: &celox_sv_syntax::Declarations,
) -> Converted<ExprId> {
    let root = if discarded {
        let ExprKind::Cast { target, expression } = native.expression(root).kind else {
            return Err(disagreement());
        };
        let ExprKind::Type(data_type) = native.expression(target).kind else {
            return Err(disagreement());
        };
        let data_type = native.data_type(data_type);
        if !matches!(&data_type.kind, celox_sv_syntax::DataTypeKind::Builtin(name) if name == "void")
            || data_type.signed.is_some()
            || !data_type.packed_dimensions.is_empty()
        {
            return Err(disagreement());
        }
        expression
    } else {
        root
    };
    Ok(root)
}

pub(in crate::ast) fn statement(
    root: ExprId,
    discarded: bool,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    signatures: &HashMap<String, Vec<String>>,
) -> Converted<Option<Expr>> {
    let root = statement_root(root, discarded, native)?;
    if matches!(
        native.expression(root).kind,
        ExprKind::ArrayMethodWith { .. }
    ) {
        return Err(unsupported("array method with expression"));
    }
    let callee = match native.expression(root).kind {
        ExprKind::Call { expression, .. } => expression,
        _ => root,
    };
    if callee_name(tree, session, callee, native, dimensions)?.is_none() {
        return match &native.expression(callee).kind {
            ExprKind::Name(name) if name.spelling.starts_with('$') => Ok(None),
            ExprKind::Member { separator, .. } if separator == "." => Ok(None),
            _ => Err(unsupported("subroutine callee")),
        };
    }
    if matches!(
        native.expression(root).kind,
        ExprKind::Name(_) | ExprKind::Member { .. }
    ) {
        let name =
            callee_name(tree, session, root, native, dimensions)?.ok_or_else(disagreement)?;
        return subroutine(root, name, Vec::new(), Vec::new(), native, dimensions).map(Some);
    }
    // A context that already holds `signatures` binds the call as it is.
    let context = if std::ptr::eq(signatures, &*dimensions.subroutine_param_names) {
        std::borrow::Cow::Borrowed(dimensions)
    } else {
        let mut context = dimensions.clone();
        context.subroutine_param_names = std::sync::Arc::new(signatures.clone());
        std::borrow::Cow::Owned(context)
    };
    // The result, which may be a chandle, is discarded (13.4.1).
    super::bind_discarded_value(root, native, tree, session, &context).map(Some)
}

/// A context import may be called at many sites, including while another
/// import is suspended. Pass its location as two trailing values on this
/// call, after binding the authored positional and named actuals (H.9.3).
pub(super) fn subroutine(
    id: ExprId,
    name: String,
    mut args: Vec<Option<Expr>>,
    arg_order: Vec<usize>,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    if let Some(formals) = dimensions.subroutine_param_shapes.get(&name)
        && let [ports @ .., _, line] = formals.as_slice()
        && line.dpi_caller
    {
        let pos = ports.len();
        if args.iter().skip(pos).any(Option::is_some)
            || (arg_order.is_empty() && args.len() > pos.max(1))
        {
            return Err(AnalyzerError::InvalidCallArguments {
                subroutine: name,
                detail: format!("expected at most {pos} arguments"),
            });
        }
        args.resize(pos, None);
        let first = native
            .token_slice()
            .range(native.expression(id).tokens.range())
            .find(|token| !token.is_trivia())
            .ok_or_else(disagreement)?;
        let (file, line, _) = native
            .sources
            .logical_location(native.sources.invocation(first.origin));
        let path = bytes_literal(file.to_string_lossy().as_bytes());
        args.push(Some(strings::to_string(path, dimensions)));
        args.push(Some(Expr::Literal(
            i32::try_from(line).unwrap_or(0).to_string(),
        )));
    }
    Ok(Expr::Call {
        callee: Callee::Subroutine(name),
        args,
        arg_order,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_reduction_predicate_is_checked_in_skipped_constant_operand() {
        let result = crate::analyze_source(
            "module M; int a[3]; localparam N = 0 && a.sum() with (item); endmodule",
            Path::new("array-method-with.sv"),
        );
        assert!(
            matches!(result.as_ref().map_err(AnalyzerError::source_error), Err(AnalyzerError::Unsupported(construct)) if construct.contains("array method with expression")),
            "{result:?}"
        );
    }

    #[test]
    fn indexed_interface_statement_calls_keep_the_selected_element() {
        let tree = crate::source_tree::parse_source(
            "interface I; function int value(); return 7; endfunction endinterface
             module M; I lanes[2]();
             initial lanes[1].value();
             initial lanes[0].value;
             for (genvar i=0; i<2; i++) begin:g
                 initial void'(lanes[i].value());
             end endmodule",
            Path::new("indexed-interface-statement-calls.sv"),
        )
        .unwrap();
        let source = Source::from_syntax_module_with_parameter_expr_overrides(
            &tree,
            "M",
            &HashMap::default(),
            &crate::ModuleInterfaces::default(),
        )
        .unwrap();
        let module = source
            .modules()
            .iter()
            .find(|module| module.name() == "M")
            .unwrap();
        let calls = module
            .initial_processes()
            .iter()
            .flat_map(|process| process.body())
            .map(|statement| match statement {
                Stmt::Call { name, .. } => name.as_str(),
                other => panic!("expected interface function call: {other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), 4);
        assert_ne!(calls[0], calls[1]);
        assert_eq!(calls[0], calls[3]);
        assert_eq!(calls[1], calls[2]);
    }
}
