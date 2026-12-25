# Coverage check

Checks that tests cover every line of Bevy's crates, except for those listed in [`coverage-exceptions.toml`](../../coverage-exceptions.toml).
It fails on:

- a line that was compiled but never executed, and has no exception
- code that no run compiled, or that the reports can't tell about, and that has no exception
- an exception that no longer applies

## Measure

Coverage comes from [`cargo-llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov), as LCOV reports.
**Make one report for each build**, that is, for each set of features and each target.
For one crate with its default features and with all of them:

```sh
cargo llvm-cov --package bevy_color --lcov --output-path target/default.lcov
cargo llvm-cov --package bevy_color --all-features --lcov --output-path target/all.lcov
```

A report made from several builds hides conditional code that one of them left out.
If the tool notices such a report, it prints a warning.

Reports from other checkouts and systems work too, if they were made from the same commit.

## Check

From the root of the repository:

```sh
cargo run -p coverage-check -- --lcov target/default.lcov --lcov target/all.lcov bevy_color
```

- Repeat `--lcov` to join reports. A line counts if any of them has it as executed.
- Name crates by their folder below `crates/`, such as `bevy_ecs` or `bevy_ecs/macros`. A folder includes the crates inside it. Without a name, all crates are checked.
- The exit code is 0 if everything passed, 1 if something was found, and 2 if the arguments or files can't be used.

A finding looks like this, with the function's name as an exception has to spell it, and the first line of the code:

```text
crates/bevy_color/src/srgba.rs:169: uncovered in Srgba::from_hex: unreachable!()
crates/bevy_vulkan_rhi/src/pipeline/cache.rs:410-411: not compiled in sync_parent: #[cfg(not(unix))]
crates/bevy_utils/src/debug_info.rs:58-59: maybe not compiled in DebugName::borrowed: #[cfg(feature = "debug")]
```

## Exceptions

`coverage-exceptions.toml` explains the format. A person approves every entry.

- An entry quotes whole lines, and none of them may be executed.
- For code that isn't compiled, or maybe not, it quotes all lines that the finding names. So any change of that code ends the exception.
- An uncovered `}` after an `if` without `else` means that the condition was never false.

## What isn't counted

- **Test code:** items with `#[test]` or `#[cfg(test)]`, files that only such modules lead to, and the folders `tests`, `examples` and `benches`. Tests are nearly always covered, so they would only improve the numbers, and their uncovered lines are mostly messages for failures.
- **Constants and declarations.** They have no code that could be executed, so a file with nothing else is fine without a report.

## How it finds code that wasn't compiled

Reports don't say what was left out. So the tool parses each source file and looks in each report for:

- functions with a body, also in the definition or the arguments of a macro
- closures outside of functions
- inside of functions, conditional statements, match arms, fields, arguments and elements, and the arms of `cfg_select!`, `cfg_if!` and the macros in Bevy's `cfg` modules

What was compiled has lines there, but so can code that was left out: a report marks all lines of an expression without branches, whatever is in it.
In this function, every line counts as executed without the feature:

```rust
fn label(source: Source) -> String {
    match source {
        Source::Local => "local".to_owned(),
        #[cfg(feature = "remote")]
        Source::Remote(address) => address.to_string(),
    }
}
```

The tool notices that, since the lines of such an expression all have the same count.
It then learns from code that has lines of its own, or clearly none, which conditions held in that build.
If that settles the condition, the code counts as compiled or not.
Otherwise it is reported as maybe not compiled, unless another report shows that it was.

## What it can't find

- **Conditional code in the arguments of other macros**, such as `vec![]` or Bevy's list of default plugins in `plugin_group!`, unless it is a function. Functions in `quote!` and its relatives are passed over too, since these don't compile them there.
- **Conditional code that shares a line with other code.** The tool goes by lines.
- **Conditional functions declared inside an expression**, if a report marks that expression as described above.
- **Functions that do nothing with a value that can't exist:** those of an `impl` for `!` that take `self`, and those with nothing but `match self {}`. The compiler leaves them out even if they were compiled.
- **Code that a derive or another procedural macro writes.** Reports count it at the attribute, all of it as one line.
- **What only the compiler runs:** constants, and macros used in them. A `const fn` is measured like any function, so one that only constants call is uncovered.
- **Parts of a line.** One with `?` counts as covered even if there never was an error.
- **Which type a generic function or macro ran with.** One type is enough.
- **Reports from another commit**, unless a file is missing or shorter than the report says.
- **Reports from several builds**, unless some code shows that a condition both held and didn't.
- **Code that `include!` takes from a file without the ending `.rs`.** A report that mentions such a file is refused.

Brackets may be nested up to 128 deep. Chains of operators have no such limit: 10,000 operands work, and 100,000 overflow the stack.

## Tests

`tests/fixtures/sample` is a small workspace with one of each kind of code, and the reports next to it are real measurements.
After a change there, run `tests/fixtures/measure.sh`.
