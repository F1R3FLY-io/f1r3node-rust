# S-12-guards decisions

Base: `f1r3lang-ca/R-16-unwind` at `22b1b667`, which is
`f1r3lang-ca/integration` at `f00523f5` plus R-16. For review by Session R;
Session D merges.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## Why this base

The manager asked for a branch from integration after Session D had merged
R-16. When the work began, integration was still at `f00523f5` without
R-16. This branch starts from R-16's own tip, so it holds exactly what
integration will hold after that merge, and both branches touch
`theory_check.rs` without conflict. If Session D merges this branch first,
R-16 comes with it.

## The gap

Four functions set a thread-local, ran a closure, and put the old value
back after it. None restored on unwind. Session R listed them in
`R-16-unwind.md`. A parser panic cannot strand them, because each wraps
normalization, after the parse. A panic in normalization would. Nobody has
an input that makes normalization panic; this closes the gap before one is
found.

| function | thread-local | what a stranded value would do |
| --- | --- | --- |
| `where_check::with_lowered` | `LOWERED`: the address of a parse node and the lowered condition to put in its place | `normalize.rs` asks it at every node. A later compile on the thread whose node lands at that address would get another deploy's condition in place of its own process |
| `theory_check::with_source` | `SOURCE`: the program's text | a later where-condition would be read against another program's text |
| `theory_check::collecting_term_variables` | `TERM_VARIABLES` | variables of a later program would be collected into an abandoned list, and a later receive could see a list that is not its own |
| `theory_check::collecting_equalities` | `MUST_BE_EQUAL` | `must_be_equal` would answer "a receive is collecting" where none is |

## What was built

Guards only. Each function now holds a value whose `Drop` puts the previous
value back. On the normal path the order of effects is as before: the
closure runs, then the previous value is restored. The two collecting
functions take what was collected and restore the outer value in one step,
as before; the guard does nothing more when that step has run.

Nothing else in either file is changed.

## Tests

Unit tests, in the two source files, because `source()` and
`term_variable` are not public:

- `where_check::tests::a_caught_panic_inside_with_lowered_puts_the_previous_substitution_back`
- `theory_check::unwind_tests::a_caught_panic_inside_with_source_puts_the_previous_source_back`
- `theory_check::unwind_tests::a_caught_panic_inside_collecting_term_variables_puts_the_outer_collection_back`
- `theory_check::unwind_tests::a_caught_panic_inside_collecting_equalities_puts_the_outer_collection_back`

Each raises a panic inside the function, catches it, and checks the value
both with nothing outside (it is empty again) and nested in an outer call
(the outer value is back, and the outer call still returns what it
collected).

## Formatting

Checked with stable rustfmt and the repository's configuration.
`where_check.rs`: no difference before or after. `theory_check.rs`: one
difference before, three after. The two added ones are
`fn drop(&mut self) { self.back(); }` on one line, the form the
repository's nightly configuration asks for and R-16 uses in the same file.

## Run

Feature `f1r3lang-ddl`:

- The four unit tests pass with the guards. With the four function bodies
  put back as they were and the tests kept, all four fail.
- `where_condition_spec` (8), `theory_check_spec` (33), `sort_check_spec`
  (39), `f1r3lang_where_e2e` (18), `f1r3lang_unwind_spec` (2): all pass.
- `cargo check -p rholang --tests` with the feature off: clean.

Not run: the whole rholang suite; anything in casper.
