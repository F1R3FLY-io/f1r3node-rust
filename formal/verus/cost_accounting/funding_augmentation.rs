#![feature(proc_macro_hygiene)]

#[path = "../../../shared/src/rust/u256/core.rs"]
mod u256_core;
use u256_core::{token_max, U256};

#[path = "../../../rholang/src/rust/interpreter/accounting/monetary_allocation/funding_arithmetic.rs"]
mod funding_arithmetic;
#[path = "../../../rholang/src/rust/interpreter/accounting/monetary_allocation/funding_graph.rs"]
mod funding_graph;
#[path = "../../../rholang/src/rust/interpreter/accounting/monetary_allocation/funding_augmentation.rs"]
mod funding_augmentation;

fn main() {}
