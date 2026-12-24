use std::cell::Cell;

thread_local! {
    static THREADS: Cell<Option<usize>> = const { Cell::new(None) };
    static EACH: Cell<usize> = const { Cell::new(8) };
    static BRANCHES_ELSEWHERE: Cell<usize> = const { Cell::new(0) };
}

pub const STACK: usize = 8 * 1024 * 1024;

pub fn count() -> usize {
    THREADS.with(|cell| cell.get()).unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|cores| cores.get())
            .unwrap_or(1)
    })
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
