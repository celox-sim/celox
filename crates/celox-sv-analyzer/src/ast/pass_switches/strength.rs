//! Keep the strength range of a switch terminal when an output conversion
//! reads it. Reading the driven logic value would lose both attenuation and
//! the distinction between L, H and X (21.2.1.4, 28.12).
use super::*;

impl Circuit<'_> {
    /// The frontend looks up each terminal by its declared index, also on
    /// ascending and nonzero-based vectors.
    pub(super) fn capture(&mut self, terminal: &Terminal, range: Expr) -> Expr {
        let name = format!("%pass_strength:{}:{}", terminal.index, terminal.name);
        let name = self.named_wire(name, 8);
        self.drive(LValue::Ident(name.clone()), range, None);
        Expr::Ident(name)
    }
}

/// For an unknown control either topology is possible (4.9.5). Take the
/// outer endpoints of their ranges. A bitwise mux of the encoded bytes
/// would introduce X bits into the strength digits themselves.
pub(super) fn select(enable: Expr, on: Expr, off: Expr) -> Expr {
    let endpoint = |high, op| {
        let a = field(&on, high);
        let b = field(&off, high);
        mux(compare(a.clone(), op, b.clone()), a, b)
    };
    let hull = Expr::Concat(vec![
        endpoint(true, BinaryOp::Gt),
        endpoint(false, BinaryOp::Lt),
    ]);
    mux(
        compare(enable.clone(), BinaryOp::EqCase, literal("1'b1")),
        on,
        mux(
            compare(enable, BinaryOp::EqCase, literal("1'b0")),
            off,
            hull,
        ),
    )
}
