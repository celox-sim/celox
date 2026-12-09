//! `sort` and `rsort` with a `with` expression (IEEE 1800-2023 7.12.2).
//!
//! The expression gives each element the key it is ordered by. The keys are
//! computed once, into a hidden queue beside the container, and a stable
//! insertion sort then moves the elements and their keys together, in place.
//!
//! The ordering methods of a fixed-size array variable, which no container
//! holds, order a container of its elements and copy them back.
use super::*;
use celox_sv_syntax::ExprKind;
use system_functions::{ContainerKind, ContainerOp, HandleProperty, ObjectOp, StringOp};

impl BodyBuilder<'_, '_, '_> {
    /// Bind ordering on ordinary fixed arrays and projected or wide-key
    /// ordering on heap-backed arrays (IEEE 1800-2023 7.12.2).
    pub(super) fn ordering_statement(
        &mut self,
        id: celox_sv_syntax::ExprId,
    ) -> Converted<Option<Vec<Stmt>>> {
        let native = self.syntax().declarations();
        let id = expression_binding::ungroup(id, native);
        let (id, predicate) = match native.expression(id).kind {
            ExprKind::ArrayMethodWith {
                expression,
                predicate,
            } => (expression, Some(predicate)),
            _ => (id, None),
        };
        let (member, arguments) = match &native.expression(id).kind {
            ExprKind::Call {
                expression,
                arguments,
            } => (*expression, arguments.as_slice()),
            _ => (id, &[][..]),
        };
        let ExprKind::Member {
            expression: base,
            separator,
            name,
        } = &native.expression(member).kind
        else {
            return Ok(None);
        };
        let op = match name.spelling.as_str() {
            "reverse" => ContainerOp::Reverse,
            "sort" => ContainerOp::Sort,
            "rsort" => ContainerOp::Rsort,
            "shuffle" => ContainerOp::Shuffle,
            _ => return Ok(None),
        };
        if separator != "." {
            return Ok(None);
        }
        let sort = matches!(op, ContainerOp::Sort | ContainerOp::Rsort);
        let (target, fixed_array) = if let Some(target) =
            containers::native_type(*base, native, &self.tree, self.session, &self.dims)?
        {
            let wide =
                target.record.is_some() && !target.element_is_unpacked_struct(&self.session.types);
            if predicate.is_none() && !(sort && wide) {
                return Ok(None);
            }
            (target, None)
        } else {
            let Some((array, prefix)) = containers::fixed_receiver(*base, &self.tree) else {
                return Ok(None);
            };
            let Some(shape) = self
                .dims
                .get(&array)
                .filter(|s| s.container().is_none() && s.unpacked.len() == prefix.len() + 1)
            else {
                return Ok(None);
            };
            let Some(mut declared) = type_names::declared_type(shape).cloned() else {
                return Ok(None);
            };
            declared.unpacked_ranges_mut().drain(..prefix.len());
            self.native_lvalue(*base, false)?;
            let target = containers::fixed_storage(
                &declared,
                &self.session.types,
                &self.tree,
                &self.dims,
                "ordering receiver",
            )?;
            (target, Some((array, prefix)))
        };
        if predicate.is_some() && !sort {
            return Err(unsupported(
                "with clause on an ordering method other than sort or rsort",
            ));
        }
        // `a.sort()` lists one empty argument.
        let arguments = match arguments {
            [argument] if argument.name.is_none() && argument.value.is_none() => &[],
            arguments => arguments,
        };
        let arg_name =
            |arg: &celox_sv_syntax::Argument| match arg.value.map(|id| &native.expression(id).kind)
            {
                Some(ExprKind::Name(name)) if arg.name.is_none() => {
                    Ok(instances::normalize_identifier(&name.spelling))
                }
                _ => Err(unsupported("ordering method iterator argument")),
            };
        let names = match arguments {
            [] => ("item".into(), "index".into()),
            [item] => (arg_name(item)?, "index".into()),
            [item, method] if item.name.is_none() && item.value.is_none() => {
                ("item".into(), arg_name(method)?)
            }
            [item, method] => (arg_name(item)?, arg_name(method)?),
            _ => return Err(unsupported("ordering method arguments")),
        };
        if predicate.is_none() && !arguments.is_empty() {
            return Err(unsupported("ordering method arguments"));
        }
        let descending = op == ContainerOp::Rsort;
        let Some((array, prefix)) = fixed_array else {
            if matches!(target.layout.kind, ContainerKind::Associative { .. }) {
                return Err(unsupported(
                    "an associative array has no ordering methods (IEEE 1800-2023 7.12.2)",
                ));
            }
            containers::check_written_storage(*base, &self.tree, self.session, &self.dims)?;
            // Every read and write in the generated sort addresses the same
            // array, even when its key reassigns a selector or class owner.
            let mut statements = Vec::new();
            if predicate.is_some() {
                self.save_ordering_receiver(*base, &mut statements)?;
            } else {
                self.save_destination(*base, true, &mut statements)?;
            }
            let array = self.native_value(*base)?;
            if inlining::effectful(&array) {
                return Err(unsupported(
                    "ordering method with expression on an array read through an expression with a side effect",
                ));
            }
            statements.extend(self.sort_by_key(array, target, predicate, &names, descending)?);
            return Ok(Some(statements));
        };
        let layout = target.layout.clone();
        if sort && predicate.is_none() {
            // Chandles have no relational operators (6.14, 7.12.2).
            if target.element.is_chandle() {
                return Err(AnalyzerError::IllegalChandleUse {
                    detail: "sorting chandles".into(),
                });
            }
            if layout.handle == Some(HandleProperty::Object)
                && (target.record.is_none()
                    || target.element_is_unpacked_struct(&self.session.types))
            {
                return Err(unsupported(
                    "sorting class handles requires a with expression",
                ));
            }
        }
        let mut stmts = Vec::new();
        if predicate.is_some() {
            self.save_ordering_receiver(*base, &mut stmts)?;
        } else {
            self.save_destination(*base, true, &mut stmts)?;
        }
        let mut indices = prefix
            .into_iter()
            .map(|id| {
                constant_binding::bind(id, &self.tree, self.session, &self.dims)?
                    .ok_or_else(|| unsupported("fixed subarray index"))
            })
            .collect::<Converted<Vec<_>>>()?;
        let ranges = &self.dims.get(&array).expect("fixed receiver").unpacked[indices.len()..];
        let mut elements = containers::fixed_variable_row(
            &array,
            ranges,
            &mut indices,
            &target,
            &self.tree,
            &self.session.types,
            &self.dims,
        )?;
        self.rename_expr(&mut elements);
        let ordered = self.declare("$celox_ordered", containers::of((*target).clone()));
        let ident = || Expr::Ident(ordered.clone());
        stmts.extend([
            Stmt::Local {
                name: ordered.clone(),
                init: None,
            },
            Stmt::Assign {
                lhs: LValue::Ident(ordered.clone()),
                rhs: elements,
                nonblocking: false,
            },
        ]);
        if predicate.is_some() || (sort && target.record.is_some()) {
            stmts.extend(self.sort_by_key(
                ident(),
                target.clone(),
                predicate,
                &names,
                descending,
            )?);
        } else {
            stmts.push(Stmt::Eval(containers::call(
                op,
                layout.clone(),
                vec![ident()],
            )));
        }
        let (left, right) = target.fixed.expect("the range of a fixed-size array");
        let element_indices: Vec<i128> = if left <= right {
            (left..=right).collect()
        } else {
            (right..=left).rev().collect()
        };
        // The container holds the elements in that order, the one at
        // position `k` the array's `k`-th from its left index.
        for (position, index) in element_indices.into_iter().enumerate() {
            let get = containers::call(
                ContainerOp::Get,
                layout.clone(),
                vec![ident(), Expr::Literal(position.to_string())],
            );
            indices.push(parameters::const_expr_from_i128(index));
            let mut lhs = selects::lvalue_from_indices(
                &self.tree,
                array.clone(),
                indices.clone(),
                &self.dims,
            )?;
            indices.pop();
            self.rename_lvalue(&mut lhs);
            stmts.push(Stmt::Assign {
                lhs,
                rhs: containers::element_read(&target, &self.session.types, get),
                nonblocking: false,
            });
        }
        Ok(Some(stmts))
    }

    fn sort_by_key(
        &mut self,
        array: Expr,
        target: Arc<ContainerType>,
        predicate: Option<celox_sv_syntax::ExprId>,
        names: &(String, String),
        descending: bool,
    ) -> Converted<Vec<Stmt>> {
        let element = target.element.clone();
        let layout = target.layout.clone();
        // An element held in a record (see `unpacked_structs::record`) is
        // moved by its record's handle, which is immutable, and the key
        // reads the members of the record the iterator holds.
        let handle_type = || {
            let mut handle = Type::new(TypeKind::Bit);
            handle.packed_ranges.push(PackedRange::new(
                ConstExpr::Literal((classes::HANDLE_WIDTH - 1).to_string()),
                ConstExpr::Literal("0".into()),
            ));
            handle
        };
        let (item_type, held_type) = match &target.record {
            Some(_) => (handle_type(), handle_type()),
            None if layout.real => (element.clone(), vector_type(layout.width as usize, false)),
            None => (element.clone(), element.clone()),
        };
        let record = target.record.is_some().then(|| target.clone());
        let item = self.declare("$celox_sort_item", item_type);
        let index = self.declare("$celox_sort_index", int_type());
        let source_index = if predicate.is_some()
            && target
                .fixed
                .is_some_and(|(left, right)| left != 0 || right < left)
        {
            self.declare("$celox_sort_source_index", int_type())
        } else {
            index.clone()
        };
        let (key, key_type) = match predicate {
            Some(predicate) => {
                let scope = locators::Iterator::scope(
                    &self.dims,
                    (&names.0, &names.1),
                    &source_index,
                    &element,
                    &int_type(),
                    record.map(|c| (c, item.clone())),
                );
                self.ordering_key(predicate, &names.0, &item, scope)?
            }
            None => (
                containers::element_read(&target, &self.session.types, Expr::Ident(item.clone())),
                element,
            ),
        };
        // Resolve any constant call in the declared key width before
        // selecting its storage layout.
        self.tree.functions.reject_missed_in_type(&key_type)?;
        // Store real keys by their IEEE payload. Compare the decoded reals
        // so negative values, signed zero and unordered NaNs follow 11.4.4.
        let real_key = matches!(key_type.kind(), TypeKind::Real | TypeKind::Shortreal);
        let real_call = |function, value| Expr::Call {
            callee: Callee::System(function),
            args: vec![Some(value)],
            arg_order: Vec::new(),
        };
        let (key, key_type) = if real_key {
            (
                real_call(SystemFunction::Realtobits, key),
                vector_type(64, false),
            )
        } else {
            (key, key_type)
        };
        let keys_type =
            containers::queue_of(key_type.clone(), &self.tree, self.session, &self.dims)?;
        let keys_storage = keys_type.container().expect("a queue").clone();
        let key_layout = keys_storage.layout.clone();
        let keys = self.declare("$celox_sort_keys", keys_type);
        let slot = self.declare("$celox_sort_slot", int_type());
        let held = self.declare("$celox_sort_held", held_type);
        let held_key = self.declare(
            "$celox_sort_held_key",
            if keys_storage.record.is_some() {
                handle_type()
            } else {
                key_type.clone()
            },
        );

        let ident = |name: &str| Expr::Ident(name.to_string());
        let literal = |text: &str| Expr::Literal(text.to_string());
        let binary = |left, op, right| Expr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let assign = |name: &str, rhs| Stmt::Assign {
            lhs: LValue::Ident(name.to_string()),
            rhs,
            nonblocking: false,
        };
        let size = || containers::call(ContainerOp::Size, layout.clone(), vec![array.clone()]);
        let get = |name: &str| {
            containers::call(
                ContainerOp::Get,
                layout.clone(),
                vec![array.clone(), ident(name)],
            )
        };
        let key_at = |at: Expr| {
            containers::call(ContainerOp::Get, key_layout.clone(), vec![ident(&keys), at])
        };
        let set = |at: Expr, value| {
            Stmt::Eval(containers::call(
                ContainerOp::Set,
                layout.clone(),
                vec![array.clone(), at, value],
            ))
        };
        let set_key = |at: Expr, value| {
            Stmt::Eval(containers::call(
                ContainerOp::Set,
                key_layout.clone(),
                vec![ident(&keys), at, value],
            ))
        };
        let next = |name: &str| binary(ident(name), BinaryOp::Add, literal("1"));
        // Whether the key at `slot` belongs after the held key: a stable
        // sort moves only strictly greater keys (strictly less for rsort).
        let order = if descending {
            BinaryOp::Lt
        } else {
            BinaryOp::Gt
        };
        let after = if key_type.kind() == TypeKind::String {
            binary(
                expression_binding::string_call(
                    StringOp::Compare,
                    vec![key_at(ident(&slot)), ident(&held_key)],
                ),
                order,
                literal("0"),
            )
        } else if real_key {
            binary(
                real_call(SystemFunction::Bitstoreal, key_at(ident(&slot))),
                order,
                real_call(SystemFunction::Bitstoreal, ident(&held_key)),
            )
        } else {
            binary(
                containers::element_read(&keys_storage, &self.session.types, key_at(ident(&slot))),
                order,
                containers::element_read(&keys_storage, &self.session.types, ident(&held_key)),
            )
        };
        let for_loop = |name: &str, start: &str, body| Stmt::Loop {
            kind: LoopKind::For,
            init: vec![assign(name, literal(start))],
            condition: Some(binary(ident(name), BinaryOp::Lt, size())),
            step: vec![assign(name, next(name))],
            body,
        };
        let local = |name: &str| Stmt::Local {
            name: name.to_string(),
            init: None,
        };
        let stored_key = match &keys_storage.record {
            Some(record) => classes::object_call(ObjectOp::Box(record.clone()), vec![key]),
            None => key,
        };
        let mut compute_key = vec![assign(
            &item,
            layout.decode_element(get(&index), containers::scalar_call),
        )];
        if source_index != index {
            let (left, right) = target.fixed.expect("a fixed array index");
            compute_key.push(assign(
                &source_index,
                binary(
                    literal(&format!("32'sh{:08x}", left as i32 as u32)),
                    if left <= right {
                        BinaryOp::Add
                    } else {
                        BinaryOp::Sub
                    },
                    ident(&index),
                ),
            ));
        }
        compute_key.push(Stmt::Eval(containers::call(
            ContainerOp::PushBack,
            key_layout.clone(),
            vec![ident(&keys), stored_key],
        )));
        Ok(vec![
            local(&keys),
            local(&held_key),
            local(&held),
            local(&item),
            local(&index),
            local(&slot),
            assign(
                &keys,
                containers::call(ContainerOp::Literal, key_layout.clone(), Vec::new()),
            ),
            for_loop(&index, "0", compute_key),
            for_loop(
                &index,
                "1",
                vec![
                    assign(&held, get(&index)),
                    assign(&held_key, key_at(ident(&index))),
                    assign(&slot, binary(ident(&index), BinaryOp::Sub, literal("1"))),
                    Stmt::Loop {
                        kind: LoopKind::While,
                        init: Vec::new(),
                        condition: Some(binary(
                            binary(ident(&slot), BinaryOp::Ge, literal("0")),
                            BinaryOp::LogicAnd,
                            after,
                        )),
                        step: Vec::new(),
                        body: vec![
                            set(next(&slot), get(&slot)),
                            set_key(next(&slot), key_at(ident(&slot))),
                            assign(&slot, binary(ident(&slot), BinaryOp::Sub, literal("1"))),
                        ],
                    },
                    set(next(&slot), ident(&held)),
                    set_key(next(&slot), ident(&held_key)),
                ],
            ),
        ])
    }

    /// Capture the receiver and its selectors once, in source order, before
    /// evaluating the keys. A later selector can change an earlier index.
    fn save_ordering_receiver(
        &mut self,
        base: celox_sv_syntax::ExprId,
        statements: &mut Vec<Stmt>,
    ) -> Converted<()> {
        let (owners, indices, lasts) = self.destination_operands(base, true, true);
        let mut operands: Vec<_> = owners
            .into_iter()
            .chain(indices)
            .map(|id| (id, false))
            .collect();
        operands.extend(lasts.into_iter().map(|id| (id, true)));
        let native = self.syntax().declarations();
        operands.sort_by_key(|(id, _)| native.expression(*id).tokens.end);
        for (id, last) in operands {
            if last {
                self.save_last_index(id, statements)?;
            } else {
                statements.extend(self.effects(&[id])?);
                self.save_operands(vec![id], statements)?;
            }
        }
        Ok(())
    }

    /// The key that `with` expression `predicate` gives the element in local
    /// `item`, which the expression names `iterator`, and its type: a string
    /// or an integral value.
    fn ordering_key(
        &mut self,
        predicate: celox_sv_syntax::ExprId,
        iterator: &str,
        item: &str,
        scope: PackedDimensions,
    ) -> Converted<(Expr, Type)> {
        let native = self.syntax().declarations();
        let mut key =
            expression_binding::value(predicate, native, &self.tree, self.session, &scope)?;
        let string = expression_binding::string_value(&key, &scope)
            || expression_binding::native_string(
                &self.tree,
                self.session,
                predicate,
                native,
                &scope,
            );
        let key_type = if string {
            key = expression_binding::string_operand(key, &scope);
            type_binding::builtin_type("string", None).expect("string is a builtin type")
        } else if expression_binding::real_value(&key, &scope)
            || expression_types::type_of(&self.tree, self.session, predicate, native, &scope)
                .is_ok_and(|ty| {
                    matches!(
                        self.session.types.data(ty),
                        semantic_types::TyData::Real | semantic_types::TyData::Shortreal
                    )
                })
        {
            Type::new(TypeKind::Real)
        } else {
            let bits = dimensions::bound_bits_type(&self.tree, &key, &scope)
                .filter(|bits| bits.width != 0)
                .ok_or_else(|| unsupported("ordering method with a nonintegral key"))?;
            key = Expr::Resize {
                expr: Box::new(key),
                width: bits.width,
                signed: bits.signed,
            };
            let mut ty = Type::new(TypeKind::Logic);
            ty.is_signed = bits.signed;
            ty.packed_ranges = vec![PackedRange::new(
                ConstExpr::Literal((bits.width - 1).to_string()),
                ConstExpr::Literal("0".into()),
            )];
            ty
        };
        rename_expr_idents(&mut key, &mut |name| {
            if *name == iterator {
                *name = item.to_string();
            }
            None
        });
        self.rename_expr(&mut key);
        Ok((key, key_type))
    }
}
