# Coverage check

Checks that tests cover every line of Bevy's crates, except for those listed in [`coverage-exceptions.toml`](../../coverage-exceptions.toml).
It fails on:

- a line that was compiled but never executed, and has no exception
- code that no run compiled, and that has no exception
- an exception that no longer applies

## Measure

Coverage comes from [`cargo-llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov), as LCOV reports.
For one crate with its default features and with all of them:

```sh
cargo llvm-cov clean --workspace
cargo llvm-cov --no-report --package bevy_color
cargo llvm-cov --no-report --package bevy_color --all-features
cargo llvm-cov report --package bevy_color --lcov --output-path target/bevy_color.lcov
```

Reports from other checkouts and systems work too, if they were made from the same commit.

## Check

From the root of the repository:

```sh
cargo run -p coverage-check -- --lcov target/bevy_color.lcov bevy_color
```

- Repeat `--lcov` to join reports. A line counts if any of them has it as executed.
- Name crates by their folder below `crates/`, such as `bevy_ecs` or `bevy_ecs/macros`. A folder includes the crates inside it. Without a name, all crates are checked.
- The exit code is 0 if everything passed, 1 if something was found, and 2 if the input can't be used.

A finding looks like this, with the function's name and the code as an exception has to spell them:

```text
crates/bevy_color/src/srgba.rs:169: uncovered in Srgba::from_hex: unreachable!()
```

## Exceptions

`coverage-exceptions.toml` explains the format. A person approves every entry.

- The quoted code has to match whole lines, and none of them may be executed.
- An entry for a function that isn't compiled quotes its first line and covers the whole function. Quote the whole function to be told when it changes.
- An uncovered `}` after an `if` without `else` means that the condition was never false.

## What isn't counted

- **Test code:** items with `#[test]` or `#[cfg(test)]`, files of such modules, and the folders `tests`, `examples` and `benches`. Tests are nearly always covered, so they would only improve the numbers, and their uncovered lines are mostly messages for failures.
- **Constants and declarations.** They have no code that could be executed, so a file with nothing else is fine without a report.

## How it finds code that wasn't compiled

Reports leave out such code without a word. So the tool parses each source file and expects at least one line in a report for each:

- function with a body, also in the definition or the arguments of a macro
- closure outside of functions
- statement, match arm or arm of `cfg_select!`, `cfg_if!` or Bevy's `cfg` macros that is conditional and inside a function

## What it can't find

- **Conditional fields and arguments** inside an expression. Reports count all lines of the expression around them.
- **Conditional code that isn't a function in other macros**, and arms without braces.
- **Code that a derive or another procedural macro writes.** Reports count it at the attribute, all of it as one line.
- **What only the compiler runs:** constants, and macros used in them. A `const fn` is measured like any function, so one that only constants call is uncovered.
- **Parts of a line.** One with `?` counts as covered even if there never was an error.
- **Which type a generic function or macro ran with.** One type is enough.
- **Reports from another commit**, unless a file is missing or shorter than the report says.

## Tests

`tests/fixtures/sample` is a small workspace with one of each kind of code, and the two reports next to it are real measurements.
After a change there, run `tests/fixtures/measure.sh`.
