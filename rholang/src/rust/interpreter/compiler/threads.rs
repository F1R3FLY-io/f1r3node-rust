use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

thread_local! {
    static THREADS: Cell<Option<usize>> = const { Cell::new(None) };
    static EACH: Cell<usize> = const { Cell::new(8) };
    static BRANCHES_ELSEWHERE: Cell<usize> = const { Cell::new(0) };
}

const STACK: usize = 8 * 1024 * 1024;

static POOL_THREADS: AtomicUsize = AtomicUsize::new(0);
static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();

fn pool_threads() -> usize {
    match POOL_THREADS.load(Ordering::Relaxed) {
        0 => std::thread::available_parallelism()
            .map(|cores| cores.get())
            .unwrap_or(1),
        set => set,
    }
}

fn pool() -> Option<&'static rayon::ThreadPool> {
    POOL.get_or_init(|| {
        let threads = pool_threads();
        if threads < 2 {
            return None;
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .stack_size(STACK)
            .thread_name(|index| format!("f1r3lang-compile-{index}"))
            .build()
            .ok()
    })
    .as_ref()
}

pub fn set_pool_threads(threads: usize) -> bool {
    POOL_THREADS.store(threads, Ordering::Relaxed);
    POOL.get().is_none()
}

pub fn pool_is_started() -> bool {
    POOL.get().is_some()
}

pub fn count() -> usize {
    THREADS.with(|cell| cell.get()).unwrap_or_else(pool_threads)
}

pub fn in_pool<R: Send>(f: impl FnOnce() -> R + Send) -> Option<R> {
    pool().map(|pool| pool.install(f))
}

pub(super) fn share(helpers: usize, here: impl FnOnce(), elsewhere: &(dyn Fn() + Sync)) {
    match pool() {
        Some(pool) => pool.in_place_scope(|scope| {
            for _ in 0..helpers {
                scope.spawn(|_| elsewhere());
            }
            here();
        }),
        None => here(),
    }
}

pub fn with<R>(threads: usize, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            THREADS.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(THREADS.with(|cell| cell.replace(Some(threads))));
    f()
}

pub fn each() -> usize {
    EACH.with(|cell| cell.get()).max(1)
}

pub fn with_each<R>(each: usize, f: impl FnOnce() -> R) -> R {
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            EACH.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(EACH.with(|cell| cell.replace(each)));
    f()
}

pub fn branches_normalized_on_other_threads() -> usize {
    BRANCHES_ELSEWHERE.with(|cell| cell.get())
}

pub(super) fn normalized_on_another_thread(branches: usize) {
    BRANCHES_ELSEWHERE.with(|cell| cell.set(cell.get() + branches));
}
