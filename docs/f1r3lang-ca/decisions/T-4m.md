# Modality surface (node side)

Branch `f1r3lang-ca/T-4m`, cut from `f1r3lang-ca/integration` at `f45e93f`.
The manager gave this work no tranche name; `T-4m` is this session's label.
The parser change is on rholang-rs `f1r3lang-ca/T-4m` at `ae58d0e`; its log is
`docs/f1r3lang-ca/decisions/T-4m.md` there.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

1. The parser pin moves from `37edb06` to `ae58d0e`. The only change between
   them is the modality: `<|K|> phi` and `<|K; r|> phi`.
2. `normalize.rs` refuses the node with
   `InterpreterError::ModalConditionNotYetChecked { kernel, source_span }`.
   The text is `Modal condition <|K|> (at <span>): modal conditions are not
   yet checked.` The span is that of the whole condition, label and `phi`.
   The refusal holds with the `f1r3lang-ddl` feature on or off, and whether or
   not the theory check is active.
3. The sort check walks into `phi` and does not look at `K` or `r`.
4. The web handler reports the error as a bad term, as it does for the other
   two "not yet checked" errors.
5. When Session D's checker is wired, the one arm in `normalize.rs` is the
   place to call it.
