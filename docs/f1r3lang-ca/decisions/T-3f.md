# T-3f decisions: bound variables in a stored term

Branch `f1r3lang-ca/T-3f`, cut from `f1r3lang-ca/integration` at `427c9b3`.
The mettail-rust crates are pinned to `f1r3lang-ca/T-3f` at `358fda7`.
The conversion itself is in mettail-rust; its log is
`docs/f1r3lang-ca/decisions/T-3f.md` on that branch.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

Ruling from Meredith, 2026-12-15: a bound variable is stored as a de Bruijn
index; a free variable is an error that names the variable and its span; a
hole under a binder is refused for now with its own error.

## 1. The stored Par

A constructor node is `[tag, ground marker, children..]`, as before.
A reserved leaf, whose name starts with `^`, is a list that holds its tag
alone. It has no ground marker. That is how `reflect_ground_term_par` already
stores `^dynamic-unit` and the other reserved leaves.

```
lam x. x          [Lam, ^gnd, [^dynamic-binder], [^dynamic-bound:0]]
lam x. lam y. x   [Lam, ^gnd, [^dynamic-binder],
                    [Lam, ^gnd, [^dynamic-binder], [^dynamic-bound:1]]]
```

Each name is the tag `GPrivate("mettail.term.<label>.<name>")`.
The reading report of 2026-12-15 showed a ground marker in the two leaves.
That was wrong; the test `bound_variables_are_stored_as_de_bruijn_indices`
holds the form above.

## 2. What changed in the node

- `InstalledTheory` holds a binder table, built once when the image is built.
  `install_theory` reads the binder pairs from the elaborated presentation.
  `stored_theory_image` reads them from the stored canonical value.
- `template_ground_term` calls the conversion that closes bound variables.
- `reflect_stored_value` and `reflect_receive_pattern` are unchanged.
- The tag string is unchanged. The stored form of a term without a binder is
  unchanged, and so is its charge: the allowance figures that the tests pin
  did not move.

If the stored value cannot be read as a presentation, the image is built with
no binder pairs. A term of that theory that uses a binder is then refused.

## 3. Refusals, as the deploy sees them

| Case | Text |
| --- | --- |
| free variable | free variable `z` in the term at 0..9 |
| hole under a binder | hole 0 is under a binder |

The span is that of the smallest term that holds the variable. A variable
carries no span of its own.

## 4. The install charge in the two storage modes

Monoid, 268 bytes of source, rholang runtime harness:

| Part | charge on produce | left in space |
| --- | --- | --- |
| elaboration | 268 | 268 |
| claim consume, token and COMM | 279 | 23 |
| value datum and its event | 1,356 | 1,356 |
| name datum and its event | 172 | 172 |
| install in all | 2,075 | 1,819 |
| whole deploy, accepted | 4,117 | 3,658 |
| whole deploy, name bound | 2,019 | 1,816 |

Left in space is the mode that `cost.charge_storage_left_in_space()` turns on,
as the v6 executor does. It was measured in the rholang harness with that call,
not through the v6 executor.

## 5. Open

1. A stored term with a binder cannot be read back into a parse value.
2. A pattern with a hole under a binder is refused (ruling: for now).
3. A binder that binds several names in one field is refused.
