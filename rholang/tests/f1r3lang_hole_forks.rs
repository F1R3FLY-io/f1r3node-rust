#![cfg(feature = "f1r3lang-ddl")]

use std::collections::BTreeMap;

use rholang::rust::interpreter::f1r3lang_ddl::{
    category, template_bytes, theory_install_outcome, GroundTerm, InstalledTheory,
    ParserImageCache, ReflectionAllowance, RuntimeTemplateHole, RuntimeTemplatePiece,
    DISTINCT_PARSES, PARSE_LIMIT,
};
use rholang::rust::interpreter::f1r3lang_forks::{
    read_template_forked, too_many_branches, ForkCounts,
};
use rholang::rust::interpreter::f1r3lang_holes::{
    read_template, HoleChoice, HoleChoice::MostGeneral, HoleChoice::MostSpecific, SortOrder,
};

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const OVERLOADED: &str = include_str!("f1r3lang_oslf/overloaded.theory");
const ALLOWANCE: ReflectionAllowance = ReflectionAllowance {
    work: 1 << 20,
    bytes: 1 << 20,
};

struct Theory {
    parser: std::sync::Arc<InstalledTheory>,
    table: mettail_lalr::Table,
    order: SortOrder,
}

fn theory(name: &str, source: &str) -> Theory {
    let stored = theory_install_outcome(name, source.as_bytes()).expect("the theory installs");
    let parser = ParserImageCache::new()
        .image(&stored)
        .expect("the parser image builds");
    let table = mettail_lalr::build(parser.grammar())
        .expect("the table builds")
        .table;
    Theory {
        parser,
        table,
        order: SortOrder::of_theory(&stored).expect("the stored value reads"),
    }
}

#[derive(Clone, Copy)]
enum Piece<'a> {
    Text(&'a str),
    Hole(&'a str, Option<&'a str>),
}
use Piece::{Hole, Text};

struct Template {
    pieces: Vec<RuntimeTemplatePiece>,
    holes: Vec<RuntimeTemplateHole>,
    names: BTreeMap<u32, String>,
}

type Read = Result<(String, BTreeMap<String, String>), String>;

impl Theory {
    fn template(&self, parts: &[Piece]) -> Template {
        let mut template = Template {
            pieces: vec![],
            holes: vec![],
            names: BTreeMap::new(),
        };
        for part in parts {
            match part {
                Text(text) => template
                    .pieces
                    .push(RuntimeTemplatePiece::Text(text.to_string())),
                Hole(name, sort) => {
                    let known = template
                        .names
                        .iter()
                        .find(|(_, known)| known.as_str() == *name)
                        .map(|(id, _)| *id);
                    let id = known.unwrap_or(template.holes.len() as u32);
                    template.pieces.push(RuntimeTemplatePiece::Hole(id));
                    if known.is_none() {
                        template.holes.push(RuntimeTemplateHole {
                            id,
                            category: sort
                                .map(|sort| category(&self.parser, sort).expect("a sort")),
                        });
                        template.names.insert(id, name.to_string());
                    }
                }
            }
        }
        template
    }

    fn today(&self, choice: HoleChoice, root: &str, parts: &[Piece]) -> Read {
        let template = self.template(parts);
        let root = (category(&self.parser, root).expect("a sort"), root);
        read_template(
            &self.parser,
            &self.order,
            choice,
            root,
            &template.pieces,
            &template.holes,
            &template.names,
            template_bytes(&template.pieces),
            ALLOWANCE,
        )
        .map(|reading| (show(&reading.term), reading.sorts))
    }

    fn forked(
        &self,
        choice: HoleChoice,
        root: &str,
        parts: &[Piece],
    ) -> Result<(String, BTreeMap<String, String>, ForkCounts), String> {
        let template = self.template(parts);
        let root = (category(&self.parser, root).expect("a sort"), root);
        read_template_forked(
            &self.parser,
            &self.table,
            &self.order,
            choice,
            root,
            &template.pieces,
            &template.holes,
            &template.names,
            ALLOWANCE,
        )
        .map(|reading| (show(&reading.term), reading.sorts, reading.counts))
    }

    fn read(&self, choice: HoleChoice, root: &str, parts: &[Piece]) -> Read {
        self.forked(choice, root, parts)
            .map(|(term, sorts, _)| (term, sorts))
    }
}

fn show(term: &GroundTerm) -> String {
    if term.constructor == "^free" {
        return term.children[0].constructor.clone();
    }
    if term.children.is_empty() {
        return format!("({})", term.constructor);
    }
    let children: Vec<String> = term.children.iter().map(show).collect();
    format!("({} {})", term.constructor, children.join(" "))
}

fn sorts(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(hole, sort)| (hole.to_string(), sort.to_string()))
        .collect()
}

#[test]
fn a_fork_reads_what_the_readings_of_today_read() {
    let regex = theory("RegexNullable", REGEX);
    let overloaded = theory("Overloaded", OVERLOADED);
    let cases: Vec<(&Theory, &str, Vec<Piece>)> = vec![
        (
            &regex,
            "Computation",
            vec![Text("nEval("), Hole("p", None), Text(",nNil)")],
        ),
        (
            &regex,
            "Computation",
            vec![Text("nEval("), Hole("p", Some("Scalar")), Text(",nNil)")],
        ),
        (
            &regex,
            "Computation",
            vec![Text("nEval("), Hole("p", Some("Pattern")), Text(",nNil)")],
        ),
        (
            &regex,
            "Pattern",
            vec![Hole("p", Some("Scalar")), Text("|"), Hole("q", None)],
        ),
        (
            &regex,
            "Pattern",
            vec![Hole("p", Some("Pattern")), Text("|"), Hole("q", None)],
        ),
        (
            &regex,
            "Pattern",
            vec![Hole("p", None), Text("|"), Hole("q", None)],
        ),
        (&regex, "Pattern", vec![Hole("p", None), Text("*")]),
        (&regex, "Pattern", vec![Hole("p", None)]),
        (
            &regex,
            "Computation",
            vec![
                Text("nReturn("),
                Hole("b", None),
                Text(","),
                Hole("k", None),
                Text(")"),
            ],
        ),
        (&regex, "Computation", vec![Text("nEval(.*,nNil)")]),
        (
            &overloaded,
            "Box",
            vec![Text("box("), Hole("x", None), Text(")")],
        ),
        (
            &overloaded,
            "Box",
            vec![Text("box("), Hole("x", Some("Right")), Text(")")],
        ),
        (
            &overloaded,
            "Box",
            vec![Text("box("), Hole("x", Some("Left")), Text(")")],
        ),
    ];
    let mut compared = 0;
    for (theory, root, parts) in &cases {
        for choice in [MostGeneral, MostSpecific] {
            assert_eq!(
                theory.read(choice, root, parts),
                theory.today(choice, root, parts),
                "{root}, case {compared}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 26);
}

#[test]
fn the_readings_and_the_sorts_are_the_ones_the_rule_names() {
    let regex = theory("RegexNullable", REGEX);
    assert_eq!(
        regex.read(
            MostGeneral,
            "Computation",
            &[Text("nEval("), Hole("p", None), Text(",nNil)")]
        ),
        Ok(("(NEval p (NNil))".to_string(), sorts(&[("p", "Pattern")])))
    );
    assert_eq!(
        regex.read(
            MostSpecific,
            "Computation",
            &[Text("nEval("), Hole("p", None), Text(",nNil)")]
        ),
        Ok((
            "(NEval (PLiteral p) (NNil))".to_string(),
            sorts(&[("p", "Scalar")])
        ))
    );
    assert_eq!(
        regex.read(
            MostGeneral,
            "Pattern",
            &[Hole("p", Some("Scalar")), Text("|"), Hole("q", None)]
        ),
        Ok((
            "(PAlt (PLiteral p) q)".to_string(),
            sorts(&[("p", "Scalar"), ("q", "Pattern")])
        ))
    );
    let overloaded = theory("Overloaded", OVERLOADED);
    let error = overloaded
        .read(
            MostGeneral,
            "Box",
            &[Text("box("), Hole("x", None), Text(")")],
        )
        .expect_err("neither sort is above the other");
    assert!(error.contains("the hole x"), "{error}");
    assert!(error.contains("Left") && error.contains("Right"), "{error}");
}

#[test]
fn a_fork_counts_its_branches() {
    let regex = theory("RegexNullable", REGEX);
    let (_, _, none) = regex
        .forked(MostGeneral, "Computation", &[Text("nEval(.*,nNil)")])
        .expect("it reads");
    assert_eq!(
        (none.branches, none.finished, none.refused, none.clones),
        (1, 1, 0, 0)
    );
    let (_, _, one) = regex
        .forked(MostGeneral, "Pattern", &[Hole("p", None), Text("*")])
        .expect("it reads");
    assert_eq!(
        (one.branches, one.finished, one.refused, one.clones),
        (2, 2, 0, 2)
    );
    let (_, _, two) = regex
        .forked(MostGeneral, "Pattern", &[Hole("p", None), Hole("q", None)])
        .expect("it reads");
    assert_eq!(
        (two.branches, two.finished, two.refused, two.clones),
        (4, 4, 0, 6)
    );
    assert!(two.shifts >= 8 && two.reductions >= 12, "{two:?}");
    let (term, kept, again) = regex
        .forked(
            MostGeneral,
            "Pattern",
            &[Hole("p", None), Text("|"), Hole("p", None)],
        )
        .expect("it reads");
    assert_eq!(
        (again.branches, again.finished, again.refused, again.clones),
        (2, 2, 0, 2)
    );
    assert_eq!(
        (term.as_str(), kept),
        ("(PAlt p p)", sorts(&[("p", "Pattern")]))
    );
}

#[test]
fn every_branch_refused_is_a_refusal() {
    let regex = theory("RegexNullable", REGEX);
    let error = regex
        .forked(
            MostGeneral,
            "Computation",
            &[
                Text("nEval("),
                Hole("p", None),
                Text(","),
                Hole("p", None),
                Text(")"),
            ],
        )
        .expect_err("no sort serves both places");
    assert!(error.contains("Syntax"), "{error}");
    assert!(regex
        .forked(MostGeneral, "Computation", &[Text("nEval(")])
        .is_err());
}

fn holes_in_a_row(names: &[String]) -> Vec<Piece<'_>> {
    names.iter().map(|name| Hole(name, None)).collect()
}

#[test]
fn the_cap_admits_64_branches_and_refuses_the_65th() {
    assert_eq!(DISTINCT_PARSES, 64);
    let regex = theory("RegexNullable", REGEX);
    let names: Vec<String> = (0..7).map(|index| format!("h{index}")).collect();

    let (_, read_at, six) = regex
        .forked(MostGeneral, "Pattern", &holes_in_a_row(&names[..6]))
        .expect("64 branches are within the cap");
    assert_eq!((six.branches, six.finished, six.refused), (64, 64, 0));
    assert_eq!(six.clones, 126);
    assert!(read_at.values().all(|sort| sort == "Pattern"));

    let error = regex
        .forked(MostGeneral, "Pattern", &holes_in_a_row(&names))
        .expect_err("128 branches are past the cap");
    assert_eq!(error, too_many_branches());
    assert!(error.starts_with(PARSE_LIMIT));

    let mut sorted = holes_in_a_row(&names);
    sorted[0] = Hole(&names[0], Some("Pattern"));
    let (_, _, seven) = regex
        .forked(MostGeneral, "Pattern", &sorted)
        .expect("a written sort brings it back under the cap");
    assert_eq!(seven.branches, 64);
}
