# O-2-compile: the compile stage on more than one thread

Session S, 2026-12-23. Branch `f1r3lang-ca/O-2-compile`, from integration
at `4a884af60`. This file cites no Glossary anchors. The STE Check and the
reference checker were not run. No time was taken in the session workspace:
it has two cores, and the numbers are Meredith's iMac's.

## 1. One theory read for each theory in a deploy

`theory_check::within` puts a memo over the lookup it is given. The memo
is made when the compile of one deploy starts and dropped when it ends. It
keeps the answer of `theory`, of `sort_order` and of `where_parts` for each
name, the refusals too, so a theory that cannot be read is asked for once
and every term that names it gets the same text.

- **Why it is exact.** The compile reads the space as it stands before the
  deploy runs, and nothing installs a theory during a compile. A second
  read of the same name in the same compile gives what the first gave.
- **What it removes.** For each typed term the compiler made two lookups.
  Each read the name cell and the whole stored value from the store, and
  took a mutex of the process: the parser image cache for `theory`, the
  sort-order table for `sort_order`. Both are now taken once for each
  theory in a deploy. No other mutex of the process is on the path of a
  term: `term_table` is a `OnceLock`, read without a lock once it is set.
- **The memo is in `within`, not in `InstalledTheories`**, so every lookup
  has it, the test lookups and the harness's probe too. A probe that counts
  calls now counts one for each theory and each kind of answer.
- **Not kept between deploys.** A later deploy may see another theory under
  the same name.

Pinned in `rholang/tests/compile_concurrent_spec.rs`: 64 terms of one
theory, one call of `theory` and one of `sort_order`; the bodies charged
are the 64, in the order written.

## 2. Typed terms read by several threads

Before the normalizer starts, `theory_check::reading_ahead` finds the typed
terms of the tree that is about to be normalized and reads them on several
threads. The normalizer then walks the tree on one thread, as before, and
takes each term's reading where it used to make it.

- **What a reading is.** `read_term`: the theory and type are found, the
  body is parsed by the theory's table, converted to its stored form and
  bounded by its allowance. It is what `parsed` did after its charge. Its
  result, the refusal included, depends on the term's text, its span, the
  theory and the allowance, and on nothing else: not on the terms before
  it, not on the variables in scope, not on the phlo left.
- **What stays on one thread, in the order written.** The charge for each
  body, taken before its reading is used. The checks that follow a reading
  (`top_is_a_constructor`, `holes_name_what_their_sorts_allow`,
  `reflected_pattern`, the rewrite to the stored value) and everything
  else the normalizer does.
- **Why the refusal is the serial one.** A term that does not read keeps
  its own refusal in its place. The walk reaches the terms in the order it
  always did and returns the first refusal it reaches. A deploy that
  cannot pay for body k is refused at body k, with the bodies before it
  charged and no other; the readings of the bodies after it are dropped.
- **A reading is kept by the place of the term's node and its span.** The
  nodes of the tree being normalized stay where they are until the
  normalizer returns. A term the walk reaches that was not found first (a
  node the normalizer builds, a position the tree walk does not enter) is
  read where it is reached, as before. A reading is taken once.
- **The lookups are made first, on the compiling thread**, one theory and
  one sort order for each theory a term names, through the memo of part 1.
  A lookup changes nothing and is not charged. A deploy refused before its
  first term now has asked for the theories of its terms; before, it had
  not.
- **Threads.** As many as the machine has cores, and no more than one for
  each 8 terms; under 16 terms nothing is read ahead. Scoped threads with
  an 8 MiB stack, made for the compile and joined before the normalizer
  starts. `theory_check::with_readers(n, ..)` sets the number for a
  compile; with 1 the compiler is the serial compiler.
- **Not read ahead:** the template of a where-condition
  (`x matches (T:S`...`)`). It is read by `lower_where`, on the compiling
  thread.

To escalate, not decided here: a body is now parsed before it is charged
for. The work done for a deploy that then cannot pay is at most one parse
of each term body. The deploy has already paid for the parse of its whole
source, of which the bodies are a part, at the same rate. No charge was
changed.

Pinned in `rholang/tests/compile_concurrent_spec.rs`, each compile made
with one reader and with four and compared: the compiled bytes of 16, 64
and 200 mixed terms (sends, receive patterns, patterns with holes, `let`);
four pairs of failing terms; a deploy that can pay for 0, 1, 17, 50 and 51
bodies of 64 with a failing term after the fiftieth.
