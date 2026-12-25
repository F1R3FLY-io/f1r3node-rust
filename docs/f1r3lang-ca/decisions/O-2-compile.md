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
- **Threads.** No more than one for each 8 terms; under 16 terms nothing
  is read ahead. The threads are the pool's (part 4).
  `theory_check::with_readers(n, ..)` sets the number for a compile; with
  1 the compiler is the serial compiler.
- **Where-conditions** are read ahead too (part 4).

Ruled, TD-58 (Meredith, 24 December): a body is parsed before it is
charged for, as built. The charges and their order stay as they are.

Pinned in `rholang/tests/compile_concurrent_spec.rs`, each compile made
with one reader and with four and compared: the compiled bytes of 16, 64
and 200 mixed terms (sends, receive patterns, patterns with holes, `let`);
four pairs of failing terms; a deploy that can pay for 0, 1, 17, 50 and 51
bodies of 64 with a failing term after the fiftieth.

## 3. The branches of a par normalized on several threads

`compiler/concurrent.rs`, called by `normalize_p_par` for the flattened
list of a par's branches. The list is cut into as many runs of neighbouring
branches as there are threads. The first run is normalized on the compiling
thread, with the compile's own state. Each other run is normalized on a
thread of its own. The runs are then taken in the order written.

### Why the result is the serial compiler's

- **A branch does not see its neighbours, except through the free map.**
  The serial loop hands each branch the free map the branch before it
  returned. Every run starts from the free map the par was given. A run's
  result is used only if every run before it returned that same free map
  unchanged, which is what a par in a process position does. If one did
  not, the runs after it are normalized again from the right free map.
- **Charges are kept and made in order.** A thread that is not the
  compiling thread does not touch the deploy's phlo. It records the bodies
  it would charge for. When its run's turn comes, the compiling thread
  makes those charges, in the order recorded, before it looks at the run's
  result. The first charge the deploy cannot pay is the refusal, and
  nothing after it is charged, as in the serial compiler. A run that ends
  in a refusal has its charges made first, so a deploy that could not pay
  for a body before the refused term gets the phlo refusal.
- **The first refusal in the order written is the refusal.** The first run
  is the serial compiler. Each later run is looked at only after every run
  before it was accepted.
- **Sort-check notes.** A thread gets a copy of the notes. It records which
  holes it settled; the compiling thread settles the same holes in its own
  notes when the run's turn comes. A hole is settled by the receive that
  binds it, so two runs never settle the same hole.
- **Nesting.** A thread starts at the nesting level and the count of open
  normalizer calls the par was reached at.
- **Theories.** A thread reads theories only from what the deploy's memo
  held when the par was divided. If a branch asks for something the memo
  did not hold, the run is not used: the compiling thread makes those
  lookups, and the runs from that one on are normalized again. Four rounds
  at most, then the rest is normalized on the compiling thread.
- **Tree nodes.** The normalizer builds nodes in the parser's arena, which
  is not shared between threads. A thread has an arena of its own for the
  nodes it builds, and reads the nodes of the program's tree.
- **Readings of part 2** are shared: each is behind its own lock and is
  taken once, by whichever thread reaches the term.

### When a par is not divided

Under 16 branches (8 for each thread). In a pattern (the bound-map chain is
below the top). While the variables or equalities of a receive's patterns
are being collected, or a where-condition's lowered form is in place: the
collections are in the order written and a par there is a pattern, not a
process. Inside a thread that is already normalizing a run.

### Recursion as deep as the par is wide

It was not in the normalizer: `normalize_p_par` already flattened the par.
It was in `elaborate::seal`, which called itself on the left branch of
each par node, and a par written `a | b | c | ...` leans left, one node
for each branch. `seal` now walks the left spine in a loop and rebuilds the
same nodes with the same spans in the same order. A debug build compiled a
par 1,024 wide under elaboration only with more than 8 MiB of stack; it
now compiles one 4,096 wide on 2 MiB (pinned).

### Threads

`threads::with(n, ..)` sets the number of threads for a compile;
`with(1, ..)` is the serial compiler, branch for branch and term for term.
`threads::with_each` sets how many terms or branches a thread must have
(8). The threads are the pool's (part 4).

### Pinned

`rholang/tests/compile_concurrent_spec.rs`, each compile made with one
thread and with four and compared byte for byte:

- cells of the shape of T-1's (distinct channels and one shared channel,
  with and without `where true`, 8, 64 and 257 wide), with and without
  elaboration; at least half of the branches are normalized off the
  compiling thread;
- a par 256 wide with a term that does not parse and, later, a typed
  channel of a type the theory has not, and a deploy that can pay for
  0 to 300 bodies: the refusal is the one thread's refusal and the bodies
  charged are the same;
- every `.rho` and `.rhox` file of the repository (208), with and without
  elaboration, with one branch for each thread;
- a par 4,096 wide under elaboration on a 2 MiB stack.

### Run with every par divided

Not committed: with `threads::each` at 1 and at least three threads, so
that every par of two branches or more is divided and every deploy of two
terms or more is read ahead, the whole rholang suite with `f1r3lang-ddl`:
3,121 pass, 0 fail, 72 ignored.

### For the harness

`bench_par_scaling --stages` calls the compiler's steps one at a time. To
measure part 2 it has to call `theory_check::reading_ahead(&proc, ..)`
around `normalize_ann_proc`, as `compiler.rs` does. Part 3 is inside
`normalize_ann_proc`. Its lookup probe now counts one call for each theory
and each kind of answer.

## The exit test, against the compiler at `4a884af60`

Not committed: a line written by `source_to_adt_with_normalizer_env` for
each compile, with the hash of the source, whether it is elaborated,
whether the theory check is on, and the hash of the compiled bytes or of
the refusal. The same lines were taken at `4a884af60` and at this branch
with every par divided (part 3, "Run with every par divided"), from:

- every T-1 cell (5 guards, 5 payloads, both shapes; the generator is
  `scaling_workloads.rs` of `T-4-compile-split`), 16 wide, and 128 wide
  for the distinct shape and for the shared shape without a guard, run
  through a runtime with and without seal records, with phlo to spare and,
  at 128 wide, with 20,000 and 60,000 phlo;
- P's acceptance suite, `f1r3lang_ground_acceptance.rs` of `opt-T` at
  `496e59e6`, with its ignored tests;
- `theory_check_spec` and `f1r3lang_where_e2e`.

536 different compiles (source and mode): 482 compile and 54 are refused.
All 536 give the same hash on both. 296 are elaborated with the theory
check on, 229 not elaborated with it on, 11 with it off.

The phlo of each T-1 run was taken too. For the distinct shape all 200
lines are equal, the runs that stop for phlo included, so the charge for
term bodies is unchanged. For the shared shape the phlo of the run differs
between the two, and it differs as much between two runs of `4a884af60`
itself (55 of 80 lines): many sends and many receives on one channel, and
the compiled bytes are the same. That is in the reducer and is reported,
not looked into here.

P's suite: 97 pass and 9 fail at both, the same 9.

## 4. One pool, and where-conditions read ahead

### The pool

Ruled by the manager, 24 December: one pool for compile work in the
process, sized to the cores unless set; no thread started for a compile; a
compile inside the pool does not wait on it forever; small sources stay
serial.

- `compiler/threads.rs` holds one rayon pool, made at the first compile
  that divides its work. Its threads have an 8 MiB stack and the name
  `f1r3lang-compile-N`. `threads::set_pool_threads(n)` sets its size before
  it is made and answers whether it was in time. With fewer than two
  threads there is no pool and every compile is serial.
- **The compiling thread works too.** `threads::share` runs one closure on
  the compiling thread and offers another to the pool. For the readings of
  part 2 both take the next unread term until none is left. For a par, the
  compiling thread normalizes the first run with the compile's own state,
  then takes any run the pool has not started. So a compile does not need
  a free pool thread to finish: with the pool busy it does all the work
  itself, in the same order of results.
- **A compile inside the pool.** A pool thread that waits for its runs
  takes other work of the pool while it waits, another compile's run
  included. A run therefore puts back every piece of thread state it set
  (theory context, memo, source, skeleton flag, readings, collections,
  notes, nesting, elaboration, thread count) when it ends, by a guard that
  also runs on a panic. Pinned: 12 compiles started inside the pool at
  once, each dividing its pars, give the serial bytes and charges.
- **A run that panics** is caught in the run and not used; the compiling
  thread normalizes it, where the panic, if it is the program's, happens
  again in its place.
- **The thread a run is on has an arena of its own** for the nodes the
  normalizer builds, the compiling thread too when it takes a later run.

### Where-conditions

- **A template's reading is kept for the deploy.** `Lowering::template`
  reads a template through `TemplateReadings`, made by
  `theory_check::within` for one deploy. The key is everything
  `read_template` is given: the theory's hash, the root sort, the pieces,
  the holes with their sorts, the hole names and the written length. The
  reading depends on nothing else, so a second condition with the same
  template takes the first one's reading, refusal included. A cell of
  1,024 receives with one condition reads its template once.
- **Read ahead.** `reading_ahead` now takes the parser. It collects the
  guards of the receives, reads each as a where-condition
  (`where_condition`; a guard that is not one is left), asks for the
  where-parts of each theory a template names, once, on the compiling
  thread, and works out what `Lowering::template` would give
  `read_template` for each template that uses no variable of the receive.
  Those are read by the pool with the typed terms and put in the deploy's
  readings.
- **Not read ahead:** a template that holds `${x}` for a variable the
  receive binds, and the context of a modality. What they are read with
  depends on the sorts of the receive's variables, which the walk works
  out. They are read where the walk reaches them, once for each different
  template.
- **The where-parts are in the memo before a par is divided**, so the runs
  of a par of receives with conditions are used the first time. Pinned:
  with four threads three quarters of the branches are normalized off the
  compile's own state, and `where_parts` is called once.
- A typed term inside a guard is not read ahead as a term; it is read
  where the walk reaches it.
- The charge for a where-condition is made after it is lowered, as before.

### Run again at `0f56f733`

- The whole rholang suite with `f1r3lang-ddl`, in the normal setting:
  3,123 pass, 0 fail, 72 ignored.
- The exit test of the section above, again, with every par divided and
  at least three threads asked of the pool: the same 536 compiles give the
  same hash as at `4a884af60`; all 200 distinct-shape T-1 lines have the
  same phlo; P's suite fails the same 9 of 106.
- `compile_concurrent_spec` has 11 tests: the two new ones are
  where-conditions read ahead (one template, three templates, a template
  with a bound variable, a template that does not parse; 16 and 64 wide;
  with and without elaboration) and 12 compiles started inside the pool.
- Not rerun: the whole suite with every par divided. It was run before the
  pool, at the code of `7f02fd1f`.

## 5. O-2b: with F-2-two-bind

Branch `f1r3lang-ca/O-2b`, from `O-2-compile` at `30d84a91a`, with R's
`F-2-two-bind` at `f5be7f211` merged. The merge had no textual conflict.

F-2 keeps the term variables of the enclosing receives in thread state in
`theory_check` (`ENCLOSING`), so a where-condition in a receive's body can
use them. A run of a par normalized off the compile's own state starts
with fresh thread state. Without the stack a condition there that reaches
back is refused, "c is not bound by the receive", where one thread
compiles it.

- `theory_check::carry` copies the stack as it stands where the par is
  divided; `theory_check::carried` puts it in place for the run and puts
  back what was there, with the rest of the thread state.
- The stack is only read by a run: a receive inside the run pushes its
  own variables on the copy and takes them off again.
- A template that uses an earlier variable is not read ahead (part 4); it
  is read where the walk reaches it.

Pinned in `compile_concurrent_spec`: a receive whose body is a par of 16
and of 64 receives, each with a condition that reaches back (the earlier
variable as the subject, in the template, both, and under a `new`), with
and without elaboration. Four threads give the serial bytes and charges,
and three quarters of the branches are normalized off the compile's own
state. With the carry taken out (not committed) the same test fails with
the refusal above.

Run at `c6487774`: the whole rholang suite with `f1r3lang-ddl`, in the
normal setting, 3,138 pass, 0 fail, 72 ignored (the 3,123 of `0f56f733`,
R's 14, and the new test). The exit test against `4a884af60` was not run
again: F-2 changes the bytes of a guard that reaches back, by design.
