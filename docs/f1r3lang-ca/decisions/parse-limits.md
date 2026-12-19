# Parser limits and the body cap (2026-12-19)

Rulings these follow: limits from the body's length, 128 parse items and
128 forest nodes for each byte and one more; at most 64 distinct parses;
the parser may return `64 + 4 x b` parses; a body of at most 256 bytes.

1. **One function applies the limits**: `parse_within` in
   `f1r3lang_ddl.rs`. Nothing else in the node calls the parser's
   `parse_template`. The constants are `TERM_BODY_BYTES`,
   `PARSE_UNITS_PER_BYTE`, `DISTINCT_PARSES` and
   `RETURNED_PARSES_PER_BYTE`, beside it. None is a node setting.
2. **The body's length is passed in** by the two paths on which a deploy
   reaches the parser, both through `read_template`, which gained a
   `body` argument:
   - the theory check passes the bytes between the backticks;
   - `lower_where` passes `written_bytes` of the template: its text, and
     each hole as written at its shortest (`${name}`, `${name:Sort}`,
     `${_}`, `${[]}`). The where surface does not carry the bytes between
     the backticks, so layout inside a hole and a wildcard's own condition
     are not counted. The count never exceeds what was written.
3. **The 256-byte cap is checked in `parse_term_template_readings_of`,
   before the parser is called.** A longer body is an error whether or not
   it is a term.
4. **`parse_term_template` and `parse_term_template_readings` keep their
   signatures and take no body length.** Only tests call them. They apply
   the three limits to the template's own length (text, and four bytes a
   hole) and not the cap: two existing tests of Session B's measure the
   conversion allowance on bodies of 385 and 769 bytes, and the instruction
   is that existing tests pass unchanged.
5. **Distinct parses are counted in the node**, by the signature that
   already folds the parser's copies. `parse_term_template` now reads the
   folded list, so "expected one parse, found N" counts distinct parses;
   the one test that states N still passes.
6. **The 4 in `64 + 4 x b` is a guess and is too small for adjacent
   holes with no sort.** The parser's copies are a defect of the backend
   to fix. Measured in the regex excerpt: three adjacent unsorted holes
   return 48 parses, 8 distinct; four return 192, 16 distinct, which is
   more than `64 + 4 x 16`, so that template is refused though it has
   fewer than 64 readings. A longer body with the same four holes is
   accepted. The message asks for the holes' sorts in both cases.
7. **Messages** begin with `parse limit: ` inside the node; the theory
   check strips the prefix and reports the rest as a theory error with the
   theory, the type and the span. `lower_where` reports it as it reports
   any template that does not parse.
8. **No new charge.** The theory check charges for the body before it
   parses, so a limit error is charged as any failed theory check.
9. **`parse_for_limit_tests`** takes the three limits as numbers. It
   exists so a test can reach the forest-node limit and the node's own
   count of distinct parses, which the formula never reaches before the
   item limit. Nothing but tests may call it.
10. **Files of other sessions changed**: `compiler/theory_check.rs`, the
    `read_template` call and its error mapping (7 lines).
