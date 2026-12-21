# L-2: LALR(1) admission at install (2026-12-20)

The written specification of this tranche did not reach Session D. This
is built from the rulings relayed on 2026-12-19 and 2026-12-20: a theory
installs only if its grammar is LALR(1) conflict-free after its declared
associativity and binding powers; install answers `(false, reason)`;
replay checks again; install's charge is unchanged; the tables are a
node-local cache.

1. **One call, in `elaborate_for_install`**, after elaboration and the
   name check: `grammar_admission(&language.grammar_core)`, which runs
   `mettail_lalr::build`. Two paths reach it: the install system process
   in play, and the replay check of a recorded install. Rebuilding an
   image from a stored value (`stored_theory_image`) does not check: a
   stored theory is one that was admitted when it was installed. (An
   earlier version of this line said all three; that was wrong.)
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

## Rulings of 2026-12-20

8. **The pin move to `2dff4d0` is approved.**
9. **The refusal text is consensus.** Constants:
   - prefix `grammar-not-admitted: ` (`REFUSED_GRAMMAR`);
   - for conflicts: `the grammar is not LALR(1), with N conflicts: `,
     then at most four conflicts (`CONFLICTS_SHOWN`) joined by `; `,
     then `; and M more` when N is over four;
   - a shift-reduce conflict reads `shift-reduce conflict in state S on
     L, between reducing P and shifting: WHY`; a reduce-reduce conflict
     reads `reduce-reduce conflict in state S on L, between P and Q; no
     declaration resolves it`;
   - L is a token's literal text in backquotes, `a hole of Sort`, `a
     literal of Sort` or `the end of the term`;
   - the order is the report's: shift-reduce before reduce-reduce, then
     by state number, then by lookahead text, then by the productions;
   - for the caps: `the grammar's automaton has more than 4096 states`
     or `... 32768 kernel items`; for an item with no table form:
     `production P has ITEM, which has no table form yet`.
   Replay compares the whole string, so any change to these, to state
   numbering or to the construction's order needs a protocol version.
10. **No separate switch.** Admission depends on every validator of a
    shard running one build from a fresh genesis. A node with admission
    does not replay a block in which a node without it accepted a theory
    that admission refuses.
11. **`App` is declared `left prefix(20)`** in the System F of
    `rholang/tests/theory_check_spec.rs` and of the `with_terms` module
    of `casper/tests/v6/region_spec.rs`. One line in each; nothing else
    in those files changed.
12. **`unadmitted_theory_for_tests`** elaborates a theory without the
    admission check, with a doc comment that it must never be called
    from a deploy path. The five parse-limit tests that need an
    ambiguous grammar use it; the one that goes through a deploy writes
    the theory into the store directly. They retire with the old parser.
13. **The install harness's play and replay costs** differ for every
    install and are left alone: Session P, finding P-002.

## The cap on work (2026-12-20)

14. **A third consensus cap: 1,048,576 set unions** (`MAX_SET_UNIONS` in
    `mettail-lalr`), beside the 4,096 states and the 32,768 kernel
    items, ruled by Meredith on finding S-13. The construction stops at
    the cap and install answers `grammar-not-admitted: the grammar's
    automaton has more than 1048576 set unions`. The text is consensus
    like the other two. What is counted, and that the count depends on
    the construction's algorithm, is in mettail's `L-1.md`, items 21 to
    25.
15. **The mettail pin moves to `caba9e1`** on all six crates.
16. **`regex-syntax` stays at 0.8.11 by the node's lock file.** The
    identifier classes of the lexer come from that library's tables.
    The exact pin waits for the parser switch-over after December 23.
    The tables of 0.8.11 and 0.8.12 were compared by running and do not
    differ (mettail's `L-1.md`, items 26 to 29).
17. **Meredith keeps the cap of 1,048,576 set unions for this phase**
    (ruled 21 December 2026); a cost-accounting design for admission
    replaces it in a later phase. At install the limit is 30 binary
    operators in one sort, whatever the number of binding powers (the
    unions are n^4 + 6n^3 + 16n^2 + 20n + 10); a theory that gives each
    level its own sort installs with 65 operators over 5 levels and 80
    over 10 (Session S's counts, S-13). The propagation that unions only
    what changed is not for this phase (mettail's `L-1.md`, items 30 to
    36).
18. **`regex-automata`** 0.4.16 (the node's lock file) and 0.4.19 build
    the same automata for the identifier pattern and every token of the
    six admitted theories, compared by running (`L-1.md`, item 29).
