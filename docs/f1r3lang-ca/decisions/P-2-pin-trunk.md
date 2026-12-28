# P-2-pin-trunk: the second pin move

Branch `f1r3lang-ca/P-2-pin-trunk`, cut from `f1r3lang-ca/ground-integration-2`
at `d7dcabe1b`. The six mettail pins in `rholang/Cargo.toml` and their
entries in `Cargo.lock` move from trunk `8b49f09b` to trunk `a4927571`,
which adds G-6-predeclare-2 (`bfc783a3`), L-1-collection-texts (`ac45f678`)
and mettail G-3-regex-sort (`79acd59d`).

## What the pin brings

- A theory that mentions a ground sort without declaring it gets it when
  the grammar core is built: the 15 scalars, `F1r3langProc`,
  `F1r3langTerm`. The stored theory is unchanged (option B).
- `F1r3langTerm` brings its own productions, each with a reserved
  constructor name: one cast per scalar with a written form,
  `F1r3langList`, `F1r3langTuple`, `F1r3langSet`, `F1r3langMap`,
  `F1r3langPathMap`.
- `Map(K, V)` is accepted as an argument sort.

## Decisions made here

1. **The reserved-name check reads the names the theory declares.**
   `ground_sorts_respected` now takes the stored value beside the grammar
   core and skips a sort the theory does not declare. Without this a
   theory that only mentions `F1r3langTerm` was refused as declaring a
   reserved name. The three refusal texts are unchanged.
2. **Two refusal texts reach install from the elaborator**, new with this
   pin, both with the `elaboration-failed` prefix:
   - ``[repeat-label] constructor `X` has a reserved name``
   - ``[argument-use] term `M` applies a separator projection to `m`, a
     path map, which has no table form yet`` (proposed text)
3. **The collection texts are pinned by a node test**,
   `rholang/tests/f1r3lang_collections_install.rs`: the changed one ("a
   collection with no separator") and two of the four new ones ("a
   collection whose separator is not a token", "more than four
   collections"). The other two ("a map whose key separator is not a
   token", "a collection with a key and no key separator") cannot be
   reached through install: the front end gives a map its key separator
   and refuses a path map first. They stay pinned in mettail only.

## Seen, not changed

- A separator of one space (`xs.*sep(" ")`) installs. I did not look into
  what token it becomes.
- A map whose entry separator is also `:` (`m.*sep(":")`) installs with no
  conflict.
