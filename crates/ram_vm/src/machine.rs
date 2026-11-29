//! Running a compiled program.

use ram_core::{Fault, FaultKind, Pc, Register};

use crate::program::{Op, Program, Target, Value};
use crate::storage::{Heap, Registers};
use crate::tape::Tape;

/// How a run ended when nothing went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Halted {
    /// How many instructions ran, counting the final `HALT`.
    pub steps: u64,
}

/// The state of the RAM model while a [`Program`] runs.
#[derive(Debug, Clone)]
pub struct Machine<'p> {
    program: &'p Program,
    registers: Registers,
    heap: Heap,
    pc: Pc,
    steps: u64,
}

/// What the machine does after an instruction.
enum Flow {
    Next,
    Jump(Pc),
    Halt,
}

impl<'p> Machine<'p> {
    /// A machine at the first instruction, with every register and heap cell
    /// zero.
    pub fn new(program: &'p Program) -> Self {
        Self {
            program,
            registers: Registers::with_len(program.register_count()),
            heap: Heap::default(),
            pc: Pc::default(),
            steps: 0,
        }
    }

    /// Runs until `HALT` or the end of the program.
    pub fn run(&mut self, tape: &mut Tape) -> Result<Halted, Fault> {
        self.run_for(tape, u64::MAX)
    }

    /// Runs like [`run`](Self::run), but stops with
    /// [`FaultKind::StepLimit`] before instruction number `max_steps + 1`.
    pub fn run_for(&mut self, tape: &mut Tape, max_steps: u64) -> Result<Halted, Fault> {
        while let Some(op) = self.program.get(self.pc) {
            if self.steps == max_steps {
                return Err(Fault { pc: self.pc, kind: FaultKind::StepLimit(max_steps) });
            }
            self.steps += 1;
            match self.step(op, tape) {
                Ok(Flow::Next) => self.pc = self.pc.next(),
                Ok(Flow::Jump(target)) => self.pc = target,
                Ok(Flow::Halt) => break,
                Err(kind) => return Err(Fault { pc: self.pc, kind }),
            }
        }
        Ok(Halted { steps: self.steps })
    }

    #[inline]
    fn step(&mut self, op: Op, tape: &mut Tape) -> Result<Flow, FaultKind> {
        let acc = self.acc();
        let new_acc = match op {
            Op::Load(value) => self.read(value)?,
            Op::Add(value) => acc.checked_add(self.read(value)?).ok_or(FaultKind::Overflow)?,
            Op::Sub(value) => acc.checked_sub(self.read(value)?).ok_or(FaultKind::Overflow)?,
            Op::Mul(value) => acc.checked_mul(self.read(value)?).ok_or(FaultKind::Overflow)?,
            Op::Div(value) => match self.read(value)? {
                0 => return Err(FaultKind::DivisionByZero),
                divisor => acc.checked_div(divisor).ok_or(FaultKind::Overflow)?,
            },
            Op::Unary(run) => run(acc)?,
            Op::Binary(run, value) => run(acc, self.read(value)?)?,
            Op::Store(target) => {
                self.write(target, acc)?;
                return Ok(Flow::Next);
            }
            Op::Read(target) => {
                let input = tape.read().ok_or(FaultKind::InputExhausted)?;
                self.write(target, input)?;
                return Ok(Flow::Next);
            }
            Op::Write(value) => {
                tape.output.push(self.read(value)?);
                return Ok(Flow::Next);
            }
            Op::Jump(target) => return Ok(Flow::Jump(target)),
            Op::JumpIfPositive(target) if acc > 0 => return Ok(Flow::Jump(target)),
            Op::JumpIfZero(target) if acc == 0 => return Ok(Flow::Jump(target)),
            Op::JumpIfPositive(_) | Op::JumpIfZero(_) => return Ok(Flow::Next),
            Op::Halt => return Ok(Flow::Halt),
        };
        self.registers.set(Register::ACC, new_acc);
        Ok(Flow::Next)
    }

    #[inline]
    fn read(&self, value: Value) -> Result<i64, FaultKind> {
        match value {
            Value::Immediate(number) => Ok(number),
            Value::Register(register) => Ok(self.registers.get(register)),
            Value::Indirect(pointer) => self.heap.get(self.registers.get(pointer)),
            Value::Indexed { base, index } => self.heap.get(self.indexed(base, index)?),
        }
    }

    #[inline]
    fn write(&mut self, target: Target, value: i64) -> Result<(), FaultKind> {
        match target {
            Target::Register(register) => {
                self.registers.set(register, value);
                Ok(())
            }
            Target::Indirect(pointer) => self.heap.set(self.registers.get(pointer), value),
            Target::Indexed { base, index } => self.heap.set(self.indexed(base, index)?, value),
        }
    }

    fn indexed(&self, base: i64, index: Register) -> Result<i64, FaultKind> {
        let offset = self.registers.get(index);
        base.checked_add(offset).ok_or(FaultKind::BadAddress(base.saturating_add(offset)))
    }

    /// The accumulator, which is register 0.
    pub fn acc(&self) -> i64 {
        self.registers.get(Register::ACC)
    }

    pub fn registers(&self) -> &Registers {
        &self.registers
    }

    /// Lets a caller set registers before the run, as an initial state.
    pub fn registers_mut(&mut self) -> &mut Registers {
        &mut self.registers
    }

    pub fn heap(&self) -> &Heap {
        &self.heap
    }

    /// Lets a caller set heap cells before the run, as an initial state.
    pub fn heap_mut(&mut self) -> &mut Heap {
        &mut self.heap
    }
}
