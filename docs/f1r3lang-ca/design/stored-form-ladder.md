# The stored form of a term: the ladder A, B, C

Session R, 2026-12-20, branch `f1r3lang-ca/opt-R`. A design note. No code
is changed by it and nothing in it is built before December 23.

Meredith's ruling of 2026-12-20: the stored form moves by rungs, A, then B,
then C, in that order. Form D (a packed byte array) is set aside until the
e-graph design.

This note cites no Glossary anchors. The STE Check and the reference
checker were not run.

## 0. Where the numbers come from

- **Measured**: from `rholang/tests/f1r3lang_opt_r_sizes.rs` and
  `f1r3lang_opt_r_runtime.rs` on this branch; rows in
  `docs/f1r3lang-ca/optimization/findings/R-00-measurements.txt`.
- **Ladder test**: `f1r3lang_opt_r_sizes.rs`, module `ladder`, test
  `bytes_of_each_part_of_each_rung`. It builds each part of each rung as a
  value and takes its encoded length. Nothing in the node writes or reads
  these forms. Its rows are in section 8. Run it with
  `cargo test -p rholang --features f1r3lang-ddl,shared/perf-counters --test f1r3lang_opt_r_sizes ladder -- --nocapture`.
- **Arithmetic**: worked from the measured sizes. Marked where used.

Bytes are `prost` encoded lengths, which is what a send is charged.

The present form: a node is `EList[tag, marker, children..]`. The tag and
the marker are each a `GPrivate` whose id is the protobuf encoding of the
string `mettail.term.f1r3lang-theory:<64 hex>.<label>`: 98 bytes plus the
label. A reserved leaf (a binder, a bound variable) is a list that holds
its tag alone.

The terms used below:

| name | theory | body | constructors | reserved leaves |
|---|---|---|---|---|
| M3 | Monoid | `(1*1)` | 3 | 0 |
| M31 | Monoid | 15 nested products | 31 | 0 |
| F3 | System F | `k y` | 3 | 0 |
| Fid | System F | `(lam x.x)` | 1 | 2 |
| F5 | System F | `(lam x. (lam z. (x z))) (lam w. w)` | 5 | 6 |
| F8 | System F | 8 nested `lam` | 8 | 9 |
| R3 | RegexNullable | `nEval(.,nNil)` | 3 | 0 |
| R35 | RegexNullable | `nEval` with 16 `nAltLeft` frames | 35 | 0 |

## 1. Rung A

One node is still one list and still names its theory. Five parts.

### 1.1 The parts

**A1. The tag is 33 bytes.** `GPrivate(id)` with `id` as in section 5: one
domain byte and a 32-byte hash of the theory's hash and the label.

A1 cannot land alone, for a reason not in the findings: **some labels
carry data.** A literal is stored today as a leaf whose label holds the
value (`^dynamic-text:..`, `^dynamic-integer:..`, `^dynamic-boolean:..`,
and the big-integer, rational, fixed-point and bytes forms), and a bound
variable as `^dynamic-bound:<n>`. A hash of such a label cannot be read
back. So A1 includes: a literal leaf is stored as the rho value itself (a
string, an integer, a boolean, a byte array). A bound variable is A4.

**A2. The marker is a boolean** at index 1, `true` for ground. A node that
has no marker today still has none. Ruled 2026-12-20: the ground marker is
kept, as a boolean under A.

**A3. The marker of a node above a hole** (R-03). With A2 the expression
T-3e writes is the conjunction itself,
`h.slice(1, 2) == [true]`, with no map and no marker names in it.

**A4. Binder and bound-variable leaves** (R-04). A bound variable is the
integer of its de Bruijn index, standing as a child. The binder leaf is
dropped; the theory's binder table says which field binds.

**A5. Guard-charge records** (R-10). On a consume event the record drops
the receive's hash, which is the event's own. Not a part of the stored
term. It is in `rspace++`, `models` and `casper`. **A5 is Session P's**
when the ladder is scheduled.

### 1.2 Bytes, part by part

From the ladder test, except the first column, which is measured.

| term | present | A1 alone | A2 alone | A4 alone | A1 + A2 | all of A |
|---|---|---|---|---|---|---|
| M3 | 673 | 267 | 355 | 661 | 162 | 162 |
| M31 | 6,987 | 2,801 | 3,715 | 6,863 | 1,716 | 1,716 |
| F3 | 668 | 267 | 350 | 656 | 162 | 162 |
| Fid | 475 | 185 | 367 | 224 | 150 | 58 |
| F5 | 1,881 | 745 | 1,349 | 1,120 | 570 | 291 |
| F8 | 2,932 | 1,165 | 2,082 | 1,771 | 885 | 453 |
| R3 | 676 | 267 | 358 | 664 | 162 | 162 |
| R35 | 8,036 | 3,163 | 4,342 | 7,896 | 1,938 | 1,938 |

The "alone" columns for A2 and A4 are 4 bytes for each constructor lower
than they would be in the node, because my model of the present tag leaves
out the string's protobuf wrapper. A4 does nothing for a theory without
binders, as it should.

A constructor costs 222 to 229 bytes today and about 55 under A.

**A3**, the expression at each node above a hole (ladder test, within a
few bytes): about 430 present, 226 with A1 alone, 66 with A2. A term in use grows,
for each level above its hole (two constructors a level, Monoid):

| | closed | with the hole |
|---|---|---|
| present (measured) | 454 | 788 |
| A1 alone (arithmetic) | 181 | 361 |
| A1 + A2 (arithmetic) | 111 | 171 |

**A5** (measured): a record is 36 to 39 bytes; without the hash, 2 to 5.
A consume event with one record goes from 106 to about 72.

### 1.3 What each part can land without

| part | lands without | needs | effort, days |
|---|---|---|---|
| A1 with literals | A2, A3, A4, A5 | the table of section 4.2 | 4 |
| A2 | A1, A4, A5 | nothing | 3 alone, 1 with A1 |
| A3 | A1, A4, A5 | A2 | 1, tests only |
| A4 | A1, A2, A5 | Session D's decision on R-11, since both rewrite the reader of a binder | 4 alone, 3 with A1 |
| A5 (Session P) | all of the stored term | nothing in this note | 1 consume side, 3 with the produce side |
| differential and replay tests, pins | | | 3 |

All of A: 12 to 14 days, 15 with the produce side of A5.

## 2. Rung B

The theory's hash is written once, at the root. A datum on a typed channel
is `EList[root, body]`. `root` is `GPrivate(domain byte ‖ theory hash)`,
33 bytes. A node of the body is `EList[tag, marker, children..]` as in A,
with the tag `GPrivate(domain byte ‖ label)`.

**Gate.** B is not started until the repair of R-12 (Session S) is merged
and reviewed. Below the root, B rests on the sort check alone.

### 2.1 The rule: rooted on a channel, bare in a variable

- A datum on a typed channel is rooted.
- A theory-typed variable holds a bare node: a body, or a part of one.
- A term written in a program is rooted where it is a send argument and
  bare everywhere else.

### 2.2 The one site that wraps

The send on a typed channel. For each argument:

| argument | compiled to |
|---|---|
| a written term without holes | `[root, body]`, at compile time |
| a written term with holes | `[root, body]` with each hole's variable spliced bare |
| a variable `f` | `[root, f]` |

Nothing unwraps: every receive pattern on a typed channel is
`[root, pattern]`, and the matcher takes the root off by matching it.

Every other use of a theory-typed variable is bare against bare and needs
nothing: a hole of a term in use, `==` and `!=`, the target and the cases
of a `match`, the right side of a `let`, a repeated hole's equality, the
marker expression of A3, and the subject and captures of a where-guard
(the guard holds the theory's hash, and the reader is given the theory by
its caller today).

### 2.3 What the normalizer must newly track

Today nothing about a channel's theory is kept after its declaration is
checked (T-3d decision 5). B needs two records, both compile-time:

1. **For each typed channel in scope, the hash of its theory.** Read once
   at the declaration (the lookup is already made there) and kept with the
   channel's binding. Rule 5 makes this enough: a typed channel cannot be
   sent, aliased or put in a pattern, so at every send its declaration is
   in lexical scope.
2. **For each written term, whether its position is a send argument.**
   The normalizer's foreign-term arm is told by the send normalizer.

No record is needed for a variable: it is always bare.

If typed channels are later allowed to travel, record 1 must travel with
the analysis that tracks them. A channel whose theory is known only at run
time cannot be served by B.

### 2.4 A hole that stands alone

Today ``@T:X`${a}` `` compiles to a bare free variable and binds any
value on the channel (measured in R-12: it bound the integer 42). Under B
it compiles to `[root, a]`: it binds the body of a datum that carries the
theory's root and nothing else. This is the one pattern B makes stronger.

A bare variable or a wildcard as the whole pattern stays refused (rule 3).

### 2.5 Bytes

From the ladder test; A for comparison.

| term | present | A | B | C |
|---|---|---|---|---|
| M3 | 673 | 162 | 122 | 103 |
| M31 | 6,987 | 1,716 | 877 | 675 |
| F3 | 668 | 162 | 117 | 103 |
| Fid | 475 | 58 | 77 | 71 |
| F5 | 1,881 | 291 | 194 | 161 |
| F8 | 2,932 | 453 | 264 | 212 |
| R3 | 676 | 162 | 125 | 103 |
| R35 | 8,036 | 1,938 | 1,135 | 757 |

The root costs 46 bytes a datum, so a term of one constructor is larger
under B than under A (69 to 71 against 52), and so is `(lam x.x)`. B pays
from three constructors up. Beyond the root, a constructor costs 27 to 31
bytes under B, depending on the length of its label.

## 3. Rung C

As B, with the tag an integer: the constructor's index.

### 3.1 What makes the index stable

The index must be a function of the theory's stored bytes and of nothing
else, since the theory is fixed by the hash of those bytes.

Read at mettail-rust `48b1f0d`: a production's constructor is numbered by
its position in the loop that lowers the theory's terms
(`ConstructorId(index as u32)`, in `canonical.rs` and again in
`schema.rs`), and a label declared twice in one theory is refused. So
today the index is the position of the term's rule, and it is computed by
code, in two places.

Proposed definition, to be written into the protocol: **the index of a
constructor is the position of its entry in the `terms` list of the
theory's canonical value**, counted from zero. That is a property of the
stored bytes. The installed grammar must agree with it, and a test pins
that for every theory in the repository, through both lowering paths.

Not checked: whether the `terms` list is in source order or sorted. Either
is stable. If it is source order, two theories that differ only in the
order of their rules already have different hashes, so nothing is lost.

Reserved nodes that are not constructors (unit, sequence, the collection
forms) take fixed negative indices, the same in every theory. A literal
and a bound variable are not nodes under A and need none.

Beyond the root, a constructor costs about 20 bytes under C.

### 3.2 What is forgeable, and what stops it

| | A | B | C |
|---|---|---|---|
| a datum on a typed channel | every node unforgeable | root and every node unforgeable | root unforgeable |
| a bare node in a variable | names its theory | does not name its theory | integers and booleans any rho program can write |
| equal across two theories | never | when labels and shape agree | when indices and shape agree |

Under C, what stops a forged node:

1. No source text compiles to the root, and every pattern on a typed
   channel begins with it. A rho value sent on a typed channel matches no
   pattern.
2. A bare node exists only in a theory-typed variable, and a variable is
   bound only by a pattern that matched a root, or by a `let` of a written
   term.
3. The sort check keeps a theory-typed variable out of every rho position
   and a rho value out of every term position, and keeps one theory's
   variable out of another theory's terms.

Points 1 and 2 are the matcher's. Point 3 is the sort check's alone, and
there is no second line behind it: a variable of the wrong theory is not
caught at the next pattern as it is today. Hence the gate on R-12, and a
second gate for C, adopted by the manager on 2026-12-20: a review of the
sort check for any other path by which a name changes sort.

**The review, first pass (2026-12-20).** `sort_check.rs` is now read
whole. A name's sort is decided in one place, `sort_of`, from one scope,
and the scope is written at these sites: `new`; the patterns of a receive,
a `select` branch, a contract's formals, a `match` case and a `let`
(all through `pattern_at` or `bind_holes`); `let` of a term; lambda, pi
and `foreach` parameters. I found one defect, the one of R-12, and it is
wider than R-12's program. Probes
(`f1r3lang_opt_r_runtime.rs`,
`probe_other_paths_by_which_a_name_might_change_sort`), each ending with
the integer 42 bound to a Monoid variable unless noted:

| path | result |
|---|---|
| a `for` inside the pattern of a receive (R-12) | 42 bound |
| the same pattern as a `match` case | 42 bound |
| the same pattern as a contract's formal | 42 bound |
| `new s in {..}` inside a pattern | 42 bound |
| `match 1 { s => .. }` inside a pattern | 42 bound |
| the same pattern on the left of a `let` | not reachable: the parser refuses the quote |
| a join that binds a hole's name again, `& a <- c` | refused by the normalizer: bound twice |
| a later receipt that binds a hole's name again, `; @a <- c` | accepted, and correct: the name is rho in the body in both passes |
| a where-condition joined to a rho test, `(a matches (..)) and (a == 5)` | refused by the theory check: mixed guard |

So the defect is one arm of `pattern_at`, reached from three kinds of
pattern, for every kind of binder inside the pattern. Session S's repair
must be tested at each. The other direction, a name the normalizer binds
and the sort check does not, I did not find: every binder of `parts_of`
has an arm in `proc_at` that scopes it.

Not judged by the sort check at all, by design: a guard that holds a
where-condition (`holds_a_condition`) is skipped whole and left to the
lowering. The probe above shows the lowering refuses a mixed guard. I did
not probe a modality whose body mentions a typed channel.

A hole-variable has no type within its theory and is let through onto a
channel restricted to one type (T-3a ruling 2). That is so today and is
not changed by any rung.

## 4. For every rung

### 4.1 What is charged

Measured on the present form: a datum that stays on a channel costs its
sender about 2.5 phlo for each stored byte (36,700 phlo for a
65-constructor Monoid term of 14,690 bytes). The table applies that rate;
it is an estimate, not a run.

| send of | present | A | B | C |
|---|---|---|---|---|
| M31 | 17,500 | 4,300 | 2,200 | 1,700 |
| F5 | 4,700 | 730 | 490 | 400 |
| R35 | 20,100 | 4,800 | 2,800 | 1,900 |

Send by send:

- **A send of a closed term**: the storage charge follows the bytes. The
  parsing charge (the body's bytes, at compile) does not change. The
  conversion allowance does not change: it bounds the conversion to a
  ground term, which no rung touches.
- **A send of a term with holes**: also the evaluation of each marker
  expression. Measured today: 856 phlo more for each node above a hole.
  With A2 the expression is a `slice` and a comparison, with no map.
  Expected near a quarter; to be measured.
- **A send of a variable**: unchanged under A. Under B and C one list of
  two elements is built: a few phlo.
- **A receive**: the stored continuation holds its patterns; they shrink
  as values do (372 bytes today for ``nEval(${p},nNil)``).
- **`==`**: not traced. If it is priced by size it falls with the bytes.

For a where-condition (read in `f1r3lang_oslf.rs`):

- **The reduct of an explored step** is priced at the encoded length of
  its stored form (`NodeSchedule::substitution`). It falls with every
  rung, by the factors of the table. This is the largest change to what a
  guard costs.
- **The match of a step** is priced by the matcher's steps. A1 and A2
  keep the shape of every node, so the step count should not move; that
  is asserted by test, not assumed. A4 changes the shape of terms with
  binders, which the checker cannot read today (R-11). B and C do not
  change it: the checker works on bare nodes.
- **Read-back** of the subject and captures is not charged on any rung
  (R-07).
- **The guard itself** in the stored continuation (R-14) does not change
  with the ladder.

Every rung changes charges and the state root. Each lands with the new
protocol version at a fresh genesis, as ruled on 2026-12-11. There is no
migration.

### 4.2 Every place that reads a label out of a stored tag

In the node:

| place | what it reads today | A | B | C |
|---|---|---|---|---|
| `f1r3lang_oslf.rs` `stored_term`, `tag_of` | decodes the id to a string, splits it into theory and label | looks the 33-byte id up in the theory's tag table | checks nothing at a bare node; label from the id | production from the index |
| the same, the theory test `theory != label` | compares the theory part of every tag | implied by the table: an id of another theory is not in it | the root, once, where there is one | the root, once |
| the same, `is_marked_object_label`, `is_ground_marker_par` | whether the label is marked; builds both marker names to compare | from the table; marker is a boolean | the same | the same |
| the same, `label_literal` | decodes a literal out of the label | reads the rho value | the same | the same |
| `Formulae::resolve`, `theory_tag_label` | builds the label string from the guard's theory hash | passes the hash and the image | the same | the same |
| `NodeEngine::match_term`, `substitute`; `reflect_term` | writers, through `reflect_flt_pattern`, `reflect_flt_construction`, `reflect_ground_term_par` | the new writers | the same, bare | the same, bare |
| `theory_check.rs` `Rewrite::node_at` | compares index 1 with the two marker names; a wildcard there means "above a hole" | compares with `true` and `false` | the same | the same |
| `theory_check.rs` `marker_when` | writes the map and `[^gnd]` | writes `== [true]` | the same | the same |
| `f1r3lang_ddl.rs` `ground_marker`, `reflect_stored_value`, `reflect_receive_pattern`, `language_tag_label`, `theory_tag_label` | the entry points | take the image, not a label string | add the root at a send and in a pattern | the same |
| `tests/f1r3lang_ddl_stored_value.rs`, `tag` | builds the present tag by hand | rewritten once | again | again |

**What replaces the label: the tag table.** Built once with the theory's
image and kept in it: for each production, its tag id, label, index,
arity, and whether it is marked; and the fixed reserved nodes. Under A it
is keyed by the 33-byte id. Under B by label. Under C it is a vector. The
where-guard's side reaches it through the guard's theory hash, as it
reaches the logic image today.

**Agreed with the manager, 2026-12-20: the node's stored form gets its own
writer and reader in mettail-rust, and `reflect_tag` is not changed.**
`reflect_tag` is shared by every rho-backed language of that repository.

Which of mettail-rust's other readers the node can reach, read at
`48b1f0d` against the node's `Cargo.lock` and its imports:

| reader | where | reached by the node? |
|---|---|---|
| `run::decode_reflected_term` | named in comments of `rho_net_lower.rs` and `runtime/src/language.rs`; no function of that name exists at `48b1f0d` | no |
| `native_contract::par_to_ground_term` | crate `rholang-runtime` | no: `rholang-runtime` is not in the node's `Cargo.lock` |
| `rho_net_pattern_guard` | crate `rholang-codegen`, which the node links | no: its entry points (`naive_kt_*`) are called by nothing the node calls. It writes receivers with `reflect_tag`; it does not read a stored term |
| `native_shift.rs` (`reflected_tag`, `shift_reflected_par_by`) | crate `rholang-codegen` | no: `shift_reflected_par_by` has no caller in the crates the node links, and the node does not call it |
| `reflected_codec.rs`, `read_head` (not on the manager's list) | crate `rholang-codegen` | not traced to the end. It calls `parse_reflected_tag`. The node's entry points into that file are `encode_dynamic_native_label` and `decode_dynamic_native_label`, which I did not follow into `read_head` |

What the node does call in `rholang-codegen`, in full:
`dynamic_syntax_to_ground_term_with_binders`, `reflect_ground_term_par`,
`reflect_flt_pattern`, `reflect_flt_construction`,
`ground_marker_tag_par`, `is_ground_marker_par`,
`is_marked_object_label`, `parse_reflected_tag`,
`encode_dynamic_native_label`, `decode_dynamic_native_label`. The new
writer and reader replace the second to the eighth of these for the node.
`rho_net_flt.rs`, which holds the two `reflect_flt` functions, imports none
of the four readers above.

"Reached" here means by a call path from the node's own code. The linked
crate still contains the unreached code.

### 4.3 The tests that show behaviour unchanged

For each rung, before it merges:

**The matcher.**
- A translation test: for every term and every pattern of Monoid, System
  F and RegexNullable up to a size, the old stored form translated to the
  new one equals the new writer's output.
- A differential test: over the same terms and patterns, the matcher
  gives the same verdict and the same bindings (translated) on the old
  form and on the new, and, for A1 and A2, the same step count.
- Unchanged in verdict: `theory_check_spec` (the receive fires with `f`
  and `arg` bound; terms compare and match by their stored form; the
  repeated-hole tests; several patterns in one receive; the hole-sort
  tests), `f1r3lang_holes`.
- The rule-table of `f1r3lang_ddl_stored_value.rs` is rewritten by hand
  to the new form, once a rung.

**The sort check.**
- A does not touch it: `sort_check_spec` and the unit tests of
  `sort_check.rs` pass with no edit.
- B and C: the same, plus the R-12 probe as a test that expects a rule 5
  error, plus new tests that a variable sent on a typed channel arrives
  rooted and that a rho value on a typed channel matches no pattern, the
  hole standing alone included.

**Replay.**
- `deploys_with_terms_play_and_replay_to_the_same_cost_and_state_root`:
  play and replay agree deploy by deploy. The costs themselves are
  re-pinned.
- `guard_replay_commit_spec`, `guard_replay_block_spec`,
  `f1r3lang_where_e2e`: equal verdicts; costs re-pinned where a reduct is
  priced.
- For A5: a starved receive is still verified by recomputing its cost.
- A read-back test: `stored_term` of the new form equals `stored_term` of
  the old, for every term the old one can read.

## 5. The tag

**Input.**

```
id = D ‖ H( "f1r3lang/term-tag/v1" ‖ theory hash (32 bytes) ‖ label (UTF-8) )
```

`D` is one domain byte. `H` is a 256-bit hash. The id is 33 bytes.

- **The theory hash** is the 32 raw bytes of the canonical value's
  fingerprint, not its 64 hex digits and not the installed name. A theory
  is bound to its hash once and never rebound, so the tag is fixed with
  the theory. Nothing of the build is in it (ruling of 2026-12-14).
- **The label** as declared. Its length is fixed by position: the prefix
  and the hash have fixed lengths, so no separator is needed.
- **Sort and arity do not belong in it.** A label is declared once in a
  theory (a second declaration is refused at elaboration), so the theory
  and the label already fix the sort and the arity. Session D's
  `overloaded.theory` overloads the syntax `box(..)`, not a label: its
  rules are `BoxLeft` and `BoxRight`. Adding sort or arity would change
  no identity and would make the tag depend on how they are spelled.
- **Which hash.** Ruled by Meredith, 2026-12-20: BLAKE3, for now. It may
  change when the post-quantum work resumes. Section 5.1 makes it a named
  constant and lists what depends on it.

**The domain byte, and how long a `new` name is.** Checked:
`reduce.rs` makes a `new` name from `Blake2b512Random::next()`, which
returns 32 bytes (`crypto/src/rust/hash/blake2b512_random.rs`, `next`:
`hash_array[0..32]` or `[32..64]`). So a `new` name's id is always 32
bytes and a tag's is always 33: they differ by length, by construction,
whatever the byte's value. The byte also says what kind of id it is.
Proposed values: one for a constructor tag, one for a root.

Other fixed `GPrivate` ids exist: the where-guard's tag and the skeleton's
placeholder (22 bytes each), and the channels of the theory store (32
bytes, a hash). None that I know of is 33 bytes; I have not searched the
whole node. A test should pin the list.

Under B the tag is `D ‖ label`. It is 32 bytes when a label is 31 bytes
long, and then equals a `new` name only if 31 random bytes agree. If
"by construction" is wanted there too, install refuses a label of 31
bytes, or the tag becomes its own kind of unforgeable in the `models`
protocol. The second is cleaner and costs a field in the protocol. This
waits until B is opened (manager, 2026-12-20).

The marker is a boolean and has no tag.

### 5.1 The hash is a named protocol constant

Two constants, each fixed by the protocol version:

| constant | today | used for |
|---|---|---|
| `THEORY_HASH` | BLAKE3, 32 bytes | the fingerprint of a theory's canonical value |
| `TERM_TAG_HASH` | BLAKE3, 32 bytes | `H` in the tag |

They need not be the same function. The tag is derived from the theory's
hash, so a change of `THEORY_HASH` changes every tag even if
`TERM_TAG_HASH` stays.

**A change of hash is a new version of the domain string under a new
protocol version.** `"f1r3lang/term-tag/v1"` names the pair (function,
layout of the input). A different `TERM_TAG_HASH`, or a different length
of theory hash in the input, is `"f1r3lang/term-tag/v2"`. The input has no
separators, so its layout is fixed only because each field before the
label has a fixed length within one version. Two versions never meet in
one shard: a protocol version begins at a fresh genesis (ruling of
2026-12-11). Nothing is re-hashed in place.

**What depends on the output size of `TERM_TAG_HASH`** (call it `n`, 32
today):

1. The tag's id is `1 + n` bytes: 33.
2. **The rule that separates a tag from a `new` name.** A `new` name is 32
   bytes because `Blake2b512Random::next` hands out half of a 64-byte
   block. The rule is `1 + n` is not the length of a `new` name. At `n` of
   48 or 64 the tag is 49 or 65 bytes and the rule holds. It would fail
   only if `new` names were made one byte longer than `n`. If the
   post-quantum work changes the length of `new` names, this rule must be
   checked again; a test should pin both lengths side by side.
3. The key of the tag table under A.
4. The bytes of every node under A, one for one:

   | | `n` = 32 | 48 | 64 |
   |---|---|---|---|
   | a constructor under A | 55 | 71 | 87 |
   | M31 under A | 1,716 | 2,212 | 2,708 |
   | R35 under A | 1,938 | 2,498 | 3,058 |

   (Arithmetic: 16 or 32 bytes more for each tag. The length prefix of the
   id stays one byte up to 127.)
5. Nothing under B and C: their tags hold no hash.

**What depends on the output size of `THEORY_HASH`** (32 today):

1. The tag's input, and so the version of the domain string.
2. The root under B and C: `1 +` that size, 33 bytes, once a datum. At 48
   or 64: 16 or 32 bytes more for each datum, whatever its size.
3. In the node, every place that holds the hash as `[u8; 32]` or checks
   for 32 bytes: `StoredTheory.hash`; `lookup_theory` ("a hash that is not
   32 bytes"); the name datum, which stores the hash (70 bytes today); the
   preimage of the value channel; the install's reply and its replayed
   record (`recorded_install`, "the hash is not 32 bytes"); the keys of
   the parser-image, logic-image, sort-order and sorted-condition caches;
   the where-guard, which holds the theory's hash and the logic image's
   digest (64 of its 138 bytes of envelope, R-14); `theory_tag_label` and
   `language_tag_label`, which write it as 64 hex digits and go away with
   rung A.
4. In mettail-rust, `RhoValue::fingerprint`, which is where the function
   is chosen.

**What a 48- or 64-byte output would change, in sum.** Rung A pays for the
hash at every node: a constructor grows from 55 bytes to 71 or 87, against
226 today, so A keeps 91 or 81 percent of what it saved. Rungs B and C pay
once a datum. A longer hash is therefore a reason to go on to B, and not
a reason to change the ladder. No rule of this note breaks at either
size; item 2 above is the one to re-check.

Not covered here: the hashes of the tuple space itself (the event and
channel hashes of `rspace++`, among them the receive's hash in a
guard-charge record). They are a different constant and are not derived
from the theory's hash.

## 6. Compatibility with an e-graph layer

Meredith intends `==` on terms to become semantic, by e-graphs. What each
rung leaves for that:

**A: the tag is a context-free operator identity.** Two tags are equal
exactly when they name the same constructor of the same theory, wherever
the nodes stand. So a node `[tag, marker, c1 .. cn]` can be hash-consed on
`(tag, c1 .. cn)` with no context, and an e-node can be this node with
class identifiers in place of its children: `[tag, id1 .. idn]`. One table
can serve every theory, and nodes of two theories never meet in it.

The marker is not part of the key. It is derived from the children, which
is what an e-graph calls an analysis of a class. This matters with A4: a
bound variable is an index into its context, so a sub-term with a bound
variable is not closed, and two equal open sub-terms under different
binders mean different things. Hash-consing them as values is sound;
merging their classes by an equation is not, in general. The ground bit
is what tells the two cases apart. Ruled 2026-12-20: the marker is kept.

**B and C: the identity needs the theory.** A bare node says only a label
or an index. To intern it, the key must be `(theory hash, node)`, or
there must be one table for each theory. A table keyed by the value alone
would give one identifier to `[0, true]` of two theories, and an equation
of one theory would then merge classes of the other. One e-graph for each
theory is the natural shape anyway, since equations belong to a theory.
What B and C require is that every path that hands a bare sub-term to the
e-graph also hands it the theory: the same record the normalizer keeps in
section 2.3, and the hash the where-guard already holds.

**D has no node boundaries to share.** In D a term is one byte array, its
constructors in pre-order. A sub-term is a range of that array whose end
is known only by walking it with the arities. No value stands for a node,
so there is nothing to hash-cons and nothing a class identifier could
replace: an e-node is an operator with children that are separately
named, and D has no such children. D is a wire format. It can be the
encoding of an e-graph's extracted term; it cannot be the e-graph's node.

## 7. Order of work, and what each rung gives up

| step | work | effort, days | gate |
|---|---|---|---|
| A1 with literals, A2, A3 | the tag, the tag table, the boolean marker | 6 | none |
| A4 | binder and bound-variable leaves | 3 | Session D's decision on R-11 |
| A5 | guard-charge records | 1 to 4 | Session P |
| A, tests | translation, differential, replay, pins | 3 | |
| B | the root, the normalizer's two records, the send | 8 | R-12 merged and reviewed |
| C | the index, its definition in the protocol, reserved indices | 3 | a review of the sort check for other changes of sort |

A is 12 to 14 days, B 8, C 3: about 25 in all, one session. A1 to A3 can
go first and alone; A4 and A5 are independent of them and of each other.

What is lost at each rung, against the one before:

- **A, against the present form.** A stored term can no longer be read by
  eye or by splitting a string: reading a label needs the theory's image.
  The trick of carrying data in a label ends. The node's stored form is no
  longer the form mettail-rust's other rho-backed languages reflect to.
- **B, against A.** A sub-term no longer names its theory. The second
  line of defence goes: a term in a variable of the wrong theory is not
  stopped at the next pattern. The tag is no longer an operator identity
  without context. A typed channel's theory must be known at compile
  time. The normalizer gains state. A term of one constructor gets
  larger.
- **C, against B.** A node no longer carries its label, so printing a
  term needs the grammar. A bare node is no longer unforgeable as a value.
  The numbering of a theory's constructors becomes part of the protocol.

What each rung buys, on the 31-constructor Monoid term: 6,987 bytes to
1,716 at A, to 877 at B, to 675 at C. A takes three quarters of the bytes
and gives up the least. B takes half of what is left and gives up the
most. C takes a quarter of what B leaves.

## 8. The ladder test's rows

As printed by `bytes_of_each_part_of_each_rung`. `tag_only` is A1, `marker_only` A2,
`leaves_only` A4. `present_model` is my model of the present form, 4 bytes
a constructor under the measured `present`.

```
theory=Monoid body_bytes=5 present=673 present_model=661 tag_only=267 marker_only=355 leaves_only=661 tag_and_marker=162 rung_a=162 rung_b=122 rung_c=103
theory=Monoid body_bytes=61 present=6987 present_model=6863 tag_only=2801 marker_only=3715 leaves_only=6863 tag_and_marker=1716 rung_a=1716 rung_b=877 rung_c=675
theory=SystemF body_bytes=3 present=668 present_model=656 tag_only=267 marker_only=350 leaves_only=656 tag_and_marker=162 rung_a=162 rung_b=117 rung_c=103
theory=SystemF body_bytes=9 present=475 present_model=467 tag_only=185 marker_only=367 leaves_only=224 tag_and_marker=150 rung_a=58 rung_b=77 rung_c=71
theory=SystemF body_bytes=34 present=1881 present_model=1849 tag_only=745 marker_only=1349 leaves_only=1120 tag_and_marker=570 rung_a=291 rung_b=194 rung_c=161
theory=SystemF body_bytes=65 present=2932 present_model=2882 tag_only=1165 marker_only=2082 leaves_only=1771 tag_and_marker=885 rung_a=453 rung_b=264 rung_c=212
theory=RegexNullable body_bytes=13 present=676 present_model=664 tag_only=267 marker_only=358 leaves_only=664 tag_and_marker=162 rung_a=162 rung_b=125 rung_c=103
theory=RegexNullable body_bytes=221 present=8036 present_model=7896 tag_only=3163 marker_only=4342 leaves_only=7896 tag_and_marker=1938 rung_a=1938 rung_b=1135 rung_c=757
marker expression: present_model=427 hashed_tag_marker=226 boolean_marker=66
```

In these forms the root and the A tag are 33-byte ids, the B tag is
one byte and the label, the C tag is the production's position in the
installed grammar, and a regex literal does not occur (the text frontend
has no token for a `Scalar`).
