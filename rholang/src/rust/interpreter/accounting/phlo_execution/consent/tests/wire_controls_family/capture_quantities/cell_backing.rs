use super::*;
use crate::rust::interpreter::accounting::phlo_execution::{
    RetainedCellBackingError, RetainedCellBackingLimits,
};

fn cells(
    wallets: usize,
    price: u64,
    quantity: u64,
    rotation: usize,
    reverse: bool,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell amounts are U256 token amounts.
    // ) -> Vec<Vec<Vec<(Vec<u8>, u64)>>> {
) -> Vec<Vec<Vec<(Vec<u8>, U256)>>> {
    let mut result = Vec::new();
    with_capture(wallets, price, quantity, rotation, reverse, |capture| {
        let limits = RetainedCellBackingLimits {
            cells: 4096,
            contributions: 8192,
        };
        for column in capture.obligations() {
            if !matches!(column.key(), PhloObligationKey::RetainedResource(_)) {
                assert!(matches!(
                    column.split_retained_cells(limits),
                    Err(RetainedCellBackingError::NotRetained)
                ));
                continue;
            }
            let split = column.split_retained_cells(limits).unwrap();
            assert_eq!(split.obligation().encoded_key(), column.encoded_key());
            assert_eq!(split.cells().len() as u64, column.quantity());
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value is a U256
            // token amount.
            // assert_eq!(split.unit_value(), 7 * price);
            assert_eq!(split.unit_value(), U256::from_u64(7 * price));
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the wallet totals are U256
            // token amounts.
            // let mut totals = vec![0u64; wallets];
            let mut totals = vec![U256::ZERO; wallets];
            let output = split
                .cells()
                .map(|cell| {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256
                    // token amounts, which have no `+`, so the BigInt oracle (`exact`) checks the
                    // sums.
                    // assert_eq!(
                    //     cell.iter().map(|row| row.amount).sum::<u64>(),
                    //     split.unit_value()
                    // );
                    assert_eq!(
                        cell.iter().map(|row| exact(row.amount)).sum::<BigInt>(),
                        exact(split.unit_value())
                    );
                    cell.iter()
                        .map(|row| {
                            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256 has no
                            // `+=`, so the total uses a checked add.
                            // totals[row.source_index] += row.amount;
                            totals[row.source_index] = totals[row.source_index]
                                .checked_add(row.amount)
                                .expect("a wallet total is a token amount");
                            (
                                capture.sources()[row.source_index]
                                    .source()
                                    .custody
                                    .to_vec(),
                                row.amount,
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            assert_eq!(
                totals,
                column
                    .contributions()
                    .map(|(_, amount)| amount)
                    .collect::<Vec<_>>()
            );
            result.push(output);
        }
    });
    result
}

#[test]
fn checked_retained_cell_backing_binds_original_quantities_sources_and_purpose() {
    for wallets in [1, 3, 65] {
        for price in [0, 1, 19] {
            assert_eq!(
                cells(wallets, price, 7, 0, false),
                cells(wallets, price, 7, wallets / 2, true)
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn checked_retained_cell_backing_is_independent_of_source_and_column_input_order(
        wallets in 1usize..76, price in 0u64..100, quantity in 1u64..65, rotation in any::<usize>(),
    ) {
        prop_assert_eq!(cells(wallets, price, quantity, 0, false), cells(wallets, price, quantity, rotation, true));
    }
}
