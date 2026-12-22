# G-3-regex-sort decisions

Base: `f1r3lang-ca/integration` at `1bd3114c9`, mettail at `caba9e1`.
Session D, 21 December 2026.

## Why

Meredith ruled on 21 December that a theory which declares a sort with a
ground type's name and gives it constructors of its own is refused at
install by name. RegexNullable declared `noadmit Bool = bool;` with the
constructors `BFalse` ("no") and `BTrue` ("yes"). The rule is not built
yet; this branch changes the theory ahead of it.

## What changed

1. **The sort `Bool` is renamed `Flag`** in
   `rholang/tests/f1r3lang_oslf/regex_nullable.theory`: the declaration
   and the seven productions that name the sort. `yes` and `no` stay, as
   constructors of `Flag`. The carrier stays `bool`, so the grammar is the
   same. The constructor label `DoneBool` and its text `doneBool(` are
   labels, not the sort, and stay.
2. **The same rename in the `Frames` theory** inside
   `rholang/tests/f1r3lang_ddl_stored_value.rs`, which declared the same
   sort with `BFalse`. It was found by search, not named in the request.
3. **Four test lines that name the sort as a string**:
   `f1r3lang_holes.rs` (two) and `f1r3lang_oslf.rs` (two).
4. `Flag` has the length of `Bool`, so the theory's source is the same
   number of bytes.

No program in the tests or workloads selects the sort
(`RegexNullable:Bool`), so no rholang source changed.

## What moved, by running

- **Tests edited**: 4 lines in 2 files, in 4 tests. The other files load
  the theory text and needed no edit: 8 test files in `rholang/tests` and
  `casper/tests/batch1/f1r3lang_end_to_end_spec.rs`.
- **The stored theory**: 11,686 bytes before and after; the content
  differs (the sort's name), so its hash differs.
- **The table**: byte-identical, 5,338 bytes. Counts unchanged: 73
  states, 101 kernel items, 243 goto computations, 558 propagation steps,
  4,688 set unions.
- **Stored terms and charges**: no test that pins bytes or a cost needed
  a new value. A term's tag holds the theory and the constructor, not the
  sort.
- **Run on this branch**, feature `f1r3lang-ddl`, all passing:
  `f1r3lang_holes` 10, `f1r3lang_oslf` 9, `f1r3lang_ddl_stored_value` 14,
  `f1r3lang_admission` 7, `f1r3lang_where_binders` 5,
  `f1r3lang_parse_limits` 7, `where_condition_spec` 8,
  `f1r3lang_where_e2e` 18, `theory_check_spec` 33; casper `--test mod`
  filtered by `f1r3lang`, 10. `region_spec` and `forms_spec` were not
  run: neither loads this theory.

## Not changed

- **mettail-rust.** The copy the admission tests use,
  `lalr/tests/theories/regex_nullable.theory`, is renamed on mettail's
  `f1r3lang-ca/G-3-regex-sort`; the crate's 19 tests pass there. Five
  other files in mettail hold a theory with the same declaration
  (`oslf-image/tests/fixtures/regex_nullable.theory`,
  `mettail-elab/src/lib.rs`, and three fixtures under
  `rholang-runtime/tests/fixtures`). They are mettail's own fixtures and
  are untouched. They will be refused once the rule is built in the
  elaborator and have to change with it.
- **Session R's `f1r3lang-ca/G-1-ground-leaves`** has a test theory with
  `noadmit Bool = bool;` and a constructor into it. It is R's branch.
- **`noadmit Scalar = String;`** in RegexNullable is not a ground name
  and is left as it is.
