# G-4-ground-refusal decisions

Base: `f1r3lang-ca/G-3-regex-sort` at `d50bfca3a`. mettail pin moved to
`64079df` (`f1r3lang-ca/G-5-scalar-kind`), which gives a category its
scalar kind. Session D, 21 December 2026.

## What is built

The install refusal for a reserved name, and for a ground sort or an
alias of one given its own constructors. Meredith's rulings of 21
December: a theory that declares a sort with a ground type's name and the
same meaning refers to the ground sort; with another meaning it is
refused at install by name; a sort with a rholang carrier is the ground
sort under another name, and constructors on it are refused.

1. **Where.** `ground_sorts_respected` in `f1r3lang_ddl.rs`, called in
   `elaborate_for_install` before the grammar's admission. So it runs
   where admission runs: in play at install, and in the replay check of a
   recorded install. Rebuilding an image from a stored theory does not
   run it, as it does not run admission.
2. **What it reads.** The grammar core: each category's name and scalar
   kind, and the result sort of each production.
3. **Three refusals**, each a fixed text after `ground-sort-redeclared: `,
   S the sort, G the ground type, P the production:
   - `sort S is reserved for a ground type`, for `Int64`, `List`, `Tuple`,
     `Set`, `Map`, `PathMap`, `Zipper`, `F1r3langProc` and
     `F1r3langTerm`;
   - `sort S has the name of a ground type and another carrier`, for one
     of the fifteen scalar names declared with a carrier that is not that
     scalar's, or with none;
   - `sort S is the ground type G; production P constructs it`, for a
     sort with a scalar kind, whatever its name, that is the result of a
     production.
4. **Order.** Sorts in the order the theory declares them; for one sort
   the three tests in the order above; the production named is the first
   in the theory's order. One refusal is reported.
5. **The text is consensus**, like the admission texts: replay compares
   the whole string.
6. **No added charge.** Install's charge is unchanged.
7. **`Uri` cannot be declared by a theory today.** It has no carrier
   spelling, so a declaration of `Uri` is the second refusal. It becomes
   available when the ground sorts are predeclared.
8. **`Int64` is reserved** (ruled 21 December, after the first commit of
   this branch). Rholang reads it as `Int`. A theory that declares a sort
   `Int64`, with any carrier or none, gets the first refusal.
9. **A carrier that is not rholang's** (`Small = i8`) has no kind, so
   none of the three tests applies and it may have constructors.

## Not built

- The ground sorts are not predeclared; a theory still has to declare
  `Bool = bool` to use it.
- The refusal of a bare ground value as a whole term (the theory check).
- mettail's own elaborator does not refuse; the check is the node's.

## Tests

`rholang/tests/f1r3lang_ground_sorts.rs`, 8 tests: the admitted theories
install; a ground name with its carrier and no constructor installs; a
ground name with a constructor is refused naming the production, the
same text twice; an alias with a constructor is refused naming the
ground type; a ground name with another carrier or none is refused; the
nine reserved names are refused, and `Int64` with a carrier or without; `Small = i8` and a sort called `Proc`
install with constructors.
