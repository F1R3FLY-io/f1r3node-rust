#![cfg(feature = "f1r3lang-ddl")]

use std::collections::BTreeMap;

use models::rhoapi::Par;
use models::rust::rholang::implicits::GPrivateBuilder;
use models::rust::utils::{new_elist_par, new_freevar_par, new_wildcard_par};
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, language_content_commitment, language_tag_label,
    reflect_receive_pattern, reflect_stored_value, FltHole, GroundTerm, InstalledTheory,
    ReflectionAllowance, ReflectionUse, RuntimeTemplateHole, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_forks::{parse_template, template_term};

const MONOID: &str = r#"
Theory Monoid() {
  Types { Elem; }
  Exports { Elem; }
  Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }
  Equations {
    (Mult (Mult x y) z) == (Mult x (Mult y z));
    (Mult x (One)) == x;
    (Mult (One) x) == x;
  }
}
"#;

const MONOID_WITH_COMMENTS_AND_OTHER_LAYOUT: &str = r#"
{- A monoid: one carrier, a unit and an associative product. -}
Theory Monoid() {
  Types {
    Elem;   -- the carrier
  }
  Exports { Elem; }

  Terms {
    One . |- "1" : Elem;
    -- the product
    Mult . x:Elem, y:Elem
        |- "(" x "*" y ")" : Elem;
  }
  Equations {
    (Mult (Mult x y) z) == (Mult x (Mult y z));    -- associativity
    (Mult x (One)) == x;
    (Mult (One) x) == x;
  }
}
"#;

const HOLE: &str = "h";
const GENEROUS: ReflectionAllowance = ReflectionAllowance {
    work: 1_000_000,
    bytes: 1_000_000,
};

fn monoid() -> InstalledTheory {
    let language = elaborate_theory(MONOID).expect("Monoid elaborates");
    install_theory(&language).expect("Monoid installs")
}

fn text(source: &str) -> RuntimeTemplatePiece { RuntimeTemplatePiece::Text(source.to_string()) }

fn hole() -> RuntimeTemplatePiece { RuntimeTemplatePiece::Hole(0) }

fn ground_term_with(
    theory: &InstalledTheory,
    pieces: &[RuntimeTemplatePiece],
    allowance: ReflectionAllowance,
) -> Result<(GroundTerm, ReflectionUse), String> {
    let elem = category(theory, "Elem").expect("Elem is a category");
    let has_hole = pieces
        .iter()
        .any(|piece| matches!(piece, RuntimeTemplatePiece::Hole(_)));
    let holes: Vec<RuntimeTemplateHole> = has_hole
        .then_some(RuntimeTemplateHole {
            id: 0,
            category: Some(elem),
        })
        .into_iter()
        .collect();
    let hole_names: BTreeMap<u32, String> = has_hole
        .then(|| (0, HOLE.to_string()))
        .into_iter()
        .collect();
    let parse = parse_template(theory, elem, pieces, &holes)?;
    template_term(theory, &parse, &hole_names, allowance)
}

fn ground_term(theory: &InstalledTheory, pieces: &[RuntimeTemplatePiece]) -> GroundTerm {
    ground_term_with(theory, pieces, GENEROUS)
        .expect("the template converts to a ground term")
        .0
}

fn tag(theory: &InstalledTheory, name: &str) -> Par {
    GPrivateBuilder::new_par_from_string(format!("mettail.term.{}.{name}", theory.label()))
}

fn stored_node(elements: Vec<Par>) -> Par {
    new_elist_par(elements, Vec::new(), false, None, Vec::new(), false)
}

fn pattern_node(elements: Vec<Par>) -> Par {
    new_elist_par(elements, Vec::new(), true, None, Vec::new(), true)
}

fn stored_one(theory: &InstalledTheory) -> Par {
    stored_node(vec![tag(theory, "One"), tag(theory, "^gnd")])
}

fn stored_mult(theory: &InstalledTheory, left: Par, right: Par) -> Par {
    stored_node(vec![tag(theory, "Mult"), tag(theory, "^gnd"), left, right])
}

fn pattern_mult(theory: &InstalledTheory, left: Par, right: Par) -> Par {
    pattern_node(vec![
        tag(theory, "Mult"),
        new_wildcard_par(Vec::new(), true),
        left,
        right,
    ])
}

fn right_nested_product(constructors: usize) -> String {
    assert!(
        constructors % 2 == 1,
        "a product term has an odd constructor count"
    );
    let products = constructors / 2;
    let mut term = String::new();
    for _ in 0..products {
        term.push_str("(1 * ");
    }
    term.push('1');
    for _ in 0..products {
        term.push(')');
    }
    term
}

#[test]
fn a_ground_term_reflects_to_the_par_built_from_the_nodes_own_constructors() {
    let theory = monoid();
    let term = ground_term(&theory, &[text("(1 * (1 * 1))")]);
    let par = reflect_stored_value(&theory, &term);

    let expected = stored_mult(
        &theory,
        stored_one(&theory),
        stored_mult(&theory, stored_one(&theory), stored_one(&theory)),
    );
    assert_eq!(par, expected);
    assert!(!par.connective_used);
}

#[test]
fn a_template_with_one_hole_reflects_to_a_pattern_with_one_free_variable() {
    let theory = monoid();
    let term = ground_term(&theory, &[text("("), hole(), text(" * 1)")]);
    let reflection =
        reflect_receive_pattern(&theory, &term, &[FltHole::new(HOLE)]).expect("reflects");

    let expected = pattern_mult(&theory, new_freevar_par(0, Vec::new()), stored_one(&theory));
    assert_eq!(reflection.pattern, expected);
    assert_eq!(reflection.free_count, 1);
    assert_eq!(reflection.hole_bindings, [(HOLE.to_string(), 0)]);
    assert!(reflection.linearity_guards.is_empty());
}

#[test]
fn a_repeated_hole_binds_two_free_variables_and_one_linearity_guard() {
    let theory = monoid();
    let term = ground_term(&theory, &[
        text("("),
        hole(),
        text(" * "),
        hole(),
        text(")"),
    ]);
    let reflection =
        reflect_receive_pattern(&theory, &term, &[FltHole::new(HOLE)]).expect("reflects");

    let expected = pattern_mult(
        &theory,
        new_freevar_par(0, Vec::new()),
        new_freevar_par(1, Vec::new()),
    );
    assert_eq!(reflection.pattern, expected);
    assert_eq!(reflection.free_count, 2);
    assert_eq!(reflection.hole_bindings, [
        (HOLE.to_string(), 0),
        (HOLE.to_string(), 1)
    ]);
    assert_eq!(reflection.linearity_guards, [(0, 1)]);
}

#[test]
fn the_tag_label_is_the_content_commitment_of_the_canonical_language_value() {
    let language = elaborate_theory(MONOID).expect("elaborates");
    let label = language_tag_label(&language);
    let commitment = language_content_commitment(&language);

    let hex = label
        .strip_prefix("f1r3lang-theory:")
        .expect("the label carries the theory prefix");
    assert_eq!(hex.len(), 64);
    assert!(hex
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
    let expected_hex: String = blake3::hash(&language.canonical_value.canonical_bytes())
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(hex, expected_hex);
    assert_eq!(commitment, language.canonical_value.fingerprint());

    let theory = install_theory(&language).expect("installs");
    assert_eq!(theory.label(), label);
    assert_eq!(
        tag(&theory, "Mult"),
        GPrivateBuilder::new_par_from_string(format!(
            "mettail.term.f1r3lang-theory:{expected_hex}.Mult"
        ))
    );
    println!("tag string for Mult in Monoid: mettail.term.{label}.Mult");
}

#[test]
fn the_tag_label_ignores_comments_and_layout() {
    let plain = elaborate_theory(MONOID).expect("elaborates");
    let decorated = elaborate_theory(MONOID_WITH_COMMENTS_AND_OTHER_LAYOUT).expect("elaborates");
    assert_eq!(language_tag_label(&plain), language_tag_label(&decorated));
}

#[test]
fn the_tag_label_changes_when_a_constructor_is_renamed() {
    let plain = elaborate_theory(MONOID).expect("elaborates");
    let renamed = elaborate_theory(&MONOID.replace("Mult", "Times")).expect("elaborates");
    assert_ne!(language_tag_label(&plain), language_tag_label(&renamed));
}

#[test]
fn the_tag_label_changes_when_an_equation_is_dropped() {
    let plain = elaborate_theory(MONOID).expect("elaborates");
    let fewer = elaborate_theory(&MONOID.replace("(Mult (One) x) == x;", "")).expect("elaborates");
    assert_ne!(language_tag_label(&plain), language_tag_label(&fewer));
}

fn smallest_passing(upper: u128, passes: impl Fn(u128) -> bool) -> u128 {
    assert!(passes(upper), "the upper bound must pass");
    let (mut low, mut high) = (0_u128, upper);
    while low < high {
        let middle = low + (high - low) / 2;
        if passes(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

#[test]
fn the_smallest_reflection_allowance_grows_linearly_with_term_size() {
    let theory = monoid();
    let mut rows = Vec::new();
    for constructors in [1_usize, 3, 5, 9, 17, 33, 65, 129] {
        let source = right_nested_product(constructors);
        let pieces = [text(&source)];
        let (_, used) = ground_term_with(&theory, &pieces, GENEROUS).expect("converts");
        let work = smallest_passing(GENEROUS.work as u128, |work| {
            ground_term_with(&theory, &pieces, ReflectionAllowance {
                work: work as u64,
                bytes: GENEROUS.bytes,
            })
            .is_ok()
        }) as u64;
        let bytes = smallest_passing(GENEROUS.bytes as u128, |bytes| {
            ground_term_with(&theory, &pieces, ReflectionAllowance {
                work: GENEROUS.work,
                bytes: bytes as usize,
            })
            .is_ok()
        }) as usize;
        let exact = ReflectionAllowance { work, bytes };
        assert!(ground_term_with(&theory, &pieces, exact).is_ok());
        if work > 0 {
            let short = ReflectionAllowance {
                work: work - 1,
                bytes,
            };
            assert!(ground_term_with(&theory, &pieces, short).is_err());
        }
        if bytes > 0 {
            let short = ReflectionAllowance {
                work,
                bytes: bytes - 1,
            };
            assert!(ground_term_with(&theory, &pieces, short).is_err());
        }
        rows.push((constructors, source.len(), work, bytes, used));
    }

    println!("constructors | source bytes | smallest work | smallest bytes | reported use");
    for (constructors, source_bytes, work, bytes, used) in &rows {
        println!(
            "{constructors:>12} | {source_bytes:>12} | {work:>13} | {bytes:>14} | work {} bytes {}",
            used.work, used.bytes
        );
    }

    let (first_size, _, first_work, first_bytes, _) = rows[rows.len() - 2];
    let (last_size, _, last_work, last_bytes, _) = rows[rows.len() - 1];
    let work_per_constructor = (last_work - first_work) as f64 / (last_size - first_size) as f64;
    let bytes_per_constructor = (last_bytes - first_bytes) as f64 / (last_size - first_size) as f64;
    println!("marginal work per constructor:  {work_per_constructor:.2}");
    println!("marginal bytes per constructor: {bytes_per_constructor:.2}");
    for window in rows.windows(2) {
        let (size_a, _, work_a, bytes_a, _) = window[0];
        let (size_b, _, work_b, bytes_b, _) = window[1];
        assert!(
            work_b >= work_a && bytes_b >= bytes_a,
            "{size_a} to {size_b}"
        );
    }
}

const BINDERS: &str = r#"
Theory Binders() {
  Types { Proc; }
  Exports { Proc; }
  Terms {
    Zero . |- "0" : Proc;
    Mark . p:Proc |- "mark" "(" p ")" : Proc;
    Lam . ^x.p:[Proc -> Proc] |- "lam" x "." p : Proc;
  }
}
"#;

const NESTED: &str = r#"
Theory Nested() {
  Types { Tree; }
  Exports { Tree; }
  Terms {
    Leaf . |- "z" : Tree;
    Succ . t:Tree |- "s" "(" t ")" : Tree;
    Node . a:Tree, b:Tree, c:Tree |- "[" a "," b "," c "]" : Tree;
  }
}
"#;

fn smallest_allowance(
    theory: &InstalledTheory,
    category_name: &str,
    source: &str,
) -> Result<(u64, usize, ReflectionUse), String> {
    let wanted = category(theory, category_name).expect("the category exists");
    let parse = parse_template(theory, wanted, &[text(source)], &[])?;
    let convert =
        |allowance: ReflectionAllowance| template_term(theory, &parse, &BTreeMap::new(), allowance);
    let (_, used) = convert(GENEROUS)?;
    let work = smallest_passing(GENEROUS.work as u128, |work| {
        convert(ReflectionAllowance {
            work: work as u64,
            bytes: GENEROUS.bytes,
        })
        .is_ok()
    }) as u64;
    let bytes = smallest_passing(GENEROUS.bytes as u128, |bytes| {
        convert(ReflectionAllowance {
            work: GENEROUS.work,
            bytes: bytes as usize,
        })
        .is_ok()
    }) as usize;
    assert!(convert(ReflectionAllowance { work, bytes }).is_ok());
    assert!(
        work == 0
            || convert(ReflectionAllowance {
                work: work - 1,
                bytes
            })
            .is_err()
    );
    assert!(
        bytes == 0
            || convert(ReflectionAllowance {
                work,
                bytes: bytes - 1
            })
            .is_err()
    );
    Ok((work, bytes, used))
}

fn print_rows(
    title: &str,
    theory: &InstalledTheory,
    category_name: &str,
    terms: Vec<(usize, String)>,
) {
    println!("{title}");
    println!("constructors | source bytes | smallest work | smallest bytes");
    for (constructors, source) in terms {
        match smallest_allowance(theory, category_name, &source) {
            Ok((work, bytes, _)) => {
                println!(
                    "{constructors:>12} | {:>12} | {work:>13} | {bytes:>14}",
                    source.len()
                )
            }
            Err(error) => println!(
                "{constructors:>12} | {:>12} | refused: {error}",
                source.len()
            ),
        }
    }
}

#[test]
fn the_smallest_allowance_on_a_theory_with_binders_and_on_nested_terms() {
    let sizes = [1_usize, 3, 5, 9, 17, 33, 65, 129];
    let binders = install_theory(&elaborate_theory(BINDERS).expect("Binders elaborates"))
        .expect("Binders installs");
    let marks = |n: usize| format!("{}0{}", "mark(".repeat(n - 1), ")".repeat(n - 1));
    print_rows(
        "Binders, no binder used: mark(mark(..0..))",
        &binders,
        "Proc",
        sizes.iter().map(|&n| (n, marks(n))).collect(),
    );
    let lams = |n: usize| {
        let mut source = String::new();
        for index in 0..n - 1 {
            source.push_str(&format!("lam x{index} . "));
        }
        source.push('0');
        source
    };
    print_rows(
        "Binders, closed body: lam x0 . lam x1 . .. 0",
        &binders,
        "Proc",
        sizes.iter().map(|&n| (n, lams(n))).collect(),
    );
    let lams_using = |n: usize| {
        let mut source = String::new();
        for index in 0..n / 2 {
            source.push_str(&format!("lam x{index} . "));
        }
        source.push_str("x0");
        source
    };
    print_rows(
        "Binders, body is the outermost variable: lam x0 . .. x0",
        &binders,
        "Proc",
        sizes
            .iter()
            .filter(|&&n| n > 1)
            .map(|&n| (n / 2 + 1, lams_using(n)))
            .collect(),
    );

    assert_eq!(
        smallest_allowance(&binders, "Proc", &marks(129)).map(|r| (r.0, r.1)),
        Ok((1306, 4150))
    );

    let nested = install_theory(&elaborate_theory(NESTED).expect("Nested elaborates"))
        .expect("Nested installs");
    let chain = |n: usize| format!("{}z{}", "s(".repeat(n - 1), ")".repeat(n - 1));
    print_rows(
        "Nested, unary chain: s(s(..z..))",
        &nested,
        "Tree",
        sizes.iter().map(|&n| (n, chain(n))).collect(),
    );
    let spine = |n: usize| {
        let nodes = (n - 1) / 3;
        format!("{}z{}", "[z,z,".repeat(nodes), "]".repeat(nodes))
    };
    print_rows(
        "Nested, ternary spine: [z,z,[z,z,..z..]]",
        &nested,
        "Tree",
        [1_usize, 4, 7, 10, 19, 34, 64, 130]
            .iter()
            .map(|&n| (n, spine(n)))
            .collect(),
    );
    assert_eq!(
        smallest_allowance(&nested, "Tree", &chain(129)).map(|r| (r.0, r.1)),
        Ok((1307, 4151))
    );
    assert_eq!(
        smallest_allowance(&nested, "Tree", &spine(130)).map(|r| (r.0, r.1)),
        Ok((1317, 4183))
    );
}

fn stored_par(
    theory: &InstalledTheory,
    category_name: &str,
    pieces: &[RuntimeTemplatePiece],
) -> Result<Par, String> {
    let wanted = category(theory, category_name).expect("the category exists");
    let holes: Vec<RuntimeTemplateHole> = pieces
        .iter()
        .filter_map(|piece| match piece {
            RuntimeTemplatePiece::Hole(id) => Some(RuntimeTemplateHole {
                id: *id,
                category: Some(wanted),
            }),
            _ => None,
        })
        .collect();
    let names: BTreeMap<u32, String> = holes
        .iter()
        .map(|hole| (hole.id, format!("h{}", hole.id)))
        .collect();
    let parse = parse_template(theory, wanted, pieces, &holes)?;
    let (term, _) = template_term(theory, &parse, &names, GENEROUS)?;
    Ok(reflect_stored_value(theory, &term))
}

fn binders_theory() -> InstalledTheory {
    install_theory(&elaborate_theory(BINDERS).expect("Binders elaborates"))
        .expect("Binders installs")
}

fn reserved_leaf(theory: &InstalledTheory, name: &str) -> Par {
    assert!(
        name.starts_with('^'),
        "a reserved leaf is a tag alone, with no ground marker"
    );
    stored_node(vec![tag(theory, name)])
}

#[test]
fn bound_variables_are_stored_as_de_bruijn_indices() {
    let theory = binders_theory();
    let par = |source: &str| stored_par(&theory, "Proc", &[text(source)]);
    let lam = |body: Par| {
        stored_node(vec![
            tag(&theory, "Lam"),
            tag(&theory, "^gnd"),
            reserved_leaf(&theory, "^dynamic-binder"),
            body,
        ])
    };

    assert_eq!(
        par("lam x . x"),
        Ok(lam(reserved_leaf(&theory, "^dynamic-bound:0")))
    );
    assert_eq!(
        par("lam x . lam y . x"),
        Ok(lam(lam(reserved_leaf(&theory, "^dynamic-bound:1"))))
    );
    assert_eq!(
        par("lam x . x"),
        par("lam y . y"),
        "renaming a bound variable does not change the stored form"
    );
    assert_ne!(par("lam x . lam y . x"), par("lam x . lam y . y"));
    assert_eq!(
        par("lam x . lam y . y"),
        Ok(lam(lam(reserved_leaf(&theory, "^dynamic-bound:0"))))
    );
}

#[test]
fn a_free_variable_and_a_hole_under_a_binder_are_each_refused_by_name() {
    let theory = binders_theory();
    assert_eq!(
        stored_par(&theory, "Proc", &[text("lam x . z")]),
        Err("free variable `z` in the term at 0..9".to_string())
    );
    assert_eq!(
        stored_par(&theory, "Proc", &[
            text("lam x . mark("),
            RuntimeTemplatePiece::Hole(0),
            text(")")
        ]),
        Err("hole 0 is under a binder".to_string())
    );
    stored_par(&theory, "Proc", &[
        text("mark("),
        RuntimeTemplatePiece::Hole(0),
        text(")"),
    ])
    .expect("a hole under no binder converts");
}

#[test]
fn an_image_rebuilt_from_the_stored_value_closes_variables_the_same_way() {
    use rholang::rust::interpreter::f1r3lang_ddl::{stored_theory_image, theory_install_outcome};
    let record =
        theory_install_outcome("Binders", BINDERS.as_bytes()).expect("Binders is accepted");
    let rebuilt = stored_theory_image(&record).expect("the stored value builds an image");
    let elaborated = binders_theory();
    assert_eq!(rebuilt.label(), elaborated.label());
    for source in [
        "lam x . x",
        "lam x . lam y . x",
        "lam a . mark(lam b . mark(a))",
        "mark(0)",
    ] {
        assert_eq!(
            stored_par(&rebuilt, "Proc", &[text(source)]),
            stored_par(&elaborated, "Proc", &[text(source)]),
            "{source}"
        );
        assert!(
            stored_par(&rebuilt, "Proc", &[text(source)]).is_ok(),
            "{source}"
        );
    }
}

const FRAMES: &str = r#"
Theory Frames() {
  Types {
    noadmit Pattern;
    noadmit NFrames;
    noadmit Flag;
  }
  Terms {
    PEpsilon . |- "()" : Pattern;
    PAny . |- "." : Pattern;
    BFalse . |- "no" : Flag;
    NNil . |- "nNil" : NFrames;
    NAltLeft . p:Pattern, k:NFrames |- "nAltLeft(" p "," k ")" : NFrames;
    NAltRight . b:Flag, k:NFrames |- "nAltRight(" b "," k ")" : NFrames;
    PAlt . p:Pattern, q:Pattern |- p "|" q : Pattern left prefix(10);
    PConcat . p:Pattern, q:Pattern |- p q : Pattern left prefix(20);
    PStar . p:Pattern |- p "*" : Pattern nonassoc prefix(30);
  }
}
"#;

const AMBIGUOUS: &str = r#"
Theory Ambiguous() {
  Types { noadmit T; }
  Terms {
    A . |- "a" : T;
    B . |- "a" : T;
    Wrap . t:T |- "w(" t ")" : T;
  }
}
"#;

#[test]
fn parses_that_are_the_same_in_every_part_count_as_one() {
    use mettail_grammar_core::{
        DefaultRuntimeHost, InstalledLanguageTable, LanguageRight, LanguageRights, RuntimePolicy,
    };
    use mettail_prattail::runtime_backend::{
        compile_parser_image, RUNTIME_COMPILER_ABI, RUNTIME_UNICODE_ABI,
    };
    use mettail_prattail::wpda_owned::backend::SharedWpdaRuntimeFactory;

    let language = elaborate_theory(FRAMES).expect("Frames elaborates");
    let core = language.grammar_core.clone();
    let frames = core
        .categories
        .iter()
        .find(|c| c.name == "NFrames")
        .expect("NFrames")
        .id;
    let pieces = [
        text("nAltLeft((),"),
        RuntimeTemplatePiece::Hole(0),
        text(")"),
    ];
    let holes = [RuntimeTemplateHole {
        id: 0,
        category: Some(frames),
    }];

    let table =
        InstalledLanguageTable::with_runtime_factory(std::sync::Arc::new(SharedWpdaRuntimeFactory));
    let grant = table
        .install_runtime(
            core.clone(),
            compile_parser_image(&core).expect("the image compiles"),
            LanguageRights::from_rights([LanguageRight::Parse, LanguageRight::Construct]),
            RUNTIME_COMPILER_ABI,
            RUNTIME_UNICODE_ABI,
            "mettail-language-capability/1",
            [0; 32],
        )
        .expect("the language installs");
    let raw = table
        .parse_template(
            &grant.handle,
            &pieces,
            &holes,
            Some(frames),
            &DefaultRuntimeHost,
            RuntimePolicy::default(),
            LanguageRight::Construct,
        )
        .expect("the template parses");
    assert_eq!(
        raw.len(),
        2,
        "the parser backend still returns this parse twice"
    );

    let theory = install_theory(&language).expect("Frames installs");
    let wanted = category(&theory, "NFrames").expect("NFrames is a category");
    let parse = parse_template(&theory, wanted, &pieces, &holes)
        .expect("two parses that are the same count as one");
    let names = BTreeMap::from([(0, "h".to_string())]);
    let (term, _) = template_term(&theory, &parse, &names, GENEROUS).expect("converts");
    assert_eq!(term.constructor, "NAltLeft");
    assert_eq!(term.children[0].constructor, "PEpsilon");

    let other = [
        text("nAltLeft(.,"),
        RuntimeTemplatePiece::Hole(0),
        text(")"),
    ];
    parse_template(&theory, wanted, &other, &holes).expect("the same holds for another pattern");
    parse_template(&theory, wanted, &[text("nAltLeft((),nNil)")], &[])
        .expect("a term with one parse parses as before");
}

#[test]
fn parses_that_differ_are_still_an_ambiguity() {
    let theory = install_theory(&elaborate_theory(AMBIGUOUS).expect("Ambiguous elaborates"))
        .expect("Ambiguous installs");
    let wanted = category(&theory, "T").expect("T is a category");
    for source in ["a", "w(a)"] {
        assert_eq!(
            parse_template(&theory, wanted, &[text(source)], &[]).err(),
            Some(
                "grammar-not-admitted: the grammar is not LALR(1), with 2 conflicts: \
                 reduce-reduce conflict in state 1 on `)`, between A and B; no declaration \
                 resolves it; reduce-reduce conflict in state 1 on the end of the term, between \
                 A and B; no declaration resolves it"
                    .to_string()
            ),
            "{source}: two constructors for one text is refused"
        );
    }
}
