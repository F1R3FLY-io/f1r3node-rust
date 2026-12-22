use prost::Message;
use rholang::rust::interpreter::compiler::compiler::Compiler;

fn stored_bytes(text: &str) -> usize {
    Compiler::source_to_adt(text)
        .unwrap_or_else(|error| panic!("{text} compiles: {error:?}"))
        .encoded_len()
}

#[test]
fn a_fixed_point_literal_stores_about_a_byte_for_each_two_and_a_half_digits_of_scale() {
    assert_eq!(stored_bytes("1p100"), 51);
    assert_eq!(stored_bytes("1p1000"), 429);
    assert_eq!(stored_bytes("1p10000"), 4_166);
}

#[test]
#[should_panic(expected = "Formatting argument out of range")]
fn a_scale_of_65536_panics_the_compile() {
    let _ = Compiler::source_to_adt("1p65536");
}

#[test]
#[should_panic(expected = "Formatting argument out of range")]
fn a_scale_of_four_thousand_million_panics_the_compile_and_asks_for_no_memory() {
    let _ = Compiler::source_to_adt("1p4000000000");
}

#[test]
#[ignore = "takes seconds: the time grows as the square of the scale (CA-28)"]
fn the_largest_scale_that_compiles() {
    let started = std::time::Instant::now();
    let bytes = stored_bytes("1p65535");
    println!(
        "CA-28 text=1p65535 compile_ms={} stored_bytes={bytes}",
        started.elapsed().as_millis()
    );
    assert_eq!(bytes, 27_230);
}
