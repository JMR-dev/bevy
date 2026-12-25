# Coverage check

Checks that tests cover every line of Bevy's crates, except for those listed in [`coverage-exceptions.toml`](../../coverage-exceptions.toml).
It fails on:

- a line that was compiled but never executed, and has no exception
- code that no run compiled, or that may not have been compiled, and that has no exception
- an exception that no longer applies

## Measure

Coverage comes from [`cargo-llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov), as LCOV reports.
A report doesn't say which code was left out, so the tool also needs a **record of the builds** that the report is from.

A build is one call of `rustc` for a crate, with its features and everything else that `#[cfg]` can ask for.
Even one run of the tests can have several builds of a crate: the unit tests have the library with `cfg(test)`, and integration tests and other crates have it without.

The tool makes the record itself.
If `RUSTC_WORKSPACE_WRAPPER` names it, Cargo runs it in place of `rustc` for the crates of the workspace.
It then asks `rustc` which conditions hold, adds them to the file that `COVERAGE_CHECK_RECORD` names, and lets `rustc` do its work.

**The record belongs beside the report, with `.builds` added to its name.**
For one crate with all features, from the root of the repository:

```sh
cargo build -p coverage-check
cargo llvm-cov clean --workspace
rm -f target/all.lcov.builds
RUSTC_WORKSPACE_WRAPPER="$PWD/target/debug/coverage-check" \
    COVERAGE_CHECK_RECORD="$PWD/target/all.lcov.builds" \
    cargo llvm-cov --package bevy_color --all-features --lcov --output-path target/all.lcov
```

Clean before each measurement, and delete the old record.
Cargo doesn't compile again what it already has, and then the record lacks that build.
What can lead to that are the options `--no-report` and `--no-clean`, and a change of `--target`. In all other cases, `cargo llvm-cov` cleans by itself.
A record with builds from an earlier run makes more code unclear.

**Make one report for each set of features and each target.**
A report made from several of them leaves more code unclear, since it can't tell where a count comes from.

Reports and records from other checkouts and systems work too, if they were made from the same commit.

## Check

```sh
cargo run -p coverage-check -- --lcov target/all.lcov bevy_color
```

- Repeat `--lcov` to join reports, such as this one and one with default features. A line counts if any of them has it as executed.
- Name crates by their folder below `crates/`, such as `bevy_ecs` or `bevy_ecs/macros`. A folder includes the crates inside it. Without a name, all crates are checked.
- The exit code is 0 if everything passed, 1 if something was found, and 2 if the arguments or files can't be used. A missing record, or one that lacks a build that the report is from, is such an error.

A finding has the name of the function, the condition of the code if it has one, and the code's first line:

```text
crates/bevy_color/src/srgba.rs:169: uncovered in Srgba::from_hex: unreachable!()
crates/bevy_vulkan_rhi/src/pipeline/cache.rs:410-411: not compiled in sync_parent if not(unix): #[cfg(not(unix))]
```

## Exceptions

`coverage-exceptions.toml` explains the format. A person approves every entry.

- An entry quotes whole lines, and none of them may be executed.
- It holds the condition of its code as the finding has it, including those of the modules and the `impl` around it. If the condition changes, the entry no longer applies. A `?` stands for what a macro or an unknown attribute decides.
- All findings that it excuses have to be in its function and have its condition.
- For code that isn't compiled, or maybe not, it quotes all lines that the finding names. If there are more than 30, it can hold their hash instead, which the finding shows.
- If the same text occurs more often in the function, covered or not, `after` has to tell the places apart.
- An uncovered `}` after an `if` without `else` means that the condition was never false.

## What isn't counted

- **Test code:** items with `#[test]` or `#[cfg(test)]`, files that only such modules lead to, and the folders `tests`, `examples` and `benches`. Tests are nearly always covered, so they would only improve the numbers, and their uncovered lines are mostly messages for failures.
- **Build scripts.**
- **Constants and declarations.** They have no code that could be executed, so a file with nothing else is fine without a report.

## How it finds code that wasn't compiled

The tool parses each source file and notes:

- functions with a body, also in the definition or the arguments of a macro
- closures outside of functions
- inside of functions, conditional statements, match arms, fields, arguments and elements, and the arms of `cfg_select!`, `cfg_if!` and the macros in Bevy's `cfg` modules

For each of them it looks up the condition, with those of everything around it, in the builds of each report:

| The condition held in | The code is |
| --- | --- |
| none of the builds | not compiled, and its lines are ignored |
| all builds | compiled, even if the report has no line of it, as for a function that can't be called |
| some of them, or the record doesn't tell | compiled if some of its lines have a count, but not all; not compiled if none has |

In the last case, code can also be **unclear**, which is reported as "maybe not compiled".
A report marks all lines of an expression without branches, whatever is in it.
Without the feature, every line of this function counts as executed:

```rust
fn label(source: Source) -> String {
    match source {
        Source::Local => "local".to_owned(),
        #[cfg(any(test, feature = "remote"))]
        Source::Remote(address) => address.to_string(),
    }
}
```

So if all lines of conditional code have a count, it can come from a build without that code.
The code is also unclear if only some of the builds had it and it has no line at all.

The record doesn't tell what a name such as `cfg::std` in Bevy's macros stands for, or what other macros and attributes do with the code they are given.

If no line of a file is in a report, nothing in the file counts as compiled there.

## What it can't find

- **Code in the body of a `macro_rules!`**, unless it is in a function there. Reports count it where the macro is called, all of it as one line. So `pick!(true)` is covered even if the macro is `if $a { .. } else { .. }` and nothing ever ran the second part. For each crate it checks, the tool lists its macros that have `if`, `else`, `match`, `while` or `for` outside of functions, or any condition. Somebody has to read them, but these notes don't fail.
- **Conditional code in the arguments of other macros**, such as `vec![]` or Bevy's list of default plugins in `plugin_group!`, unless it is a function. Functions in `quote!` and its relatives are passed over too, since these don't compile them there.
- **Conditional code that shares a line with other code.** The tool goes by lines.
- **Functions in the arguments of macros, inside of an expression** that a report marks as described above. They count as compiled.
- **A function that has no line although its condition held.** It counts as compiled. That is right for functions that can't be called, but it would also hide a reason that the tool doesn't know.
- **Code that a derive or another procedural macro writes.** Reports count it at the attribute, all of it as one line.
- **What only the compiler runs:** constants, and macros used in them. A `const fn` is measured like any function, so one that only constants call is uncovered.
- **Parts of a line.** One with `?` counts as covered even if there never was an error.
- **Which type a generic function or macro ran with.** One type is enough.
- **Reports from another commit**, unless a file is missing or shorter than the report says.
- **A record from another run**, unless it lacks a build. The tool counts the builds of each crate that function names in the report tell of, and refuses a record with fewer.
- **Macros with a misleading name.** Every macro in a module called `cfg` counts as one of Bevy's conditions, and two such modules in different crates count as the same.
- **Code that `include!` takes from a file without the ending `.rs`.** A report that mentions such a file is refused.

Brackets may be nested up to 128 deep.
What nests without them has no such limit, and too much of it overflows the stack, which stops the tool with an error.
In a debug build, a chain of 1,000 operators and 100 nested generic arguments work, while 10,000 and 1,000 don't.

## Tests

`tests/fixtures/sample` is a small workspace with one of each kind of code, and the reports and records next to it are real measurements.
After a change there, run `tests/fixtures/measure.sh`.
