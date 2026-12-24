#!/bin/sh
# Tests the whole cinema against made-up devices on 127.0.0.1, all parts at once. Real devices and settings stay untouched.
# Each in a network of its own, which nothing leaves, so that none of them finds the devices of another one. Needs cargo, python3, uv, openssl and unshare. The output of a part that fails is shown.
set -eu
cd "$(dirname "$0")/.."
program=$(cargo test --no-run --bin control_8k --message-format=json 2>/dev/null | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -1)
[ -n "$program" ] || { cargo test --no-run --bin control_8k; exit 1; }
uv run --script tools/mock_tv.py --help >/dev/null # fetches what it needs only once
CONTROL_8K_TV_PYTHON=$(uv python find --script tools/mock_tv.py)
export CONTROL_8K_TV_PYTHON
if [ -z "${CUT_OFF:-}" ]; then
    CUT_OFF=1 UV_OFFLINE=1 exec unshare -rn tools/test_cinema.sh
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$program" "$work/program" # it may be built anew meanwhile
program=$work/program
parts=$("$program" --ignored --list 2>/dev/null | sed -n 's/^cinema::tests::\(cinema_.*\): test$/\1/p')
for part in $parts; do
    mkdir "$work/$part"
    (XDG_CONFIG_HOME="$work/$part" CONTROL_8K_PORTS=47100 timeout 120 unshare -n sh -c 'ip link set lo up && ip link set lo multicast on && ip route add 224.0.0.0/4 dev lo && exec "$@"' sh \
        "$program" --ignored --exact --nocapture "cinema::tests::$part" >"$work/$part.log" 2>&1 && touch "$work/$part.ok" || true) &
done
wait
failed=0
for part in $parts; do
    if [ -e "$work/$part.ok" ]; then
        echo "ok      $part $(sed -n 's/.*finished in //p' "$work/$part.log")"
    else
        echo "FAILED  $part"
        grep -A8 panicked "$work/$part.log" || tail -20 "$work/$part.log"
        failed=1
    fi
done
exit $failed
