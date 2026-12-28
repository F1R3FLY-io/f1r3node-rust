use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

async fn stored(runtime: &RhoRuntimeImpl, expression: &str, seed: u16) -> Result<Vec<u8>, String> {
    let channel = format!("value {seed}");
    let mut random = [0u8; 32];
    random[..2].copy_from_slice(&seed.to_be_bytes());
    let result = runtime
        .evaluate(
            &format!(r#"@"{channel}"!({expression})"#),
            Cost::create(i64::MAX, "ground value encoding".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&random),
        )
        .await
        .map_err(|error| format!("{error:?}"))?;
    if !result.errors.is_empty() {
        return Err(format!("{:?}", result.errors));
    }
    let data = runtime.get_data(&RhoString::create_par(channel)).await;
    let [datum] = data.as_slice() else {
        return Err(format!("{} values stored", data.len()));
    };
    let [par] = datum.a.pars.as_slice() else {
        return Err(format!("{} values sent", datum.a.pars.len()));
    };
    Ok(par.encode_to_vec())
}

const SAME: [(&str, &str); 55] = [
    ("1n + 2n", "3n"),
    ("1n - 1n", "0n"),
    ("127n + 1n", "128n"),
    ("255n + 1n", "256n"),
    ("0n - 128n", "-128n"),
    ("-128n - 1n", "-129n"),
    ("0n - 1n", "-1n"),
    ("18446744073709551616n - 18446744073709551615n", "1n"),
    ("18446744073709551616n - 18446744073709551617n", "-1n"),
    ("4294967296n * 4294967296n", "18446744073709551616n"),
    ("-4294967296n * 4294967296n", "-18446744073709551616n"),
    ("18446744073709551616n / 4294967296n", "4294967296n"),
    ("300n % 256n", "44n"),
    ("-(5n)", "-5n"),
    ("7.toBigInt()", "7n"),
    ("(-129).toBigInt()", "-129n"),
    ("0.toBigInt()", "0n"),
    ("7n.toBigInt()", "7n"),
    ("6r / 3r", "2r"),
    ("2r / 2r", "1r"),
    ("0r / 5r", "0r"),
    ("1r - 1r", "0r"),
    ("1r / 3r + 2r / 3r", "1r"),
    ("2r / 4r", "1r / 2r"),
    ("1r / -3r", "-1r / 3r"),
    ("-1r / -3r", "1r / 3r"),
    ("(1r / 3r) * 3r", "1r"),
    ("(1r / 6r) + (1r / 3r)", "1r / 2r"),
    ("3r / 6r", "2r / 4r"),
    ("1.5p1 + 1.5p1", "3.0p1"),
    ("1.50p2 - 1.50p2", "0.00p2"),
    ("1.5p1 * 2.0p1", "3.0p1"),
    ("1.25p2 * 2.00p2", "2.50p2"),
    ("-(1.5p1)", "-1.5p1"),
    ("0.0p1 - 1.5p1", "-1.5p1"),
    ("12.8p1 - 0.1p1", "12.7p1"),
    ("3.0p1 / 2.0p1", "1.5p1"),
    ("1.0p1 / 3.0p1", "0.3p1"),
    ("-1.0p1 / 3.0p1", "-0.3p1"),
    ("7.5p1 % 2.0p1", "1.5p1"),
    ("7 + 1", "8"),
    ("7i32 + 1i32", "8i32"),
    ("255u8 - 1u8", "254u8"),
    ("65535u16 - 1u16", "65534u16"),
    ("7u32 + 1u32", "8u32"),
    ("7u64 + 1u64", "8u64"),
    ("1.5f64 + 1.5f64", "3.0f64"),
    ("1.5f32 + 1.5f32", "3.0f32"),
    ("0.0f64 - 0.0f64", "0.0f64"),
    ("0.0f64 * -1.0f64", "-0.0f64"),
    (r#""ab".toUtf8Bytes()"#, r#""6162".hexToBytes()"#),
    (r#""00FF".hexToBytes()"#, r#""00ff".hexToBytes()"#),
    (r#""00ff".hexToBytes().bytesToHex()"#, r#""00ff""#),
    (r#""ab".toUtf8Bytes().decodeUtf8()"#, r#""ab""#),
    ("true and true", "true"),
];

#[tokio::test]
async fn a_value_made_at_run_time_has_the_bytes_of_the_same_value_written() {
    with_runtime("ground-value-encoding-", |runtime| async move {
        for (index, (made, written)) in SAME.into_iter().enumerate() {
            let made_bytes = stored(&runtime, made, index as u16 * 2).await;
            let written_bytes = stored(&runtime, written, index as u16 * 2 + 1).await;
            assert!(made_bytes.is_ok(), "{made}: {made_bytes:?}");
            assert_eq!(made_bytes, written_bytes, "{made} against {written}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_big_integer_is_stored_in_its_shortest_form_and_a_rational_in_lowest_terms() {
    with_runtime("ground-value-encoding-", |runtime| async move {
        let big_int = |bytes: &[u8]| {
            let mut expected = vec![0x2a, bytes.len() as u8 + 3, 0x9a, 0x02, bytes.len() as u8];
            expected.extend_from_slice(bytes);
            expected
        };
        for (index, (made, bytes)) in [
            ("127n + 1n", &[0u8, 128][..]),
            ("0n - 128n", &[128][..]),
            ("-128n - 1n", &[255, 127][..]),
            ("255n + 1n", &[1, 0][..]),
            ("1n - 1n", &[0][..]),
            ("18446744073709551616n - 18446744073709551615n", &[1][..]),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                stored(&runtime, made, index as u16).await,
                Ok(big_int(bytes)),
                "{made}"
            );
        }
        let rational = |numerator: u8, denominator: u8| {
            vec![
                0x2a,
                9,
                0xa2,
                0x02,
                6,
                0x0a,
                1,
                numerator,
                0x12,
                1,
                denominator,
            ]
        };
        for (index, (made, numerator, denominator)) in [
            ("2r / 4r", 1u8, 2u8),
            ("1r / -3r", 255, 3),
            ("0r / 5r", 0, 1),
            ("6r / 3r", 2, 1),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                stored(&runtime, made, 100 + index as u16).await,
                Ok(rational(numerator, denominator)),
                "{made}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn negative_zero_and_zero_are_different_stored_floats() {
    with_runtime("ground-value-encoding-", |runtime| async move {
        let zero = stored(&runtime, "0.0f64", 1).await.expect("zero is stored");
        let negative = stored(&runtime, "-0.0f64", 2)
            .await
            .expect("negative zero is stored");
        assert_ne!(zero, negative);
    })
    .await;
}

#[tokio::test]
async fn operands_of_two_scales_or_two_kinds_and_a_zero_divisor_give_no_value() {
    with_runtime("ground-value-encoding-", |runtime| async move {
        for (index, (expression, cause)) in [
            ("1.5p1 + 1.50p2", "OperatorExpectedError"),
            ("1.5p1 - 1.50p2", "OperatorExpectedError"),
            ("1.5p1 * 1.50p2", "OperatorExpectedError"),
            ("1n + 1", "OperatorExpectedError"),
            ("1r + 1n", "OperatorExpectedError"),
            ("1.5p1 + 1", "OperatorExpectedError"),
            ("1n / 0n", "Division by zero"),
            ("1r / 0r", "Division by zero"),
            ("1.0p1 / 0.0p1", "Division by zero"),
            (r#""255".toBigInt()"#, "MethodNotDefined"),
        ]
        .into_iter()
        .enumerate()
        {
            let result = stored(&runtime, expression, index as u16).await;
            assert!(
                matches!(&result, Err(why) if why.contains(cause)),
                "{expression}: {result:?}"
            );
        }
    })
    .await;
}

const SAME_COLLECTION: [(&str, &str); 7] = [
    (r#"{"a": 1, "a": 2}"#, r#"{"a": 1}"#),
    (r#"{"a": 2, "a": 1}"#, r#"{"a": 2}"#),
    (r#"{"a": 1}.union({"a": 2})"#, r#"{"a": 2}"#),
    (r#"{"b": 1, "a": 2}"#, r#"{"a": 2, "b": 1}"#),
    ("Set(2, 1, 2)", "Set(1, 2)"),
    ("Set(2, 1)", "Set(1, 2)"),
    ("Set(1).union(Set(2, 1))", "Set(1, 2)"),
];

#[tokio::test]
async fn a_written_map_keeps_the_first_value_of_a_repeated_key_and_a_set_one_of_each_element() {
    with_runtime("ground-collections-", |runtime| async move {
        let mut seed = 5000u16;
        for (left, right) in SAME_COLLECTION {
            seed += 2;
            let left_bytes = stored(&runtime, left, seed).await.expect(left);
            let right_bytes = stored(&runtime, right, seed + 1).await.expect(right);
            assert_eq!(left_bytes, right_bytes, "{left} and {right}");
        }
        let one = stored(&runtime, r#"{"a": 1}"#, 6000).await.unwrap();
        let two = stored(&runtime, r#"{"a": 2}"#, 6001).await.unwrap();
        assert_ne!(one, two);
    })
    .await
}
