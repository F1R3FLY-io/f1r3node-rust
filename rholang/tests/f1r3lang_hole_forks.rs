#![cfg(feature = "f1r3lang-ddl")]

use std::collections::BTreeMap;

use rholang::rust::interpreter::f1r3lang_ddl::{
    category, template_bytes, theory_install_outcome, GroundTerm, InstalledTheory,
    ParserImageCache, ReflectionAllowance, RuntimeTemplateHole, RuntimeTemplatePiece,
    DISTINCT_PARSES, PARSE_LIMIT,
};
use rholang::rust::interpreter::f1r3lang_forks::{
    fork_template, read_template_forked, too_many_branches, ForkCounts,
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

#[derive(Clone, Copy, Debug)]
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
            template_bytes(&template.pieces),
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
    assert_eq!(
        error,
        "none of the 2 readings of the term's body parses; the one that gets furthest stops at \
         byte 8 of the body, where one of these is expected: `nAltLeft(`, `nAltRight(`, \
         `nConcatLeft(`, `nConcatRight(`, `nNil`, a hole of sort NFrames"
    );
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

const DEEP: &str = r#"Theory Deep() { Types { P; S; } Exports { P; } Terms {
    One . |- "o" : S;
    Lit . s:S |- s : P;
    Neg . p:P |- "-" p : P nonassoc prefix(5);
    Cat . p:P, q:P |- p q : P left prefix(20); } }"#;

#[test]
fn the_worst_case_under_the_cap_for_a_body_of_256_bytes() {
    let deep = theory("Deep", DEEP);
    let names: Vec<String> = (0..6).map(|index| format!("h{index}")).collect();
    let holes = holes_in_a_row(&names);
    let prefix = "-".repeat(256 - 6 * 4);
    let mut parts = vec![Text(&prefix)];
    parts.extend(holes.iter().copied());
    assert_eq!(template_bytes(&deep.template(&parts).pieces), 256);
    let (_, read_at, counts) = deep
        .forked(MostGeneral, "P", &parts)
        .expect("64 branches of a 256-byte body are within the cap");
    println!("WORST 256-byte body, 232 prefix tokens, 6 unsorted holes: {counts:?}");
    assert_eq!(
        (
            counts.branches,
            counts.finished,
            counts.refused,
            counts.clones
        ),
        (64, 64, 0, 126)
    );
    assert!(read_at.values().all(|sort| sort == "P"));
    assert!(counts.most_shifted_before_a_clone >= 232);

    let longer = "-".repeat(256 - 6 * 4 + 1);
    let mut parts = vec![Text(&longer)];
    parts.extend(holes.iter().copied());
    let error = deep
        .forked(MostGeneral, "P", &parts)
        .expect_err("257 bytes are past the body cap");
    assert!(
        error.starts_with(PARSE_LIMIT) && error.contains("257 bytes"),
        "{error}"
    );

    let regex = theory("RegexNullable", REGEX);
    let (_, _, six) = regex
        .forked(MostGeneral, "Pattern", &holes)
        .expect("64 branches");
    println!("REGEX 6 unsorted holes in a row: {six:?}");
}

const MONOID: &str = r#"Theory Monoid() { Types { Elem; } Exports { Elem; } Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem; } }"#;
const LAMBDA: &str = r#"Theory Lambda() { Types { Term; } Exports { Term; } Terms {
    Lam . ^x.b:[Term -> Term] |- "(" "lam" x "." b ")" : Term;
    App . f:Term, a:Term |- "(" f a ")" : Term; } }"#;
const SYSTEM_F: &str = r#"
Theory SystemF() {
  Types { Term; Type; }
  Exports { Term; }
  Terms {
    K    . |- "k" : Term;
    Y    . |- "y" : Term;
    Lam  . ^x.body:[Term -> Term] |- "(" "lam" x "." body ")" : Term;
    App  . fun:Term, arg:Term |- fun arg : Term left prefix(20);
    Unit . |- "unit" : Type;
  }
}
"#;
const WITHHELD: &str = include_str!("f1r3lang_oslf/withheld.theory");
const JUXTAPOSITION: &str = include_str!("f1r3lang_parse_bound/juxtaposition_system_f.theory");

#[derive(Debug, PartialEq, Eq)]
enum Driver {
    One(String),
    Refused,
    Choice,
}

impl Theory {
    fn driver(&self, root: &str, text: &str) -> Driver {
        use mettail_lalr_driver::{Lexer, Parse, Stopped};
        let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
        let root = category(&self.parser, root).expect("a sort");
        let Ok(lexer) = Lexer::new(&self.table, self.parser.grammar(), &pieces, &[]) else {
            return Driver::Refused;
        };
        let mut parse =
            Parse::new(&self.table, self.parser.grammar(), &lexer, root).expect("a start state");
        match parse.step_to_choice() {
            Stopped::Done(value) => Driver::One(show(
                &rholang::rust::interpreter::f1r3lang_ddl::value_ground_term(
                    &self.parser,
                    &value.term,
                    &BTreeMap::new(),
                    ALLOWANCE,
                )
                .expect("the value has a stored form"),
            )),
            Stopped::Refused(_) => Driver::Refused,
            Stopped::Choice { .. } => Driver::Choice,
        }
    }
}

#[test]
fn every_theory_gives_one_parse_for_each_closed_term() {
    assert!(
        theory_install_outcome("SystemF", JUXTAPOSITION.as_bytes()).is_err(),
        "the undeclared juxtaposition is not admitted, so it has no table"
    );
    let corpus: Vec<(&str, &str, &str, Vec<&str>)> = vec![
        (
            "Monoid",
            MONOID,
            "Elem",
            vec![
                "1",
                "(1*1)",
                "(1*(1*1))",
                "((1*1)*1)",
                "( 1 * 1 )",
                "(1*",
                "1 1",
            ],
        ),
        (
            "Lambda",
            LAMBDA,
            "Term",
            vec![
                "(lam x.x)",
                "((lam x.x)(lam y.y))",
                "(lam x.(lam y.(x y)))",
                "(lam x . x)",
                "(lam x.",
            ],
        ),
        (
            "SystemF",
            SYSTEM_F,
            "Term",
            vec![
                "k",
                "y",
                "k y",
                "k y y",
                "k y y y y y y y",
                "(lam x. x)",
                "(lam x. x) y",
                "(lam x. x y) k",
                "(lam x. (lam z. x z)) k y",
                "k (",
            ],
        ),
        (
            "RegexNullable",
            REGEX,
            "Pattern",
            vec![
                ".", ".*", "(?!)", "()", ". .", ".|.", ". .|.*", ".|.|.", ". . .", ".?", ".* .",
                "()|.", "(?!) .", ".*?", ".**", "|",
            ],
        ),
        (
            "RegexNullable",
            REGEX,
            "Computation",
            vec![
                "nEval(.*,nNil)",
                "nullableCore(nEval((),nNil))",
                "nReturn(yes,nNil)",
                "nReturn(no,nAltLeft(.,nNil))",
                "nEval(.|.,nConcatLeft(.*,nAltRight(yes,nNil)))",
                "forkYes",
                "twinYes",
                "doneBool(yes)",
                "nullable(.)",
                "nDone(no)",
                "nEval(",
            ],
        ),
        (
            "RegexNullable",
            REGEX,
            "NFrames",
            vec![
                "nNil",
                "nAltRight(yes,nNil)",
                "nConcatRight(no,nAltLeft(.,nNil))",
            ],
        ),
        (
            "Overloaded",
            OVERLOADED,
            "Box",
            vec!["box(l)", "box(r)", "box()"],
        ),
        (
            "Withheld",
            WITHHELD,
            "Proc",
            vec!["stop", "go", "wrap(go)", "wrap(wrap(stop))", "wrap("],
        ),
    ];
    let mut installed: BTreeMap<&str, Theory> = BTreeMap::new();
    let (mut terms, mut read, mut refused) = (0, 0, 0);
    let mut once_refused: Vec<String> = Vec::new();
    for (name, source, root, texts) in &corpus {
        let theory = installed
            .entry(name)
            .or_insert_with(|| theory(name, source));
        for text in texts {
            terms += 1;
            match theory.driver(root, text) {
                Driver::Choice => panic!("{name}:{root} `{text}` stops at a choice"),
                Driver::One(term) => {
                    read += 1;
                    if matches!(*text, ".*?" | ".**") {
                        once_refused.push(format!("{name}:{root} `{text}` reads {term}"));
                    }
                }
                Driver::Refused => refused += 1,
            }
        }
    }
    assert_eq!((installed.len(), terms, read, refused), (6, 60, 52, 8));
    assert_eq!(
        once_refused,
        [
            "RegexNullable:Pattern `.*?` reads (POptional (PStar (PAny)))",
            "RegexNullable:Pattern `.**` reads (PStar (PStar (PAny)))",
        ]
    );
}

const MINUS: &str = r#"Theory Minus() { Types { noadmit Int = i64; A; T; E; S; } Exports { S; } Terms {
  AOne . |- "a" : A;
  Num . n:Int |- n : T;
  Var . |- "e" : T;
  Lift . t:T |- t : E;
  Sub . l:E, r:T |- l "-" r : E;
  Tag . x:A, n:Int |- "tag" x n : S;
  Wrap . y:E |- "tag" y : S;
} }"#;

#[test]
fn two_branches_read_a_later_minus_differently_and_both_are_counted() {
    let minus = theory("Minus", MINUS);
    let parts = [Text("tag "), Hole("h", None), Text(" -1")];
    let template = minus.template(&parts);
    let root = category(&minus.parser, "S").expect("a sort");
    let (terms, counts) = fork_template(
        &minus.parser,
        &minus.table,
        root,
        &template.pieces,
        &template.holes,
        &template.names,
        template_bytes(&template.pieces),
        ALLOWANCE,
    )
    .expect("the template forks");
    let mut shown: Vec<String> = terms.iter().map(show).collect();
    shown.sort();
    assert_eq!(
        shown,
        vec![
            "(Tag h -1)",
            "(Wrap (Sub (Lift (Num h)) (Num 1)))",
            "(Wrap (Sub (Lift h) (Num 1)))",
            "(Wrap (Sub h (Num 1)))",
        ]
    );
    assert_eq!(
        (
            counts.branches,
            counts.finished,
            counts.refused,
            counts.clones
        ),
        (4, 4, 0, 4)
    );
}

const TWICE: &str = r#"Theory Twice() { Types { noadmit Int = i64; noadmit Count = i64; S; } Exports { S; } Terms {
  AsInt . x:Int |- "v" x : S;
  AsCount . y:Count |- "v" y : S;
} }"#;

#[test]
fn a_literal_two_sorts_read_is_refused_by_its_place_and_the_sorts() {
    let twice = theory("Twice", TWICE);
    let refused = twice
        .forked(MostGeneral, "S", &[Text("v 7")])
        .expect_err("two sorts read the literal");
    assert_eq!(
        refused,
        "the literal at byte 2 of the body can be read at the sorts Int, Count; write the term \
         so that one sort reads it"
    );
}

#[test]
fn a_body_no_branch_reads_is_refused_where_the_furthest_branch_stops() {
    let minus = theory("Minus", MINUS);
    let refused = minus
        .forked(
            MostGeneral,
            "S",
            &[Text("tag "), Hole("h", None), Text(" - e e")],
        )
        .expect_err("no branch reads the body");
    assert_eq!(
        refused,
        "none of the 4 readings of the term's body parses; the one that gets furthest stops at \
         byte 10 of the body, where one of these is expected: `-`, the end of the term"
    );
    let refused = minus
        .forked(MostGeneral, "S", &[Text("tag a a")])
        .expect_err("the body does not parse");
    assert_eq!(
        refused,
        "the term's body does not parse; it stops at byte 6 of the body, where one of these is \
         expected: a hole of sort Int, a literal of sort Int"
    );
}

const LISTED: &str = r#"Theory Listed() { Types { E; } Exports { E; } Terms {
  Z . |- "z" : E;
  L . xs:List(E) |- "[" xs.*sep(",") "]" : E;
  Any . xs:List(F1r3langTerm) |- "any" "[" xs.*sep(",") "]" : E;
  Both . x:E, xs:List(F1r3langTerm) |- "both" x "[" xs.*sep(",") "]" : E;
} }"#;

#[test]
fn an_unsorted_hole_at_an_element_of_a_collection_is_forked_like_any_other() {
    let listed = theory("Listed", LISTED);
    let mut seen = Vec::new();
    for parts in [
        vec![Text("["), Hole("h", None), Text(",z]")],
        vec![Text("any["), Hole("h", None), Text("]")],
        vec![
            Text("both "),
            Hole("g", None),
            Text("["),
            Hole("h", None),
            Text("]"),
        ],
    ] {
        let template = listed.template(&parts);
        let root = category(&listed.parser, "E").expect("a sort");
        let forked = fork_template(
            &listed.parser,
            &listed.table,
            root,
            &template.pieces,
            &template.holes,
            &template.names,
            template_bytes(&template.pieces),
            ALLOWANCE,
        )
        .map(|(terms, counts)| {
            let mut shown: Vec<String> = terms.iter().map(show).collect();
            shown.sort();
            (shown, counts.branches, counts.finished, counts.refused)
        });
        let chose = listed
            .forked(MostGeneral, "E", &parts)
            .map(|reading| reading.1);
        seen.push(format!("{forked:?} chose {chose:?}"));
    }
    assert_eq!(
        seen,
        [
            r#"Ok((["(L (^dynamic-list h (Z)))"], 1, 1, 0)) chose Ok({"h": "E"})"#,
            r#"Ok((["(Any (^dynamic-list h))"], 1, 1, 0)) chose Ok({"h": "F1r3langTerm"})"#,
            r#"Ok((["(Both g (^dynamic-list h))"], 1, 1, 0)) chose Ok({"g": "E", "h": "F1r3langTerm"})"#,
        ]
    );
}

const MAPPED: &str = r#"Theory Mapped() { Types { E; K; V; } Exports { E; } Terms {
  A . |- "a" : K;
  B . |- "b" : V;
  M . m:Map(K, V) |- "{" m.*sep(",") "}" : E;
} }"#;

#[test]
fn an_unsorted_hole_at_a_key_or_a_value_of_a_map_has_its_sort() {
    let mapped = theory("Mapped", MAPPED);
    let mut seen = Vec::new();
    for parts in [
        vec![
            Text("{"),
            Hole("k", None),
            Text(":"),
            Hole("v", None),
            Text("}"),
        ],
        vec![
            Text("{"),
            Hole("k", None),
            Text(":b,a:"),
            Hole("v", None),
            Text("}"),
        ],
    ] {
        seen.push(format!(
            "{:?}",
            mapped.forked(MostGeneral, "E", &parts).map(|reading| (
                reading.0,
                reading.1,
                reading.2.branches
            ))
        ));
    }
    assert_eq!(
        seen,
        [
            r#"Ok(("(M (^dynamic-map (^kv k v)))", {"k": "K", "v": "V"}, 1))"#,
            r#"Ok(("(M (^dynamic-map (^kv k (B)) (^kv (A) v)))", {"k": "K", "v": "V"}, 1))"#,
        ]
    );
}
