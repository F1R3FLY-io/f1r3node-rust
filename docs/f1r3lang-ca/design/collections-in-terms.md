# Collections inside a theory's term

Session D, 21 December 2026. A design note; nothing here is built. It was
written from reading mettail-rust at `caba9e1` and the node at integration
`1bd3114c9`. Section 9 says what was run.

## Open for Meredith

1. **May a behavioral test on a sort that holds a collection be refused by
   name in this tranche?** The manager's default is yes, with structural
   tests allowed. Section 6 says what the refusal would look like.

## 1. The rulings this note is written to

All of 21 December 2026.

- A collection inside a term is typed `CT[f1r3lang-term]`, `CT` being the
  collection type constructor. There is one element type for all six
  constructors; for a map, keys and values alike.
- A f1r3lang term is any term of the language. `F1r3langTerm` is the
  union of theory terms, ground values and processes.
- **A process is a ground type**, opaque, working name `Proc`; accepted as
  technical debt. With it there are 22 ground types. This note does not
  list the 22; it names only the ones it needs.
- Element sorts are not checked. `List[Int]` cannot be written. Refinement
  is a later phase.
- Everything rholang can write is written inline in a theory's term as
  rholang writes it. A hole is needed only for a process, a term of
  another theory, a ByteArray or a Zipper.
- ByteArray and Zipper have no term-level syntax. That is accepted
  technical debt. Leaving Bag out is accepted too, provisionally.
- Zipper is a sort and a hole with no literal.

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

**`Proc`.** A second reserved sort name, by the ruling's working name.

- Its carrier is opaque: `Carrier::Extern`.
- It has no written form inside a term. A process enters through a hole
  and in no other way.
- A theory may use it as the sort of a constructor argument
  (`Spawn . p:Proc |- "spawn(" p ")" : Task;`) as well as it being one
  kind of collection element.
- No rule rewrites it, and the generated logic does not look inside it.
- It is reserved: no theory may declare a sort of that name. A theory
  that models a process calculus and calls its own sort `Proc` would be
  refused, so the working name matters; this is for the manager when the
  name is fixed.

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
an element; it is typed, a leaf of sort `Proc`, at a constructor argument
of that sort or as a collection element. What is still only admitted by
the element sort, and not typed more closely, is a term of another theory
inside a collection.

**How a process or a foreign term gets in.** Only through a hole
(section 4). So the change lands on rule 11, which today requires every
hole to name a variable bound to a term of the same theory, and reports
rule 4 otherwise.

**What Session S must say:**

1. That a hole at a position of sort `Proc` names a rho-bound variable,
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
   `Proc` leaf can be bound to a rho variable; an element of a collection
   is a f1r3lang term of unknown kind and can be bound only to an untyped
   variable.

## 4. How the parser reads an element

**Inline, as rholang writes it.** The reserved element sort has a fixed
set of productions:

| element | written |
| --- | --- |
| Bool | `true`, `false` |
| Int | `42` |
| String | `"text"` |
| Uri | `` `rho:io:stdout` `` |
| List | `[a, b]` |
| Tuple | `(a, b)` |
| Set | `Set(a, b)` |
| Map | `{k: v}` |
| PathMap | `{| [a, b], [c] |}` |
| a hole | `${x}` |

Each `a`, `b`, `k`, `v` is again an element, so collections nest.

**By a hole**, and only by a hole: a process (sort `Proc`), a term of
another theory, a ByteArray, a Zipper. The `Theory:Sort` form with backquotes is
not read inside a collection. A theory's parser is built from that
theory's grammar alone, and reading another grammar inline would need a
nested region with its own end, its own parse limits and extra tokens in
every admitted grammar.

**What follows from this:**

1. **It depends on the scalar repair.** Today's term parser loses the
   value of `true` and `false` and refuses integer and string literals at
   the lexer (Session D's estimate of 21 December). The scalar elements
   need that repair, and a Uri needs a carrier that does not exist yet.
2. **A Uri collides with the backquote opener.** A term opened with a
   backquote ends at the next backquote, so a Uri cannot be written inside
   it. Either such a term must use the fence or brace opener, or the
   refusal must name the cause.
3. **Every theory that uses a collection gains the same tokens**: `[`,
   `]`, `(`, `)`, `{`, `}`, `,`, `:`, `Set`, `{|`, `|}`, and the scalar
   literal tokens. The first six and the comma are already implicit
   terminals of every theory. `Set` becomes a word a theory's own
   identifier cannot be where an element is expected.
4. **Admission refuses collections today.** The LALR(1) admission on the
   candidate refuses a production with a collection syntax item by name
   ("has a collection, which has no table form yet"). A comma-separated
   sequence needs helper rules in the table, and those were put off until
   after 23 December. Until then no theory that writes a collection in a
   term installs.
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

1. **A term of the same theory as an element** is written through a hole.
   It is not something rholang can write, and it is not one of the four
   hole cases, so the ruling names it in neither list. Inline, it would
   need a production from the element sort to every sort of the theory,
   and two sorts that begin with the same token would then give a
   reduce-reduce conflict at admission. A hole naming a variable bound to
   a term of the same theory is already allowed by rule 11.
2. **A whole collection as one hole** is allowed, at the element sort.
   The ruling's four hole cases do not name it; the note reads a rho
   variable bound to a collection as a ground value entering by a hole.
3. **An empty `{}`** at an element is the empty map.

## 6. Tests on a sort that holds a collection

The manager's default, pending the question at the top.

- **Behavioral tests are refused by name.** The mechanism is the one
  R-11 uses for binders: `lower_where` refuses a where-condition whose
  subject sort, or the sort of a bound variable the condition mentions,
  reaches a collection sort. Proposed text: "terms of S may hold a
  collection (P); a where-condition on them cannot be decided yet", S the
  sort and P the production. It is compile-time text, compared on replay
  like the other refusals.
- **A `Proc` leaf is opaque to both kinds of test.** The generated logic
  does not look inside it and no rule rewrites it, so a test can only
  match around it. Whether two `Proc` leaves can be compared for equality
  goes with the stored form.
- **Structural tests are allowed.** The checker carries a collection as a
  form it does not look inside (`Term::Other` in `oslf-image`), so a
  structural test can match around a collection and compare two for
  equality. Whether equality of two sets or two maps is up to order has to
  be fixed with the stored form (section 7).

## 7. Not designed here

- **The stored form** of a collection inside a term, and whether a set or
  a map is stored in rholang's sorted order. Stored bytes and replay
  depend on it. Sessions B and C.
- **Charging** for parsing, storing and matching a collection. Session C.
- **The driver's lexer** for the new tokens. Session B.

## 8. Work this implies, in order

1. The scalar repair in today's parser: Bool, Int and String, then Uri.
2. `Tuple` and `Zipper` in the core and the DDL; the two reserved sorts,
   `F1r3langTerm` and `Proc`; the refusals by name for any other element
   sort and for `HashBag`.
3. A table form for collections in `mettail-lalr` (helper rules), so that
   admission can pass them.
4. Rule 11 and rules 2, 5 and 9 as Session S states them.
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
- **Read only**: the core's collection carrier and syntax item, the DDL's
  collection sorts, the sort rules in `T-3a.md`, rholang's surface syntax
  in `docs/rholang`. A hole or an inline element inside collection
  brackets was not run through today's parser.
