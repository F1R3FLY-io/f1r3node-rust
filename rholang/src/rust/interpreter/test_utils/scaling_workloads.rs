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
}
