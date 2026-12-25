#!/bin/bash
set -euo pipefail
bridge=apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
native_test() {
  local name="$1"
  shift
  "${CC:-clang}" -std=c11 -Wall -Werror -I"$bridge" "$@" -o "$out/$name" &&
    "$out/$name" "$out"
}
python3 ios/tests/device_policy.py & policy=$!
native_test log ios/tests/log.c "$bridge/QuartzLog.c" & log=$!
native_test inventory ios/tests/runtime_inventory.c "$bridge/QuartzRuntimeInventory.c" & inventory=$!
native_test backend ios/tests/backend.c "$bridge/QuartzInput.c" & backend=$!
native_test jvm ios/tests/jvm.c "$bridge/QuartzJVM.c" & jvm=$!
native_test gate ios/q6d/gate_test.c & gate=$!
native_test input ios/tests/input_batch.c & input=$!
native_test window ios/tests/window.c & window=$!
native_test gl ios/tests/gl_compat.c & gl=$!
native_test profile ios/tests/profile.c & profile=$!
native_test fetch ios/tests/metal_fetch.c & fetch=$!
status=0
for pid in "$fetch" "$inventory" "$policy" "$log" "$backend" "$jvm" "$gate" "$input" "$window" "$gl" "$profile"; do
  wait "$pid" || status=1
done
exit "$status"
