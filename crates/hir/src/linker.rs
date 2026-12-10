//! Joins the modules of a package into one body.
//!
//! This is symbol resolution and relocation, as in any linker: give every
//! symbol its final value, then patch every use. A label's value is the index
//! of the instruction it names, and a register's value is its number. The
//! result is a plain [`Body`], so the analyses and the VM read a package the
//! way they read a single file.

use std::collections::{HashMap, HashSet};

use base_db::{Db, File, ModulePath, Package};
use la_arena::{ArenaMap, Idx, RawIdx};
use ram_core::{Mnemonic, Opcode, Operand, Register};

use crate::body::{
    Body, Broken, Instruction, InstructionId, Label, LabelId, LabelRef, ModuleBody,
    ModuleInstructionId, ModuleLabelId, Name, RegisterRef,
};
use crate::def_map::{Def, DefMap, ModuleId};
use crate::item_tree::ItemKind;
use crate::module_body::Module;
use crate::{FileExt as _, PackageExt as _};

/// Where each part of the linked body came from.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LinkMap {
    origins: ArenaMap<InstructionId, Origin>,
    instructions: HashMap<(File, ModuleInstructionId), InstructionId>,
    labels: ArenaMap<LabelId, (File, ModuleLabelId)>,
    linked_labels: HashMap<(File, ModuleLabelId), LabelId>,
    registers: Vec<RegisterAssignment>,
    segments: Vec<Segment>,
    diagnostics: Vec<LinkDiagnostic>,
}

/// Where a linked instruction came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A line of a module.
    Module { file: File, instruction: ModuleInstructionId },
    /// A `HALT` the linker added at the end of a module, so that running past
    /// its last line does not start the next module.
    End { file: File },
}

/// The number a named register got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterAssignment {
    pub file: File,
    pub name: Name,
    pub register: Register,
    /// Written as `reg name = number`.
    pub pinned: bool,
}

/// The instructions of one module in the linked body, in layout order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub file: File,
    pub path: ModulePath,
    /// The first instruction, as an index into the linked body.
    pub start: u32,
    /// How many instructions, with an added `HALT` counted.
    pub len: u32,
}

/// A problem only linking finds.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkDiagnostic {
    #[error("`reg {name} = {number}` names no register")]
    BadPin { file: File, name: Name, number: i64 },
    #[error("the package names more registers than the 65 536 that exist")]
    OutOfRegisters { file: File, name: Name },
}

impl LinkMap {
    pub fn origin(&self, id: InstructionId) -> Origin {
        self.origins[id]
    }

    /// Where a module's instruction landed. `None` when its module is not
    /// linked.
    pub fn instruction(&self, file: File, id: ModuleInstructionId) -> Option<InstructionId> {
        self.instructions.get(&(file, id)).copied()
    }

    /// Where a module's label landed. `None` when its module is not linked.
    pub fn linked_label(&self, file: File, id: ModuleLabelId) -> Option<LabelId> {
        self.linked_labels.get(&(file, id)).copied()
    }

    /// The module label a linked label came from.
    pub fn label(&self, id: LabelId) -> (File, ModuleLabelId) {
        self.labels[id]
    }

    /// The number of a named register of `file`. `None` when its module is
    /// not linked.
    pub fn register(&self, file: File, name: &str) -> Option<Register> {
        self.registers
            .iter()
            .find(|it| it.file == file && it.name.as_str() == name)
            .map(|it| it.register)
    }

    /// Every named register, in layout order.
    pub fn registers(&self) -> &[RegisterAssignment] {
        &self.registers
    }

    /// The linked modules, the entry first.
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn diagnostics(&self) -> &[LinkDiagnostic] {
        &self.diagnostics
    }
}

/// The modules to link, in layout order: the entry first, then every module
/// the entry reaches through imports, sorted by path. Modules nothing reaches
/// are left out.
///
/// An import reaches the module that defines the name and also the module
/// it names. `use prelude::SIDE` reaches `prelude` even when `SIDE` comes
/// from elsewhere through a `pub use` there.
fn layout(db: &dyn Db, def_map: &DefMap) -> Vec<ModuleId> {
    let Some(entry) = def_map.entry() else { return Vec::new() };
    let mut reached = HashSet::from([entry]);
    let mut queue = vec![entry];
    while let Some(module) = queue.pop() {
        let defined = def_map[module].scope.iter().map(|(_, binding)| {
            let (Def::Item(target, _) | Def::Module(target)) = binding.def;
            target
        });
        let named = def_map[module].file.item_tree(db).imports().filter_map(|(_, import)| {
            let path = if import.glob { &import.path[..] } else { import.path.split_last()?.1 };
            def_map.module(&path.iter().map(|it| it.as_str().into()).collect::<ModulePath>())
        });
        for target in defined.chain(named).collect::<Vec<_>>() {
            if reached.insert(target) {
                queue.push(target);
            }
        }
    }
    let mut rest: Vec<ModuleId> = reached.into_iter().filter(|&it| it != entry).collect();
    rest.sort_by(|&a, &b| def_map[a].path.cmp(&def_map[b].path));
    std::iter::once(entry).chain(rest).collect()
}

/// Whether control can run past the module's last line: its last
/// instruction is not a `JUMP` or a `HALT`, or a label sits after it.
/// Plugins never change control flow, so only standard opcodes count.
fn falls_off_the_end(db: &dyn Db, body: &ModuleBody) -> bool {
    if body.labels().any(|(_, label)| label.target.is_none()) {
        return true;
    }
    let Some((_, last)) = body.instructions().next_back() else { return false };
    !matches!(
        db.instruction_set().opcode(last.mnemonic.as_str()),
        Some(Opcode::Standard(Mnemonic::Jump | Mnemonic::Halt))
    )
}

pub(crate) fn link(db: &dyn Db, package: Package) -> (Body, LinkMap) {
    let def_map = package.def_map(db);
    let modules: Vec<(ModuleId, &ModuleBody)> = layout(db, def_map)
        .into_iter()
        .map(|id| (id, Module { package, file: def_map[id].file }.body(db)))
        .collect();
    let mut body = Body::default();
    let mut map = LinkMap::default();

    // Where each module lands, and whether it gets a `HALT` at its end. The
    // last module needs none: running past it ends the program.
    let mut start = 0u32;
    for (i, &(id, module_body)) in modules.iter().enumerate() {
        let halt = i + 1 < modules.len() && falls_off_the_end(db, module_body);
        let len = u32::try_from(module_body.instructions().len()).expect("fewer than 4 G lines")
            + u32::from(halt);
        let module = &def_map[id];
        map.segments.push(Segment { file: module.file, path: module.path.clone(), start, len });
        start += len;
    }
    let instruction_at = |index: u32| -> InstructionId { Idx::from_raw(RawIdx::from_u32(index)) };

    // Labels first, so that a jump into a later module finds its target.
    // The entry's labels keep their names, so a lone file links to the body
    // it always had. Other labels are qualified with their module's path.
    let segments = map.segments.clone();
    let mut labels: HashMap<(File, &Name), LabelId> = HashMap::new();
    for (i, (&(_, module_body), segment)) in modules.iter().zip(&segments).enumerate() {
        let qualify = |name: &Name| {
            if i == 0 { name.clone() } else { Name::new(&format!("{}::{name}", segment.path)) }
        };
        for (id, label) in module_body.labels() {
            let target = match label.target {
                Some(target) => Some(instruction_at(segment.start + target.into_raw().into_u32())),
                // A label after the last line names the added `HALT`, or the
                // end of the program in the last module.
                None if segment.len as usize > module_body.instructions().len() => {
                    Some(instruction_at(segment.start + segment.len - 1))
                }
                None => None,
            };
            let linked = body.labels.alloc(Label { name: qualify(&label.name), target });
            map.labels.insert(linked, (segment.file, id));
            map.linked_labels.insert((segment.file, id), linked);
            labels.insert((segment.file, &label.name), linked);
        }
    }

    assign_registers(db, &modules, def_map, &mut map);

    for (&(_, module_body), segment) in modules.iter().zip(&segments) {
        let file = segment.file;
        for (id, instruction) in module_body.instructions() {
            let operand = instruction.operand.clone().map(|operand| {
                let operand = operand?;
                let label = |label: LabelRef| match label {
                    LabelRef::Local(local) => {
                        labels.get(&(file, &module_body[local].name)).copied().ok_or(Broken)
                    }
                    LabelRef::Foreign { file, name } => {
                        labels.get(&(file, &name)).copied().ok_or(Broken)
                    }
                };
                let register = |register: RegisterRef| match register {
                    RegisterRef::Number(number) => Ok(number),
                    RegisterRef::Named { file, name } => {
                        map.register(file, name.as_str()).ok_or(Broken)
                    }
                };
                lift(operand.map_label(label).map_register(register))
            });
            let linked = body
                .instructions
                .alloc(Instruction { mnemonic: instruction.mnemonic.clone(), operand });
            map.origins.insert(linked, Origin::Module { file, instruction: id });
            map.instructions.insert((file, id), linked);
        }
        if segment.len as usize > module_body.instructions().len() {
            let halt = body
                .instructions
                .alloc(Instruction { mnemonic: Name::new(Mnemonic::Halt.name()), operand: None });
            map.origins.insert(halt, Origin::End { file });
        }
    }
    (body, map)
}

/// Moves the `Result`s of a relocated label and register out of the operand.
fn lift(
    operand: Operand<Result<LabelId, Broken>, Result<Register, Broken>>,
) -> Result<Operand<LabelId>, Broken> {
    Ok(match operand {
        Operand::Immediate(number) => Operand::Immediate(number),
        Operand::Direct(register) => Operand::Direct(register?),
        Operand::Indirect(register) => Operand::Indirect(register?),
        Operand::Indexed { base, index } => Operand::Indexed { base, index: index? },
        Operand::Label(label) => Operand::Label(label?),
    })
}

/// Pinned registers keep their number. The others are numbered above the
/// highest number any linked module writes or pins, so a name can never land
/// on a register a program uses by number.
fn assign_registers(
    db: &dyn Db,
    modules: &[(ModuleId, &ModuleBody)],
    def_map: &DefMap,
    map: &mut LinkMap,
) {
    let mut highest = 0;
    for &(id, module_body) in modules {
        for (_, instruction) in module_body.instructions() {
            if let Some(Ok(operand)) = &instruction.operand
                && let Operand::Direct(RegisterRef::Number(number))
                | Operand::Indirect(RegisterRef::Number(number))
                | Operand::Indexed { index: RegisterRef::Number(number), .. } = operand
            {
                highest = highest.max(number.index());
            }
        }
        for (_, item) in def_map[id].file.item_tree(db).items() {
            if let ItemKind::Register { pinned: Some(number) } = item.kind
                && let Ok(register) = Register::try_from(number)
            {
                highest = highest.max(register.index());
            }
        }
    }

    let mut next = highest + 1;
    for &(id, _) in modules {
        let file = def_map[id].file;
        let mut seen = HashSet::new();
        for (_, item) in file.item_tree(db).items() {
            let ItemKind::Register { pinned } = item.kind else { continue };
            if !seen.insert(&item.name) {
                continue;
            }
            let name = item.name.clone();
            let register = match pinned {
                Some(number) => match Register::try_from(number) {
                    Ok(register) => register,
                    Err(_) => {
                        map.diagnostics.push(LinkDiagnostic::BadPin { file, name, number });
                        continue;
                    }
                },
                None => match u16::try_from(next) {
                    Ok(number) => {
                        next += 1;
                        Register::new(number)
                    }
                    Err(_) => {
                        map.diagnostics.push(LinkDiagnostic::OutOfRegisters { file, name });
                        continue;
                    }
                },
            };
            map.registers.push(RegisterAssignment {
                file,
                name,
                register,
                pinned: pinned.is_some(),
            });
        }
    }
}
