#!/usr/bin/env bash
# scripts/verify-reified/tlc-inputs.sh: sourced by the Reified RSpaces TLC
# scripts. rrs_tlc_inputs_hash <cfg> <module> prints one hash of the
# configuration, every module next to <module>, and the TLC jar ($TLC_JAR).
# A script compares the hash before and after a TLC run. A change of a formal
# input or of the checker during the run then fails the check.

rrs_tlc_inputs_hash() {
  local config="$1" module="$2" module_dir
  local -a sources=()
  module_dir="$(cd "$(dirname "$module")" && pwd)" || return 1
  mapfile -t sources < <(find "$module_dir" -maxdepth 1 -type f -name '*.tla' -print | sort)
  sha256sum -- "$config" "${sources[@]}" "$TLC_JAR" | sha256sum | awk '{print $1}'
}
