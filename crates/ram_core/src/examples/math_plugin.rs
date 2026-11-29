//! A plugin that adds three math instructions.

use crate::{Action, CustomInstruction, FaultKind, OperandKind, Plugin};

/// Adds `POW`, `SQRT` and `ABS`.
pub const MATH: Plugin = Plugin { name: "math", instructions: &[POW, SQRT, ABS] };

const POW: CustomInstruction = CustomInstruction {
    name: "POW",
    doc: "Raise the accumulator to the power of the operand's value.",
    action: Action::Binary {
        operands: &[OperandKind::Immediate, OperandKind::Direct, OperandKind::Indirect],
        run: |acc, exponent| {
            let exponent = u32::try_from(exponent)
                .map_err(|_| FaultKind::Plugin("POW needs an exponent from 0 to 2^32 - 1"))?;
            acc.checked_pow(exponent).ok_or(FaultKind::Overflow)
        },
    },
};

const SQRT: CustomInstruction = CustomInstruction {
    name: "SQRT",
    doc: "Replace the accumulator with its square root, rounded down.",
    action: Action::Unary(|acc| match u64::try_from(acc) {
        // `isqrt` of a value below 2^63 is below 2^32, so it always fits.
        Ok(acc) => Ok(acc.isqrt().cast_signed()),
        Err(_) => Err(FaultKind::Plugin("SQRT of a negative number")),
    }),
};

const ABS: CustomInstruction = CustomInstruction {
    name: "ABS",
    doc: "Replace the accumulator with its absolute value.",
    action: Action::Unary(|acc| acc.checked_abs().ok_or(FaultKind::Overflow)),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InstructionSet, Opcode};

    fn action(name: &str) -> Action {
        let set = InstructionSet::standard().with_plugin(MATH).unwrap();
        match set.opcode(name) {
            Some(Opcode::Custom(custom)) => custom.action,
            other => panic!("{name} resolved to {other:?}"),
        }
    }

    fn unary(name: &str, acc: i64) -> Result<i64, FaultKind> {
        let Action::Unary(run) = action(name) else { panic!("{name} is not unary") };
        run(acc)
    }

    #[test]
    fn pow() {
        let Action::Binary { run, .. } = action("pow") else { panic!("POW is not binary") };
        assert_eq!(run(3, 4), Ok(81));
        assert_eq!(run(2, 64), Err(FaultKind::Overflow));
        assert!(matches!(run(2, -1), Err(FaultKind::Plugin(_))));
    }

    #[test]
    fn sqrt_and_abs() {
        assert_eq!(unary("SQRT", 17), Ok(4));
        assert_eq!(unary("SQRT", i64::MAX), Ok(3_037_000_499));
        assert!(matches!(unary("SQRT", -1), Err(FaultKind::Plugin(_))));
        assert_eq!(unary("ABS", -7), Ok(7));
        assert_eq!(unary("ABS", i64::MIN), Err(FaultKind::Overflow));
    }
}
