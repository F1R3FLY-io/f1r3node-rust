# Examples

Top-level example files for quick manual checks.

## Included Examples

| File | Purpose |
| --- | --- |
| `hello_world.rho` | Minimal Rholang contract that writes to `rho:io:stdout` |
| `where_receive_guard.rho` | `where`-clause guard on a receive: only consumes messages the guard accepts |
| `where_match_fallthrough.rho` | `where`-clause guard on match cases with fall-through |

## Reified RSpaces Examples

The directory `reified_rspaces/` holds the examples of Reified spaces, one deploy in each file.
Its `MANIFEST.toml` lists each example, and the test `rholang/tests/reified_examples_execute.rs` runs each one with its expected result.
[Chapter 21](../docs/rholang/21-reified-spaces.md) of the Rholang reference explains them.

## Run With `rholang-cli`

From the repository root:

```bash
cargo run --bin rholang-cli -- examples/hello_world.rho
```

## More Examples

The larger collection of contract examples lives under:

```text
rholang/examples/
```
