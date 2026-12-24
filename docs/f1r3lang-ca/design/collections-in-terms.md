# Ground types, part 3: collections and the process

Session D, 21 December 2026. Part 3 of `ground-types.md`, which has the
15 scalars. A design note; nothing here is built by Session D. It was
written from reading mettail-rust at `caba9e1`, the node at integration
`1bd3114c9` and Session R's `f1r3lang-ca/G-1-ground-leaves` at
`6817cfe0f`. Section 9 says what was run.

## Open for Meredith

The note is written to this; it is not ruled.

1. **A collection is ground by its sort, and an element that is a theory
   term must itself be ground or the deploy fails.** Section 7.

## 1. The rulings this note is written to

All of 21 December 2026.

- A collection inside a term is typed `CT[f1r3lang-term]`, `CT` being the
  collection type constructor. There is one element type for all six
  constructors; for a map, keys and values alike.
- A f1r3lang term is any term of the language. `F1r3langTerm` is the
  union of theory terms, ground values and processes.
- **A process is a ground type**, opaque; accepted as technical debt.
  Its reserved name is `F1r3langProc`. With it there are 22 ground types: the
  15 scalars, the 6 collections below and the process.
- Ground types are available to every theory without declaration, and a
  ground value is stored in a term as the rho value itself.
- The 23 December deadline is released; the new parser comes forward into
  this tranche.
- Element sorts are not checked. `List[Int]` cannot be written. Refinement
  is a later phase.
- Everything rholang can write is written inline in a theory's term as
  rholang writes it. A hole is needed only for a process, a term of
  another theory, a ByteArray or a Zipper.
- ByteArray and Zipper have no term-level syntax. That is accepted
  technical debt. Leaving Bag out is accepted too, provisionally.
- Zipper is a sort and a hole with no literal.
- A term of any theory, the enclosing one included, is a collection
  element only through a hole.
- Behavioral tests on a sort that holds a collection are refused by name
  in this tranche; structural tests are allowed.
- A bare ground value as the whole term on a typed channel is refused by
  name (`ground-types.md`, section 5). That covers a term whose selector
  names a collection sort, `F1r3langProc` or `F1r3langTerm`.

**The six constructors**, as this note reads the ruling: List, Tuple, Set,
Map, PathMap and Zipper, which are rholang's (`docs/rholang/03-data-types.md`
and `07-pathmaps-and-zippers.md`). The ruling does not list them; if the
six are others, sections 2 and 4 change.

## 2. How `f1r3lang-term` is named as a sort

**In the grammar core** an element sort is a category. A collection's
carrier holds the element's category name (`CollectionCarrier.key`, and
`.value` for a map), and a collection syntax item holds the element's
category id, and the key's for a map. So `f1r3lang-term` has to be a
category of every theory that uses a collection.

**The name.** It cannot be `f1r3lang-term` as written: the elaborator
accepts only ASCII identifiers as sort names. It cannot be `Term`: Lambda
and System F use that for their own sort.

**Proposal.** One reserved sort name, `F1r3langTerm`, for the union of
theory terms, ground values and processes.

- No theory may declare it; the elaborator refuses a theory that does, by
  name.
- The elaborator adds it to a theory that declares a collection sort. Its
  productions are the fixed ones of section 4, the same in every theory.
- Its carrier is opaque. The core already has `Carrier::Extern` for a
  value the grammar does not look inside.

**`F1r3langProc`.** A second reserved sort name.

- Its carrier is opaque: `Carrier::Extern`.
- It has no written form inside a term. A process enters through a hole
  and in no other way.
- A theory may use it as the sort of a constructor argument
  (`Spawn . p:F1r3langProc |- "spawn(" p ")" : Task;`) as well as it being one
  kind of collection element.
- No rule rewrites it, and the generated logic does not look inside it.
- It is reserved: no theory may declare a sort of that name. The ruling's
  first working name, `Proc`, would have refused any theory of a process
  calculus that calls its own sort that; Withheld does.

**In the DDL.** The theory text already writes collection sorts as
`List(A)`, `Set(A)`, `HashBag(A)`, `Map(K, V)` and `PathMap(K, V)`. For
this tranche:

- the only argument accepted is the reserved name: `List(F1r3langTerm)`,
  `Map(F1r3langTerm, F1r3langTerm)`. Any other argument is refused by
  name. Refinement later is lifting that refusal;
- `Tuple(F1r3langTerm)` is new. The core's `CollectionKind` has Bag, Set,
  List, Map and PathMap, and no tuple;
- `Zipper` is a sort with an opaque carrier and no production, so it is
  not a `CollectionKind`;
- `HashBag(...)` is refused by name while Bag is left out. None of the six
  admitted theories uses it.

## 3. The consequence for sort rule 2

Rule 2 today (`decisions/T-3a.md`, item 12): on a typed channel, an
argument that is not a term of the channel's theory is refused.

**The guarantee of a typed channel, as ruled:** what travels on it is a
term of the channel's theory whose leaves are ground values, one kind of
which is a process.

**What changes.** Rule 2 itself does not: the argument is still a term of
the channel's theory. A process inside it is not something tolerated in
an element; it is typed, a leaf of sort `F1r3langProc`, at a constructor argument
of that sort or as a collection element. What is still only admitted by
the element sort, and not typed more closely, is a term of another theory
inside a collection.

**How a process or a foreign term gets in.** Only through a hole
(section 4). So the change lands on rule 11, which today requires every
hole to name a variable bound to a term of the same theory, and reports
rule 4 otherwise.

**What Session S must say:**

1. That a hole at a position of sort `F1r3langProc` names a rho-bound variable,
   and that a hole at the element sort may name a rho-bound variable or a
   variable bound to a term of any theory. A hole at any other sort is
   unchanged.
2. Whether a typed channel may be reached through a process leaf. Today a
   typed channel cannot leave the deploy that declares it (rules 1, 3, 5
   and 9). A hole whose variable is bound to a process that mentions a
   typed channel would carry it out inside a term. The generated logic
   does not look inside a process; whether the sort check does, where the
   process is visible to it, is the question. This note recommends that
   it stays rule 5.
3. What the receiving side may do with a leaf it takes out of a term: a
   `F1r3langProc` leaf can be bound to a rho variable; an element of a
   collection is a f1r3lang term of unknown kind, and the variable it is
   bound to is marked as such. **The marked variable is accepted as
   technical debt TD-42, marked for review.**

## 4. How the parser reads an element

**Inline, as rholang writes it.** The reserved element sort has a fixed
set of productions:

| element | written |
| --- | --- |
| a scalar with a written form | as in `ground-types.md`, sections 3 and 4 |
| List | `[a, b]` |
| Tuple | `(a, b)`, and `(a,)` for one element |
| Set | `Set(a, b)` |
| Map | `{k: v}` |
| PathMap | `{| [a, b], [c] |}` |
| a hole | `${x}` |

Each `a`, `b`, `k`, `v` is again an element, so collections nest.

**The tuple's production has one reserved constructor name** (from
Session R; to be fixed when the tuple is predeclared). Session B's tests
call it `ETuple`; the name is fixed then, as one reserved name. No
theory may declare a tuple production of its own, because the writer of
stored terms recognises a tuple by the label of its tag alone. Like the
other reserved names it is refused at install by name.

**What an element may not be, and the separator at the end** (ruled;
accepted as technical debt TD-45, marked for review). Rholang reads
`(1)` and `((1))` as the process `1` in parentheses, `{1}` as a block
holding it, and `()` as the unit value. A term refuses all four: an
element is a ground value or a hole and has no grouping of its own, and
unit is not a ground type. A collection may end with its separator, as
rholang's may: `[1, 2,]` is read as `[1, 2]`. `[,]` and `[1,,]` are
refused, as in rholang. Session B's table form on
`f1r3lang-ca/L-4-collections` reads it this way.

**By a hole**, and only by a hole: a process (sort `F1r3langProc`), a
term of any theory, the enclosing one included, a ByteArray, a Zipper. The `Theory:Sort` form with backquotes is
not read inside a collection. A theory's parser is built from that
theory's grammar alone, and reading another grammar inline would need a
nested region with its own end, its own parse limits and extra tokens in
every admitted grammar.

**What follows from this:**

1. **It depends on the scalars.** Today's term parser loses the value of
   `true` and `false` and refuses integer and string literals at the
   lexer. The scalar elements need parts 1 and 2 of `ground-types.md`.
2. **A Uri collides with the backquote opener**; see `ground-types.md`,
   section 3.
3. **Every theory that uses a collection gains the same tokens**: `[`,
   `]`, `(`, `)`, `{`, `}`, `,`, `:`, `Set`, `{|`, `|}`, and the scalar
   literal tokens. The first six and the comma are already implicit
   terminals of every theory. `Set` becomes a word a theory's own
   identifier cannot be where an element is expected.
4. **Admission refuses collections today.** The LALR(1) admission on the
   candidate refuses a production with a collection syntax item by name
   ("has a collection, which has no table form yet"). A comma-separated
   sequence needs helper rules in the table. They were put off until
   after 23 December; with the deadline released they belong to this
   tranche. Until they exist no theory that writes a collection in a term
   installs.
5. **The fixed productions must themselves be conflict-free** beside each
   theory's own. Two places to check when the table form exists: a tuple
   against a theory's own parenthesised production where the two sorts
   meet, and `{` of a map against `{|` of a path map (longest match
   settles the second in the lexer).
6. **The 256-byte cap on a term body bounds an inline collection.** A
   larger collection arrives as one hole at the element sort whose
   variable is bound to a rho collection.

## 5. Readings this note took that the rulings do not state

For the manager; none is put to Meredith.

1. **A whole collection as one hole** is allowed, at the element sort.
   The ruling's four hole cases do not name it; the note reads a rho
   variable bound to a collection as a ground value entering by a hole.
2. **An empty `{}`** at an element is the empty map.

## 6. Tests on a sort that holds a collection

Ruled: behavioral tests are refused by name in this tranche, structural
tests allowed.

- **Behavioral tests are refused by name.** The mechanism is the one
  R-11 uses for binders: `lower_where` refuses a where-condition whose
  subject sort, or the sort of a bound variable the condition mentions,
  reaches a collection sort. Proposed text: "terms of S may hold a
  collection (P); a where-condition on them cannot be decided yet", S the
  sort and P the production. It is compile-time text, compared on replay
  like the other refusals.
- **A `F1r3langProc` leaf is opaque to both kinds of test.** The generated logic
  does not look inside it and no rule rewrites it, so a test can only
  match around it. Whether two `F1r3langProc` leaves can be compared for equality
  goes with the stored form.
- **Structural tests are allowed.** The checker carries a collection as a
  form it does not look inside (`Term::Other` in `oslf-image`), so a
  structural test can match around a collection and compare two for
  equality. Whether equality of two sets or two maps is up to order has to
  be fixed with the stored form (section 7).

## 7. The stored form

**Ruled:** a ground value is stored in a term as the rho value itself. So
a collection in a term is the rho collection, and a set or a map is in
rholang's own order.

**The conversion to rho collections is the writer's last pass** (from
Session R). A collection is read from a term as the constructors the
table gives it, and the writer turns those into the rho list, tuple,
set, map or path map as its last step, after everything else about the
term is written.

**A tuple as the whole term on a typed channel is refused as a bare
ground value**, like any other collection (`ground-types.md`,
section 5): the top of a term on a typed channel is a constructor of
the theory, and the tuple's reserved constructor is not one.

**Telling the kinds of child apart** (Session R, G-1-ground-leaves; read
and not run by Session D). A child of a node is told by its `Par` alone:
a scalar is one ground expression; a term's own node is an `EList` whose
head is a tag of this theory; a collection is any other `EList`, or an
`ETuple`, `ESet`, `EMap`, path map or zipper.

**A process at a position of sort `F1r3langProc` is wrapped** in a node
with a reserved label, `EList[tag(^proc/1), P]` (R's proposal, accepted
by the manager). A reader stops at the label and never looks inside `P`.
The wrapper is in the template, around the hole's variable, so it can be
applied only where the position's sort is `F1r3langProc`.

**A process that is an element of a collection is stored bare** (R's
objection 7.1). At an element position the sort is `F1r3langTerm`; a
hole there may name a variable of unknown kind, so the template cannot
know to wrap, and a whole collection through one hole is a rho collection
that nobody walks.

**So a collection is not looked into below its top by the term's
readers** (objection 7.2). Inside a collection the element `7` may be the
scalar or the process `7`, and a list that starts with this theory's tag
may be a term or a process that holds one. The rule for telling kinds
apart holds for a node's children and not for a collection's elements.
The checker already treats a collection so (`Term::Other`).

**The ground bit of a collection** (awaiting Meredith's word, top;
objection 7.3). A collection is ground by its sort, known when the term
is compiled, as a scalar hole is in G-1. Walking the collection to find
out cannot be done soundly, by the paragraph above. The cost of "ground
by sort" alone is that a term taken from under a binder and put in a
collection would sit under a parent marked ground; so an element that is
a theory term must itself be ground, or the deploy fails. Where that
test is made is not designed here: it is a run-time test over the
elements that are this theory's terms, and by the paragraph above an
element cannot always be told to be one. **What the element check is
charged is accepted as technical debt TD-43, marked for review.**

**The element check is wired, as a guard that cannot fail today**
(ruled; accepted as technical debt TD-46, marked for review). Why it
cannot fail:

- every stored term is closed, and is marked ground, because a hole
  under a binder is refused;
- so no element that is a theory term can be other than ground, and the
  check always passes.

What the mark does not do: **the marker does not record a bound variable
that escapes its binder.** A term taken from under a binder and stored
would be marked ground like any other. That is sound only while holes
under binders are refused, and **it must change before holes under
binders are allowed**: the marker, or the check, then has to know that a
term has a variable bound outside it.

**The element check is a reducer primitive** (ruled; accepted as
technical debt TD-44, marked for review; built by Session Q on
`f1r3lang-ca/G-4-element-check` as `^elementGround`). Like the scalar
type test it is charged as a call, 10 phlo, plus the ruled amount.

**What "opaque" means for a process.** An earlier draft asked whether a
process in a term is kept as written. R ran it (objection 7.4): a process
enters only through a hole, so it is a value a variable already holds,
and storing the term changes nothing in it. `["y"!(1 + 2)]` built from a
received process keeps the expression; what was evaluated was evaluated
when the value was first sent.

- **Two process leaves are the same** when the two `Par`s are the same
  after sorting. That is identity of syntax, not an equivalence of
  processes. R has no objection.
- **In a term pattern a process is only ever a hole**, and the hole
  binds. A process has no written form in a term, so a closed process
  cannot be written in a pattern (objection 7.6).

**Not designed here:** charging for parsing, storing and matching a
collection (Session C); the driver's lexer for the new tokens
(Session B).

### What a variable at an element binds

Each scalar element stands under its cast (`F1r3langInt` over the leaf,
and so for all fifteen kinds). A variable at an element position binds
the bare value, not its cast: matched against `[1, 2]`, the `x` of
`[x, 2]` is the literal `1`, not `F1r3langInt(1)`. The capture is read
without its position. Writing it back gives the same bytes either way,
since the cast is dropped in the stored form. This is where the node
differs from the reference matcher, which binds the cast. (Session R's
log, `G-1-ground-leaves.md`; run by R, not by me.)

A zipper is not read by the checker (TD-53).

## 8. Work this implies, in order

1. The scalars, `ground-types.md` parts 1 and 2.
2. `Tuple` and `Zipper` in the core and the DDL; the two reserved sorts,
   `F1r3langTerm` and `F1r3langProc`; the refusals by name for any other element
   sort and for `HashBag`.
3. A table form for collections in `mettail-lalr` (helper rules), so that
   admission can pass them.
4. Rule 11 and rules 2, 5 and 9 as Session S states them. S's
   G-2-rule-4 already moves the hole check from the sort check to the
   theory check and adds a run-time test of the value.
5. The refusal of behavioral tests in `lower_where`.
6. The stored form and its charges.

Each of 2 to 6 changes what installs or what replays, so each lands before
a shard's genesis or under a version.

## 9. What was run and what was read

- **Run** (21 December, a probe in mettail, discarded): `true` and `false`
  in a `bool` sort parse to the same unit leaf; an integer and a string
  literal are refused at the lexer.
- **Run earlier**: the admission test that a production with a collection
  is refused by name (`lalr/tests/theories.rs`).
- **Read only**: G-1-ground-leaves and G-2-rule-4; the core's collection carrier and syntax item, the DDL's
  collection sorts, the sort rules in `T-3a.md`, rholang's surface syntax
  in `docs/rholang`. A hole or an inline element inside collection
  brackets was not run through today's parser.
