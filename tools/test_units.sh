#!/bin/sh
# The tests that need no device, in two parts side by side.
#
# They run without a network and without a display: whatever is started here by mistake reaches neither the devices at home nor the screen.
# The program is the one cargo names. Never take the newest file in target/debug/deps: when the tests do not compile, that is the app itself.
set -eu
cd "$(dirname "$0")/.."

out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
cargo test --offline --no-run --bin control_8k --message-format=json-render-diagnostics > "$out/built"
tests=$(python3 -c '
import json, sys
for line in open(sys.argv[1]):
    j = json.loads(line)
    if j.get("reason") == "compiler-artifact" and j["profile"]["test"] and "bin" in j["target"]["kind"]:
        print(j["executable"])
' "$out/built")
[ -x "$tests" ] || { echo "cargo names no test program" >&2; exit 1; }

part() {
    env -u DISPLAY -u WAYLAND_DISPLAY -u XDG_CONFIG_HOME unshare --map-root-user --net sh -c 'ip link set lo up && exec "$@"' - timeout 170 "$tests" "$@"
}
part app:: > "$out/window" 2>&1 & window=$!
part --skip app:: > "$out/rest" 2>&1 & rest=$!
failed=0
wait $window || failed=1
wait $rest || failed=1
for log in "$out/window" "$out/rest"; do
    [ $failed = 0 ] || grep -E 'FAILED|panicked' -A 6 "$log" || true
    grep 'test result' "$log" || { echo "no result:" >&2; tail -5 "$log" >&2; failed=1; }
done
exit $failed
