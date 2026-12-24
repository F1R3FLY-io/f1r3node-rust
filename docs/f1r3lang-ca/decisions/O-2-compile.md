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
