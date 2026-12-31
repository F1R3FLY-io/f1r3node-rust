use std::collections::HashSet;

use models::create_bit_vector;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{EPathMap, ESet, EZipper, Expr, GPrivate, GUnforgeable, Par};
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use models::rust::sorted_par_hash_set::SortedParHashSet;
use models::rust::utils::{
    new_boundvar_par, new_elist_par, new_emap_par, new_emethod_expr, new_eplus_par, new_eset_par,
    new_gbool_par, new_gint_expr, new_gint_par, new_gstring_par, new_key_value_pair,
};
use prost::Message;

fn create_pars() -> Vec<Par> {
    let par_ground = Par::default().with_exprs(vec![
        new_gint_expr(2),
        new_gint_expr(1),
        new_gint_expr(-1),
        new_gint_expr(-2),
        new_gint_expr(0),
    ]);

    let par_expr = new_eplus_par(
        new_eplus_par(
            new_gint_par(1, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
        ),
        new_gint_par(2, Vec::new(), false),
    );

    let par_methods = Par::default().with_exprs(vec![
        new_emethod_expr(
            "nth".to_string(),
            new_boundvar_par(2, create_bit_vector(&[2]), false),
            vec![new_gint_par(1, Vec::new(), false)],
            create_bit_vector(&[2]),
        ),
        new_emethod_expr(
            "nth".to_string(),
            new_boundvar_par(2, create_bit_vector(&[2]), false),
            vec![new_gint_par(1, Vec::new(), false)],
            create_bit_vector(&[2]),
        ),
        new_emethod_expr(
            "nth".to_string(),
            new_boundvar_par(2, create_bit_vector(&[2]), false),
            vec![
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ],
            create_bit_vector(&[2]),
        ),
        new_emethod_expr(
            "nth".to_string(),
            new_boundvar_par(2, create_bit_vector(&[2]), false),
            vec![new_gint_par(2, Vec::new(), false)],
            create_bit_vector(&[2]),
        ),
    ]);

    vec![par_ground, par_expr, par_methods]
}

fn sample() -> SortedParHashSet {
    let pars = create_pars();
    SortedParHashSet::create_from_vec(pars)
}

fn roundtrip_test(par_tree_set: &SortedParHashSet) {
    let serialized = serialize_eset(par_tree_set);
    let deserialized = ESet::decode(&*serialized).expect("Failed to deserialize ESet");
    assert_eq!(
        deserialized.ps, par_tree_set.sorted_pars,
        "Roundtrip serialization failed: deserialized ps does not match sorted_pars"
    );
}

fn serialize_eset(par_tree_set: &SortedParHashSet) -> Vec<u8> {
    let eset = ESet {
        ps: par_tree_set.sorted_pars.clone(),
        locally_free: vec![],
        connective_used: false,
        remainder: None,
    };
    eset.encode_to_vec()
}

#[test]
fn sorted_par_hash_set_should_preserve_structure_during_round_trip_protobuf_serialization() {
    let par_tree_set = sample();
    roundtrip_test(&par_tree_set);
}

#[test]
fn sorted_par_hash_set_should_preserve_ordering_during_serialization_required_for_deterministic_serialization(
) {
    let reference_bytes = serialize_eset(&sample());

    // Ensure serialization is deterministic across 1000 iterations
    for i in 1..=1000 {
        let serialized = serialize_eset(&sample());
        let res = serialized == reference_bytes; // Equivalent to util.Arrays.equals from Scala
        assert!(
            res,
            "Run #{} serialization failed: serialized bytes differ from reference bytes",
            i
        );
    }
}

#[test]
fn sorted_par_hash_set_should_deduplicate_its_elements_where_last_seen_element_wins() {
    fn deduplicate(in_seq: Vec<Par>) -> HashSet<Par> { in_seq.into_iter().collect() }

    let elements: Vec<Par> = vec![
        new_gint_par(1, Vec::new(), false),
        new_gint_par(1, Vec::new(), false),
        new_gbool_par(true, Vec::new(), false),
        new_gbool_par(true, Vec::new(), false),
        new_gbool_par(false, Vec::new(), false),
        Par::default().with_exprs(vec![new_emethod_expr(
            "nth".to_string(),
            new_boundvar_par(2, create_bit_vector(&[2]), false),
            vec![new_gint_par(1, Vec::new(), false)],
            create_bit_vector(&[2]),
        )]),
        Par::default().with_exprs(vec![new_emethod_expr(
            "nth".to_string(),
            new_boundvar_par(2, create_bit_vector(&[2]), false),
            vec![new_gint_par(1, Vec::new(), false)],
            create_bit_vector(&[2]),
        )]),
    ];

    let expected = deduplicate(elements.clone());

    let shs = SortedParHashSet::create_from_vec(elements);

    assert_eq!(
        shs.sorted_pars.into_iter().collect::<HashSet<_>>(),
        expected,
        "SortedParHashSet did not deduplicate elements correctly"
    );
}

#[test]
fn sorted_par_hash_set_should_be_equal_when_it_is_equal() {
    let elements: Vec<Par> = vec![Par {
        unforgeables: vec![
            GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![0] })),
            },
            GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate::default())),
            },
        ],
        connective_used: true,
        ..Default::default()
    }];

    assert_eq!(
        SortedParHashSet::create_from_vec(elements.clone()),
        SortedParHashSet::create_from_vec(elements),
        "SortedParHashSet instances created from the same elements should be equal"
    );
}

#[test]
fn sorted_par_hash_set_should_sort_all_input() {
    let pars = create_pars();
    let set = SortedParHashSet::create_from_vec(pars.clone());

    if let Some(unsorted) = pars.first() {
        let sorted = ParSortMatcher::sort_match(unsorted).term;

        check_sorted_input(
            |elem: Par| inserted(&set, &elem),
            unsorted.clone(),
            sorted.clone(),
        );
        check_sorted_input(
            |elem: Par| removed(&set, &elem),
            unsorted.clone(),
            sorted.clone(),
        );
        let eset = ESet {
            ps: pars.clone(),
            locally_free: Vec::new(),
            connective_used: false,
            remainder: None,
        };
        check_sorted_input(
            |elem: Par| ParSetTypeMapper::contains(&eset, &elem),
            unsorted.clone(),
            sorted.clone(),
        );
    }
}

#[test]
fn sorted_par_hash_set_should_preserve_sortedness_of_all_elements_and_whole_map() {
    let pars = create_pars();
    let set = SortedParHashSet::create_from_vec(pars.clone());

    check_sorted(&set.sorted_pars);

    if let Some(par) = pars.first() {
        check_sorted(&inserted(&set, par));
        check_sorted(&removed(&set, par));
        let other = SortedParHashSet::create_from_vec(vec![par.clone()]).sorted_pars;
        check_sorted(&ParSetTypeMapper::union(set.sorted_pars.clone(), other));
    }
}

#[test]
fn canonical_set_operations_match_a_rebuilt_set() {
    let pars = create_pars();
    let set = SortedParHashSet::create_from_vec(pars[..2].to_vec()).sorted_pars;
    let other = SortedParHashSet::create_from_vec(pars[1..].to_vec()).sorted_pars;
    let rebuilt = |ps: Vec<Par>| SortedParHashSet::create_from_vec(ps).sorted_pars;

    assert_eq!(inserted_ps(&set, &pars[2]), rebuilt(pars.clone()));
    assert_eq!(inserted_ps(&set, &pars[0]), set);
    assert_eq!(removed_ps(&set, &pars[0]), rebuilt(vec![pars[1].clone()]));
    assert_eq!(removed_ps(&set, &pars[2]), set);
    assert_eq!(
        ParSetTypeMapper::union(set.clone(), other.clone()),
        rebuilt(pars.clone())
    );
    assert_eq!(
        ParSetTypeMapper::diff(set.clone(), &other),
        rebuilt(vec![pars[0].clone()])
    );
    assert_eq!(ParSetTypeMapper::diff(set.clone(), &[]), set);
}

// The matcher matches a set in its stored order, which must be the order
// rebuilding it would give.
#[test]
fn a_canonical_set_rebuilt_keeps_its_order() {
    let pars = create_pars();
    for rotation in 0..pars.len() {
        let mut input = pars.clone();
        input.rotate_left(rotation);
        if rotation % 2 == 1 {
            input.reverse();
        }
        let canonical = ESet {
            ps: SortedParHashSet::create_from_vec(input).sorted_pars,
            locally_free: Vec::new(),
            connective_used: false,
            remainder: None,
        };
        let rebuilt = ParSetTypeMapper::eset_to_par_set(canonical.clone())
            .ps
            .sorted_pars;
        assert_eq!(rebuilt, canonical.ps, "rotation {rotation}");
    }
}

fn inserted(set: &SortedParHashSet, elem: &Par) -> Vec<Par> { inserted_ps(&set.sorted_pars, elem) }

fn removed(set: &SortedParHashSet, elem: &Par) -> Vec<Par> { removed_ps(&set.sorted_pars, elem) }

fn inserted_ps(ps: &[Par], elem: &Par) -> Vec<Par> {
    let mut ps = ps.to_vec();
    ParSetTypeMapper::insert(&mut ps, elem);
    ps
}

fn removed_ps(ps: &[Par], elem: &Par) -> Vec<Par> {
    let mut ps = ps.to_vec();
    ParSetTypeMapper::remove(&mut ps, elem);
    ps
}

fn check_sorted(iterable: &[Par]) {
    for par in iterable {
        assert!(is_sorted(par), "Element {:?} is not sorted", par);
    }
    assert_eq!(
        iterable,
        &iterable
            .iter()
            .map(|par| ParSortMatcher::sort_match(par).term)
            .collect::<Vec<_>>()[..],
        "Iterable is not sorted correctly"
    );
}

fn is_sorted(par: &Par) -> bool { *par == ParSortMatcher::sort_match(par).term }

fn check_sorted_input<A, B, F>(f: F, unsorted: A, sorted: A)
where
    A: Clone + PartialEq + std::fmt::Debug,
    B: PartialEq + std::fmt::Debug,
    F: Fn(A) -> B,
{
    assert_eq!(
        f(sorted.clone()),
        f(unsorted.clone()),
        "Function did not return the same result for sorted and unsorted inputs"
    );
}

/// `{"key": value}`
fn map_of(value: Par) -> Par {
    let key = new_gstring_par("key".to_string(), Vec::new(), false);
    let kvs = vec![new_key_value_pair(key, value)];
    new_emap_par(kvs, Vec::new(), false, None, Vec::new(), false)
}

/// A zipper over `{|["a"], ["c"], ["long"]|}` at `["at"]`
fn zipper(at: &str, is_write_zipper: bool) -> Par {
    let path = |segment: &str| {
        let ps = vec![new_gstring_par(segment.to_string(), Vec::new(), false)];
        new_elist_par(ps, Vec::new(), false, None, Vec::new(), false)
    };
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EZipperBody(EZipper {
            pathmap: Some(EPathMap {
                ps: ["a", "c", "long"].map(path).to_vec(),
                ..Default::default()
            }),
            current_path: vec![at.as_bytes().to_vec()],
            is_write_zipper,
            ..Default::default()
        })),
    }])
}

/// Values that differ only in a value of a map: in the map itself, in a map in
/// that map, in a map in a list, and in a map in a set in a map. Then zippers
/// that differ only in their position, in the flag for writing, or in both, and
/// lists of such zippers.
fn pars_that_are_nearly_equal() -> Vec<[Par; 3]> {
    let number = |value| new_gint_par(value, Vec::new(), false);
    let list = |p| new_elist_par(vec![p], Vec::new(), false, None, Vec::new(), false);
    let set = |p| new_eset_par(vec![p], Vec::new(), false, None, Vec::new(), false);
    vec![
        [1, 2, 3].map(|n| map_of(number(n))),
        [1, 2, 3].map(|n| map_of(map_of(number(n)))),
        [1, 2, 3].map(|n| list(map_of(number(n)))),
        [1, 2, 3].map(|n| map_of(set(map_of(number(n))))),
        [("a", false), ("c", false), ("long", false)].map(|(at, write)| zipper(at, write)),
        [("a", true), ("a", false), ("c", true)].map(|(at, write)| zipper(at, write)),
        [("a", true), ("a", false), ("c", true)].map(|(at, write)| list(zipper(at, write))),
    ]
}

#[test]
fn set_operations_tell_nearly_equal_elements_apart() {
    for [a, b, c] in pars_that_are_nearly_equal() {
        let canonical = |ps: Vec<Par>| SortedParHashSet::create_from_vec(ps).sorted_pars;
        let set = canonical(vec![a.clone(), b.clone()]);

        let all = canonical(vec![a.clone(), b.clone(), c.clone()]);
        assert_eq!(inserted_ps(&set, &c), all, "{c:?}");
        assert_eq!(removed_ps(&set, &c), set, "{c:?}");
        assert_eq!(removed_ps(&set, &a), vec![b.clone()], "{a:?}");
        assert_eq!(removed_ps(&set, &b), vec![a.clone()], "{b:?}");
        assert_eq!(
            ParSetTypeMapper::union(set.clone(), canonical(vec![b.clone(), c.clone()])),
            all
        );
        assert_eq!(
            ParSetTypeMapper::diff(set.clone(), &canonical(vec![b.clone(), c.clone()])),
            vec![a.clone()]
        );
        assert_eq!(ParSetTypeMapper::diff(set.clone(), &[c]), set);
    }
}

// Each set of the standard library has its own random hash seed, so each round
// sorts the elements from another order.
#[test]
fn a_set_of_nearly_equal_elements_has_one_order_for_every_hash_seed() {
    for pars in pars_that_are_nearly_equal() {
        let first = SortedParHashSet::create_from_vec(pars.to_vec());
        for round in 0..200 {
            let mut pars = pars.to_vec();
            pars.rotate_left(round % 3);
            let next = SortedParHashSet::create_from_vec(pars);
            assert_eq!(first, next, "round {round}");
            assert_eq!(serialize_eset(&first), serialize_eset(&next));
        }
    }
}

// The sorter of a set and the constructor of a set give the same order, and
// parallel terms have one order, however they are written.
#[test]
fn nearly_equal_terms_have_one_order_everywhere() {
    for pars in pars_that_are_nearly_equal() {
        let set = |ps| new_eset_par(ps, Vec::new(), false, None, Vec::new(), false);
        let canonical = set(SortedParHashSet::create_from_vec(pars.to_vec()).sorted_pars);
        let parallel = |ps: &[Par]| {
            let exprs = ps.iter().flat_map(|p| p.exprs.clone()).collect();
            let sorted = ParSortMatcher::sort_match(&Par::default().with_exprs(exprs));
            sorted.term.encode_to_vec()
        };
        for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [
            2, 1, 0,
        ]] {
            let pars = order.map(|index: usize| pars[index].clone());
            let sorted = ParSortMatcher::sort_match(&set(pars.to_vec())).term;
            assert_eq!(sorted, canonical, "{order:?}");
            assert_eq!(parallel(&pars), parallel(&canonical_elements(&canonical)));
        }
    }
}

fn canonical_elements(set: &Par) -> Vec<Par> {
    match &set.exprs[0].expr_instance {
        Some(ExprInstance::ESetBody(set)) => set.ps.clone(),
        other => panic!("not a set: {other:?}"),
    }
}

#[test]
fn map_operations_tell_zippers_as_keys_apart() {
    let entry = |at: &str, n: i64| (zipper(at, false), new_gint_par(n, Vec::new(), false));
    let kvs = |entries: &[(Par, Par)]| ParMapTypeMapper::sorted_kvs(entries.to_vec());
    let [a, c, long] = [entry("a", 1), entry("c", 2), entry("long", 3)];
    let all = kvs(&[a.clone(), c.clone(), long.clone()]);

    let mut map = kvs(&[long.clone(), a.clone()]);
    ParMapTypeMapper::insert(&mut map, &c.0, &c.1);
    assert_eq!(map, all);
    ParMapTypeMapper::remove(&mut map, &a.0);
    assert_eq!(map, kvs(&[c.clone(), long.clone()]));
    ParMapTypeMapper::remove(&mut map, &a.0);
    assert_eq!(map, kvs(&[c.clone(), long.clone()]));

    let [left, right] = [kvs(&[a.clone(), c.clone()]), kvs(&[c.clone(), long])];
    assert_eq!(ParMapTypeMapper::union(left.clone(), right.clone()), all);
    assert_eq!(ParMapTypeMapper::diff(left, &right), kvs(&[a]));

    // The sorter keeps the order that the constructor gives.
    let map = new_emap_par(all, Vec::new(), false, None, Vec::new(), false);
    assert_eq!(ParSortMatcher::sort_match(&map).term, map);
}
