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

The RAM CLI provides several commands:

```bash
# Run a RAM program
ram run <program-file> [--input <values>] [--memory]

# Validate a RAM program
ram validate <program-file> [--ast] [--reprint] [--show-cfg] [--show-hir]

# Start the Language Server Protocol (LSP) server
ram server

# Display help information
ram help

# Display version information
ram version
```

### Running a Program

To run a RAM program, use the `run` command:

```bash
# Run a program with input values
ram run program.ram --input "5 7"

# Run a program and display memory contents after execution
ram run program.ram --memory
```

### Example Program

Here's a simple RAM program that adds two numbers:

```
# Simple RAM program that adds two numbers
LOAD 1    # Load value from address 1
ADD 2     # Add value from address 2
STORE 3   # Store result in address 3
HALT      # Stop execution
```

Save this to a file (e.g., `add.ram`) and run it with:

```bash
ram run add.ram --input "5 7"
```

The program will load the value 5 from address 1, add the value 7 from address 2, and store the result (12) in address 3.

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
    AST->>HIR: Lowering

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
    E --> G[HIR - High-level Intermediate Representation]
    G --> H[Checks: ops, CFG, flow, lints]
    G --> I[VM Program]
    I --> J[Virtual Machine Execution]
```

### Pipeline Stages

Every stage from the syntax tree on is a salsa query on `ram_ide::RootDatabase`, which the CLI and the language server share. A source file is the only input. Each query result is memoized, and after an edit salsa computes again only the results whose inputs changed. `use ram_ide::prelude::*` brings every query into scope: `file.parse(db)`, `file.body(db)`, `file.lints(db)`, `file.program(db)` and `file.diagnostics(db)`.

`ram server` runs the language server (`ram_lsp`). One main loop owns the database and applies every edit in the order the editor sent it. Requests and checks run on worker threads, each with a snapshot of the database. An edit cancels the snapshots that are still running, and a check stops midway instead of finishing first. Requests run before checks, and one worker takes only requests, so the editor's requests never wait for diagnostics. A bug that makes a request panic gets an `InternalError` answer, and the server keeps running. The features themselves live in `ram_ide`, on byte offsets, so the server only converts the protocol. It offers diagnostics, semantic highlighting, completion of instructions and labels, hover with what an instruction does and the values constant propagation knows, go to definition, references, highlights and rename for labels, an outline of the labels, and the control flow graph as a Mermaid diagram through the `ram/controlFlowGraph` request.

1.  **Lexer** (`ram_parser::Lexed`): Splits the source text into tokens. Each token is a kind and a start offset; no text is copied.

2.  **Parser** (`ram_parser::parse`): A recursive descent parser that reads token kinds and writes a flat list of events. It skips whitespace and comments, and it recovers from errors line by line.

3.  **CST** (`ram_syntax::parse`): Replays the events into a lossless syntax tree that keeps every byte of the source, whitespace and comments included, and collects the syntax errors next to it.

4.  **AST** (`ram_syntax::ast`): Typed views over the tree, generated from the grammar in `crates/ram_syntax/ram.ungram` by `cargo xtask codegen`. Each view is a `Copy` reference into the tree, and `AstPtr` keeps a position that outlives it.

5.  **HIR** (`hir::lower`): Lowers the tree to a `Body` and a `BodySourceMap`. The body holds instructions and labels in typed arenas, with every label resolved and no text positions. The source map holds the positions, and a diagnostic for each part that does not lower, so an edit that only moves code gives an equal body.

6.  **Checks** (`hir_analysis`): Four queries, each built on the one before. `file.ops(db)` resolves each instruction against the database's instruction set, plugins included. `file.cfg(db)` groups the instructions into basic blocks. `file.flow(db)` runs conditional constant propagation to find which blocks and jumps can run. `file.lints(db)` reports unknown instructions, wrong operands, unreachable code, conditional jumps that always go one way, and loops that never reach `HALT`. The analyses share one dataflow solver, and the lints name instructions, not ranges, so an edit that only moves code reuses all four queries. `ram validate --show-cfg` draws the graph.

7.  **VM Program** (`ram_vm::Program`): Translates the analyzed HIR into a format specifically designed for execution by the target virtual machine.

8.  **Virtual Machine Execution** (`ram_vm::Machine`): The final stage where the VM interprets the generated program, executing instructions sequentially and manipulating the virtual machine's memory and registers to run the code.

## License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) for details.
