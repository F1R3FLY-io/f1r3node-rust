#!/usr/bin/env bash
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$here/run-t1-matrix.sh" --threads "1 $(getconf _NPROCESSORS_ONLN)" "$@"
