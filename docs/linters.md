# Linters in this Repository

## Code Format Linting with [rustfmt](https://github.com/rust-lang/rustfmt)

Can be automatically validated with [`cargo run -p ci`](../tools/ci) (which also runs other checks). Running this command will actually format the code:

```bash
cargo fmt --all
```

## Code Linting with [Clippy](https://github.com/rust-lang/rust-clippy)

Can be automatically run with [`cargo run -p ci`](../tools/ci) (which also runs other checks) or manually with this command:

```bash
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

Explanation:

* `-D warnings`: No warnings are allowed in the codebase.

## Markdown Linting with [rumdl](https://github.com/rvben/rumdl)

CI checks the `.md` files that a pull request changes. To check a file yourself, run:

```bash
rumdl check --config .github/linters/.markdown-lint.yml docs/linters.md
```

`rumdl fmt` with the same arguments fixes most problems.

`rumdl` has the rules of [markdownlint](https://github.com/DavidAnson/markdownlint/blob/main/doc/Rules.md), and some of its own.
It also reads the same configuration, which is saved in the [.markdown-lint.yml](../.github/linters/.markdown-lint.yml) file.

### Using [VS Code markdownlint](https://marketplace.visualstudio.com/items?itemName=DavidAnson.vscode-markdownlint)

If you want to use the VS Code Extension with the rules defined in [.markdown-lint.yml](../.github/linters/.markdown-lint.yml), then you need to create a local config file in the root of the project with the configuration below.
Currently, this is not needed as the extension already disables the rule `MD013` by default.

```json
{
  "extends": ".github/linters/.markdown-lint.yml"
}
```
