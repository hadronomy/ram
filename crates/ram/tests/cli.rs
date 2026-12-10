//! The `ram` binary on the packages in `tests/cli/`, as a user runs it. Run
//! with `UPDATE_EXPECT=1` to accept a change.

#![expect(
    clippy::needless_raw_string_hashes,
    reason = "expect-test writes every snapshot as a raw string with hashes"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use expect_test::{Expect, expect};

/// Runs `ram args` in `dir` and returns its exit code, stdout and stderr in
/// one text.
///
/// The environment is cleared so that a report draws the same way on every
/// machine: no color, Unicode lines, and the width of a pipe.
fn ram(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ram"))
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("NO_COLOR", "1")
        .env("LANG", "en_US.UTF-8")
        .env("TERM", "xterm")
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let code = output.status.code().unwrap();
    format!("exit {code}\n--- stdout\n{stdout}--- stderr\n{stderr}")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli").join(name)
}

/// An empty directory of its own for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ram-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn check(dir: &Path, args: &[&str], expect: &Expect) {
    expect.assert_eq(&ram(dir, args));
}

#[test]
fn a_package_of_three_modules_runs_from_its_directory() {
    check(
        &fixture("average"),
        &["run", "--input", "4 6 0"],
        &expect![[r#"
        exit 0
        --- stdout
        Output: [5]
        --- stderr
    "#]],
    );
}

#[test]
fn a_directory_inside_a_package_runs_the_package() {
    check(
        &fixture("average/src"),
        &["run", "--input", "1 2 0"],
        &expect![[r#"
        exit 0
        --- stdout
        Output: [1]
        --- stderr
    "#]],
    );
}

#[test]
fn a_fault_shows_the_line_in_the_module_where_it_happened() {
    check(
        &fixture("average"),
        &["run", "--input", "0"],
        &expect![[r#"
        exit 1
        --- stdout
        Output: []
        --- stderr
        ram::vm::division_by_zero

          × division by zero
           ╭─[src/math.ram:5:9]
         4 │         load sum
         5 │         div count
           ·         ────┬────
           ·             ╰── this instruction
         6 │         write 0
           ╰────
          help: check the divisor with JZERO first

        Error: ram::run_error

          × Failed to execute command
          ╰─▶ Run error: the program stopped with a fault

    "#]],
    );
}

#[test]
fn validate_prints_the_linked_program_and_where_each_part_went() {
    check(
        &fixture("average"),
        &["validate", "--show-hir", "--link-map"],
        &expect![[r#"
        exit 0
        --- stdout
                       JUMP io::read_all
        io::read_all:  READ 0
                       JZERO math::average
                       ADD 1
                       STORE 1
                       LOAD 2
                       ADD =1
                       STORE 2
                       JUMP io::read_all
        math::average: LOAD 1
                       DIV 2
                       WRITE 0
                       HALT
        segments:
             0..1    main (src/main.ram)
             1..9    io (src/io.ram)
             9..13   math (src/math.ram)
        registers:
             1  sum (src/io.ram)
             2  count (src/io.ram)
        labels:
             1  io::read_all
             9  math::average
        --- stderr
          ☞ src/io.ram
          ╰─▶   ☞ Advice: this jump goes on in module `math`
                 ╭─[src/io.ram:8:9]
               7 │         read 0
               8 │         jzero average
                 ·         ──────┬──────
                 ·               ╰── here
               9 │         add sum
                 ╰────

          ☞ src/main.ram
          ╰─▶   ☞ Advice: this jump goes on in module `io`
                 ╭─[src/main.ram:4:9]
               3 │
               4 │         jump read_all
                 ·         ──────┬──────
                 ·               ╰── here
                 ╰────

    "#]],
    );
}

#[test]
fn each_file_reports_its_problems_against_its_own_text() {
    check(
        &fixture("broken"),
        &["validate"],
        &expect![[r#"
        exit 1
        --- stdout
        --- stderr
          × src/io.ram
          ╰─▶   × Error: expected a number or a label
                 ╭─[src/io.ram:2:16]
               1 │ pub print:
               2 │         write =
                 ·                ┬
                 ·                ╰── here
               3 │         halt
                 ╰────

          × src/main.ram
          ├─▶   × Error: `io::missing` does not exist
          │      ╭─[src/main.ram:1:17]
          │    1 │ use io::{print, missing}
          │      ·                 ───┬───
          │      ·                    ╰── here
          │    2 │
          │      ╰────
          ╰─▶   ☞ Advice: this jump goes on in module `io`
                 ╭─[src/main.ram:4:9]
               3 │         load =1
               4 │         jump print
                 ·         ─────┬────
                 ·              ╰── here
                 ╰────

        2 errors
    "#]],
    );
}

#[test]
fn errors_stop_a_run_and_advice_is_left_out() {
    check(
        &fixture("broken"),
        &["run", "--input", "1"],
        &expect![[r#"
        exit 1
        --- stdout
        --- stderr
          × src/io.ram
          ╰─▶   × Error: expected a number or a label
                 ╭─[src/io.ram:2:16]
               1 │ pub print:
               2 │         write =
                 ·                ┬
                 ·                ╰── here
               3 │         halt
                 ╰────

          × src/main.ram
          ╰─▶   × Error: `io::missing` does not exist
                 ╭─[src/main.ram:1:17]
               1 │ use io::{print, missing}
                 ·                 ───┬───
                 ·                    ╰── here
               2 │
                 ╰────

        Error: ram::run_error

          × Failed to execute command
          ╰─▶ Run error: could not run the program: 2 errors

    "#]],
    );
}

#[test]
fn a_lone_file_runs_without_a_package() {
    let dir = scratch("lone");
    std::fs::write(dir.join("echo.ram"), "READ 1\nWRITE 1\nHALT\n").unwrap();
    check(
        &dir,
        &["run", "echo.ram", "--input", "7"],
        &expect![[r#"
        exit 0
        --- stdout
        Output: [7]
        --- stderr
    "#]],
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_program_that_never_reads_asks_for_no_input() {
    let dir = scratch("no_input");
    std::fs::write(dir.join("seven.ram"), "WRITE =7\nHALT\n").unwrap();
    check(
        &dir,
        &["run", "seven.ram"],
        &expect![[r#"
        exit 0
        --- stdout
        Output: [7]
        --- stderr
    "#]],
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_directory_outside_any_package_is_an_error() {
    let dir = scratch("nowhere");
    check(
        &dir,
        &["validate"],
        &expect![[r#"
        exit 1
        --- stdout
        --- stderr
        Error:   × no `ram.toml` in `.` or a directory above it
          help: pass a `.ram` file, or create a package with `ram init`

    "#]],
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn init_creates_a_package_that_runs() {
    let dir = scratch("init");
    check(
        &dir,
        &["init", "sums"],
        &expect![[r#"
        exit 0
        --- stdout
        Created package `sums`. Run it with `ram run sums`.
        --- stderr
    "#]],
    );
    check(
        &dir.join("sums"),
        &["validate"],
        &expect![[r#"
        exit 0
        --- stdout
        --- stderr
    "#]],
    );
    check(
        &dir.join("sums"),
        &["run", "--input", "1 2 3 0"],
        &expect![[r#"
        exit 0
        --- stdout
        Output: [6]
        --- stderr
    "#]],
    );
    check(
        &dir,
        &["init", "sums"],
        &expect![[r#"
        exit 1
        --- stdout
        --- stderr
        Error:   × `sums` already exists and is not empty

    "#]],
    );
    check(
        &dir,
        &["init", "2sums"],
        &expect![[r#"
        exit 1
        --- stdout
        --- stderr
        Error:   × `2sums` is not a valid package name
          help: use a letter, then letters, digits or `_`

    "#]],
    );
    std::fs::remove_dir_all(dir).unwrap();
}
