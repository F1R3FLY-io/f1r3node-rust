# Parse-bound cases

For Session D's install check (LALR(1) conflict-free after declared
associativity and binding powers).

- `juxtaposition_system_f.theory`: the System F of `theory_check_spec.rs`,
  as that file has it. Application is juxtaposition, `App . fun:Term,
  arg:Term |- fun arg : Term`, with no associativity declared.
- `k_y30.term`: `k` followed by 30 ` y`, 31 constants, 61 bytes. At type
  `Term`.
- `k_y200.term`: `k` followed by 200 ` y`, 201 constants, 401 bytes. At type
  `Term`.

Each `.term` file ends with one newline that is not part of the term.

Observed on `f1r3lang-ca/cap-base`, in a cloud session with 2 cores and
8 GB, compiling `let t = SystemF:Term`<term>` in { Nil }` with the theory
check active: the 31-constant term did not finish in 200 seconds; the
201-constant term was killed for memory. Whether the parse or the
conversion of each parse grows was not isolated. A nested term of the same
size, `(k (k ... y))`, compiles at once.
