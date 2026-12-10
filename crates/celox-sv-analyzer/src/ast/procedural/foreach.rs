//! Native foreach slots feed the shared dimension and lexical declaration kernel.
use super::*;
use celox_sv_syntax::{ExprKind, ForeachHeader};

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
        let mut array = header.array;
        let mut unit_member = None;
        let array = loop {
            match &native.expression(array).kind {
                ExprKind::Name(name) if name.spelling == "$unit" => {
                    break unit_member.ok_or_else(|| unsupported("foreach array"))?;
                }
                ExprKind::Name(name) => break instances::normalize_identifier(&name.spelling),
                ExprKind::Member {
                    expression, name, ..
                } => {
                    unit_member = Some(instances::normalize_identifier(&name.spelling));
                    array = *expression;
                }
                ExprKind::Select { expression, .. } => array = *expression,
                _ => return Err(unsupported("foreach array")),
            }
        };
        // Fixed-size properties iterate the dimensions of the declared type.
        let variables: Vec<_> = header
            .variables
            .iter()
            .map(|name| {
                name.as_ref()
                    .map(|name| instances::normalize_identifier(&name.spelling))
            })
            .collect();
        let fixed = container.as_ref().and_then(|ty| ty.fixed_type());
        if let Some(container) = container.filter(|ty| ty.fixed.is_none()) {
            // A fixed suffix iterates its declared bounds, even when the
            // dynamic outer array is empty or its loop variable is omitted
            // (IEEE 1800-2023 12.7.3).
            let mut dynamic = Vec::new();
            let mut fixed_loops = None;
            let mut next = Some(container);
            let count = variables
                .iter()
                .rposition(Option::is_some)
                .map_or(0, |last| last + 1);
            for (position, variable) in variables[..count].iter().enumerate() {
                let ty = next
                    .take()
                    .ok_or_else(|| unsupported("foreach index beyond the container dimensions"))?;
                if let Some(fixed) = ty.fixed_type() {
                    fixed_loops = Some((fixed, &variables[position..count]));
                    break;
                }
                next = ty.element.container().cloned();
                dynamic.push((ty, variable));
            }
            // An unnamed dynamic index is only needed to reach a later
            // named dynamic dimension whose bounds depend on its parent.
            while dynamic.last().is_some_and(|(_, name)| name.is_none()) {
                dynamic.pop();
            }
            let mut array = self.native_value(header.array)?;
            let mut loops = Vec::new();
            for (container, variable) in dynamic {
                if let Some(ForeachLoop::Container { layout, index, .. }) = loops.last() {
                    array = containers::call(
                        ContainerOp::Get,
                        layout.clone(),
                        vec![array, Expr::Ident(index.clone())],
                    );
                }
                if container.layout.kind.wildcard_index() {
                    return Err(unsupported(
                        "foreach on a wildcard associative array index (IEEE 1800-2023 7.8.1)",
                    ));
                }
                let (index_type, status) = self.container_index_type(&container);
                let index = self.declare(
                    variable.as_deref().unwrap_or("$celox_foreach_index"),
                    index_type,
                );
                loops.push(ForeachLoop::Container {
                    array: array.clone(),
                    index,
                    layout: container.layout.clone(),
                    status,
                });
            }
            if let Some((fixed, variables)) = fixed_loops {
                loops.extend(self.foreach_bound_indices(&dimensions_from_type(&fixed), variables)?);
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
        let dimensions = if let Some(ty) = &fixed {
            dimensions_from_type(ty)
        } else if let Some((property, _)) = expression_binding::object_property(
            &self.tree,
            self.session,
            header.array,
            native,
            &self.dims,
        )? {
            dimensions_from_type(&property.r#type)
        } else {
            self.dims
                .get(&array)
                .cloned()
                .ok_or_else(|| unsupported(format!("foreach over `{array}`")))?
        };
        self.foreach_bound_indices(&dimensions, &variables)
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
