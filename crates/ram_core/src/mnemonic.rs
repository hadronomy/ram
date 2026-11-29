//! The standard instructions, written down once.

use std::fmt;
use std::str::FromStr;

use crate::operand::OperandKind;

/// Expands the instruction table into [`Mnemonic`] and everything derived from
/// it. Each row is one line of documentation, the canonical name, any aliases,
/// and the operand kinds the instruction accepts; a row without `takes` takes
/// no operand.
macro_rules! instruction_set {
    ($(
        #[doc = $doc:literal]
        $variant:ident = $name:literal $(| $alias:literal)* $(takes $($kind:ident)|+)?;
    )+) => {
        /// A standard RAM instruction.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Mnemonic {
            $(#[doc = $doc] $variant,)+
        }

        impl Mnemonic {
            /// Every standard instruction, in table order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The canonical spelling, in upper case.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }

            /// Other spellings the parser accepts, in upper case.
            pub const fn aliases(self) -> &'static [&'static str] {
                match self {
                    $(Self::$variant => &[$($alias),*],)+
                }
            }

            /// The operand kinds this instruction accepts. Empty means it takes
            /// no operand.
            pub const fn operands(self) -> &'static [OperandKind] {
                match self {
                    $(Self::$variant => &[$($(OperandKind::$kind),+)?],)+
                }
            }

            /// One sentence that says what the instruction does.
            pub const fn doc(self) -> &'static str {
                match self {
                    $(Self::$variant => $doc.trim_ascii(),)+
                }
            }
        }
    };
}

instruction_set! {
    /// Copy the operand's value into the accumulator.
    Load = "LOAD" takes Immediate | Direct | Indirect | Indexed;
    /// Copy the accumulator into a register or heap cell.
    Store = "STORE" takes Direct | Indirect | Indexed;
    /// Add the operand's value to the accumulator.
    Add = "ADD" takes Immediate | Direct | Indirect | Indexed;
    /// Subtract the operand's value from the accumulator.
    Sub = "SUB" takes Immediate | Direct | Indirect | Indexed;
    /// Multiply the accumulator by the operand's value.
    Mul = "MUL" takes Immediate | Direct | Indirect | Indexed;
    /// Divide the accumulator by the operand's value, rounding toward zero.
    Div = "DIV" takes Immediate | Direct | Indirect | Indexed;
    /// Continue at a label.
    Jump = "JUMP" | "JMP" takes Label;
    /// Continue at a label if the accumulator is greater than zero.
    Jgtz = "JGTZ" takes Label;
    /// Continue at a label if the accumulator is zero.
    Jzero = "JZERO" takes Label;
    /// Read the next input value into a register or heap cell.
    Read = "READ" takes Direct | Indirect | Indexed;
    /// Write the operand's value to the output.
    Write = "WRITE" takes Immediate | Direct | Indirect | Indexed;
    /// Stop the program.
    Halt = "HALT";
}

// Two rows that share a spelling would make `from_str` depend on table order.
const _: () = assert!(spellings_are_unique(), "two instructions share a spelling");

impl Mnemonic {
    /// The canonical name followed by the aliases.
    fn spellings(self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.name()).chain(self.aliases().iter().copied())
    }
}

/// Parses an instruction name, ignoring ASCII case: `load`, `LOAD` and `Load`
/// are the same instruction.
impl FromStr for Mnemonic {
    type Err = UnknownMnemonic;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|mnemonic| mnemonic.spellings().any(|name| name.eq_ignore_ascii_case(text)))
            .ok_or_else(|| UnknownMnemonic(text.into()))
    }
}

impl fmt::Display for Mnemonic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The text is not the name of a standard instruction.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a standard instruction")]
pub struct UnknownMnemonic(pub Box<str>);

const fn spellings_are_unique() -> bool {
    let mut all = [""; 64];
    let mut count = 0;
    let mut row = 0;
    while row < Mnemonic::ALL.len() {
        let mnemonic = Mnemonic::ALL[row];
        all[count] = mnemonic.name();
        count += 1;
        let mut alias = 0;
        while alias < mnemonic.aliases().len() {
            all[count] = mnemonic.aliases()[alias];
            count += 1;
            alias += 1;
        }
        row += 1;
    }
    let mut i = 0;
    while i < count {
        let mut j = i + 1;
        while j < count {
            if all[i].eq_ignore_ascii_case(all[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_aliases_in_any_case() {
        assert_eq!("load".parse(), Ok(Mnemonic::Load));
        assert_eq!("Jmp".parse(), Ok(Mnemonic::Jump));
        assert_eq!("JUMP".parse(), Ok(Mnemonic::Jump));
        assert_eq!("POW".parse::<Mnemonic>(), Err(UnknownMnemonic("POW".into())));
    }

    #[test]
    fn display_round_trips_through_from_str() {
        for &mnemonic in Mnemonic::ALL {
            assert_eq!(mnemonic.to_string().parse(), Ok(mnemonic));
        }
    }

    #[test]
    fn docs_are_single_trimmed_sentences() {
        for &mnemonic in Mnemonic::ALL {
            let doc = mnemonic.doc();
            assert!(doc.ends_with('.') && doc == doc.trim(), "{mnemonic}: {doc:?}");
        }
    }
}
