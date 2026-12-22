#![cfg(feature = "f1r3lang-ddl")]

use std::collections::BTreeMap;

use rholang::rust::interpreter::f1r3lang_forks::{parse_template_readings, parse_template};
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, template_bytes,
    theory_install_outcome, GroundTerm, InstalledTheory, ParserImageCache, ReflectionAllowance,
    RuntimeTemplateHole, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_holes::{
    choose_reading, hole_choice, read_template, HoleChoice, HoleError, SortOrder,
};

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const OVERLOADED: &str = include_str!("f1r3lang_oslf/overloaded.theory");
const ALLOWANCE: ReflectionAllowance = ReflectionAllowance {
    work: 1 << 20,
    bytes: 1 << 20,
};

struct Theory {
    parser: std::sync::Arc<InstalledTheory>,
    order: SortOrder,
}

fn theory(name: &str, source: &str) -> Theory {
    let stored = theory_install_outcome(name, source.as_bytes()).expect("the theory elaborates");
    Theory {
        parser: ParserImageCache::new()
            .image(&stored)
            .expect("the parser image builds"),
        order: SortOrder::of_theory(&stored).expect("the stored value reads"),
    }
}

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
                    let id = template.holes.len() as u32;
                    template.pieces.push(RuntimeTemplatePiece::Hole(id));
                    template.holes.push(RuntimeTemplateHole {
                        id,
                        category: sort.map(|sort| category(&self.parser, sort).expect("a sort")),
                    });
                    template.names.insert(id, name.to_string());
                }
            }
        }
        template
    }

    fn read(
        &self,
        root: &str,
        parts: &[Piece],
    ) -> Result<(String, BTreeMap<String, String>), String> {
        self.read_as(hole_choice(), root, parts)
    }

    fn read_as(
        &self,
        choice: HoleChoice,
        root: &str,
        parts: &[Piece],
    ) -> Result<(String, BTreeMap<String, String>), String> {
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

    fn readings(&self, root: &str, parts: &[Piece]) -> usize {
        let template = self.template(parts);
        let root = category(&self.parser, root).expect("a sort");
        parse_template_readings(&self.parser, root, &template.pieces, &template.holes)
            .expect("the template parses")
            .len()
    }

    fn one_parse(&self, root: &str, parts: &[Piece]) -> Result<(), String> {
        let template = self.template(parts);
        let root = category(&self.parser, root).expect("a sort");
        parse_template(&self.parser, root, &template.pieces, &template.holes).map(|_| ())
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
fn the_order_is_the_injections_with_no_syntax_of_their_own() {
    let regex = theory("RegexNullable", REGEX);
    assert_eq!(
        regex.order.injections(),
        [("Scalar".to_string(), "Pattern".to_string())]
    );
    assert!(regex.order.is_below("Scalar", "Pattern"));
    assert!(regex.order.is_below("Pattern", "Pattern"));
    assert!(!regex.order.is_below("Pattern", "Scalar"));
    assert!(!regex.order.is_below("Flag", "Pattern"));
    assert!(theory("Overloaded", OVERLOADED)
        .order
        .injections()
        .is_empty());
}

#[test]
fn a_hole_in_a_receive_pattern_takes_the_most_general_sort() {
    let regex = theory("RegexNullable", REGEX);
    let pattern = [Text("nEval("), Hole("p", None), Text(",nNil)")];
    let found = regex.readings("Computation", &pattern);
    println!("nEval(${{p}},nNil): {found} parses");
    assert!(found > 1);
    assert!(
        regex.one_parse("Computation", &pattern).is_err(),
        "refused today"
    );
    assert_eq!(
        regex.read("Computation", &pattern),
        Ok(("(NEval p (NNil))".to_string(), sorts(&[("p", "Pattern")])))
    );
}

#[test]
fn a_written_sort_wins() {
    let regex = theory("RegexNullable", REGEX);
    assert_eq!(
        regex.read(
            "Computation",
            &[Text("nEval("), Hole("p", Some("Scalar")), Text(",nNil)")]
        ),
        Ok((
            "(NEval (PLiteral p) (NNil))".to_string(),
            sorts(&[("p", "Scalar")])
        ))
    );
    assert_eq!(
        regex.read(
            "Computation",
            &[Text("nEval("), Hole("p", Some("Pattern")), Text(",nNil)")]
        ),
        Ok(("(NEval p (NNil))".to_string(), sorts(&[("p", "Pattern")])))
    );
    assert_eq!(
        regex.read(
            "Pattern",
            &[Hole("p", Some("Scalar")), Text("|"), Hole("q", None)]
        ),
        Ok((
            "(PAlt (PLiteral p) q)".to_string(),
            sorts(&[("p", "Scalar"), ("q", "Pattern")])
        ))
    );
}

#[test]
fn every_hole_is_resolved_on_its_own() {
    let regex = theory("RegexNullable", REGEX);
    assert_eq!(
        regex.read("Pattern", &[Hole("p", None), Text("|"), Hole("q", None)]),
        Ok((
            "(PAlt p q)".to_string(),
            sorts(&[("p", "Pattern"), ("q", "Pattern")])
        ))
    );
    assert_eq!(
        regex.read("Pattern", &[Hole("p", None), Text("*")]),
        Ok(("(PStar p)".to_string(), sorts(&[("p", "Pattern")])))
    );
    assert_eq!(
        regex.read("Pattern", &[Hole("p", None)]),
        Ok(("p".to_string(), sorts(&[("p", "Pattern")])))
    );
    assert_eq!(
        regex.read(
            "Computation",
            &[
                Text("nReturn("),
                Hole("b", None),
                Text(","),
                Hole("k", None),
                Text(")")
            ]
        ),
        Ok((
            "(NReturn b k)".to_string(),
            sorts(&[("b", "Flag"), ("k", "NFrames")])
        ))
    );
    assert_eq!(
        regex.read("Computation", &[Text("nEval(.*,nNil)")]),
        Ok(("(NEval (PStar (PAny)) (NNil))".to_string(), sorts(&[])))
    );
    assert!(regex.read("Computation", &[Text("nEval(")]).is_err());
}

#[test]
fn no_most_general_reading_is_an_error_that_names_the_hole() {
    let overloaded = theory("Overloaded", OVERLOADED);
    let template = [Text("box("), Hole("x", None), Text(")")];
    assert_eq!(overloaded.readings("Box", &template), 2);
    let error = overloaded
        .read("Box", &template)
        .expect_err("neither sort is above the other");
    assert!(error.contains("the hole x"), "{error}");
    assert!(error.contains("Left") && error.contains("Right"), "{error}");
    assert_eq!(
        overloaded.read("Box", &[Text("box("), Hole("x", Some("Right")), Text(")")]),
        Ok(("(BoxRight x)".to_string(), sorts(&[("x", "Right")])))
    );
}

#[test]
fn the_choice_is_a_function_of_the_readings() {
    let regex = theory("RegexNullable", REGEX);
    let free = |name: &str| GroundTerm::new("^free", vec![GroundTerm::nullary(name)]);
    let direct = GroundTerm::new("NEval", vec![free("p"), GroundTerm::nullary("NNil")]);
    let wrapped = GroundTerm::new(
        "NEval",
        vec![
            GroundTerm::new("PLiteral", vec![free("p")]),
            GroundTerm::nullary("NNil"),
        ],
    );
    let holes = ["p".to_string()];
    for readings in [
        vec![direct.clone(), wrapped.clone()],
        vec![wrapped.clone(), direct.clone()],
        vec![
            wrapped.clone(),
            direct.clone(),
            wrapped.clone(),
            direct.clone(),
        ],
    ] {
        let chosen = choose_reading(
            &regex.order,
            HoleChoice::MostGeneral,
            "Computation",
            &readings,
            &holes,
        )
        .expect("one reading is most general");
        assert_eq!(readings[chosen.index], direct);
        assert_eq!(chosen.sorts, sorts(&[("p", "Pattern")]));
    }
    let only = choose_reading(
        &regex.order,
        HoleChoice::MostGeneral,
        "Computation",
        std::slice::from_ref(&wrapped),
        &holes,
    )
    .expect("a single reading is the most general");
    assert_eq!(only.sorts, sorts(&[("p", "Scalar")]));
    assert_eq!(
        choose_reading(
            &regex.order,
            HoleChoice::MostGeneral,
            "Computation",
            &[],
            &holes
        ),
        Err(HoleError::NoReading)
    );
}

use HoleChoice::{MostGeneral, MostSpecific};

#[test]
fn the_default_choice_is_the_most_general() {
    assert_eq!(hole_choice(), MostGeneral);
    assert_eq!(HoleChoice::default(), MostGeneral);
}

#[test]
fn most_specific_is_the_mirror_image_on_the_regex_theory() {
    let regex = theory("RegexNullable", REGEX);
    let pattern = [Text("nEval("), Hole("p", None), Text(",nNil)")];
    assert_eq!(
        regex.read_as(MostGeneral, "Computation", &pattern),
        Ok(("(NEval p (NNil))".to_string(), sorts(&[("p", "Pattern")])))
    );
    assert_eq!(
        regex.read_as(MostSpecific, "Computation", &pattern),
        Ok((
            "(NEval (PLiteral p) (NNil))".to_string(),
            sorts(&[("p", "Scalar")])
        ))
    );

    let two = [Hole("p", None), Text("|"), Hole("q", None)];
    assert_eq!(
        regex.read_as(MostGeneral, "Pattern", &two),
        Ok((
            "(PAlt p q)".to_string(),
            sorts(&[("p", "Pattern"), ("q", "Pattern")])
        ))
    );
    assert_eq!(
        regex.read_as(MostSpecific, "Pattern", &two),
        Ok((
            "(PAlt (PLiteral p) (PLiteral q))".to_string(),
            sorts(&[("p", "Scalar"), ("q", "Scalar")])
        ))
    );

    let written = [Hole("p", Some("Pattern")), Text("|"), Hole("q", None)];
    assert_eq!(
        regex.read_as(MostSpecific, "Pattern", &written),
        Ok((
            "(PAlt p (PLiteral q))".to_string(),
            sorts(&[("p", "Pattern"), ("q", "Scalar")])
        )),
        "a written sort wins under the most specific choice too"
    );
    let written = [Hole("p", Some("Scalar")), Text("|"), Hole("q", None)];
    assert_eq!(
        regex.read_as(MostGeneral, "Pattern", &written),
        Ok((
            "(PAlt (PLiteral p) q)".to_string(),
            sorts(&[("p", "Scalar"), ("q", "Pattern")])
        ))
    );

    let one_reading = [
        Text("nReturn("),
        Hole("b", None),
        Text(","),
        Hole("k", None),
        Text(")"),
    ];
    assert_eq!(
        regex.read_as(MostSpecific, "Computation", &one_reading),
        regex.read_as(MostGeneral, "Computation", &one_reading),
        "holes with one reading are the same under both choices"
    );
}

#[test]
fn neither_choice_reads_the_overloaded_theory_without_a_written_sort() {
    let overloaded = theory("Overloaded", OVERLOADED);
    let template = [Text("box("), Hole("x", None), Text(")")];
    for (choice, wanted) in [
        (MostGeneral, "most general"),
        (MostSpecific, "most specific"),
    ] {
        let error = overloaded
            .read_as(choice, "Box", &template)
            .expect_err("neither sort is above the other");
        assert!(error.contains("the hole x"), "{error}");
        assert!(error.contains("Left") && error.contains("Right"), "{error}");
        assert!(error.contains(wanted), "{error}");
        assert_eq!(
            overloaded.read_as(
                choice,
                "Box",
                &[Text("box("), Hole("x", Some("Left")), Text(")")]
            ),
            Ok(("(BoxLeft x)".to_string(), sorts(&[("x", "Left")])))
        );
    }
}

#[test]
fn the_most_specific_choice_is_a_function_of_the_readings() {
    let regex = theory("RegexNullable", REGEX);
    let free = |name: &str| GroundTerm::new("^free", vec![GroundTerm::nullary(name)]);
    let direct = GroundTerm::new("NEval", vec![free("p"), GroundTerm::nullary("NNil")]);
    let wrapped = GroundTerm::new(
        "NEval",
        vec![
            GroundTerm::new("PLiteral", vec![free("p")]),
            GroundTerm::nullary("NNil"),
        ],
    );
    let holes = ["p".to_string()];
    for readings in [
        vec![direct.clone(), wrapped.clone()],
        vec![wrapped.clone(), direct.clone()],
    ] {
        let chosen = choose_reading(&regex.order, MostSpecific, "Computation", &readings, &holes)
            .expect("one reading is most specific");
        assert_eq!(readings[chosen.index], wrapped);
        assert_eq!(chosen.sorts, sorts(&[("p", "Scalar")]));
    }
}
