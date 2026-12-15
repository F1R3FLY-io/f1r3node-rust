# T-3d decisions (f1r3node-rust): the theory check, first cut

Branch `f1r3lang-ca/T-3d` from `f1r3lang-ca/integration` at `f39f7901`.
Everything here is compiled only with the `f1r3lang-ddl` feature. With the
feature off, or on with no theories given to the runtime, the two "not yet
checked" refusals stand exactly as before.

## Rulings applied

- **Charge (Meredith, 2026-12-15).** `parsing_cost` on each term body's
  bytes, charged before the body is looked up or parsed. The conversion
  allowance is a termination bound, not a charge.

## What was built

1. **Where.** `compiler/theory_check.rs`. The interpreter enters it at its
   compile step (`interpreter.rs`, "build-normalized-term") through a scoped
   thread-local, the same mechanism the cost-accounting elaboration uses.
   `RhoRuntimeImpl` is one struct for play and replay and both reach that
   step through `evaluate`, so the path is the same (read, not separately
   tested under replay).
2. **Lookup.** `trait TheoryLookup { fn theory(&self, name) ->
   Option<Arc<InstalledTheory>> }`. The runtime holds an optional one,
   set by `RhoRuntimeImpl::set_theory_lookup`. Until Session B's install
   lands this is the only way a theory reaches the check. The name looked
   up is the term's selector, or the first segment of a channel's path.
3. **A term** is charged, its theory looked up, its type looked up as a
   category of the theory, its body split into text and holes and parsed by
   `parse_term_template` (exactly one parse or an error), converted under
   the allowance, and reflected: `reflect_stored_value` where it is used,
   `reflect_receive_pattern` where it is a pattern. The normalizer's
   foreign-term arm puts the result where the term stood.
4. **Pattern or value.** A term is a pattern when the normalizer is inside
   a pattern (its bound-map chain is one level down), a value otherwise.
5. **A typed channel** whose theory exists, and whose type exists if one is
   written, is accepted and is an ordinary unforgeable name from then on.
   Nothing about the theory is kept at run time: the sort check has already
   held every use of the channel to its theory.
6. **Errors.** One new error, `TheoryError { theory, ty, problem,
   source_span }`: unknown theory, unknown type, a body that does not parse,
   a term with no stored form (including an exhausted allowance), and the
   three things the first cut does not do (below). HTTP: 400
   `rholang_bad_term`.
7. **Billing on failure.** A compile error used to be billed the source's
   parsing cost only. A `TheoryError` is billed what has been charged so
   far: the source's parsing cost plus every body charged before the error.
   A deploy that cannot pay for a body gets `OutOfPhlogistonsError` and is
   billed as any other out-of-phlo deploy. To do this the interpreter passes
   those two errors through as they are instead of wrapping them in
   `ParserError`. **This is a charging detail the ruling did not spell out;
   it needs confirming.**
8. **Conversion allowance.** 2^20 work units and 2^24 bytes per term, fixed.
   By Session B's measurement (32 work and about 162 bytes per constructor
   on Monoid) that is about 32,000 constructors. Not measured on other
   grammars.
9. **Hole categories.** Holes are handed to the parser with no category:
   T-3a deferred a hole's type within its theory, and this keeps it
   deferred. The parser accepts a hole wherever some category fits.

## What the first cut refuses, each by name with its span

10. **A term in use with holes** (`s!(T:X`f ${h}`)`): its stored form
    depends on run-time values, including the ground marker on every
    enclosing node, and no T-3d-0 function builds it.
11. **A hole repeated in one pattern** (`${f} ${f}`): T-3d-0 returns an
    equality guard to add to the receive's condition, which is the guard
    pricing W-2 changed. Left for a ruling.
12. **A term pattern with holes after another pattern that binds variables,
    in one receive** (`for(@T:X`${a}`, @T:Y`${b}` <- s)`): the stored
    pattern numbers its variables from zero and would need renumbering.

## Found, not decided here

13. **Variables have no stored form.** At mettail-rust `529a472d` a term
    containing a bound or a free variable fails conversion with "native
    variable has no portable identity projection". So a theory with binders
    (`Lam . ^x.body:[Term -> Term]`) cannot store `lam x. x`, and Meredith's
    example cannot run against a real System F yet. The test theory is
    first-order: `x` and `y` are constants and `lam v. b` is a two-argument
    constructor.
14. **An unknown word parses as a variable.** In a first-order theory `z`
    (not a constant) parses, as a variable, and then fails as in 13. So a
    misspelt constant is reported as "no stored form", not "does not parse".
15. **Parentheses.** With a rule `"(" t ")"` the example's term has two
    parses; with none, `(lam x. x) y` has no parse. The test theory writes
    the abstraction with its parentheses in the rule,
    `"(" "lam" v "." body ")"`.
16. **`==` on terms** compares stored forms, so it is syntactic equality of
    parsed terms (layout does not matter, equations of the theory are not
    applied). Still open, as the manager noted.

## The depth bound, revisited

17. The sort check stops at 16 x the nesting limit with the normalizer's
    nesting error. `sort_check_spec`
    `the_depth_bound_refuses_only_what_the_normalizer_refuses` builds, for
    15 ways a program can nest, an untyped program nested exactly that deep
    and shows the normalizer alone refuses each for nesting. So for those
    shapes the bound refuses nothing the normalizer would accept. It is
    evidence by shape, not a proof over all programs. The bound stands.

18. Meredith's ruling of 2026-12-12 applies: agents commit under her
    identity with the `[agent]` prefix on `f1r3lang-ca/*` branches.
