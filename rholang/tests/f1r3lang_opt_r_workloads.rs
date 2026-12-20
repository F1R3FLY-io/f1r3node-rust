#![cfg(feature = "f1r3lang-ddl")]

use std::alloc::{GlobalAlloc, Layout, System};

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

#[path = "opt_workloads.rs"]
mod workloads;
