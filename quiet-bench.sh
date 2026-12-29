#!/bin/bash
# Times 4K exports, each started when other programs use under 15% of the CPU (waits up to 60 s for that).
# quiet-bench.sh <runs> <encoder>...
export LC_ALL=C
cd "$(dirname "$0")" || exit 1
busy() { awk '/^cpu /{print $2+$3+$4+$7+$8+$9}' /proc/stat; }
runs=$1; shift
for _ in $(seq "$runs"); do for e in "$@"; do
  for _ in $(seq 30); do a=$(busy); sleep 2; b=$(busy); [ $((b - a)) -lt $((2 * 15 * $(nproc))) ] && break; done
  a=$(busy); o=$(/usr/bin/time -f "%e %U %S" ./target/release/agentframes render film.json -o "out/4k-$e.mp4" --scale 2 --encoder "$e" 2>&1 >/dev/null); b=$(busy)
  echo "$o" | awk -v n="$e" -v b=$((b - a)) '{printf "%-14s %.1f s, own CPU %.0f s, other programs %.0f s\n", n, $1, $2+$3, b/100-$2-$3}'
done; done
