#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ENTRY_DIR="formal/verus/cost_accounting"
NATIVE_DIR="rholang/src/rust/interpreter/accounting/monetary_allocation"
# Added by DR-138 item 22 (ruling of 2026-11-23): the shared U256 core that holds dev's token
# amounts. Each funding entry includes it, so the gate verifies it and mutates it first.
CORE_DIR="shared/src/rust/u256"
WORK_ROOT="$REPO_ROOT/target/verification/cost-accounted-rho/native-funding-verus"

for required in verus jq timeout rg; do
  command -v "$required" >/dev/null || { echo "Required tool is unavailable: $required" >&2; exit 1; }
done
mkdir -p "$WORK_ROOT"
RUN_ROOT="$(mktemp -d "$WORK_ROOT/run.XXXXXXXX")"
trap 'rm -rf -- "$RUN_ROOT"' EXIT

verify_source() {
  local source="$1" name="$2"
  timeout 300 verus --crate-name "$crate" --no-cheating --output-json \
    "$source" > "$WORK_ROOT/$name.json" 2> "$WORK_ROOT/$name.stderr"
}

check_report() {
  local name="$1" verified="$2" errors="$3"
  jq -e --argjson verified "$verified" --argjson errors "$errors" --arg function "$function" '
    .["verification-results"] as $result |
    $result.verified == $verified and
    $result.errors == $errors and
    $result["encountered-vir-error"] == false and
    $result["is-verifying-entire-crate"] == true and
    (.["func-details"] | has($function))
  ' "$WORK_ROOT/$name.json" >/dev/null
}

# Changed by DR-138 item 22 (ruling of 2026-11-23): the source check also covers the U256 core and
# its entry.
# sha256sum "$REPO_ROOT/$NATIVE_DIR/funding_arithmetic.rs" "$REPO_ROOT/$ENTRY_DIR/funding_arithmetic.rs" \
sha256sum "$REPO_ROOT/$CORE_DIR/core.rs" "$REPO_ROOT/$ENTRY_DIR/u256_core.rs" \
  "$REPO_ROOT/$NATIVE_DIR/funding_arithmetic.rs" "$REPO_ROOT/$ENTRY_DIR/funding_arithmetic.rs" \
  "$REPO_ROOT/$NATIVE_DIR/funding_graph.rs" "$REPO_ROOT/$ENTRY_DIR/funding_graph.rs" \
  "$REPO_ROOT/$NATIVE_DIR/funding_augmentation.rs" "$REPO_ROOT/$ENTRY_DIR/funding_augmentation.rs" \
  "$REPO_ROOT/$NATIVE_DIR/funding_discovery.rs" "$REPO_ROOT/$ENTRY_DIR/funding_discovery.rs" \
  "$REPO_ROOT/$NATIVE_DIR/funding_adjacency.rs" "$REPO_ROOT/$ENTRY_DIR/funding_adjacency.rs" > "$WORK_ROOT/sources.sha256"
# Changed by DR-138 item 22 (ruling of 2026-11-23): the run root also holds the U256 core at the
# path that the entries include.
# mkdir -p "$RUN_ROOT/$ENTRY_DIR" "$RUN_ROOT/$NATIVE_DIR"
mkdir -p "$RUN_ROOT/$ENTRY_DIR" "$RUN_ROOT/$NATIVE_DIR" "$RUN_ROOT/$CORE_DIR"

# Added by DR-138 item 22 (ruling of 2026-11-23): the U256 core and its incorrect variants. Each
# variant must fail verification with the stated number of errors and the stated first error.
crate="u256_core"
entry="$ENTRY_DIR/$crate.rs"
core="$CORE_DIR/core.rs"
function="$crate::$crate::sum_at_least"
core_verified_count=38
verify_source "$REPO_ROOT/$entry" core-native
check_report core-native "$core_verified_count" 0
jq -e '.["verification-results"]["encountered-error"] == false' "$WORK_ROOT/core-native.json" >/dev/null
cp "$REPO_ROOT/$entry" "$RUN_ROOT/$entry"
core_mutations=(
  core_add_drops_carry core_add_overflow_test core_sub_drops_borrow core_sub_sign_test core_monus_floor
  core_mul_drops_carry core_mul_top_carry core_mul_overflow_test core_div_remainder core_div_chain
  core_less_than_tie core_compare_greater core_sum_early_exit core_sum_skips_last core_sum_adds_first
  core_sum_final_test core_to_bytes_order core_limb_byte core_group_byte core_from_bytes_groups
  core_from_u128_limbs core_from_u64_limb core_zero_constant core_one_constant core_max_constant
  core_is_zero_limb core_partial_cmp_swap core_cmp_swap core_token_max_spec
)
for mutation in "${core_mutations[@]}"; do
  expected_errors=1
  expected_message='postcondition not satisfied'
  case "$mutation" in
    core_add_drops_carry) expression='s/^        let third = self\.0\[2\] as u128 + rhs\.0\[2\] as u128 + lowest \/ LIMB_BASE;/        let third = self.0[2] as u128 + rhs.0[2] as u128;/' ;;
    core_add_overflow_test) expression='0,/^        if highest >= LIMB_BASE {/s/^        if highest >= LIMB_BASE {/        if highest > LIMB_BASE {/' ;;
    core_sub_drops_borrow) expression='s/^        let lowest_borrow = 1 - lowest \/ LIMB_BASE;/        let lowest_borrow = 0;/' ;;
    core_sub_sign_test) expression='s/^        if highest < LIMB_BASE {/        if highest <= LIMB_BASE {/' ;;
    core_monus_floor) expression='s/^            None => U256::ZERO,/            None => U256::ONE,/' ;;
    core_mul_drops_carry) expression='s/^        let second = second_limb \* wide_factor + third \/ LIMB_BASE;/        let second = second_limb * wide_factor;/' ;;
    core_mul_top_carry) expression='s/^        let highest = highest_limb \* wide_factor + second \/ LIMB_BASE;/        let highest = highest_limb * wide_factor;/' ;;
    core_mul_overflow_test) expression='/^        let highest = highest_limb \* wide_factor + second \/ LIMB_BASE;/,/^        if highest >= LIMB_BASE {/s/^        if highest >= LIMB_BASE {/        if highest > LIMB_BASE {/' ;;
    core_div_remainder) expression='s/^        (quotient, lowest_remainder as u64)/        (quotient, third_remainder as u64)/' ;;
    core_div_chain)
      expression='s/^        let third = second_remainder \* LIMB_BASE + self\.0\[2\] as u128;/        let third = self.0[2] as u128;/'
      expected_message='requires not satisfied'
      ;;
    core_less_than_tie) expression='s/^        self\.0\[3\] < other\.0\[3\]$/        self.0[3] <= other.0[3]/' ;;
    core_compare_greater) expression='s/^        } else if other\.less_than(self) {/        } else if self.less_than(other) {/' ;;
    core_sum_early_exit) expression='s/^        if !total\.less_than(target) {/        if total.less_than(target) {/' ;;
    core_sum_skips_last)
      expression='s/^    while index < values\.len() {/    while index + 1 < values.len() {/'
      expected_errors=2
      expected_message='possible arithmetic underflow/overflow'
      ;;
    core_sum_adds_first) expression='s/^        match total\.checked_add(values\[index\]) {/        match total.checked_add(values[0]) {/' ;;
    core_sum_final_test) expression='s/^    !total\.less_than(target)$/    total.less_than(target)/' ;;
    core_to_bytes_order) expression='s/^            highest\[7\], second\[0\],/            second[0], highest[7],/' ;;
    core_limb_byte) expression='s/^    let byte1 = rest2 % BYTE_BASE;/    let byte1 = rest3 % BYTE_BASE;/' ;;
    core_group_byte) expression='s/^    group = group \* BYTE_BASE + bytes\[start + 2\] as u64;/    group = group * BYTE_BASE + bytes[start + 3] as u64;/' ;;
    core_from_bytes_groups) expression='s/^        group_from_be_bytes(&bytes, 8),/        group_from_be_bytes(\&bytes, 16),/' ;;
    core_from_u128_limbs) expression='s/^    U256(\[0, 0, (value \/ LIMB_BASE) as u64, (value % LIMB_BASE) as u64\])/    U256([0, 0, (value % LIMB_BASE) as u64, (value \/ LIMB_BASE) as u64])/' ;;
    core_from_u64_limb) expression='s/^pub const fn from_u64(value: u64) -> U256 { U256(\[0, 0, 0, value\]) }/pub const fn from_u64(value: u64) -> U256 { U256([0, 0, value, 0]) }/' ;;
    core_zero_constant) expression='s/^    pub const ZERO: Self = U256(\[0, 0, 0, 0\]);/    pub const ZERO: Self = U256([0, 0, 0, 1]);/' ;;
    core_one_constant) expression='s/^    pub const ONE: Self = U256(\[0, 0, 0, 1\]);/    pub const ONE: Self = U256([0, 0, 1, 0]);/' ;;
    core_max_constant) expression='s/^    pub const MAX: Self = U256(\[u64::MAX, u64::MAX, u64::MAX, u64::MAX\]);/    pub const MAX: Self = U256([u64::MAX, u64::MAX, u64::MAX, u64::MAX - 1]);/' ;;
    core_is_zero_limb) expression='s/^        self\.0\[0\] == 0 && self\.0\[1\] == 0 && self\.0\[2\] == 0 && self\.0\[3\] == 0$/        self.0[0] == 0 \&\& self.0[1] == 0 \&\& self.0[2] == 0/' ;;
    core_partial_cmp_swap) expression='s/^    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self\.cmp(other)) }/    fn partial_cmp(\&self, other: \&Self) -> Option<Ordering> { Some(other.cmp(self)) }/' ;;
    core_cmp_swap) expression='s/^    fn cmp(&self, other: &Self) -> Ordering { self\.compare(\*other) }/    fn cmp(\&self, other: \&Self) -> Ordering { other.compare(*self) }/' ;;
    core_token_max_spec)
      expression='s/^            \* 0x1_0000_0000_0000_0000 - 1) as nat/            * 0x1_0000_0000_0000_0000 - 2) as nat/'
      expected_errors=4
      ;;
  esac
  sed "$expression" "$REPO_ROOT/$core" > "$RUN_ROOT/$core"
  if [ "$(diff "$REPO_ROOT/$core" "$RUN_ROOT/$core" | grep -c '^>')" -ne 1 ]; then
    echo "Mutation did not change exactly one line of the U256 core: $mutation" >&2
    exit 1
  fi
  if verify_source "$RUN_ROOT/$entry" "$mutation"; then
    echo "Verifier accepted an incorrect U256 core: $mutation" >&2
    exit 1
  else
    verification_status=$?
    if [ "$verification_status" -ne 1 ]; then
      echo "Verifier failed outside the expected proof check: $mutation (status $verification_status)" >&2
      exit 1
    fi
  fi
  if ! check_report "$mutation" "$((core_verified_count - expected_errors))" "$expected_errors"; then
    echo "Verifier report differs from the expected $expected_errors error(s): $mutation" >&2
    exit 1
  fi
  if ! rg -q -F "error: $expected_message" "$WORK_ROOT/$mutation.stderr"; then
    echo "Verifier did not report \"$expected_message\": $mutation" >&2
    exit 1
  fi
done
cp "$REPO_ROOT/$core" "$RUN_ROOT/$core"

for kernel in arithmetic graph augmentation discovery adjacency; do
  crate="funding_$kernel"
  entry="$ENTRY_DIR/$crate.rs"
  native="$NATIVE_DIR/$crate.rs"
  # Changed by DR-138 item 22 (ruling of 2026-11-23): each entry also verifies the U256 core, so each
  # count adds the core's count. The counts were 1, 7, 11, 10 and 8.
  if [ "$kernel" = arithmetic ]; then
    function="$crate::$crate::checked_residual_transfer"
    mutations=(missing_forward_debit missing_reverse_credit false_rejection)
    verified_count=$((core_verified_count + 1))
  elif [ "$kernel" = graph ]; then
    function="$crate::$crate::add_edge"
    mutations=(incorrect_reverse_endpoint nonzero_initial_reverse missing_reverse_head cyclic_forward_adjacency)
    verified_count=$((core_verified_count + 7))
  elif [ "$kernel" = augmentation ]; then
    function="$crate::$crate::augment_edge"
    mutations=(premature_capacity_mutation omitted_pair_credit wrong_predecessor)
    verified_count=$((core_verified_count + 11))
  elif [ "$kernel" = discovery ]; then
    function="$crate::$crate::discover_parent"
    mutations=(overwrite_existing_parent enqueue_zero_capacity omit_queue_push)
    verified_count=$((core_verified_count + 10))
  else
    function="$crate::$crate::advance_adjacency"
    mutations=(unadvanced_adjacency returned_successor sentinel_as_edge)
    verified_count=$((core_verified_count + 8))
  fi
  verify_source "$REPO_ROOT/$entry" "$kernel-native"
  check_report "$kernel-native" "$verified_count" 0
  jq -e '.["verification-results"]["encountered-error"] == false' "$WORK_ROOT/$kernel-native.json" >/dev/null
  cp "$REPO_ROOT/$entry" "$RUN_ROOT/$entry"
  for dependency in arithmetic graph augmentation discovery adjacency; do
    cp "$REPO_ROOT/$NATIVE_DIR/funding_$dependency.rs" "$RUN_ROOT/$NATIVE_DIR/funding_$dependency.rs"
  done
  for mutation in "${mutations[@]}"; do
    # Changed by DR-138 item 22 (ruling of 2026-11-23): the expressions match only uncommented lines,
    # because each changed kernel keeps its u64 version as a comment, and the capacities are U256
    # values. The expressions were:
    #   missing_forward_debit) expression='s/forward\.checked_sub(amount)?/forward/' ;;
    #   missing_reverse_credit) expression='s/reverse\.checked_add(amount)?/reverse/' ;;
    #   false_rejection) expression='s/    Some((forward\.checked_sub(amount)?, reverse\.checked_add(amount)?))/    None/' ;;
    #   incorrect_reverse_endpoint) expression='s/to: from,/to: to,/' ;;
    #   nonzero_initial_reverse) expression='s/capacity: 0,/capacity: 1,/' ;;
    #   missing_reverse_head) expression='/    heads\[to\] = forward + 1;/d' ;;
    #   cyclic_forward_adjacency) expression='s/next: heads\[from\],/next: forward,/' ;;
    #   premature_capacity_mutation) expression='/    let (forward, reverse) =/i\    edges[index].capacity = 0;' ;;
    #   omitted_pair_credit) expression='/    edges\[index \^ 1\].capacity = reverse;/d' ;;
    #   wrong_predecessor) expression='s/Some(edges\[index \^ 1\].to)/Some(edges[index].to)/' ;;
    #   overwrite_existing_parent) expression='s/if edge.capacity != 0 \&\& parents\[edge.to\] == usize::MAX {/if edge.capacity != 0 {/' ;;
    #   enqueue_zero_capacity) expression='s/if edge.capacity != 0 \&\& parents\[edge.to\] == usize::MAX {/if parents[edge.to] == usize::MAX {/' ;;
    #   omit_queue_push) expression='/        queue.push(edge.to);/d' ;;
    #   unadvanced_adjacency) expression='/    \*cursor = edges\[current\].next;/d' ;;
    #   returned_successor) expression='s/    Some(current)/    Some(*cursor)/' ;;
    #   sentinel_as_edge) expression='s/        return None;/        return Some(0);/' ;;
    case "$mutation" in
      missing_forward_debit) expression='s/^    Some((forward\.checked_sub(amount)?, /    Some((forward, /' ;;
      missing_reverse_credit) expression='s/^    Some((forward\.checked_sub(amount)?, reverse\.checked_add(amount)?))/    Some((forward.checked_sub(amount)?, reverse))/' ;;
      false_rejection) expression='s/^    Some((forward\.checked_sub(amount)?, reverse\.checked_add(amount)?))/    None/' ;;
      incorrect_reverse_endpoint) expression='s/^        to: from,/        to: to,/' ;;
      nonzero_initial_reverse) expression='s/^        capacity: U256::ZERO,/        capacity: U256::ONE,/' ;;
      missing_reverse_head) expression='/^    heads\[to\] = forward + 1;/d' ;;
      cyclic_forward_adjacency) expression='s/^        next: heads\[from\],/        next: forward,/' ;;
      premature_capacity_mutation) expression='/^    let (forward, reverse) =/i\    edges[index].capacity = U256::ZERO;' ;;
      omitted_pair_credit) expression='/^    edges\[index \^ 1\]\.capacity = reverse;/d' ;;
      wrong_predecessor) expression='s/^    Some(edges\[index \^ 1\]\.to)/    Some(edges[index].to)/' ;;
      overwrite_existing_parent) expression='s/^    if !edge\.capacity\.is_zero() \&\& parents\[edge\.to\] == usize::MAX {/    if !edge.capacity.is_zero() {/' ;;
      enqueue_zero_capacity) expression='s/^    if !edge\.capacity\.is_zero() \&\& parents\[edge\.to\] == usize::MAX {/    if parents[edge.to] == usize::MAX {/' ;;
      omit_queue_push) expression='/^        queue\.push(edge\.to);/d' ;;
      unadvanced_adjacency) expression='/^    \*cursor = edges\[current\]\.next;/d' ;;
      returned_successor) expression='s/^    Some(current)/    Some(*cursor)/' ;;
      sentinel_as_edge) expression='s/^        return None;/        return Some(0);/' ;;
    esac
    sed "$expression" "$REPO_ROOT/$native" > "$RUN_ROOT/$native"
    if cmp -s "$REPO_ROOT/$native" "$RUN_ROOT/$native"; then
      echo "Mutation did not change the native body: $mutation" >&2
      exit 1
    fi
    # Added by DR-138 item 22 (ruling of 2026-11-23): a mutation changes one live line, so no
    # expression also rewrites a commented-out u64 line.
    if [ "$(diff "$REPO_ROOT/$native" "$RUN_ROOT/$native" | grep -c '^[<>]')" -gt 2 ]; then
      echo "Mutation changed more than one line of the native body: $mutation" >&2
      exit 1
    fi
    if verify_source "$RUN_ROOT/$entry" "$mutation"; then
      echo "Verifier accepted an incorrect native body: $mutation" >&2
      exit 1
    else
      verification_status=$?
      if [ "$verification_status" -ne 1 ]; then
        echo "Verifier failed outside the expected proof check: $mutation (status $verification_status)" >&2
        exit 1
      fi
    fi
    check_report "$mutation" "$((verified_count - 1))" 1
    if [ "$mutation" = overwrite_existing_parent ]; then
      rg -q 'precondition not satisfied' "$WORK_ROOT/$mutation.stderr"
      rg -q -F '!queue.contains(fresh)' "$WORK_ROOT/$mutation.stderr"
      rg -q -F 'queue.no_duplicates()' "$WORK_ROOT/$mutation.stderr"
    else
      rg -q 'postcondition not satisfied' "$WORK_ROOT/$mutation.stderr"
    fi
  done
done
sha256sum --check --status "$WORK_ROOT/sources.sha256"
# Changed by DR-138 item 22 (ruling of 2026-11-23): the gate also verifies and mutates the U256 core.
# echo "Native funding arithmetic, graph construction, augmentation, discovery, and adjacency verified. All sixteen incorrect bodies were rejected by contract verification."
echo "The U256 core and the native funding arithmetic, graph construction, augmentation, discovery, and adjacency verified. All twenty-nine incorrect U256 core variants and all sixteen incorrect funding bodies were rejected by contract verification."
