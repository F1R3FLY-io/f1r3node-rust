# T-3c decisions: install one closed Theory

Branch `f1r3lang-ca/T-3c`, cut from `f1r3lang-ca/integration` at `3b3804d`.
The mettail-rust crates are pinned to `f1r3lang-ca/T-3c` at `90de6e3`.

These decisions are reversible unless the text says "for a ruling".
This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## 1. The system process

- URN `rho:f1r3lang:theory:install`, fixed channel and body reference 73,
  arity 3: `(name, sourceText, ack)`.
- `name` is a string of 1 to 128 bytes.
- `sourceText` is a string, or a byte array that holds UTF-8.
  A Rholang string literal on this line keeps a backslash as written, so it
  cannot hold a double quote. Theory text holds double quotes around every
  terminal. A deploy therefore sends the text as `"<hex>".hexToBytes()`.
- The answer on `ack` is `(true, <32 hash bytes>)` or `(false, "<reason>")`.
  Reasons: `name-invalid`, `source-too-large`, `source-not-utf8`,
  `name-bound`, `elaboration-failed: <diagnostic>`.
- The process exists only when the `f1r3lang-ddl` feature is on.

## 2. Size limit

The source text is at most 65,536 bytes. A text of 65,536 bytes is accepted
and a text of 65,537 bytes is refused before elaboration. The Monoid text is
268 bytes and its canonical value is 1,210 bytes. There is no separate limit
on the size of the canonical value.

## 3. What is stored

Two reserved unforgeable channels, written directly to the hot store, as the
REV stack does:

- name channel, `GPrivate(Blake2b256("f1r3fly/f1r3lang/theory-name/v1/" ‖ name))`,
  holds `("f1r3lang-theory-name", hash)`;
- value channel, `GPrivate(Blake2b256("f1r3fly/f1r3lang/theory-value/v1/" ‖ hash))`,
  holds `("f1r3lang-theory-value", canonical bytes)`.

`hash` is BLAKE3-256 of the canonical bytes, the same 32 bytes that the tag
label carries. One text installed under two names is stored once and bound
twice. Nothing removes a binding or a value.

## 4. Lookup

`f1r3lang_theory_store::lookup_theory(store: &dyn CellStore, name: &str)
-> Result<Option<StoredTheory>, TheoryStoreError>`.
The module compiles with the feature on or off and uses no mettail crate.
A caller that holds a hot store passes `&HotStoreCells(hot_store)`.
The earlier report named a second function, `lookup_theory_in_space`. It was
not written, because the manager asked for one function.

## 5. Play and replay

The process is in `non_deterministic_ops`, so its output is recorded with the
produce event and given back on replay.

- Play elaborates the text once. An accepted install records two values: the
  response and the canonical bytes. Only the response is sent on `ack`.
- Replay does not receive the source text and cannot elaborate. It decodes
  the recorded bytes, checks that their BLAKE3 hash is the recorded hash, and
  writes the same two datums. A recorded refusal is sent again unchanged.
- Replay fails the deploy if the recorded bytes are not a canonical encoding,
  if the hash does not match, or if the record binds a name that is bound.
- A process-wide lock covers the check and the write, so two installs of one
  name in one deploy bind it once.

## 6. Parser images

`ParserImageCache` is an in-memory map from hash to parser image. It is not
state. `image_by_name` reads the stored value, decodes it, rebuilds the
grammar with `value_to_core`, and compiles the image when the hash is not in
the cache. The install process does not build an image. No runtime owns a
cache yet; the tranche that parses terms must create one.

## 7. For a ruling

1. Charging. The install is not charged for elaboration or for the stored
   bytes.
2. Replay accepts the proposer's elaboration. A validator checks only that
   the recorded bytes hash to the recorded hash. It does not check that the
   bytes are the elaboration of the source text, because it must not
   elaborate. It does not check that the bytes decode to a language.
3. Feature gate. A node built without `f1r3lang-ddl` has no install process,
   so it cannot replay a block that calls it. The replay path needs only the
   byte decoder, not the elaborator; it could be registered in every build.
4. Merge. The two datums are written to the hot store without events. Two
   blocks that bind one name in parallel are not detected as a conflict.
5. Name. The name is an argument. It is not compared with the name in the
   Theory text.
6. Who may install. Any deploy may install, and a name once bound is bound
   for the life of the shard.
