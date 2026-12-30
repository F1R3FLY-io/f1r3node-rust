//! What the interpreter allocates for a value on its way from a send to a receive.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{EList, Expr, Par};
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::nesting::check_nesting;
use rholang::rust::interpreter::substitute::SubstituteTrait;
use rholang::rust::interpreter::test_utils::persistent_store_tester::create_test_space;
use rspace_plus_plus::rspace::rspace::RSpace;

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) { unsafe { System.dealloc(at, layout) } }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations<T>(run: impl FnOnce() -> T) -> (usize, T) {
    let before = ALLOCATIONS.get();
    let result = black_box(run());
    (ALLOCATIONS.get() - before, result)
}

/// The number 1 in `depth` lists.
fn nested(depth: usize) -> Par {
    let expr = |instance| {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(instance),
        }])
    };
    (0..depth).fold(expr(ExprInstance::GInt(1)), |inner, _| {
        expr(ExprInstance::EListBody(EList {
            ps: vec![inner],
            ..Default::default()
        }))
    })
}

#[test]
fn the_check_of_the_nesting_copies_nothing() {
    for depth in [1, 10, 80] {
        let value = nested(depth);
        let (count, checked) = allocations(|| check_nesting(&value));
        assert!(checked.is_ok());
        assert!(count < 10, "{count} allocations for {depth} lists");
    }
}

#[tokio::test]
async fn a_finished_value_is_not_built_again() {
    let (_, reducer) = create_test_space::<RSpace<_, _, _, _>>().await;
    let env = Env::new();
    for depth in [1, 10, 80] {
        let value = nested(depth);
        let (one_copy, copy) = allocations(|| value.clone());
        let (evaluation, result) = allocations(|| reducer.eval_expr(&value, &env));
        assert_eq!(result.expect("a value"), value);
        let (substitution, result) = allocations(|| reducer.substitute.substitute(copy, 0, &env));
        assert_eq!(result.expect("a value"), value);
        assert!(
            evaluation < one_copy + 2 * depth + 10 && substitution < 10,
            "{evaluation} and {substitution} allocations for {depth} lists, {one_copy} for a copy"
        );
    }
}
