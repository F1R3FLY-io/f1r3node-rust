// A big integer or a rational has one stored encoding only if the
// normalizer's bytes for a literal are the bytes the reducer's arithmetic
// writes for the same number. The reducer writes every big integer with
// `bigint_to_bytes` and every rational with two of them.

use models::rhoapi::expr::ExprInstance;
use num_bigint::BigInt;
use rholang::rust::interpreter::compiler::normalizer::ground_normalize_matcher::normalize_ground;
use rholang::rust::interpreter::rho_type::bigint_to_bytes;
use rholang_parser::ast::Proc;

const NUMBERS: [&str; 24] = [
    "0",
    "-0",
    "1",
    "-1",
    "7",
    "007",
    "127",
    "128",
    "-127",
    "-128",
    "-129",
    "255",
    "256",
    "-255",
    "-256",
    "-257",
    "32767",
    "32768",
    "-32768",
    "-32769",
    "9223372036854775808",
    "-9223372036854775808",
    "340282366920938463463374607431768211456",
    "-340282366920938463463374607431768211456",
];

fn from_arithmetic(number: &str) -> Vec<u8> {
    bigint_to_bytes(&number.parse::<BigInt>().expect("a decimal integer"))
}

#[test]
fn a_big_integer_literal_has_the_bytes_arithmetic_gives_the_same_number() {
    let mut differing = Vec::new();
    for number in NUMBERS {
        let literal = format!("{number}n");
        let written = match normalize_ground(&Proc::BigIntLiteral(&literal))
            .expect("the literal normalizes")
            .expr_instance
        {
            Some(ExprInstance::GBigInt(bytes)) => bytes,
            other => panic!("expected a big integer, got {other:?}"),
        };
        let computed = from_arithmetic(number);
        println!("BIGINT {number}: written {written:02x?} computed {computed:02x?}");
        if written != computed {
            differing.push(number);
        }
    }
    assert!(
        differing.is_empty(),
        "written and computed bytes differ for {differing:?}"
    );
}

#[test]
fn a_rational_literal_has_the_bytes_arithmetic_gives_the_same_number() {
    let mut differing = Vec::new();
    for number in NUMBERS {
        let written = match normalize_ground(&Proc::BigRatLiteral(number))
            .expect("the literal normalizes")
            .expr_instance
        {
            Some(ExprInstance::GBigRat(rat)) => (rat.numerator, rat.denominator),
            other => panic!("expected a rational, got {other:?}"),
        };
        let computed = (from_arithmetic(number), from_arithmetic("1"));
        println!("BIGRAT {number}: written {written:02x?} computed {computed:02x?}");
        if written != computed {
            differing.push(number);
        }
    }
    assert!(
        differing.is_empty(),
        "written and computed bytes differ for {differing:?}"
    );
}
