# Parses returned twice count as one

Branch `f1r3lang-ca/dup-parse`, cut from `f1r3lang-ca/integration` at
`f8cb7e2`. This log cites no Glossary anchors. The STE Check and the reference
checker were not run.

## What Session D saw

`parse_term_template` returns two parses for `nAltLeft((),${h})`, with `h` a
hole of sort `NFrames`, and one for `nAltLeft((),nNil)`.

## What was found (run, on mettail-rust `de324c1`)

The two parses are the same: the same constructors, the same spans, the same
hole and the same weight. The parser backend returns one parse twice.

- It happens when a hole follows a field of sort `Pattern`, for `()` and for
  `.` in that field, with the hole typed or not.
- It does not happen for `nAltRight(no,${h})`, whose first field is a `Bool`,
  nor for a hole alone, nor when `nNil` stands in place of the hole.
- `Pattern` is the sort with infix, juxtaposition and postfix productions.

**The cause in the parser backend is not found.** Nothing in mettail-rust is
changed.

## The stopgap

`f1r3lang_ddl::parse_term_template` requires exactly one parse. It now counts
parses as one when they have the same signature: the weight, and for every
node of the parse its constructor, its span and its number of fields; for
every hole its number and its sort; for every variable its identity and its
name; and the same for sequences, collections, optionals, text and unit. A
parse that cannot be read through has no signature and is never the same as
another. Parses that differ in any part are refused as before, with
`expected one parse, found N`.

When the parses are the same, the first is used.

## Tests

In `rholang/tests/f1r3lang_ddl_stored_value.rs`:

- `parses_that_are_the_same_in_every_part_count_as_one` first asks the parser
  backend directly and requires two parses, so that the test fails when the
  backend is fixed and the stopgap can go. It then requires
  `parse_term_template` to accept `nAltLeft((),${h})` and `nAltLeft(.,${h})`.
- `parses_that_differ_are_still_an_ambiguity` uses a theory with two
  constructors for one text and requires the refusal.
