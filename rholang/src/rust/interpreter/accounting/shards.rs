use std::sync::atomic::{AtomicUsize, Ordering};

pub const SHARDS: usize = 64;

#[repr(align(128))]
#[derive(Debug, Default)]
pub struct Padded<T>(pub T);

static NEXT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static SLOT: usize = NEXT.fetch_add(1, Ordering::Relaxed) % SHARDS;
}

pub fn slot() -> usize { SLOT.with(|slot| *slot) }

pub fn each<T: Default>() -> Box<[Padded<T>]> {
    (0..SHARDS).map(|_| Padded(T::default())).collect()
}
