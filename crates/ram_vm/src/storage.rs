//! The register file and the heap.

use ram_core::{FaultKind, Register};

/// The register file. Register 0 is the accumulator, and a register nobody has
/// written reads as zero.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registers {
    values: Vec<i64>,
}

impl Registers {
    /// A register file with room for `len` registers, all zero.
    pub(crate) fn with_len(len: usize) -> Self {
        Self { values: vec![0; len] }
    }

    #[inline]
    pub fn get(&self, register: Register) -> i64 {
        self.values.get(register.index()).copied().unwrap_or(0)
    }

    #[inline]
    pub fn set(&mut self, register: Register, value: i64) {
        let index = register.index();
        if index >= self.values.len() {
            self.values.resize(index + 1, 0);
        }
        self.values[index] = value;
    }
}

const PAGE_SIZE: usize = 4096;
const PAGE_SHIFT: u32 = PAGE_SIZE.trailing_zeros();

/// Heap memory, which indirect and indexed operands address.
///
/// Pages are allocated on first write, so a program can use a few far-apart
/// addresses cheaply. Every address from 0 to 2^30 - 1 reads as zero until
/// it is written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Heap {
    pages: Vec<Option<Box<[i64]>>>,
}

impl Heap {
    /// One past the largest valid address. 2^30 cells in pages of 2^12 is at
    /// most 2^18 pages, or 8 GiB if a program writes every one.
    pub const END: i64 = 1 << 30;

    #[inline]
    pub fn get(&self, address: i64) -> Result<i64, FaultKind> {
        let (page, offset) = locate(address)?;
        Ok(self.pages.get(page).and_then(Option::as_ref).map_or(0, |page| page[offset]))
    }

    #[inline]
    pub fn set(&mut self, address: i64, value: i64) -> Result<(), FaultKind> {
        let (page, offset) = locate(address)?;
        if page >= self.pages.len() {
            self.pages.resize(page + 1, None);
        }
        self.pages[page].get_or_insert_with(|| vec![0; PAGE_SIZE].into_boxed_slice())[offset] =
            value;
        Ok(())
    }
}

/// Splits an address into its page and the offset inside that page.
#[inline]
fn locate(address: i64) -> Result<(usize, usize), FaultKind> {
    match usize::try_from(address) {
        Ok(index) if address < Heap::END => Ok((index >> PAGE_SHIFT, index & (PAGE_SIZE - 1))),
        _ => Err(FaultKind::BadAddress(address)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_read_zero_until_written() {
        let mut registers = Registers::with_len(2);
        let far = Register::new(9);
        assert_eq!(registers.get(far), 0);
        registers.set(far, 7);
        assert_eq!(registers.get(far), 7);
    }

    #[test]
    fn heap_covers_zero_to_end() {
        let mut heap = Heap::default();
        assert_eq!(heap.get(Heap::END - 1), Ok(0));
        heap.set(Heap::END - 1, 5).unwrap();
        assert_eq!(heap.get(Heap::END - 1), Ok(5));
        assert_eq!(heap.set(Heap::END, 1), Err(FaultKind::BadAddress(Heap::END)));
        assert_eq!(heap.get(-1), Err(FaultKind::BadAddress(-1)));
    }
}
