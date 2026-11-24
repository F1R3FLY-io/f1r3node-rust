use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static PEAK_LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
}

fn bump(bytes: usize) {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
    let _ = BYTES.try_with(|count| count.set(count.get() + bytes));
}

fn hold(block: *mut u8, bytes: usize) -> *mut u8 {
    if !block.is_null() {
        let _ = LIVE_BYTES.try_with(|live| {
            let held = live.get() + bytes as isize;
            live.set(held);
            let _ = PEAK_LIVE_BYTES.try_with(|peak| peak.set(peak.get().max(held)));
        });
    }
    block
}

fn release(bytes: usize) {
    let _ = LIVE_BYTES.try_with(|live| live.set(live.get() - bytes as isize));
}

pub struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump(layout.size());
        hold(unsafe { System.alloc(layout) }, layout.size())
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        release(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump(layout.size());
        hold(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump(new_size);
        let block = hold(unsafe { System.realloc(ptr, layout, new_size) }, new_size);
        if !block.is_null() {
            release(layout.size());
        }
        block
    }
}

fn read() -> (usize, usize) {
    (
        ALLOCATIONS.try_with(Cell::get).unwrap_or(0),
        BYTES.try_with(Cell::get).unwrap_or(0),
    )
}

pub fn measure<R>(body: impl FnOnce() -> R) -> (R, usize, usize) {
    let (result, allocations, bytes, _) = measure_with_peak_live_bytes(body);
    (result, allocations, bytes)
}

pub fn measure_with_peak_live_bytes<R>(body: impl FnOnce() -> R) -> (R, usize, usize, usize) {
    let live_before = LIVE_BYTES.with(Cell::get);
    let enclosing_peak = PEAK_LIVE_BYTES.with(|peak| peak.replace(live_before));
    let (allocations_before, bytes_before) = read();
    let result = body();
    let (allocations_after, bytes_after) = read();
    let window_peak = PEAK_LIVE_BYTES.with(|peak| peak.replace(peak.get().max(enclosing_peak)));
    let peak_live_bytes = usize::try_from(window_peak - live_before)
        .expect("the peak of a measured window never falls below its starting live bytes");
    (
        result,
        allocations_after - allocations_before,
        bytes_after - bytes_before,
        peak_live_bytes,
    )
}

pub fn assert_subquadratic(
    label: &str,
    low_depth: usize,
    low: usize,
    high_depth: usize,
    high: usize,
) -> Result<(), String> {
    let depth_ratio = high_depth / low_depth;
    (high <= low.saturating_mul(depth_ratio + depth_ratio / 2))
        .then_some(())
        .ok_or_else(|| {
            format!(
                "{label} grew from {low} at depth {low_depth} to {high} at depth {high_depth}; \
                 this exceeds a 1.5x envelope around linear encoded-input growth"
            )
        })
}
