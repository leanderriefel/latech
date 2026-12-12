//! e-TeX expression precedence, fused scaling and deferred arithmetic errors.
use super::{CatCode, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};

/// Parentheses share one overflow flag. A nested expression primitive starts
/// its own scan, so its recovery contributes a zero operand to its caller.
#[derive(Default)]
pub(super) struct Expression {
    overflow: bool,
}

pub(super) trait Operand: Copy + Default {
    type Kind: Copy;

    fn factor(
        engine: &mut TexEngine<'_>,
        expression: &mut Expression,
        kind: Self::Kind,
        origin: Origin,
        depth: usize,
    ) -> Result<Self, CompileError>;

    fn start_term(self) -> Self {
        self
    }

    fn add(
        self,
        engine: &TexEngine<'_>,
        rhs: Self,
        subtract: bool,
        origin: Origin,
    ) -> Result<Self, CompileError>;

    fn scale(
        self,
        engine: &TexEngine<'_>,
        numerator: i64,
        denominator: i64,
        origin: Origin,
    ) -> Result<Self, CompileError>;
}

impl Expression {
    pub(super) fn scan<T: Operand>(
        engine: &mut TexEngine<'_>,
        kind: T::Kind,
        origin: Origin,
    ) -> Result<T, CompileError> {
        let mut expression = Self::default();
        let (value, terminator) = expression.evaluate::<T>(engine, kind, origin, 0)?;
        if let Some(token) = terminator
            && engine.primitive_meaning(token.kind) != Some(Primitive::Relax)
        {
            engine.unread(token);
        }
        if expression.overflow {
            engine.report_expression_overflow(terminator.map_or(origin, |t| t.origin))?;
            return Ok(T::default());
        }
        Ok(value)
    }

    /// Only numeric range checks and pure arithmetic reach this method.
    /// Input, expansion and resource errors always propagate immediately.
    pub(super) fn checked<T: Default>(
        &mut self,
        engine: &TexEngine<'_>,
        value: Result<T, CompileError>,
    ) -> Result<T, CompileError> {
        match value {
            Err(_) if engine.runtime.active_error_recovery().is_some() => {
                self.overflow = true;
                Ok(T::default())
            }
            result => result,
        }
    }

    pub(super) fn evaluate<T: Operand>(
        &mut self,
        engine: &mut TexEngine<'_>,
        kind: T::Kind,
        origin: Origin,
        depth: usize,
    ) -> Result<(T, Option<TexToken>), CompileError> {
        let mut pending: Option<(T, bool, Origin)> = None;
        loop {
            let mut term = T::factor(engine, self, kind, origin, depth)?;
            let mut next = engine.next_nonspace_expanded()?;
            if matches!(
                next.map(|t| t.kind),
                Some(TexTokenKind::Character(
                    '+' | '-' | '*' | '/',
                    CatCode::Other
                ))
            ) {
                term = term.start_term();
            }
            // Keep the terminating token in hand. Replaying a speculative
            // operator lookup would change the diagnostic input stack.
            while let Some(TexToken {
                kind: TexTokenKind::Character(op @ ('*' | '/'), CatCode::Other),
                origin: at,
            }) = next
            {
                let factor = engine.extra_factor(origin, depth, self)?;
                next = engine.next_nonspace_expanded()?;
                let (numerator, denominator) = if op == '/' {
                    (1, factor)
                } else if next
                    .is_some_and(|t| t.kind == TexTokenKind::Character('/', CatCode::Other))
                {
                    // Multiply then divide with one rounding and range check.
                    let divisor = engine.extra_factor(origin, depth, self)?;
                    next = engine.next_nonspace_expanded()?;
                    (factor, divisor)
                } else {
                    (factor, 1)
                };
                if !self.overflow {
                    term = self.checked(engine, term.scale(engine, numerator, denominator, at))?;
                }
            }
            if let Some((lhs, subtract, at)) = pending
                && !self.overflow
            {
                term = self.checked(engine, lhs.add(engine, term, subtract, at))?;
            }
            match next {
                Some(TexToken {
                    kind: TexTokenKind::Character(op @ ('+' | '-'), CatCode::Other),
                    origin: at,
                }) => {
                    pending = Some((term, op == '-', at));
                }
                _ => return Ok((term, next)),
            }
        }
    }
}

impl Operand for i64 {
    type Kind = ();

    fn factor(
        engine: &mut TexEngine<'_>,
        expression: &mut Expression,
        _: (),
        origin: Origin,
        depth: usize,
    ) -> Result<Self, CompileError> {
        engine.extra_factor(origin, depth, expression)
    }

    fn add(
        self,
        engine: &TexEngine<'_>,
        rhs: Self,
        subtract: bool,
        origin: Origin,
    ) -> Result<Self, CompileError> {
        let value = if subtract { self - rhs } else { self + rhs };
        engine.extra_integer_range(Some(value), origin)
    }

    fn scale(
        self,
        engine: &TexEngine<'_>,
        numerator: i64,
        denominator: i64,
        origin: Origin,
    ) -> Result<Self, CompileError> {
        // Both operands have passed TeX's signed 31-bit magnitude check.
        let product = self * numerator;
        if denominator == 1 {
            engine.extra_integer_range(Some(product), origin)
        } else {
            engine.extra_rounded_divide(product, denominator, origin)
        }
    }
}
