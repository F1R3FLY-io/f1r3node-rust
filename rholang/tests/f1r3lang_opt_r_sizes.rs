#![cfg(feature = "f1r3lang-ddl")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::{BTreeMap, BTreeSet};

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::Par;
use models::rust::rholang::implicits::GPrivateBuilder;
use models::rust::utils::{new_elist_par, new_gbool_par, new_gint_par};
use prost::Message;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, language_content_commitment,
    parse_term_template, reflect_stored_value, stored_theory_image, template_ground_term,
    theory_tag_label, GroundTerm, InstalledTheory, ReflectionAllowance,
    RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_oslf::{stored_term, stored_theory_logic};
use rholang::rust::interpreter::f1r3lang_theory_store::{
    theory_name_datum, theory_value_datum, StoredTheory,
};
use shared::rust::perf_counters::{self, Counter};

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        perf_counters::count(Counter::AllocCount);
        perf_counters::add(Counter::AllocBytes, layout.size() as u64);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        perf_counters::count(Counter::AllocCount);
        perf_counters::add(Counter::AllocBytes, size as u64);
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocations<R>(f: impl FnOnce() -> R) -> (R, u64, u64) {
    let before = perf_counters::snapshot();
    let result = f();
    let used = perf_counters::snapshot().since(&before);
    (
        result,
        used.get(Counter::AllocCount),
        used.get(Counter::AllocBytes),
    )
}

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

const SYSTEM_F: &str = r#"
Theory SystemF() {
  Types { Term; Type; }
  Exports { Term; }
  Terms {
    K    . |- "k" : Term;
    Y    . |- "y" : Term;
    Lam  . ^x.body:[Term -> Term] |- "(" "lam" x "." body ")" : Term;
    App  . fun:Term, arg:Term |- fun arg : Term;
    Unit . |- "unit" : Type;
  }
}
"#;

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

const GENEROUS: ReflectionAllowance = ReflectionAllowance {
    work: 1 << 30,
    bytes: 1 << 30,
};

struct Theory {
    name: &'static str,
    stored: StoredTheory,
    installed: InstalledTheory,
}

fn theory(name: &'static str, source: &str) -> Theory {
    let language = elaborate_theory(source).expect("the theory elaborates");
    let stored = StoredTheory {
        hash: language_content_commitment(&language),
        canonical_value: language.canonical_value.canonical_bytes(),
    };
    let installed = install_theory(&language).expect("the theory installs");
    Theory {
        name,
        stored,
        installed,
    }
}

struct Converted {
    term: GroundTerm,
    work: u64,
    bytes: usize,
    parse_allocs: u64,
    parse_alloc_bytes: u64,
    signature_entries: u64,
    convert_allocs: u64,
    convert_alloc_bytes: u64,
}

fn ground(theory: &Theory, sort: &str, body: &str) -> Converted {
    let of_sort = category(&theory.installed, sort).expect("the sort exists");
    let pieces = [RuntimeTemplatePiece::Text(body.to_string())];
    let entries = perf_counters::get(Counter::ParseItem);
    let (parse, parse_allocs, parse_alloc_bytes) =
        allocations(|| parse_term_template(&theory.installed, of_sort, &pieces, &[]));
    let signature_entries = perf_counters::get(Counter::ParseItem) - entries;
    let parse = parse.expect("one parse");
    let (converted, convert_allocs, convert_alloc_bytes) = allocations(|| {
        template_ground_term(&theory.installed, &parse, &BTreeMap::new(), GENEROUS)
    });
    let (term, used) = converted.expect("the term converts");
    Converted {
        term,
        work: used.work,
        bytes: used.bytes,
        parse_allocs,
        parse_alloc_bytes,
        signature_entries,
        convert_allocs,
        convert_alloc_bytes,
    }
}

fn nodes(term: &GroundTerm) -> (usize, usize) {
    let reserved = term.constructor.starts_with('^') as usize;
    term.children
        .iter()
        .map(nodes)
        .fold((1 - reserved, reserved), |(constructors, leaves), (c, l)| {
            (constructors + c, leaves + l)
        })
}

#[derive(Default)]
struct Shape {
    lists: usize,
    private_names: usize,
    private_id_bytes: usize,
    distinct: BTreeSet<Vec<u8>>,
}

fn shape(par: &Par, into: &mut Shape) {
    for unforgeable in &par.unforgeables {
        if let Some(UnfInstance::GPrivateBody(private)) = &unforgeable.unf_instance {
            into.private_names += 1;
            into.private_id_bytes += private.id.len();
            into.distinct.insert(private.id.clone());
        }
    }
    for expr in &par.exprs {
        if let Some(ExprInstance::EListBody(list)) = &expr.expr_instance {
            into.lists += 1;
            list.ps.iter().for_each(|element| shape(element, into));
        }
    }
}

fn list(elements: Vec<Par>) -> Par {
    new_elist_par(elements, Vec::new(), false, None, Vec::new(), false)
}

fn private(id: Vec<u8>) -> Par {
    use models::rhoapi::{GPrivate, GUnforgeable};
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id })),
    }])
}

fn marked(constructor: &str) -> bool {
    !constructor.starts_with('^')
}

fn hashed_tags(term: &GroundTerm, label: &str) -> Par {
    let digest = |name: &str| {
        crypto::rust::hash::blake2b256::Blake2b256::hash(
            format!("mettail.term.{label}.{name}").into_bytes(),
        )
    };
    let mut elements = vec![private(digest(&term.constructor))];
    if marked(&term.constructor) {
        elements.push(new_gbool_par(true, Vec::new(), false));
    }
    elements.extend(term.children.iter().map(|child| hashed_tags(child, label)));
    list(elements)
}

fn short_tags(term: &GroundTerm) -> Par {
    let mut elements = vec![private(term.constructor.clone().into_bytes())];
    if marked(&term.constructor) {
        elements.push(new_gbool_par(true, Vec::new(), false));
    }
    elements.extend(term.children.iter().map(short_tags));
    list(elements)
}

fn rooted(hash: &[u8; 32], body: Par) -> Par {
    list(vec![private(hash.to_vec()), body])
}

fn indexed_tags(term: &GroundTerm, index: &BTreeMap<String, i64>) -> Par {
    let next = index.len() as i64;
    let mut elements = vec![new_gint_par(
        index.get(&term.constructor).copied().unwrap_or(next),
        Vec::new(),
        false,
    )];
    if marked(&term.constructor) {
        elements.push(new_gbool_par(true, Vec::new(), false));
    }
    elements.extend(term.children.iter().map(|child| indexed_tags(child, index)));
    list(elements)
}

fn preorder(term: &GroundTerm, index: &BTreeMap<String, i64>, out: &mut Vec<u8>) {
    let next = index.len() as i64;
    let mut number = index.get(&term.constructor).copied().unwrap_or(next) as u64;
    loop {
        let byte = (number & 0x7f) as u8;
        number >>= 7;
        if number == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
    term.children
        .iter()
        .for_each(|child| preorder(child, index, out));
}

fn row(theory: &Theory, sort: &str, body: &str) {
    let label = theory_tag_label(&theory.stored.hash);
    let Converted {
        term,
        work,
        bytes: conversion_bytes,
        parse_allocs,
        parse_alloc_bytes,
        signature_entries,
        convert_allocs,
        convert_alloc_bytes,
    } = ground(theory, sort, body);
    let (constructors, leaves) = nodes(&term);
    let (stored, reflect_allocs, reflect_alloc_bytes) =
        allocations(|| reflect_stored_value(&theory.installed, &term));
    let present = stored.encoded_len();
    let mut found = Shape::default();
    shape(&stored, &mut found);

    let index: BTreeMap<String, i64> = theory
        .installed
        .grammar()
        .productions
        .iter()
        .enumerate()
        .map(|(position, production)| (production.label.clone(), position as i64))
        .collect();
    let hashed = hashed_tags(&term, &label).encoded_len();
    let short = rooted(&theory.stored.hash, short_tags(&term)).encoded_len();
    let indexed = rooted(&theory.stored.hash, indexed_tags(&term, &index)).encoded_len();
    let mut packed = Vec::new();
    preorder(&term, &index, &mut packed);
    let packed = rooted(
        &theory.stored.hash,
        models::rust::utils::new_gbytearray_par(packed, Vec::new(), false),
    )
    .encoded_len();

    let (read_back, read_allocs, read_alloc_bytes) =
        allocations(|| stored_term(&label, &stored));
    let (_, clone_allocs, clone_alloc_bytes) = allocations(|| stored.clone());
    let (_, encode_allocs, _) = allocations(|| stored.encode_to_vec());

    println!(
        "\nR-SIZE theory={} sort={sort} body={body:?} body_bytes={} constructors={constructors} \
         reserved_leaves={leaves} lists={} present_bytes={present} per_constructor={} \
         private_names={} private_id_bytes={} distinct_private_ids={} \
         proposed_hashed_tag={hashed} proposed_root_short_label={short} \
         proposed_root_index={indexed} proposed_root_packed={packed} \
         conversion_work={work} conversion_bytes={conversion_bytes} \
         parse_allocs={parse_allocs} parse_alloc_bytes={parse_alloc_bytes} \
         signature_entries={signature_entries} \
         convert_allocs={convert_allocs} convert_alloc_bytes={convert_alloc_bytes} \
         reflect_allocs={reflect_allocs} reflect_alloc_bytes={reflect_alloc_bytes} \
         read_back_ok={} read_back_allocs={read_allocs} read_back_alloc_bytes={read_alloc_bytes} \
         clone_allocs={clone_allocs} clone_alloc_bytes={clone_alloc_bytes} \
         encode_allocs={encode_allocs}",
        theory.name,
        body.len(),
        found.lists,
        present / constructors.max(1),
        found.private_names,
        found.private_id_bytes,
        found.distinct.len(),
        read_back.is_some(),
    );
}

fn nested_product(products: usize) -> String {
    let mut term = String::new();
    for _ in 0..products {
        term.push_str("(1*");
    }
    term.push('1');
    for _ in 0..products {
        term.push(')');
    }
    term
}

fn nested_application(depth: usize) -> String {
    let mut term = String::new();
    for _ in 0..depth {
        term.push_str("(lam x.");
    }
    term.push('x');
    for _ in 0..depth {
        term.push(')');
    }
    term
}

fn nested_frames(depth: usize) -> String {
    let mut term = String::from("nEval(.,");
    for _ in 0..depth {
        term.push_str("nAltLeft((),");
    }
    term.push_str("nNil");
    for _ in 0..depth {
        term.push(')');
    }
    term.push(')');
    term
}

#[test]
fn stored_bytes_of_terms_present_and_proposed() {
    println!("\nR-SIZE counters_enabled={}", perf_counters::enabled());
    let monoid = theory("Monoid", MONOID);
    for products in [0, 1, 3, 15, 63] {
        row(&monoid, "Elem", &nested_product(products));
    }
    let system_f = theory("SystemF", SYSTEM_F);
    for body in [
        "k",
        "k y",
        "(lam x.x)",
        "(lam x. x) y",
        "(lam x. (lam z. (x z))) (lam w. w)",
    ] {
        row(&system_f, "Term", body);
    }
    for depth in [8, 32] {
        row(&system_f, "Term", &nested_application(depth));
    }
    let regex = theory("RegexNullable", REGEX);
    row(&regex, "Pattern", ".");
    row(&regex, "Pattern", "()*");
    row(&regex, "Computation", "nEval(.,nNil)");
    row(&regex, "Computation", "nEval(.|()*,nNil)");
    for depth in [4, 16] {
        row(&regex, "Computation", &nested_frames(depth));
    }
}

#[test]
fn bytes_and_work_of_a_theory_in_store_and_in_memory() {
    println!("\nR-THEORY counters_enabled={}", perf_counters::enabled());
    for (name, source) in [
        ("Monoid", MONOID),
        ("SystemF", SYSTEM_F),
        ("RegexNullable", REGEX),
    ] {
        let found = theory(name, source);
        let value = theory_value_datum(&found.stored);
        let bound = theory_name_datum(name, &found.stored.hash);
        let value_bytes: usize = value.pars.iter().map(Message::encoded_len).sum();
        let name_bytes: usize = bound.pars.iter().map(Message::encoded_len).sum();
        let (image, image_allocs, image_alloc_bytes) =
            allocations(|| stored_theory_image(&found.stored));
        let image = image.expect("the stored value has an image");
        let (logic, logic_allocs, logic_alloc_bytes) =
            allocations(|| stored_theory_logic(&found.stored));
        logic.expect("the stored value has a logic");
        let (_, label_allocs, label_alloc_bytes) =
            allocations(|| theory_tag_label(&found.stored.hash));
        let (_, table_allocs, _) = allocations(|| image.rule_table());
        let table = image.rule_table();
        let (_, marker_allocs, marker_alloc_bytes) = allocations(|| {
            rholang::rust::interpreter::f1r3lang_ddl::ground_marker(&image, true)
        });
        println!(
            "R-THEORY theory={name} source_bytes={} canonical_value_bytes={} \
             value_datum_bytes={value_bytes} name_datum_bytes={name_bytes} rules={} \
             label_bytes={} tag_label_bytes={} image_build_allocs={image_allocs} \
             image_build_alloc_bytes={image_alloc_bytes} logic_build_allocs={logic_allocs} \
             logic_build_alloc_bytes={logic_alloc_bytes} tag_label_allocs={label_allocs} \
             tag_label_alloc_bytes={label_alloc_bytes} rule_table_allocs={table_allocs} \
             ground_marker_allocs={marker_allocs} ground_marker_alloc_bytes={marker_alloc_bytes}",
            source.len(),
            found.stored.canonical_value.len(),
            table.rules,
            table.label_bytes,
            image.label().len(),
        );
    }
}

#[test]
fn a_tag_is_the_prefix_the_theory_label_and_the_constructor() {
    let monoid = theory("Monoid", MONOID);
    let term = ground(&monoid, "Elem", "1").term;
    let stored = reflect_stored_value(&monoid.installed, &term);
    let label = theory_tag_label(&monoid.stored.hash);
    assert_eq!(label.len(), "f1r3lang-theory:".len() + 64);
    let expected = list(vec![
        GPrivateBuilder::new_par_from_string(format!("mettail.term.{label}.One")),
        GPrivateBuilder::new_par_from_string(format!("mettail.term.{label}.^gnd")),
    ]);
    assert_eq!(stored, expected);
}

mod in_use {
    use std::sync::Arc;

    use models::rhoapi::Par;
    use prost::Message;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::compiler::theory_check::{
        self, TheoryContext, TheoryLookup, CONVERSION_ALLOWANCE_PER_BYTE,
    };
    use rholang::rust::interpreter::f1r3lang_ddl::InstalledTheory;
    use rholang::rust::interpreter::f1r3lang_holes::SortOrder;

    use super::{allocations, theory, MONOID};

    struct Only(Arc<InstalledTheory>, Arc<SortOrder>);

    impl TheoryLookup for Only {
        fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
            Ok((name == "Monoid").then(|| self.0.clone()))
        }

        fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
            Ok((name == "Monoid").then(|| self.1.clone()))
        }
    }

    fn lookup() -> Arc<Only> {
        let found = theory("Monoid", MONOID);
        let order = SortOrder::of_theory(&found.stored).expect("the sort order");
        Arc::new(Only(Arc::new(found.installed), Arc::new(order)))
    }

    fn compile(lookup: &Arc<Only>, source: &str) -> Par {
        theory_check::within(
            Some(TheoryContext {
                lookup: lookup.clone(),
                charge: Arc::new(|_| Ok(())),
                allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
            }),
            || Compiler::source_to_adt(source),
        )
        .unwrap_or_else(|error| panic!("{source}: {error:?}"))
    }

    fn above(depth: usize, innermost: &str) -> String {
        let mut term = String::new();
        for _ in 0..depth {
            term.push_str("(1*");
        }
        term.push_str(innermost);
        for _ in 0..depth {
            term.push(')');
        }
        term
    }

    fn wide(holes: usize) -> String {
        let mut term = String::from("${a}");
        for _ in 1..holes {
            term = format!("({term}*${{a}})");
        }
        term
    }

    fn program(sent: &str) -> String {
        format!(
            "new s : Monoid in {{ for(@Monoid:Elem`${{a}}` <- s) {{ s!(Monoid:Elem`{sent}`) }} }}"
        )
    }

    #[test]
    fn compiled_bytes_of_a_term_in_use_as_its_hole_gets_deeper() {
        let lookup = lookup();
        for depth in [0, 1, 2, 4, 8, 16, 32, 48] {
            let source = program(&above(depth, "1"));
            let (closed, closed_allocs, closed_alloc_bytes) =
                allocations(|| compile(&lookup, &source));
            let source = program(&above(depth, "${a}"));
            let (open, allocs, alloc_bytes) = allocations(|| compile(&lookup, &source));
            println!(
                "\nR-INUSE shape=one_hole depth={depth} program_bytes_closed={} \
                 program_bytes_with_hole={} closed_compile_allocs={closed_allocs} \
                 closed_compile_alloc_bytes={closed_alloc_bytes} compile_allocs={allocs} \
                 compile_alloc_bytes={alloc_bytes}",
                closed.encoded_len(),
                open.encoded_len(),
            );
        }
        for holes in [1, 2, 4, 8, 16] {
            let source = program(&wide(holes));
            let (open, allocs, alloc_bytes) = allocations(|| compile(&lookup, &source));
            println!(
                "\nR-INUSE shape=left_comb_same_hole appearances={holes} \
                 program_bytes_with_hole={} compile_allocs={allocs} \
                 compile_alloc_bytes={alloc_bytes}",
                open.encoded_len(),
            );
        }
    }
}

#[test]
fn encoded_bytes_of_a_guard_charge_record() {
    use models::casper::{ConsumeEventProto, GuardChargeProto, ProduceEventProto};

    for (phlo, starved) in [(0, true), (100, false), (10_000, false), (10_000, true)] {
        let one = GuardChargeProto {
            receive: vec![7u8; 32].into(),
            phlo,
            starved,
        };
        let bare_produce = ProduceEventProto {
            channels_hash: vec![1u8; 32].into(),
            hash: vec![2u8; 32].into(),
            ..Default::default()
        };
        let mut charged_produce = bare_produce.clone();
        charged_produce.guard_charges = vec![one.clone()];
        let bare_consume = ConsumeEventProto {
            channels_hashes: vec![vec![1u8; 32].into()],
            hash: vec![2u8; 32].into(),
            ..Default::default()
        };
        let mut charged_consume = bare_consume.clone();
        charged_consume.guard_charges = vec![one.clone()];
        println!(
            "\nR-GUARD phlo={phlo} starved={starved} record_bytes={} produce_event_bytes={} \
             produce_event_with_one_record={} consume_event_bytes={} \
             consume_event_with_one_record={}",
            one.encoded_len(),
            bare_produce.encoded_len(),
            charged_produce.encoded_len(),
            bare_consume.encoded_len(),
            charged_consume.encoded_len(),
        );
    }
}

#[test]
fn a_stored_term_that_holds_a_binder_has_no_read_back() {
    let system_f = theory("SystemF", SYSTEM_F);
    let label = theory_tag_label(&system_f.stored.hash);
    let read = |body: &str| {
        let term = ground(&system_f, "Term", body).term;
        let stored = reflect_stored_value(&system_f.installed, &term);
        stored_term(&label, &stored).is_some()
    };
    let rows = ["k", "k y", "(lam x.k)", "(lam x.x)", "k (lam x.k)"].map(|body| (body, read(body)));
    for (body, read_back) in rows {
        println!("\nR-11 body={body:?} read_back={read_back}");
    }
    assert_eq!(rows.map(|(_, read_back)| read_back), [true, true, false, false, false]);
}

mod waiting {
    use std::sync::Arc;

    use models::rhoapi::{Par, Receive};
    use prost::Message;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::compiler::theory_check::{
        self, TheoryContext, TheoryLookup, WhereParts, CONVERSION_ALLOWANCE_PER_BYTE,
    };
    use rholang::rust::interpreter::f1r3lang_ddl::InstalledTheory;
    use rholang::rust::interpreter::f1r3lang_holes::SortOrder;
    use rholang::rust::interpreter::f1r3lang_oslf::{stored_theory_logic, TheoryLogic};

    use super::{theory, MONOID, REGEX};

    struct Only {
        name: &'static str,
        hash: [u8; 32],
        parser: Arc<InstalledTheory>,
        order: Arc<SortOrder>,
        logic: Arc<TheoryLogic>,
    }

    impl TheoryLookup for Only {
        fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
            Ok((name == self.name).then(|| self.parser.clone()))
        }

        fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
            Ok((name == self.name).then(|| self.order.clone()))
        }

        fn where_parts(&self, name: &str) -> Result<Option<WhereParts>, String> {
            Ok((name == self.name).then(|| WhereParts {
                hash: self.hash,
                parser: self.parser.clone(),
                logic: self.logic.clone(),
            }))
        }
    }

    fn lookup(name: &'static str, source: &str) -> Arc<Only> {
        let found = theory(name, source);
        Arc::new(Only {
            name,
            hash: found.stored.hash,
            order: Arc::new(SortOrder::of_theory(&found.stored).expect("the sort order")),
            logic: Arc::new(stored_theory_logic(&found.stored).expect("the logic")),
            parser: Arc::new(found.installed),
        })
    }

    fn receive_of(par: &Par) -> Option<&Receive> {
        par.receives
            .first()
            .or_else(|| par.news.iter().find_map(|new| receive_of(new.p.as_ref()?)))
    }

    fn row(lookup: &Arc<Only>, what: &str, receive: &str) {
        let source = format!("new s : {} in {{ {receive} }}", lookup.name);
        let compiled = theory_check::within(
            Some(TheoryContext {
                lookup: lookup.clone(),
                charge: Arc::new(|_| Ok(())),
                allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
            }),
            || Compiler::source_to_adt(&source),
        )
        .unwrap_or_else(|error| panic!("{source}: {error:?}"));
        let receive = receive_of(&compiled).expect("a receive");
        let patterns: usize = receive
            .binds
            .iter()
            .flat_map(|bind| &bind.patterns)
            .map(Message::encoded_len)
            .sum();
        let guard = receive
            .condition
            .as_ref()
            .and_then(rholang::rust::interpreter::f1r3lang_oslf::recognise);
        println!(
            "\nR-WAIT theory={} what={what} source_bytes={} receive_bytes={} pattern_bytes={patterns} \
             condition_bytes={} is_where_guard={} written_condition_bytes={} captures={}",
            lookup.name,
            source.len(),
            receive.encoded_len(),
            receive.condition.as_ref().map_or(0, Message::encoded_len),
            guard.is_some(),
            guard.as_ref().map_or(0, |guard| guard.written.len()),
            guard.as_ref().map_or(0, |guard| guard.captures.len()),
        );
    }

    #[test]
    fn stored_bytes_of_a_waiting_receive_on_a_typed_channel() {
        let regex = lookup("RegexNullable", REGEX);
        let on = |pattern: &str, condition: &str| {
            format!("for(@RegexNullable:{pattern} <- s{condition}) {{ Nil }}")
        };
        row(&regex, "hole_alone", &on("Pattern`${c}`", ""));
        row(&regex, "closed_3_constructors", &on("Computation`nEval(.,nNil)`", ""));
        row(&regex, "one_hole_under_1", &on("Computation`nEval(${p},nNil)`", ""));
        row(&regex, "two_holes_under_1", &on("Computation`nEval(${p},${k})`", ""));
        row(
            &regex,
            "one_hole_under_5",
            &on("Computation`nEval(.,nAltLeft((),nAltLeft((),nAltLeft((),nAltLeft((),${k})))))`", ""),
        );
        row(
            &regex,
            "where_structural",
            &on("Pattern`${c}`", " where c matches (RegexNullable:Pattern`.`)"),
        );
        row(
            &regex,
            "where_true",
            &on("Pattern`${c}`", " where c matches (true)"),
        );
        row(
            &regex,
            "where_modal",
            &on(
                "Pattern`${c}`",
                " where c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|> \
                 RegexNullable:Computation`nReturn(yes,nNil)`)",
            ),
        );
        row(
            &regex,
            "where_capture",
            &on(
                "Computation`nEval(${p},${k})`",
                " where p matches (<|RegexNullable:Computation`nEval(${[]},${k})`|> \
                 RegexNullable:Computation`nReturn(yes,${k})`)",
            ),
        );
        row(
            &regex,
            "where_modal_and_structural",
            &on(
                "Pattern`${c}`",
                " where c matches ((<|RegexNullable:Computation`nEval(${[]},nNil)`|> \
                 RegexNullable:Computation`nReturn(yes,nNil)`) and (RegexNullable:Pattern`.`))",
            ),
        );
        let monoid = lookup("Monoid", MONOID);
        let on = |pattern: &str| format!("for(@Monoid:Elem`{pattern}` <- s) {{ Nil }}");
        row(&monoid, "hole_alone", &on("${f}"));
        row(&monoid, "two_holes", &on("(${f}*${g})"));
        row(&monoid, "repeated_hole_2", &on("(${f}*${f})"));
        row(&monoid, "repeated_hole_3", &on("(${f}*(${f}*${f}))"));
    }
}

mod ladder {
    use std::collections::BTreeMap;

    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::{EEq, EMethod, Expr, Par};
    use models::rust::utils::{
        new_boundvar_par, new_emap_par, new_gbool_par, new_gint_par, new_key_value_pair,
    };
    use prost::Message;
    use rholang::rust::interpreter::f1r3lang_ddl::{
        reflect_stored_value, theory_tag_label, GroundTerm,
    };

    use super::{ground, list, private, theory, Theory, MONOID, REGEX, SYSTEM_F};

    #[derive(Clone, Copy)]
    enum Tag {
        Present,
        Hashed,
        Label,
        Index,
    }

    #[derive(Clone, Copy)]
    struct Form {
        tag: Tag,
        boolean_marker: bool,
        plain_leaves: bool,
        rooted: bool,
    }

    const fn form(tag: Tag, boolean_marker: bool, plain_leaves: bool, rooted: bool) -> Form {
        Form {
            tag,
            boolean_marker,
            plain_leaves,
            rooted,
        }
    }

    fn hashed() -> Par {
        private(vec![7u8; 33])
    }

    fn tag(form: Form, label: &str, name: &str, index: &BTreeMap<String, i64>) -> Par {
        match form.tag {
            Tag::Present => private(format!("mettail.term.{label}.{name}").into_bytes()),
            Tag::Hashed => hashed(),
            Tag::Label => {
                let mut id = vec![7u8];
                id.extend_from_slice(name.as_bytes());
                private(id)
            }
            Tag::Index => new_gint_par(index.get(name).copied().unwrap_or(0), Vec::new(), false),
        }
    }

    fn marker(form: Form, label: &str, index: &BTreeMap<String, i64>) -> Par {
        match (form.boolean_marker, form.tag) {
            (true, _) => new_gbool_par(true, Vec::new(), false),
            (false, Tag::Present) => tag(form, label, "^gnd", index),
            (false, _) => hashed(),
        }
    }

    fn node(
        form: Form,
        term: &GroundTerm,
        label: &str,
        index: &BTreeMap<String, i64>,
    ) -> Option<Par> {
        if form.plain_leaves {
            if term.constructor == "^dynamic-binder" {
                return None;
            }
            if let Some(depth) = term.constructor.strip_prefix("^dynamic-bound:") {
                let depth = depth.parse().expect("a de Bruijn index");
                return Some(new_gint_par(depth, Vec::new(), false));
            }
        }
        let mut elements = vec![tag(form, label, &term.constructor, index)];
        if !term.constructor.starts_with('^') {
            elements.push(marker(form, label, index));
        }
        elements.extend(
            term.children
                .iter()
                .filter_map(|child| node(form, child, label, index)),
        );
        Some(list(elements))
    }

    fn bytes(form: Form, found: &Theory, term: &GroundTerm) -> usize {
        let label = theory_tag_label(&found.stored.hash);
        let index: BTreeMap<String, i64> = found
            .installed
            .grammar()
            .productions
            .iter()
            .enumerate()
            .map(|(position, production)| (production.label.clone(), position as i64))
            .collect();
        let body = node(form, term, &label, &index).expect("a node");
        if form.rooted {
            list(vec![hashed(), body]).encoded_len()
        } else {
            body.encoded_len()
        }
    }

    fn marker_expression(ground: Par, not_ground: Option<Par>) -> usize {
        let free = || models::create_bit_vector(&[0]);
        let wrap = |instance: ExprInstance| Par {
            exprs: vec![Expr {
                expr_instance: Some(instance),
            }],
            locally_free: free(),
            ..Default::default()
        };
        let slice = wrap(ExprInstance::EMethodBody(EMethod {
            method_name: "slice".to_string(),
            target: Some(new_boundvar_par(0, free(), false)),
            arguments: vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
            ],
            locally_free: free(),
            connective_used: false,
        }));
        let is_ground = wrap(ExprInstance::EEqBody(EEq {
            p1: Some(slice),
            p2: Some(list(vec![ground.clone()])),
        }));
        let Some(not_ground) = not_ground else {
            return is_ground.encoded_len();
        };
        let markers = new_emap_par(
            vec![
                new_key_value_pair(new_gbool_par(true, Vec::new(), false), ground),
                new_key_value_pair(new_gbool_par(false, Vec::new(), false), not_ground),
            ],
            Vec::new(),
            false,
            None,
            Vec::new(),
            false,
        );
        wrap(ExprInstance::EMethodBody(EMethod {
            method_name: "get".to_string(),
            target: Some(markers),
            arguments: vec![is_ground],
            locally_free: free(),
            connective_used: false,
        }))
        .encoded_len()
    }

    const FORMS: [(&str, Form); 8] = [
        ("present_model", form(Tag::Present, false, false, false)),
        ("tag_only", form(Tag::Hashed, false, false, false)),
        ("marker_only", form(Tag::Present, true, false, false)),
        ("leaves_only", form(Tag::Present, false, true, false)),
        ("tag_and_marker", form(Tag::Hashed, true, false, false)),
        ("rung_a", form(Tag::Hashed, true, true, false)),
        ("rung_b", form(Tag::Label, true, true, true)),
        ("rung_c", form(Tag::Index, true, true, true)),
    ];

    fn frames(depth: usize) -> String {
        format!(
            "nEval(.,{}nNil{})",
            "nAltLeft((),".repeat(depth),
            ")".repeat(depth)
        )
    }

    #[test]
    fn bytes_of_each_part_of_each_rung() {
        let products = |count: usize| format!("{}1{}", "(1*".repeat(count), ")".repeat(count));
        let lambdas = |count: usize| format!("{}x{}", "(lam x.".repeat(count), ")".repeat(count));
        let cases: [(&str, &str, &str, Vec<String>); 3] = [
            (
                "Monoid",
                MONOID,
                "Elem",
                vec![products(0), products(1), products(3), products(15)],
            ),
            (
                "SystemF",
                SYSTEM_F,
                "Term",
                vec![
                    "k".to_string(),
                    "k y".to_string(),
                    lambdas(1),
                    "(lam x. x) y".to_string(),
                    "(lam x. (lam z. (x z))) (lam w. w)".to_string(),
                    lambdas(8),
                ],
            ),
            (
                "RegexNullable",
                REGEX,
                "Computation",
                vec![
                    frames(0),
                    "nEval(.|()*,nNil)".to_string(),
                    frames(4),
                    frames(16),
                ],
            ),
        ];
        for (name, source, sort, bodies) in cases {
            let found = theory(name, source);
            for body in bodies {
                let term = ground(&found, sort, &body).term;
                let present = reflect_stored_value(&found.installed, &term).encoded_len();
                let row: Vec<String> = FORMS
                    .iter()
                    .map(|(what, form)| format!("{what}={}", bytes(*form, &found, &term)))
                    .collect();
                println!(
                    "\nL-SIZE theory={name} body_bytes={} present={present} {}",
                    body.len(),
                    row.join(" ")
                );
            }
        }
        let long = |name: &str| {
            let theory = format!("f1r3lang-theory:{}", "0".repeat(64));
            private(format!("mettail.term.{theory}.{name}").into_bytes())
        };
        println!(
            "\nL-EXPR present_model={} hashed_tag_marker={} boolean_marker={}",
            marker_expression(long("^gnd"), Some(long("^nog"))),
            marker_expression(hashed(), Some(hashed())),
            marker_expression(new_gbool_par(true, Vec::new(), false), None),
        );
    }
}
