#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workload {
    Antichain,
    FanOut,
    ForkJoin,
}

impl Workload {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "a1" | "antichain" => Some(Workload::Antichain),
            "a2" | "fan-out" => Some(Workload::FanOut),
            "a3" | "fork-collect" => Some(Workload::ForkJoin),
            _ => None,
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            Workload::Antichain => "a1",
            Workload::FanOut => "a2",
            Workload::ForkJoin => "a3",
        }
    }

    pub fn source(&self, width: usize, depth: usize) -> String {
        let width = width.max(1);
        match self {
            Workload::Antichain => (0..width)
                .map(|_| {
                    format!(
                        "new c in {{ contract c(@n) = {{ if (n <= 0) {{ Nil }} else {{ c!(n - 1) \
                         }} }} | c!({depth}) }}"
                    )
                })
                .collect::<Vec<_>>()
                .join(" |\n"),
            Workload::FanOut => (0..width)
                .map(|i| format!("@\"scaling-a2-{i}\"!({i})"))
                .collect::<Vec<_>>()
                .join(" |\n"),
            Workload::ForkJoin => {
                let branches = (0..width)
                    .map(|i| {
                        format!(
                            "new c in {{ contract c(@n) = {{ if (n <= 0) {{ done!({i}) }} else \
                             {{ c!(n - 1) }} }} | c!({depth}) }}"
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" |\n");
                let receives = (0..width)
                    .map(|_| "@_ <- done")
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("new done in {{\n{branches} |\nfor ({receives}) {{ Nil }}\n}}")
            }
        }
    }

    pub fn expected_comms(&self, width: usize, depth: usize) -> u64 {
        let width = width.max(1) as u64;
        let depth = depth as u64;
        match self {
            Workload::Antichain => width * (depth + 1),
            Workload::FanOut => 0,
            Workload::ForkJoin => width * (depth + 2),
        }
    }
}

/// How the receive and the send of each COMM are sealed. The forms are the
/// three COMM cases of cost-accounted rho, on the shape of the antichain
/// workload: `width` independent chains of `depth` steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Receive and send under the deployer's one seal.
    One,
    /// One cosigned envelope: every receive under the deployer's seal, every
    /// send under the cosigner's.
    TwoSame,
    /// Two envelopes: an installer stores a contract in an earlier run; the
    /// measured run calls it and is called back, so every COMM joins a send
    /// under one envelope's seal with a receive under the other's.
    TwoForeign,
    /// The whole redex under the compound seal of deployer and cosigner.
    Compound,
}

/// The terms of a form: one to evaluate before the measured run, under the
/// installer's envelope, and the measured term.
pub struct Sources {
    pub install: Option<String>,
    pub run: String,
}

const DEPLOYER: &str = "d(`rho:system:deployerId`)";
const COSIGNER: &str = "c(`rho:system:cosignerId:0`)";

impl Form {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "one" => Some(Form::One),
            "two-same" => Some(Form::TwoSame),
            "two-foreign" => Some(Form::TwoForeign),
            "compound" => Some(Form::Compound),
            _ => None,
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            Form::One => "one",
            Form::TwoSame => "two-same",
            Form::TwoForeign => "two-foreign",
            Form::Compound => "compound",
        }
    }

    /// Whether the measured envelope carries a cosigner.
    pub fn cosigned(&self) -> bool { matches!(self, Form::TwoSame | Form::Compound) }

    pub fn sources(&self, width: usize, depth: usize) -> Sources {
        let width = width.max(1);
        let par = |parand: &dyn Fn(usize) -> String| {
            (0..width).map(parand).collect::<Vec<_>>().join(" |\n")
        };
        match self {
            Form::One => Sources {
                install: None,
                run: Workload::Antichain.source(width, depth),
            },
            Form::TwoSame => Sources {
                install: None,
                run: format!(
                    "new {DEPLOYER}, {COSIGNER} in {{\n{}\n}}",
                    par(&|_| format!(
                        "new ch in {{ {{% contract ch(@n) = {{ if (n <= 0) {{ Nil }} else {{ {{% \
                         ch!(n - 1) %}}[c] }} }} %}}[d] | {{% ch!({depth}) %}}[c] }}"
                    ))
                ),
            },
            Form::Compound => Sources {
                install: None,
                run: format!(
                    "new {DEPLOYER}, {COSIGNER} in {{\n{}\n}}",
                    par(&|_| format!(
                        "new ch in {{ {{% contract ch(@n) = {{ if (n <= 0) {{ Nil }} else {{ \
                         ch!(n - 1) }} }} | ch!({depth}) %}}[d (*) c] }}"
                    ))
                ),
            },
            Form::TwoForeign => Sources {
                install: Some(par(&|i| {
                    format!("contract @\"scaling-foreign-{i}\"(@n, ret) = {{ ret!(n) }}")
                })),
                run: par(&|i| {
                    format!(
                        "new r in {{ contract r(@n) = {{ if (n <= 0) {{ Nil }} else {{ \
                         @\"scaling-foreign-{i}\"!(n - 1, *r) }} }} | \
                         @\"scaling-foreign-{i}\"!({depth}, *r) }}"
                    )
                }),
            },
        }
    }

    /// The COMMs of the measured run.
    pub fn expected_comms(&self, width: usize, depth: usize) -> u64 {
        let chains = width.max(1) as u64;
        let steps = depth as u64 + 1;
        match self {
            Form::One | Form::TwoSame | Form::Compound => chains * steps,
            // each step is a call and a call back
            Form::TwoForeign => chains * steps * 2,
        }
    }

    /// The cells the measured run's COMMs cost: one for a COMM whose two
    /// surfaces share a membrane, two otherwise.
    pub fn expected_cells(&self, width: usize, depth: usize) -> u64 {
        let comms = self.expected_comms(width, depth);
        match self {
            Form::One | Form::Compound => comms,
            Form::TwoSame | Form::TwoForeign => comms * 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    None,
    True,
    Structural,
    Behavioral,
    Scalar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payload {
    Number,
    BuiltinTerm,
    Monoid3,
    Wide31,
    Regex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Distinct,
    Shared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub guard: Guard,
    pub payload: Payload,
    pub shape: Shape,
}

pub const TERM_BODY_BYTES: usize = 256;
pub const NO_SCALAR: &str = "the payload holds no scalar for the receive to bind";

const REGEX_THEORY: &str = include_str!("../../../../tests/f1r3lang_oslf/regex_nullable.theory");
const BUILTIN_THEORY: &str = r#"Theory T1Int() { Types { E; } Exports { E; } Terms {
    C . x:Int |- "c(" x ")" : E; }
  Rewrites { Tick : (C X) ~> (C X); } }"#;
const MONOID_THEORY: &str = r#"Theory T1Monoid() { Types { M; } Exports { M; } Terms {
    E . |- "e" : M;
    A . |- "a" : M;
    Mult . x:M, y:M |- "(" x "*" y ")" : M; }
  Rewrites { UnitLeft : (Mult (E) X) ~> X; } }"#;

struct Written {
    theory: Option<(&'static str, String)>,
    datum: String,
    pattern: String,
    scalar: Option<(String, String)>,
    structural: String,
    behavioral: String,
}

impl Guard {
    pub const ALL: [Guard; 5] = [
        Guard::None,
        Guard::True,
        Guard::Structural,
        Guard::Behavioral,
        Guard::Scalar,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|guard| guard.id() == name)
    }

    pub fn id(&self) -> &'static str {
        match self {
            Guard::None => "none",
            Guard::True => "true",
            Guard::Structural => "structural",
            Guard::Behavioral => "behavioral",
            Guard::Scalar => "scalar",
        }
    }
}

impl Payload {
    pub const ALL: [Payload; 5] = [
        Payload::Number,
        Payload::BuiltinTerm,
        Payload::Monoid3,
        Payload::Wide31,
        Payload::Regex,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|payload| payload.id() == name)
    }

    pub fn id(&self) -> &'static str {
        match self {
            Payload::Number => "number",
            Payload::BuiltinTerm => "builtin-term",
            Payload::Monoid3 => "monoid3",
            Payload::Wide31 => "wide31",
            Payload::Regex => "regex",
        }
    }

    pub fn wide_theory() -> String {
        let leaves = (0..30)
            .map(|i| format!("    K{i} . |- \"k{i}\" : W;\n"))
            .collect::<String>();
        format!(
            "Theory T1Wide() {{ Types {{ W; }} Exports {{ W; }} Terms {{\n{leaves}    N . x:W, \
             y:W |- \"n(\" x \",\" y \")\" : W; }}\n  Rewrites {{ Left : (N X Y) ~> X; }} }}"
        )
    }

    pub fn regex_body() -> String {
        let tail = "\"x\"*";
        format!("{}{tail}", ".|".repeat((TERM_BODY_BYTES - tail.len()) / 2))
    }

    fn written(&self) -> Written {
        match self {
            Payload::Number => Written {
                theory: None,
                datum: "7".to_string(),
                pattern: "@c".to_string(),
                scalar: Some(("@a".to_string(), "a < 100".to_string())),
                structural: "c matches 7".to_string(),
                behavioral: "c matches (<||> true)".to_string(),
            },
            Payload::BuiltinTerm => Written {
                theory: Some(("T1Int", BUILTIN_THEORY.to_string())),
                datum: "T1Int:E`c(7)`".to_string(),
                pattern: "@T1Int:E`${c}`".to_string(),
                scalar: Some(("@T1Int:E`c(${a:Int})`".to_string(), "a < 100".to_string())),
                structural: "c matches (T1Int:E`c(${_})`)".to_string(),
                behavioral: "c matches (<||> true)".to_string(),
            },
            Payload::Monoid3 => Written {
                theory: Some(("T1Monoid", MONOID_THEORY.to_string())),
                datum: "T1Monoid:M`(e*(a*a))`".to_string(),
                pattern: "@T1Monoid:M`${c}`".to_string(),
                scalar: None,
                structural: "c matches (T1Monoid:M`(e*${_})`)".to_string(),
                behavioral: "c matches (<||> true)".to_string(),
            },
            Payload::Wide31 => Written {
                theory: Some(("T1Wide", Self::wide_theory())),
                datum: "T1Wide:W`n(k0,n(k17,k29))`".to_string(),
                pattern: "@T1Wide:W`${c}`".to_string(),
                scalar: None,
                structural: "c matches (T1Wide:W`n(k0,${_})`)".to_string(),
                behavioral: "c matches (<||> true)".to_string(),
            },
            Payload::Regex => Written {
                theory: Some(("RegexNullable", REGEX_THEORY.to_string())),
                datum: format!("RegexNullable:Pattern`{}`", Self::regex_body()),
                pattern: "@RegexNullable:Pattern`${c}`".to_string(),
                scalar: Some((
                    "@RegexNullable:Pattern`${p:Pattern}|${a:Scalar}*`".to_string(),
                    "a == \"x\"".to_string(),
                )),
                structural: "c matches (RegexNullable:Pattern`${_}|${_}*`)".to_string(),
                behavioral: "c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|> true)"
                    .to_string(),
            },
        }
    }
}

impl Shape {
    pub const ALL: [Shape; 2] = [Shape::Distinct, Shape::Shared];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shape| shape.id() == name)
    }

    pub fn id(&self) -> &'static str {
        match self {
            Shape::Distinct => "distinct",
            Shape::Shared => "shared",
        }
    }
}

impl Cell {
    pub fn unwritable(&self) -> Option<&'static str> {
        let no_scalar = self.payload.written().scalar.is_none();
        (self.guard == Guard::Scalar && no_scalar).then_some(NO_SCALAR)
    }

    pub fn sources(&self, width: usize) -> Sources {
        let width = width.max(1);
        let written = self.payload.written();
        let install = written.theory.as_ref().map(|(name, theory)| {
            let hex: String = theory.bytes().map(|byte| format!("{byte:02x}")).collect();
            format!(
                "new install(`rho:f1r3lang:theory:install`), ack in {{ install!(\"{name}\", \
                 \"{hex}\".hexToBytes(), *ack) | for (@r <- ack) {{ @\"t1-installed\"!(r) }} }}"
            )
        });
        let (pattern, guard) = match self.guard {
            Guard::None => (written.pattern.clone(), String::new()),
            Guard::True => (written.pattern.clone(), " where true".to_string()),
            Guard::Structural => (
                written.pattern.clone(),
                format!(" where {}", written.structural),
            ),
            Guard::Behavioral => (
                written.pattern.clone(),
                format!(" where {}", written.behavioral),
            ),
            Guard::Scalar => match &written.scalar {
                Some((pattern, guard)) => (pattern.clone(), format!(" where {guard}")),
                None => (written.pattern.clone(), String::new()),
            },
        };
        let channel = match &written.theory {
            Some((name, _)) => format!("new s : {name} in"),
            None => "new s in".to_string(),
        };
        let send = format!("s!({})", written.datum);
        let receive = format!("for ({pattern} <- s{guard}) {{ Nil }}");
        let run = match self.shape {
            Shape::Distinct => (0..width)
                .map(|_| format!("{channel} {{ {send} | {receive} }}"))
                .collect::<Vec<_>>()
                .join(" |\n"),
            Shape::Shared => {
                let all = (0..width)
                    .map(|_| send.as_str())
                    .chain((0..width).map(|_| receive.as_str()))
                    .collect::<Vec<_>>()
                    .join(" |\n");
                format!("{channel} {{\n{all}\n}}")
            }
        };
        Sources { install, run }
    }

    pub fn expected_comms(&self, width: usize) -> u64 { width.max(1) as u64 }

    pub fn expected_decisions(&self, width: usize) -> (u64, u64) {
        let width = width.max(1) as u64;
        match (self.guard, self.shape) {
            (Guard::None, _) => (0, 0),
            (_, Shape::Distinct) => (width, width),
            (_, Shape::Shared) => (width, width * (width + 1) / 2),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMS: [Form; 4] = [Form::One, Form::TwoSame, Form::TwoForeign, Form::Compound];

    #[test]
    fn a_form_is_named_by_its_id() {
        for form in FORMS {
            assert_eq!(Form::parse(form.id()), Some(form));
        }
        assert_eq!(Form::parse("three"), None);
    }

    #[test]
    fn only_the_two_envelope_form_installs_and_only_the_cosigned_forms_name_a_cosigner() {
        for form in FORMS {
            let sources = form.sources(3, 5);
            assert_eq!(
                sources.install.is_some(),
                form == Form::TwoForeign,
                "{form:?}"
            );
            assert_eq!(
                sources.run.contains("cosignerId"),
                form.cosigned(),
                "{form:?}"
            );
            assert_eq!(sources.run.matches(" |\n").count(), 2, "{form:?}");
        }
        assert_eq!(
            Form::One.sources(3, 5).run,
            Workload::Antichain.source(3, 5)
        );
        assert!(Form::TwoSame.sources(1, 5).run.contains("%}[d]"));
        assert!(Form::TwoSame.sources(1, 5).run.contains("%}[c]"));
        assert!(Form::Compound.sources(1, 5).run.contains("%}[d (*) c]"));
    }

    #[test]
    fn a_comm_costs_one_cell_under_one_membrane_and_two_across_two() {
        for form in FORMS {
            let comms = form.expected_comms(3, 5);
            let steps = 3 * 6;
            match form {
                Form::One | Form::Compound => {
                    assert_eq!((comms, form.expected_cells(3, 5)), (steps, steps))
                }
                Form::TwoSame => assert_eq!((comms, form.expected_cells(3, 5)), (steps, 2 * steps)),
                Form::TwoForeign => {
                    assert_eq!((comms, form.expected_cells(3, 5)), (2 * steps, 4 * steps))
                }
            }
        }
    }

    #[test]
    fn a_cell_is_named_by_its_ids() {
        for guard in Guard::ALL {
            assert_eq!(Guard::parse(guard.id()), Some(guard));
        }
        for payload in Payload::ALL {
            assert_eq!(Payload::parse(payload.id()), Some(payload));
        }
        for shape in Shape::ALL {
            assert_eq!(Shape::parse(shape.id()), Some(shape));
        }
        assert_eq!(Guard::parse("modal"), None);
    }

    #[test]
    fn a_cell_writes_one_send_and_one_receive_for_each_comm() {
        for guard in Guard::ALL {
            for payload in Payload::ALL {
                for shape in Shape::ALL {
                    let cell = Cell {
                        guard,
                        payload,
                        shape,
                    };
                    let sources = cell.sources(3);
                    assert_eq!(sources.run.matches("s!(").count(), 3, "{cell:?}");
                    assert_eq!(sources.run.matches("for (").count(), 3, "{cell:?}");
                    assert_eq!(
                        sources.run.matches("new s").count(),
                        if shape == Shape::Distinct { 3 } else { 1 },
                        "{cell:?}"
                    );
                    assert_eq!(
                        sources.install.is_some(),
                        payload != Payload::Number,
                        "{cell:?}"
                    );
                    let guarded = guard != Guard::None && cell.unwritable().is_none();
                    assert_eq!(
                        sources.run.matches(" where ").count(),
                        if guarded { 3 } else { 0 },
                        "{cell:?}"
                    );
                    assert_eq!(cell.expected_comms(3), 3);
                    assert_eq!(
                        cell.expected_decisions(3),
                        match (guard, shape) {
                            (Guard::None, _) => (0, 0),
                            (_, Shape::Distinct) => (3, 3),
                            (_, Shape::Shared) => (3, 6),
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn the_regex_payload_fills_the_body_cap_and_the_wide_theory_has_31_constructors() {
        assert_eq!(Payload::regex_body().len(), TERM_BODY_BYTES);
        assert_eq!(Payload::wide_theory().matches(" . ").count(), 31);
    }

    #[test]
    fn only_the_payloads_without_a_scalar_cannot_write_the_scalar_guard() {
        for payload in Payload::ALL {
            let cell = Cell {
                guard: Guard::Scalar,
                payload,
                shape: Shape::Distinct,
            };
            assert_eq!(
                cell.unwritable().is_some(),
                matches!(payload, Payload::Monoid3 | Payload::Wide31),
                "{payload:?}"
            );
        }
    }
}
