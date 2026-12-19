# Surface for conditions in where clauses: brief for the parser

Status: Meredith ruled on 2026-12-19 that the condition syntax of this brief
is final. Parentheses after `matches` are required only where the
precedence of Rholang would otherwise split the condition, that is, under
`and`, `or` and `implies`. `x matches template`, `x matches <|K|> phi` and
`x matches not phi` may be written bare. Parentheses are always allowed, and
the examples below keep them. Session A builds the parser, and its parser is
the authority on where parentheses are needed. Wildcard sorts are still open.

From Session D to Session B. Source: `publications/oslf/oslf-checker-spec.tex`,
section "Surface syntax", R-SYN-1 and R-SYN-4 to R-SYN-8, and open decision
D-2. The spec calls its spellings proposals.

## Grammar

```
guard     ::= x "matches" cond               -- x: a variable the receive binds;
                                             -- in parentheses when cond has and, or, implies
cond      ::= cond "implies" cond            -- lowest, right associative
            | cond "or" cond
            | cond "and" cond
            | "not" cond                     -- prefix, tighter than "and"
            | "<|" context "|>" cond         -- prefix, as tight as "not"
            | "<|" "|>" cond                 -- the term's own step (tau)
            | "<|" context ";" r "|>" cond   -- r: a threshold literal
            | "true"
            | template
            | "(" cond ")"
template  ::= Theory ":" Sort "`" piece* "`" -- the qualified template of today
context   ::= template                       -- exactly one ${[]}, no ${_}
piece     ::= text
            | "${" x ":" Sort "}"            -- a variable local to the template
            | "${" x "}"                     -- the value of a variable the receive binds
            | "${" "_" "}"                   -- wildcard
            | "${" "_" ":" cond "}"          -- condition hole
            | "${" "[]" "}"                  -- the context hole, in a context only
```

A template with no condition hole is a term pattern (R-SYN-3). A template
with a condition hole is a structural condition: the constructors above the
hole are the `C` of `C(phi, ...)` (R-SYN-8). The parser does not decide
which; it reports the pieces.

## Tree for the lowering

Every node carries its span. Text is not parsed by you: the lowering parses
it with the installed theory, as a receive pattern is parsed today.

```
Matches  { subject: String, condition: Cond }
Cond     = True | Not(Cond) | And(Cond, Cond) | Or(Cond, Cond) | Implies(Cond, Cond)
         | Template(Template)
         | Modality { context: Option<Template>, threshold: Option<String>, body: Cond }
Template { theory: String, sort: String, pieces: [Piece] }
Piece    = Text(String) | Local { name, sort } | Value { name }
         | Wildcard { condition: Option<Cond> } | ContextHole
```

`context: None` is `<||>`. `Wildcard { condition: None }` is `${_}`.

## Examples on the regex excerpt

`c` is bound at sort `Computation`, `p` at `Pattern`, `k` at `NFrames`; `R`
abbreviates `RegexNullable`.

1. Pattern: ``c matches R:Computation`nEval(${q:Pattern}*,${_})` ``
2. Enabled: ``p matches (<|R:Computation`nEval(${[]},nNil)`|> true)``
3. Modal, with a bound value in the context:
   ``p matches (<|R:Computation`nEval(${[]},${k})`|> R:Computation`nReturn(yes,${k})`)``
4. Own step under connectives:
   ``c matches (<||> R:Computation`nullableCore(nReturn(${b:Bool},nNil))` and not R:Computation`nDone(${_})`)``

Refused when sorted, but must parse: ``p matches R:Pattern`${_ : <||> true}|${_}` ``
(a structural condition; the observation set is empty for now, R-SYN-6) and
``p matches (<|R:Computation`nEval(${[]},nNil)`; 1/2|> true)`` (a threshold;
sets have none).

## Fixed by the spec, and chosen here

- The spec fixes: the abstract forms; `x matches cond` and the propositional
  connectives as they are today; the qualified template; a condition hole is
  the wildcard with a condition and a bare `${_}` is `${_ : true}`; one
  `${[]}` in a context and none elsewhere; no wildcard in a context; the
  threshold after a semicolon.
- The manager fixed, over the spec's `<K> phi`: `<|K|> phi`, `<|K; r|> phi`.
- Chosen here: `<||>` for the spec's `<>`; the word `implies` if no token
  exists today; the precedences; a modality binds as `not` does; `${x}` for
  a bound value against `${x:Sort}` for a local variable; a threshold is kept
  as its text; the tree. A capture that carries a condition
  (`${x:Sort : phi}`, left open by the spec) is not in the grammar.
- To check in the parser: `<|` and `|>` against the comparison operators and
  the theory's own tokens. The regex excerpt uses `|` for alternation inside
  templates; a template is delimited by backquotes, so `|>` is read only
  outside one.
