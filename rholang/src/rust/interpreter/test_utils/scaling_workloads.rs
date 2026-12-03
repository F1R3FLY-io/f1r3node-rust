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
