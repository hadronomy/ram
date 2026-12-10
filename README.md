<div align="center">
  <img src="/.github/images/github-header-image.webp" alt="GitHub Header Image" width="auto" />

  <!-- MIT License -->
  <a href="https://github.com/hadronomy/ram/blob/main/LICENSE">
    <img
      alt="Content License"
      src="https://img.shields.io/github/license/hadronomy/ram?style=for-the-badge&logo=starship&color=ee999f&logoColor=D9E0EE&labelColor=302D41"
    />
  </a>

  <!-- GitHub Repo Stars -->
  <a href="https://github.com/hadronomy/ram/stargazers">
    <img
      alt="Stars"
      src="https://img.shields.io/github/stars/hadronomy/ram?style=for-the-badge&logo=starship&color=c69ff5&logoColor=D9E0EE&labelColor=302D41"
    />
  </a>

  <!-- CodSpeed Badge -->
  <a href="https://codspeed.io/hadronomy/ram?utm_source=badge">
    <img
      alt="CodSpeed"
      src="https://img.shields.io/endpoint?url=https://codspeed.io/badge.json&style=for-the-badge&logo=codspeed&logoColor=D9E0EE&labelColor=302D41"
    />
  </a>
  <p></p>
  <span>
    <code>RAM</code> <i>(Random Access Machine)</i> <strong>language</strong> and <strong>emulator</strong>.
  </span>
  <p></p>
  <a href="#about-this-project">About</a> •
  <a href="#usage">Usage</a> •
  <a href="#requirements">Requirements</a> •
  <a href="#license">License</a>
  <hr />

</div>

## About This Project

This project aims to develop a complete ecosystem for the Random Access Machine (RAM) model of computation. `RAM` provides both a formally defined **language** based on this model and a robust **emulator** to execute programs written in that language.

### Objectives

*   **Formal Language Definition:** Define a clear, consistent, and unambiguous specification for the RAM programming language.
*   **Accurate Emulation:** Implement an emulator that faithfully executes RAM programs according to the defined semantics.
*   **Performance:** Strive for reasonable performance in the emulator to handle non-trivial programs.
*   **Educational Resource:** Serve as a practical tool and codebase for learning about the RAM model, theoretical computer science concepts, and potentially compiler/interpreter design.
*   **(Future) LLVM Backend:** Explore replacing the emulator with an LLVM-based backend for potentially higher performance code generation.
*   **(Future) Extensibility:** Design the core components with potential future extensions in mind, such as debugging tools, visualization, or integration with other systems.

> [!CAUTION]
> This project is under heavy development
> It's not in any way stable or even functional in some cases.
> **Until the first release** the `main` branch is not guaranteed
> to work in any way.

## Usage

### Installation

RAM is available as an npm package. You can install it globally using npm, yarn, or pnpm:

```bash
# Using npm
npm install -g @ramlang/cli

# Using yarn
yarn global add @ramlang/cli

# Using pnpm
pnpm add -g @ramlang/cli
```

After installation, you should have access to the `ram` command in your terminal.

### Verifying Installation

To verify that RAM is installed correctly, run:

```bash
ram --version
```

### Available Commands

```bash
# Create a package in a new directory
ram init <name>

# Run a package, or one file
ram run [path] [--input <values>]

# Report what is wrong with a package, or one file
ram validate [path] [--ast] [--reprint] [--show-cfg] [--show-hir] [--link-map]

# Start the Language Server Protocol (LSP) server
ram server

# Display help information
ram help

# Display version information
ram version
```

`path` is a `.ram` file, or a directory in a package. Without it, a command
works on the package of the current directory.

### Example Program

This program reads two numbers and writes their sum:

```
# Adds two numbers.
reg sum

        read 1
        read 2
        load 1
        add 2
        store sum
        write sum
        halt
```

Save it as `add.ram` and run it:

```bash
ram run add.ram --input "5 7"
# Output: [12]
```

### Packages

A program of several files is a package: a directory with a `ram.toml` and
its modules under `src`. `ram init sums` makes one. Modules share labels,
registers and constants with `pub` and `use`:

```
# src/main.ram
use io::print

        jump print
```

See [Modules](https://ram.hadronomy.dev/docs/language/modules) for the whole
system.

For more detailed information about the RAM language and its usage, refer to the [documentation](https://ram.hadronomy.dev/docs).

## Requirements

- mise - [Installation](https://mise.jdx.dev)
- mold - [Installation](https://github.com/rui314/mold)
- rustup/cargo - [Installation](https://rustup.rs)

`mise` Is used to manage the project dependencies and environment.
To ensure that you have the needed tools installed, run the following command:

```bash
mise trust
mise install
```

## Compilation Pipeline

The RAM compiler follows a multi-stage pipeline to transform source code into executable instructions. The following diagrams illustrate the compilation process from different perspectives.

### Sequence Diagram

```mermaid
sequenceDiagram
    participant Source as Source Code
    participant Lexer
    participant Parser
    participant CST as Concrete Syntax Tree
    participant AST as Abstract Syntax Tree
    participant HIR as High-level IR
    participant Analysis as Checks
    participant VM as VM Program
    participant Execution as VM Execution

    Source->>Lexer: Text input
    Lexer->>Parser: Token stream
    Parser->>CST: Syntax events
    CST->>AST: Node transformation
    AST->>HIR: Item trees, imports, module bodies
    HIR->>HIR: Link the package

    HIR->>Analysis: Resolve instructions
    Analysis->>Analysis: Control flow graph
    Analysis->>Analysis: Constant propagation
    Analysis-->>HIR: Lints

    HIR->>VM: Generate VM program
    VM->>Execution: Execute instructions
```

### Component Graph

```mermaid
graph TD
    A[Source Code] --> B[Lexer]
    B --> C[Parser]
    C --> D[CST - Concrete Syntax Tree]
    D --> E[AST - Abstract Syntax Tree]
    E --> F[Item trees and def map]
    F --> G[Module bodies]
    G --> L[Linked body]
    L --> H[Checks: ops, CFG, flow, lints]
    L --> I[VM Program]
    I --> J[Virtual Machine Execution]
```

### Pipeline Stages

Every stage from the syntax tree on is a salsa query on `ram_ide::RootDatabase`, which the CLI and the language server share. The inputs are source files and packages: a package is a root directory, its `ram.toml` and its modules. Each query result is memoized, and after an edit salsa computes again only the results whose inputs changed. `use ram_ide::prelude::*` brings every query into scope: `file.parse(db)`, `package.def_map(db)`, `module.body(db)`, `package.linked_body(db)`, `package.lints(db)`, `package.program(db)` and `file.diagnostics(db)`. `project_model` is the only crate that reads the disk: it finds packages and loads their files.

`ram server` runs the language server (`ram_lsp`). It reads every package in the workspace folders on a loader thread, and the editor reports changed files to it. One main loop owns the database and applies every edit in the order the editor sent it. Requests and checks run on worker threads, each with a snapshot of the database. An edit cancels the snapshots that are still running, and a check stops midway instead of finishing first. Requests run before checks, and one worker takes only requests, so the editor's requests never wait for diagnostics. A bug that makes a request panic gets an `InternalError` answer, and the server keeps running. The features themselves live in `ram_ide`, on byte offsets, so the server only converts the protocol. It offers diagnostics, semantic highlighting, completion of instructions, labels and `use` paths, hover with what an instruction does and the values constant propagation knows, hover on names with their register numbers and constant values, go to definition, references, highlights and rename across modules, an outline of the labels, and the control flow graph as a Mermaid diagram through the `ram/controlFlowGraph` request.

1.  **Lexer** (`ram_parser::Lexed`): Splits the source text into tokens. Each token is a kind and a start offset; no text is copied.

2.  **Parser** (`ram_parser::parse`): A recursive descent parser that reads token kinds and writes a flat list of events. It skips whitespace and comments, and it recovers from errors line by line.

3.  **CST** (`ram_syntax::parse`): Replays the events into a lossless syntax tree that keeps every byte of the source, whitespace and comments included, and collects the syntax errors next to it.

4.  **AST** (`ram_syntax::ast`): Typed views over the tree, generated from the grammar in `crates/ram_syntax/ram.ungram` by `cargo xtask codegen`. Each view is a `Copy` reference into the tree, and `AstPtr` keeps a position that outlives it.

5.  **HIR** (`hir`): Four steps, each a query. `file.item_tree(db)` lists what a file defines and imports, and an edit inside the code leaves it equal. `package.def_map(db)` gives each module its path from its file's path and resolves every `use` line in one pass. `module.body(db)` lowers a module to instructions and labels in typed arenas, with each name resolved through the module's scope, and a source map holds the positions. `package.linked_body(db)` puts the reached modules into one body, numbers the named registers, and adds a `HALT` where a module's code can run past its end. Its link map says where each part came from, so a lint or a fault points at the right file.

6.  **Checks** (`hir_analysis`): Four queries on the linked body, each built on the one before. `package.ops(db)` resolves each instruction against the database's instruction set, plugins included. `package.cfg(db)` groups the instructions into basic blocks. `package.flow(db)` runs conditional constant propagation to find which blocks and jumps can run. `package.lints(db)` reports unknown instructions, wrong operands, unreachable code, conditional jumps that always go one way, and loops that never reach `HALT`. The analyses share one dataflow solver, and the lints name instructions, not ranges, so an edit that only moves code reuses all four queries. `ram validate --show-cfg` draws the graph.

7.  **VM Program** (`ram_vm::Program`): `package.program(db)` checks the linked body against the instruction set once and resolves its jumps, so the machine runs with no lookups left to do.

8.  **Virtual Machine Execution** (`ram_vm::Machine`): The final stage where the VM interprets the generated program, executing instructions sequentially and manipulating the virtual machine's memory and registers to run the code.

## License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) for details.
