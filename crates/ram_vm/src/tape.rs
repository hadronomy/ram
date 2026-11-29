//! The input and output tapes.

/// The input and output tapes of the RAM model. `READ` takes the next value
/// from the input; `WRITE` appends to the output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tape {
    input: Vec<i64>,
    /// How many input values `READ` has taken so far.
    position: usize,
    pub output: Vec<i64>,
}

impl Tape {
    pub fn new(input: Vec<i64>) -> Self {
        Self { input, position: 0, output: Vec::new() }
    }

    pub(crate) fn read(&mut self) -> Option<i64> {
        let value = self.input.get(self.position).copied()?;
        self.position += 1;
        Some(value)
    }
}
