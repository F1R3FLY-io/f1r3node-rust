# The ground check on a collection in a term: specification for Session Q

Session R, 21 December 2026, on `f1r3lang-ca/G-1-ground-leaves`. A
specification of a reducer primitive. Nothing here is built, and Session R
does not edit the reducer.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## Built, and a correction (21 December, later)

**Built by Session Q** on `f1r3lang-ca/G-4-element-check` at `83c9ca78`
as the method `^elementGround`. I read its walk and its decision record
against this file and it is what this file asks for. Three points:

- **A path map.** This file says "each path and then its value". That was
  wrong about the stored form: `EPathMap` is one list of values. Q walks
  that list in stored order. That is the right reading.
- **A list whose head is a term's tag with a reserved label** (a binder
  leaf, a bound-variable leaf) is neither case 1 nor clearly case 3 in the
  text below. Q walks it as a collection, so it passes and its tag costs
  one visit. Better: the head being any term tag makes it the term's own
  structure, passed whole and not walked. It changes a count of 1 and
  nothing else.
- **A zipper holds a path map** (`EZipper.pathmap`). It is passed whole,
  as specified.

**The template** is `element_checked` in `f1r3lang_ground.rs`: the call
around the hole's variable, 50 bytes. Run against Q's method with Q's
files borrowed for one uncommitted run: the stored term is byte for byte
the term without the call; a list of three elements, one of them a list of
one, costs 14 phlo more than without the call (10 for the method call, 4
visits); a `^nog` element fails with the text. It is not wired into the
theory check yet. Ruled (TD-46): it is wired at every position of sort
`F1r3langTerm`, with the fill, when the pin moves.

**Correction: the case this check is for cannot happen today, and the
marker would not show it if it could.** Run on this branch:

- A hole under a binder is refused, in a pattern and in a term in use
  ("hole 0 is under a binder"). So no term can be taken from under a
  binder, and none can be put under one.
- The marker does not record an escaping bound variable. In
  `lam x . lam y . mark(x)` the inner `lam y . mark(x)` and `mark(x)` are
  stored with `^gnd`.

So every stored term is closed, every constructor node carries `^gnd`,
and the check cannot fail on a value a deploy can make from source. It is
a guard for the day a hole may stand under a binder; on that day the
marker must first be made to say what the check reads. What I wrote here
and in the G-1 record ("a pattern that looks under a binder binds such a
term") was read, not run, and was wrong.

## The rulings it serves

- A collection in a term is opaque and is ground by its sort.
- An element that is a theory term must itself be ground, or the deploy
  fails there.
- **Charge (TD-43):** one simple-pattern match for each element and each
  nested collection visited, paid by whoever builds the term.

## Where it is called

When a term with holes is built, for the value of a hole whose sort is a
collection sort or the element sort `F1r3langTerm`. The template that the
theory check writes holds the call around the hole's variable. It is not
called on a receive: a stored term passed the check when it was built.

## What the primitive is

One value in, the same value out, or an error.

- **In:** a `Par`, the value V the hole's variable holds, after
  substitution.
- **Out:** V, unchanged, byte for byte. So the call can stand in the
  child position of the template and leave the stored term as if it were
  not there.
- **Error:** the deploy fails at that point, as an arithmetic type error
  does. Proposed text: "a term in a collection is not ground: a term
  taken from under a binder cannot be an element". The text is compared on
  replay.

**Its form in the reducer is Session Q's to choose.** A method on the
value, in the style of `slice`, needs no change to the `Par` schema and
can be written by the template as an `EMethod`. Its name must then be one
no deploy can be hurt by calling, since any deploy can call a method.

## The walk

Define `check(v)`:

1. **v is a term.** v is one `EList` and nothing else; its first element
   is a bare unforgeable name whose identifier decodes as
   `mettail.term.<theory>.<label>`; and `<label>` is a constructor's
   (mettail's `is_marked_object_label`). Then the second element must be
   the unforgeable name `mettail.term.<theory>.^gnd`, the same theory. If
   it is, pass. If it is not, or there is no second element, **fail**. The
   term is not gone into: its marker speaks for all of it.
2. **v is a collection.** One `EList` that is not case 1, or one `ETuple`,
   `ESet`, `EMap` or path map, and nothing else in the `Par`. Then
   `check` each element, in the order below, and stop at the first that
   fails.
3. **Anything else passes**: a scalar, a process, a reserved leaf, a
   zipper. It is not gone into.

**Order**, which decides where the walk stops and so what is charged:

- a list and a tuple: by position;
- a set: in the order the set is stored;
- a map: in the order it is stored, each key and then its value;
- a path map: in the order it is stored, each path and then its value.

The call is `check(V)`. So a hole whose value is itself a term is tested
by case 1.

## The charge

One simple-pattern match, at the schedule's price for that, **for each
value `check` is called on below V**: every element of V, and every
element of a collection that is an element, at every depth. A nested
collection is an element of its parent and is counted once, when it is
visited; its elements are counted as they are visited.

- The charge is taken before the value is looked at. When the phlo runs
  out the walk stops there, as any other reduction does.
- When an element fails, the elements before it and the failing one have
  been charged, and no more.
- The top value V is not counted. The manager confirmed this reading of
  TD-43 on 2026-12-21: each value below the top once; a nested collection
  once, as an element; the top value not at all.

## Bounds

- The work is one visit for each value counted, and for a term one decode
  of its tag's identifier and one comparison of the marker's (about 100
  bytes each today, 33 under rung A of the stored-form ladder). Nothing
  is hashed, sorted, copied or read from the store.
- The depth of the walk is the depth of nesting of collections. It must
  not use the native stack without a bound; the charge bounds the number
  of visits, not the depth by itself.

## What it refuses that it need not

A process that is a list starting with a term's tag and not marked ground
is refused, because it cannot be told from a term. A term that is not
ground deeper inside a process is not seen. Both are accepted.

## Tests the primitive needs

1. Every kind of collection with ground terms, scalars and processes:
   passes, and the value out is the value in, byte for byte.
2. A term marked `^nog` as an element, at depth 1 and at depth 3, in each
   kind of collection, as a map's key and as its value: fails with the
   text.
3. V itself a term, ground and not ground.
4. The charge: the count for a flat list of n, for nesting, for a map;
   the count when the k-th element fails; out of phlo at the k-th.
5. A tag of another theory with that theory's `^gnd`: passes. A tag of one
   theory with the `^gnd` of another: fails.
6. A list whose first element is a bare unforgeable name that is not a
   tag: a collection, walked.
7. Play and replay agree, the charge and the error text included.

## Not decided here

- Whether a zipper can hold a term that should be tested. It is passed
  whole.
- The method's name and the schedule entry.
