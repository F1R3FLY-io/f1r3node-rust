# L-2: LALR(1) admission at install (2026-12-20)

The written specification of this tranche did not reach Session D. This
is built from the rulings relayed on 2026-12-19 and 2026-12-20: a theory
installs only if its grammar is LALR(1) conflict-free after its declared
associativity and binding powers; install answers `(false, reason)`;
replay checks again; install's charge is unchanged; the tables are a
node-local cache.

1. **One call, in `elaborate_for_install`**, after elaboration and the
   name check: `grammar_admission(&language.grammar_core)`, which runs
   `mettail_lalr::build`. Every path that elaborates a theory for the
   store goes through it: the install system process in play, the replay
   check of a recorded install, and rebuilding an image from a stored
   value.
2. **The refusal is `grammar-not-admitted: <reason>`**
   (`REFUSED_GRAMMAR`). The reason is the construction's own text. For
   conflicts it gives the count and the first four in the report's fixed
   order (`CONFLICTS_SHOWN`), then "and N more", so the ack stays short.
   The text is compared on replay, so it is consensus: changing the
   wording, the order or the number shown needs a protocol version.
3. **No charge is added.** Install is charged as the send it is.
4. **The table is built and dropped.** Nothing caches or stores it yet;
   terms are still parsed by the existing parser under the limits.
5. **The branch pins mettail-rust at trunk `2dff4d0`** for all six
   crates, the five already used and `mettail-lalr`. One repository at
   two revisions would give two `GrammarCoreV1` types. The standing
   instruction is not to move the node's pin until the driver parses
   Monoid; trunk differs from the old pin only by the new `lalr` crate.
   This needs the manager's word before the branch merges.
6. **A recorded acceptance of a theory this node refuses does not
   replay** ("this node refuses the accepted install"). So admission
   must switch on for every validator at one protocol version.
7. **Theories of existing tests that are now refused** are listed in the
   report; no test of another session was changed.
