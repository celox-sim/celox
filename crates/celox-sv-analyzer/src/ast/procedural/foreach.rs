//! Native foreach slots feed the shared dimension and lexical declaration kernel.
use super::*;
use celox_sv_syntax::{DimensionKind, ExprKind, ForeachHeader};

pub(super) enum ForeachLoop {
    Static(String, i128, i128),
    Container {
        array: Expr,
        index: String,
        layout: ContainerLayout,
        status: Option<String>,
    },
    /// The characters of a string, indexed from 0 below its length.
    String {
        array: Expr,
        index: String,
    },
}

impl BodyBuilder<'_, '_, '_> {
    pub(super) fn native_foreach_indices(
        &mut self,
        header: &ForeachHeader,
    ) -> Result<Vec<ForeachLoop>, AnalyzerError> {
        let native = self.syntax().declarations();
        let container =
            containers::native_type(header.array, native, &self.tree, self.session, &self.dims)?;
        let variables: Vec<_> = header
            .variables
            .iter()
            .map(|name| {
                name.as_ref()
                    .map(|name| instances::normalize_identifier(&name.spelling))
            })
            .collect();
        if let Some(container) = &container
            && (container.fixed.is_none() || container.mixed_dimensions())
        {
            // A fixed suffix iterates its declared bounds, even when the
            // dynamic outer array is empty or its loop variable is omitted
            // (IEEE 1800-2023 12.7.3).
            let mut levels = Vec::new();
            let mut fixed_loops = None;
            let mut ty = container.as_ref();
            let count = variables
                .iter()
                .rposition(Option::is_some)
                .map_or(0, |last| last + 1);
            for (position, variable) in variables[..count].iter().enumerate() {
                levels.push((ty, variable));
                if position + 1 == count {
                    break;
                }
                if let Some(inner) = ty.element.container() {
                    ty = inner;
                } else if matches!(
                    ty.element.kind(),
                    TypeKind::Bit | TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit
                ) && ty.element.keyword.get().is_none()
                {
                    // Only declared packed dimensions contribute indices.
                    // Neither a heap handle nor a predefined integer is
                    // a packed array (IEEE 1800-2023 7.4.1).
                    fixed_loops = Some((&ty.element, &variables[position + 1..count]));
                    break;
                } else {
                    return Err(unsupported("foreach index beyond the container dimensions"));
                }
            }
            // Omitted indices are only needed to reach a later dynamic
            // dimension whose bounds depend on its parent.
            let last_dynamic = levels
                .iter()
                .rposition(|(ty, name)| ty.fixed.is_none() && name.is_some());
            let mut array = self.native_value(header.array)?;
            let mut loops = Vec::new();
            for (depth, (container, variable)) in levels.into_iter().enumerate() {
                let select_child = last_dynamic.is_some_and(|last| depth < last);
                if variable.is_none() && !select_child {
                    continue;
                }
                if container.layout.kind.wildcard_index() {
                    return Err(unsupported(
                        "foreach on a wildcard associative array index (IEEE 1800-2023 7.8.1)",
                    ));
                }
                let (index_type, status) = match container.fixed {
                    Some((left, right)) => (loops::foreach_index_type(left, right), None),
                    None => self.container_index_type(container),
                };
                let index = self.declare(
                    variable.as_deref().unwrap_or("$celox_foreach_index"),
                    index_type,
                );
                loops.push(match container.fixed {
                    Some((left, right)) => ForeachLoop::Static(index.clone(), left, right),
                    None => ForeachLoop::Container {
                        array: array.clone(),
                        index: index.clone(),
                        layout: container.layout.clone(),
                        status,
                    },
                });
                if select_child {
                    let position = containers::fixed_position(container, Expr::Ident(index))?;
                    array = containers::call(
                        ContainerOp::Get,
                        container.layout.clone(),
                        vec![array, position],
                    );
                }
            }
            if let Some((fixed, variables)) = fixed_loops {
                loops.extend(self.foreach_bound_indices(&dimensions_from_type(fixed), variables)?);
            }
            return Ok(loops);
        }
        // A string is a dynamic array of bytes indexed from 0 to N-1, where
        // N is its length (IEEE 1800-2023 12.7.3).
        if expression_binding::native_string(
            &self.tree,
            self.session,
            header.array,
            native,
            &self.dims,
        ) {
            let [variable] = &header.variables[..] else {
                return Err(unsupported(
                    "foreach over a string with more than one index",
                ));
            };
            // An omitted index skips the string's only dimension, so the
            // body runs once (12.7.3).
            let Some(variable) = variable else {
                return Ok(Vec::new());
            };
            let array = self.native_value(header.array)?;
            let index = self.declare(
                &instances::normalize_identifier(&variable.spelling),
                int_type(),
            );
            return Ok(vec![ForeachLoop::String { array, index }]);
        }
        let dimensions = if let Some(ty) = container.and_then(|ty| ty.fixed_type()) {
            dimensions_from_type(&ty)
        } else {
            self.foreach_dimensions(header.array)?
        };
        self.foreach_bound_indices(&dimensions, &variables)
    }

    /// Resolve the declared dimensions of a `foreach` target expression,
    /// projecting through member accesses and element selects rather than
    /// stripping back to the root variable (IEEE 1800-2023 12.7.3).
    fn foreach_dimensions(
        &mut self,
        root: celox_sv_syntax::ExprId,
    ) -> Result<VariableDimensions, AnalyzerError> {
        enum Step {
            Index,
            Member(String),
        }
        let native = self.syntax().declarations();
        let mut id = root;
        let mut steps = Vec::new();
        let mut dimensions = loop {
            id = expression_binding::ungroup(id, native);
            if !steps.is_empty()
                && let Some(container) =
                    containers::native_type(id, native, &self.tree, self.session, &self.dims)?
            {
                if let Some(fixed) = container.fixed_type() {
                    break dimensions_from_type(&fixed);
                }
                let mut ty = container.as_ref();
                break loop {
                    if !matches!(steps.last(), Some(Step::Index)) {
                        return Err(unsupported("foreach array"));
                    }
                    steps.pop();
                    if let Some(inner) = ty.element.container() {
                        if let Some(fixed) = inner.fixed_type() {
                            break dimensions_from_type(&fixed);
                        }
                        ty = inner;
                    } else {
                        break dimensions_from_type(&ty.element);
                    }
                };
            }
            if let Some((property, _)) = expression_binding::object_property(
                &self.tree,
                self.session,
                id,
                native,
                &self.dims,
            )? {
                break dimensions_from_type(&property.r#type);
            }
            if let Some(name) = expression_binding::object_static_property(
                &self.tree,
                self.session,
                id,
                native,
                &self.dims,
            )? && let Some(shape) = self.dims.get(&name)
            {
                break shape.clone();
            }
            if let Some(name) =
                unpacked_structs::native_member(id, native, &self.session.types, &self.dims)
                && let Some(shape) = self.dims.get(&name)
            {
                break shape.clone();
            }
            if let Some(name) =
                expression_binding::path_signal(&self.tree, self.session, id, native, &self.dims)
                && let Some(shape) = self.dims.get(&name)
            {
                break shape.clone();
            }
            // Keep the package qualifier when looking up the declared bounds
            // (12.7.3, 26.3). Inside the package its own name is implicit.
            if let Some(name) = containers::array_variable_name(id, &self.tree) {
                let array = name.strip_prefix("$unit::").unwrap_or(&name);
                break self
                    .dims
                    .get(array)
                    .cloned()
                    .ok_or_else(|| unsupported(format!("foreach over `{array}`")))?;
            }
            match &native.expression(id).kind {
                ExprKind::Member {
                    expression,
                    separator,
                    name,
                } if separator == "." => {
                    steps.push(Step::Member(instances::normalize_identifier(
                        &name.spelling,
                    )));
                    id = *expression;
                }
                ExprKind::Select {
                    expression,
                    dimension,
                } if matches!(dimension.kind, DimensionKind::Index(_)) => {
                    steps.push(Step::Index);
                    id = *expression;
                }
                _ => return Err(unsupported("foreach array")),
            }
        };
        while let Some(step) = steps.pop() {
            match step {
                Step::Index => {
                    if !dimensions.unpacked.is_empty() {
                        dimensions.unpacked_mut().remove(0);
                    } else if !dimensions.packed.is_empty() {
                        dimensions.packed.remove(0);
                        if dimensions.packed.is_empty() {
                            dimensions.members = Default::default();
                        }
                    } else {
                        return Err(unsupported("foreach array"));
                    }
                }
                Step::Member(name) => {
                    if !dimensions.unpacked.is_empty() {
                        return Err(unsupported(format!(
                            "foreach over member `{name}` of an array"
                        )));
                    }
                    let next = if let Some(member) = dimensions
                        .unpacked_struct_in(&self.session.types)
                        .and_then(|record| record.member(&name))
                    {
                        Some(dimensions_from_type(&member.r#type))
                    } else if dimensions.packed.len() == 1
                        && let Some(member) = dimensions
                            .members
                            .iter()
                            .find(|member| member.name() == name)
                    {
                        Some(dimensions_from_type(member.r#type()))
                    } else {
                        None
                    };
                    dimensions =
                        next.ok_or_else(|| unsupported(format!("foreach over member `{name}`")))?;
                }
            }
        }
        Ok(dimensions)
    }

    /// The type of the loop variable that iterates `container`, and for an
    /// associative array the status local of its traversal.
    fn container_index_type(&mut self, container: &ContainerType) -> (Type, Option<String>) {
        let ContainerKind::Associative {
            key_width: Some(key_width),
            signed,
            string,
            object,
        } = container.layout.kind
        else {
            return (int_type(), None);
        };
        // A process key keeps its type, so the index is a handle whose
        // methods the body may call.
        let process = container
            .key
            .as_ref()
            .filter(|key| key.kind() == TypeKind::Process);
        let index_type = if object || container.key.as_ref().is_some_and(|key| key.is_chandle()) {
            container
                .key
                .clone()
                .expect("a class or chandle index type")
        } else if let Some(process) = process {
            process.clone()
        } else if string {
            type_binding::builtin_type("string", None).expect("string is a builtin type")
        } else if let Some(key) = container.key.as_ref().filter(|key| {
            !key.members.is_empty() || container.key_enumeration(&self.session.types).enumeration
        }) {
            // A packed structure or enumeration index keeps its type, so the
            // body may select its members or call its methods (IEEE
            // 1800-2023 12.7.3, 6.19.5).
            key.clone()
        } else {
            let mut ty = int_type();
            ty.is_signed = signed;
            ty.packed_ranges[0].left = ConstExpr::Literal((key_width - 1).to_string());
            ty
        };
        (
            index_type,
            Some(self.declare("$celox_foreach_status", int_type())),
        )
    }
}
