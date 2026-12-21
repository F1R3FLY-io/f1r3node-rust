# R-12-scope decisions

Base: `f1r3lang-ca/integration` at `a35e022c`.

## The gap

`sort_check.rs` `pattern_at` took every name and variable anywhere inside a
rho pattern for a variable the pattern binds, and put it in the
continuation's scope as an untyped name. A name bound by a binder inside the
pattern (`new`, `for`, `contract`, `match`, `let`) is not a pattern
variable: it is bound only in that inner process. So
`for(@{for(s <- @Nil){ Nil }} <- c) { s!(42) }` hid a typed `s` from its
continuation, and rule 2 did not see the send.

## What was built: exact scoping, not the fallback

1. The checker keeps `inner`: the names bound by binders inside the pattern
   it is walking. A name in `inner` is a use of an inner binding and binds
   nothing in the continuation. Every other variable of the pattern binds,
   as before.
2. `pattern_at` now walks each binding form by its own scope, as `proc_at`
   does for code: `new`, `for` (linear, repeated, peek, signed; joins;
   receipts in sequence), `select`, `contract`, `match`, `let` (sequential
   and concurrent), and the lambda, pi and foreach forms. A source, a
   channel, a seal and a bound value are read before the names of their
   binder are in scope.
3. A pattern inside the pattern (the left side of an inner receive, a
   contract's formals, a match case, a let's left side) is read with `inner`
   empty: a pattern's free variables bind whatever encloses it. What it
   binds is local to its own continuation and joins `inner` there.
4. Unchanged: `=x` and `=*x` are held to the enclosing scope; `@{*s}` with
   `s` a typed channel is refused under rule 5, also when it stands under an
   inner binder of another name; a term pattern anywhere inside a rho
   pattern is refused.
5. A variable free in the pattern still hides an outer name of the same
   spelling, typed or not: `for(@{s!(1)} <- c) { s!(42) }` passes, as
   `for(s <- c) { s!(1) }` does. That is rholang's scoping, not the gap.

## Not covered by a test

- `select` inside a pattern: the parser does not build `select`. The arm is
  written; only a `select` as the receiving form is tested, by the hand-built
  unit test in `sort_check.rs`.
- `let` with a quoted pattern on its left as the receiving form: the parser
  refuses the spelling I tried.
- The lambda, pi and foreach arms.

## Two parser panics found while testing (for Session R)

Both inputs make the rholang parser panic. Parser: `rholang-rs` at
`360a286`, `rholang-parser/src/parser/parsing.rs:3378`, function
`into_name`. Panic text, the same for both:

```text
invalid proc variant for into_name
```

Input 1:

```text
contract q(@s, ...r) = { Nil }
```

Input 2:

```text
select { s <- @Nil => { Nil } }
```

Each also panics when it stands as a pattern:
`new s, c in { for(@{<input>} <- c) { s!(42) } }`. They were given to
`Compiler::source_to_adt` in a test, under `catch_unwind`. Both may be
wrong syntax; the fault is that the parser panics where it must return a
parse error. Not checked: what the node does with a deploy that carries one.
Nothing was changed for them on this branch.

## Known limit: `=s` under an inner binder of `s` (from Session R's review)

With `s` a typed channel outside,

```text
for(@{new s in { for(@{=s} <- @Nil) { Nil } }} <- c) { Nil }
```

is refused under rule 5, though `=s` refers to the inner `s`. Item 4 above
holds `=x` and `=*x` to the scope that encloses the whole pattern and does
not consult `inner`. The refusal is on the safe side: no program that the
rules refuse is accepted because of it. Not fixed now, on the manager's
word.

## Also not covered by a test

To add to the list above: a signed bind and a join as the receiving form of
such a pattern. (A join inside the pattern is tested.)
