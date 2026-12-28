# T-3e decisions (f1r3node-rust): holes in use, repeated holes, several patterns

Branch `f1r3lang-ca/T-3e`, built on `f1r3lang-ca/integration` at `16a59962`
and then rebased onto `f45e93ff`, which has Session B's T-3f (bound
variables stored as de Bruijn indices). Compiled only with `f1r3lang-ddl`.

T-3d refused three things. This tranche builds them.

## 1. A term in use with holes: `s!(T:X`f ${h}`)`

1. The term is parsed and reflected as a pattern (Session B's
   `reflect_receive_pattern`), which gives the stored list with a free
   variable at each hole and a wildcard where the marker of each node above
   a hole goes. The normalizer then rewrites that list
   (`theory_check.rs`, `Rewrite`): each free variable becomes the bound
   variable the hole names, and each wildcard becomes the node's marker.
2. **The marker is decided from the term, at run time** (manager's
   instruction: do not assume ground). The library's rule is that a marked
   node is ground exactly when every child carries the ground marker, and an
   unmarked child never does. For a node above a hole that gives three
   cases:
   - some child without holes is not ground, or is unmarked: the marker is
     `^nog`, written at compile time;
   - no hole is below the node: it is not rewritten at all and keeps the
     marker the reflection gave it;
   - otherwise the marker depends on the values the holes take, and is
     written as an expression that the send, comparison, match or let
     evaluates with the rest of the term:
     `{true: ^gnd, false: ^nog}.get(h1.slice(1, 2) == [^gnd] and ..)`,
     one conjunct for each distinct variable below the node.
   `slice`, not `nth`: a value too short to have a marker gives the empty
   list and counts as not ground, instead of stopping the deploy.
3. The expression is ordinary Rholang and is charged as such when it is
   evaluated. Nothing new is charged at compile time beyond the body's
   bytes.
4. **The rule for a node's ground bit is the library's**, read from
   `assemble_positional_node` at mettail-rust `358fda7`: a node is ground
   when all its children are, whether or not the node itself is marked; an
   unmarked leaf (`[^dynamic-binder]`, `[^dynamic-bound:0]`) is ground.
   That is why `lam x. x` is stored with `^gnd`.
   **Not exercised: the `^nog` side.** With T-3f a stored value is closed
   and every node of it is ground, in the first-order theory and in System
   F alike, so the expression only ever takes its `true` branch. The tests
   show a term built from values that hold binders equal to the same term
   written out, which needs every marker right; they cannot show a `^nog`,
   because no program can put a non-ground value on a typed channel today.
   If a hole's value is ever an unmarked node, the expression counts it as
   not ground where the library would count it ground (see c below).
5. A hole must name a variable in scope bound as a process variable. The
   sort check has already required that it be bound to a term of the same
   theory.

## 2. A repeated hole: `for(@T:X`${f} ${f}` <- s)`

6. The reflection gives each appearance its own free variable and a pair
   (first, later) for each later appearance. The first appearance binds the
   hole's name. A later one binds a name no program can write
   (`f#<level>`).
7. The receive's normalizer (`p_input_normalizer.rs`) collects the pairs
   while it normalizes its patterns and joins `first == later` for each to
   the receive's `condition`, in front of the program's own `where` if it
   has one (`equalities and written`), in the condition's own scope. It is
   the same field W-2 prices; nothing else was added to the reducer.
8. **Only in a receive** (`for`, with any arrow, and joins). In a `match`
   case, a `let` pattern or a `contract`'s formals a repeated hole is still
   refused by name: those have no condition this tranche could join to.
   `select` cannot be reached (the parser does not build it).

## 3. Several term patterns with holes in one receive

9. The stored pattern numbers its free variables from zero. A pattern that
   comes after others in the same bind has its levels raised by the number
   of variables already bound there (the free map's next level). Binds of a
   join each keep their own numbering, as for any Rholang pattern.
10. One hole name in two patterns of one bind is refused ("bound by two
    patterns of one receive"), as the normalizer refuses any name bound
    twice.

## Other

11. `f1r3lang_ddl.rs` (Session B's entry module) gains one function,
    `ground_marker(theory, is_ground)`, which returns the library's marker
    for the theory. Nothing existing there changed.
12. The rewrite recurses once for each level of the term, on a stack that
    grows. A term's size is bounded by its body, which the deploy has paid
    for.
13. Meredith's ruling of 2026-12-12 applies: agents commit under her
    identity with the `[agent]` prefix on `f1r3lang-ca/*` branches.

## Not decided here

- a. A repeated hole in `match`, `let` and `contract` (decision 8).
- b. A hole under a binder is refused by T-3f for now; nothing here changes
  that.
- c. What a hole's value may be if it is not a marked node (a reserved
  leaf). It counts as not ground (decision 2). No program in the tests
  binds one.
