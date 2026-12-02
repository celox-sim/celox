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
use system_functions::{ContainerKind, ContainerLayout, ContainerOp, HandleProperty, StringOp};

impl BodyBuilder<'_, '_, '_> {
    /// The statements of `a.reverse()`, `a.sort()`, `a.rsort()` or
    /// `a.shuffle()` when statement expression `id` is one, of a fixed-size
    /// unpacked array variable of one dimension, which no container holds
    /// (IEEE 1800-2023 7.12.2): its elements are copied into a container,
    /// from its left index to its right one (7.4), ordered there as a
    /// container's are, and copied back.
    pub(super) fn fixed_ordering_statement(
        &mut self,
        id: celox_sv_syntax::ExprId,
    ) -> Converted<Option<Vec<Stmt>>> {
        let native = self.syntax().declarations();
        let id = expression_binding::ungroup(id, native);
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
        let Some(array) = containers::array_variable_name(*base, &self.tree) else {
            return Ok(None);
        };
        let Some(shape) = self.dims.get(&array) else {
            return Ok(None);
        };
        if separator != "." || shape.container().is_some() || shape.unpacked.len() != 1 {
            return Ok(None);
        }
        let Some(declared) = type_names::declared_type(shape).cloned() else {
            return Ok(None);
        };
        // The methods take no arguments; `a.sort()` lists one empty one.
        if !matches!(
            arguments,
            [] | [celox_sv_syntax::Argument {
                name: None,
                value: None,
                ..
            }]
        ) {
            return Err(unsupported("ordering method arguments"));
        }
        // The array is written as an assignment writes it.
        self.native_lvalue(*base, false)?;
        let target = containers::fixed_storage(
            &declared,
            &self.session.types,
            &self.tree,
            &self.dims,
            "class property",
        )?;
        let layout = target.layout.clone();
        if matches!(op, ContainerOp::Sort | ContainerOp::Rsort) {
            // Chandles have no relational operators (6.14, 7.12.2).
            if target.element.is_chandle() {
                return Err(AnalyzerError::IllegalChandleUse {
                    detail: "sorting chandles".into(),
                });
            }
            if layout.handle == Some(HandleProperty::Object) {
                return Err(unsupported(
                    "sorting class handles requires a with expression",
                ));
            }
        }
        let mut elements = containers::fixed_array_literal(
            *base,
            &self.tree,
            &self.session.types,
            &self.dims,
            &target,
        )?;
        self.rename_expr(&mut elements);
        // A container is held by its handle (see `containers::with_dimensions`).
        let mut held = Type::new(TypeKind::Object);
        held.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("31".into()),
            ConstExpr::Literal("0".into()),
        ));
        held.keep_container(Some(target.clone()));
        let ordered = self.declare("$celox_ordered", held);
        let ident = || Expr::Ident(ordered.clone());
        let mut stmts = vec![
            Stmt::Local {
                name: ordered.clone(),
                init: None,
            },
            Stmt::Assign {
                lhs: LValue::Ident(ordered.clone()),
                rhs: elements,
                nonblocking: false,
            },
            Stmt::Eval(containers::call(op, layout.clone(), vec![ident()])),
        ];
        let (left, right) = target.fixed.expect("the range of a fixed-size array");
        let indices: Vec<i128> = if left <= right {
            (left..=right).collect()
        } else {
            (right..=left).rev().collect()
        };
        // The container holds the elements in that order, the one at
        // position `k` the array's `k`-th from its left index.
        for (position, index) in indices.into_iter().enumerate() {
            let get = containers::call(
                ContainerOp::Get,
                layout.clone(),
                vec![ident(), Expr::Literal(position.to_string())],
            );
            let mut lhs = selects::lvalue_from_indices(
                &self.tree,
                array.clone(),
                vec![ConstExpr::Literal(index.to_string())],
                &self.dims,
            )?;
            self.rename_lvalue(&mut lhs);
            stmts.push(Stmt::Assign {
                lhs,
                rhs: containers::element_read(&target, &self.session.types, get),
                nonblocking: false,
            });
        }
        Ok(Some(stmts))
    }

    /// The statements of `a.sort with (key)` or `a.rsort with (key)` when
    /// statement expression `id` is one.
    pub(super) fn ordering_with_statement(
        &mut self,
        id: celox_sv_syntax::ExprId,
    ) -> Converted<Option<Vec<Stmt>>> {
        let native = self.syntax().declarations();
        let ExprKind::ArrayMethodWith {
            expression: call,
            predicate,
        } = native.expression(id).kind
        else {
            return Ok(None);
        };
        let (member, arguments) = match &native.expression(call).kind {
            ExprKind::Call {
                expression,
                arguments,
            } => (*expression, arguments.as_slice()),
            _ => (call, &[][..]),
        };
        let ExprKind::Member {
            expression: base,
            separator,
            name,
        } = &native.expression(member).kind
        else {
            return Ok(None);
        };
        let descending = match name.spelling.as_str() {
            "sort" => false,
            "rsort" => true,
            _ => return Ok(None),
        };
        if separator != "." {
            return Ok(None);
        }
        containers::check_written_storage(*base, &self.tree, self.session, &self.dims)?;
        let Some(target) =
            containers::native_type(*base, native, &self.tree, self.session, &self.dims)?
        else {
            return Err(unsupported(
                "ordering method with expression on a fixed array",
            ));
        };
        if matches!(target.layout.kind, ContainerKind::Associative { .. }) {
            return Err(AnalyzerError::Parse(
                "an associative array has no ordering methods (IEEE 1800-2023 7.12.2)".into(),
            ));
        }
        // `a.sort()` lists one empty argument.
        let arguments = match arguments {
            [argument] if argument.name.is_none() && argument.value.is_none() => &[],
            arguments => arguments,
        };
        let iterator = match arguments {
            [] => "item".to_string(),
            [argument] if argument.name.is_none() => {
                match argument.value.map(|value| &native.expression(value).kind) {
                    Some(ExprKind::Name(name)) => instances::normalize_identifier(&name.spelling),
                    _ => return Err(unsupported("ordering method iterator argument")),
                }
            }
            _ => return Err(unsupported("ordering method arguments")),
        };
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
            None => (element.clone(), element.clone()),
        };
        let record = target.record.is_some().then(|| target.clone());
        let array = self.native_value(*base)?;
        // The loops read and update the array many times, so a receiver
        // read through an expression with a side effect, such as
        // `f().q.sort with (item)`, could name another array each time.
        if inlining::effectful(&array) {
            return Err(unsupported(
                "ordering method with expression on an array read through an expression with a side effect",
            ));
        }
        let item = self.declare("$celox_sort_item", item_type);
        let (key, key_type) = self.ordering_key(predicate, &iterator, &element, &item, record)?;
        // A key type whose bounds call a function the scan of the constant
        // calls missed has no width, and would be ordered at 32 bits.
        self.tree.functions.reject_missed_in_type(&key_type)?;
        let key_layout = ContainerLayout {
            kind: ContainerKind::Queue { capacity: 0 },
            width: if key_type.kind() == TypeKind::String {
                32
            } else {
                casts::expr_type_from_type(&self.tree.functions, &key_type, &self.dims.const_env)
                    .map_or(32, |shape| shape.width as u32)
            },
            signed: key_type.kind() != TypeKind::String && key_type.is_signed(),
            // An integral key keeps its unknown bits, which order no element
            // (11.4.4).
            two_state: key_type.kind() == TypeKind::String,
            handle: (key_type.kind() == TypeKind::String).then_some(HandleProperty::String),
            enum_values: None,
            key_enum_values: None,
            fixed_elements: None,
        };
        // A container is held by its handle (see `containers::with_dimensions`).
        let mut keys_type = Type::new(TypeKind::Object);
        keys_type.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("31".into()),
            ConstExpr::Literal("0".into()),
        ));
        keys_type.keep_container(Some(Arc::new(ContainerType {
            key: None,
            layout: key_layout.clone(),
            element: key_type.clone(),
            record: None,
            fixed: None,
            binding: Default::default(),
        })));
        let keys = self.declare("$celox_sort_keys", keys_type);
        let index = self.declare("$celox_sort_index", int_type());
        let slot = self.declare("$celox_sort_slot", int_type());
        let held = self.declare("$celox_sort_held", held_type);
        let held_key = self.declare("$celox_sort_held_key", key_type.clone());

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
        } else {
            binary(key_at(ident(&slot)), order, ident(&held_key))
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
        Ok(Some(vec![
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
            for_loop(
                &index,
                "0",
                vec![
                    assign(&item, get(&index)),
                    Stmt::Eval(containers::call(
                        ContainerOp::PushBack,
                        key_layout.clone(),
                        vec![ident(&keys), key],
                    )),
                ],
            ),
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
        ]))
    }

    /// The key that `with` expression `predicate` gives the element in local
    /// `item`, which the expression names `iterator`, and its type: a string
    /// or an integral value of at most 64 bits.
    fn ordering_key(
        &mut self,
        predicate: celox_sv_syntax::ExprId,
        iterator: &str,
        element: &Type,
        item: &str,
        record: Option<Arc<ContainerType>>,
    ) -> Converted<(Expr, Type)> {
        let native = self.syntax().declarations();
        // The iterator is visible in the with expression only (7.12).
        let mut scope = self.dims.clone();
        let shape = dimensions_from_type(element);
        for key in parameters::binding_keys(iterator, &scope.const_env, shape.packed.len()) {
            scope.const_env.remove(&key);
        }
        scope.parameter_values.remove(iterator);
        match record {
            // Members of the element are read from its record (see
            // `locators::record_iterator`).
            Some(container) => {
                scope.remove(iterator);
                scope.expression_signedness.remove(iterator);
                Arc::make_mut(&mut scope.locator_iterators).push(locators::Iterator::record(
                    iterator.to_string(),
                    container,
                    item.to_string(),
                ));
            }
            None => {
                scope.insert(iterator.to_string(), shape);
                scope
                    .expression_signedness
                    .insert(iterator.to_string(), element.is_signed());
            }
        }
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
        } else {
            if expression_binding::real_value(&key, &scope) {
                return Err(unsupported("ordering method with a real key"));
            }
            let bits = dimensions::bound_bits_type(&self.tree, &key, &scope)
                .filter(|bits| (1..=64).contains(&bits.width))
                .ok_or_else(|| unsupported("ordering method with a key wider than 64 bits"))?;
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
