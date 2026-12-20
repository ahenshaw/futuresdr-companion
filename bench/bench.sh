#!/usr/bin/env bash
# Run fm_bench.grc on GNU Radio and on FutureSDR and compare them.
#
#   bench/bench.sh [seconds] [repeats]
#
# For each runtime:
#   max    Throttle at 1e12, so as fast as it goes, for 100 s of 4 MS/s
#          input: wall time, CPU time, peak memory, samples per second. Also
#          pinned to 1 and to 2 cores with taskset, where overruns show first.
#   paced  Throttle at a set rate for `seconds` of input: whether it kept up
#          (input rate achieved over the rate asked for) and the CPU it took.
#
# Run from the repository root. Needs GNU Radio (grcc, python3) and the
# companion built (cargo build). Results go to bench/results.csv.
set -euo pipefail

SECONDS_OF_INPUT=${1:-10}
REPEATS=${2:-3}
PACED_RATES=(4e6 16e6 32e6 48e6 64e6 96e6 128e6 160e6)
MAX_SAMPLES=400000000

ROOT=$(pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
COMPANION="$ROOT/target/release/futuresdr-companion"
[ -x "$COMPANION" ] || COMPANION="$ROOT/target/debug/futuresdr-companion"
OUT="$ROOT/bench/results.csv"
echo "runtime,mode,rate,samples,wall_s,user_s,sys_s,max_rss_kb,msps,cpu_pct" > "$OUT"

# A copy of the flowgraph with the throttle rate and sample count set.
variant() { # name rate samples
    sed -e "/^- name: rate$/,/value:/ s/^    value: .*/    value: '$2'/" \
        -e "/^- name: nsamples$/,/value:/ s/^    value: .*/    value: '$3'/" \
        -e "s/^    id: fm_bench$/    id: $1/" \
        "$ROOT/bench/fm_bench.grc" > "$WORK/$1.grc"
}

# Build both programs for one variant; prints the two commands to run.
build() { # name
    (cd "$WORK" && grcc -o "$WORK" "$WORK/$1.grc" >/dev/null)
    "$COMPANION" --build "$WORK/$1.grc" >/dev/null 2>"$WORK/$1.build.log" || {
        cat "$WORK/$1.build.log" >&2
        exit 1
    }
}

measure() { # runtime mode rate samples command...
    local runtime=$1 mode=$2 rate=$3 samples=$4
    shift 4
    for _ in $(seq "$REPEATS"); do
        /usr/bin/time -f "%e %U %S %M" -o "$WORK/time" "$@" >/dev/null 2>&1
        read -r wall user sys rss < "$WORK/time"
        local msps cpu
        msps=$(python3 -c "print(f'{$samples / $wall / 1e6:.2f}')")
        cpu=$(python3 -c "print(f'{($user + $sys) / $wall * 100:.0f}')")
        echo "$runtime,$mode,$rate,$samples,$wall,$user,$sys,$rss,$msps,$cpu" | tee -a "$OUT"
    done
}

run_variant() { # name mode rate samples [taskset prefix...]
    local name=$1 mode=$2 rate=$3 samples=$4
    shift 4
    variant "$name" "$rate" "$samples"
    build "$name"
    measure gnuradio "$mode" "$rate" "$samples" "$@" python3 -u "$WORK/$name.py"
    measure futuresdr "$mode" "$rate" "$samples" "$@" "$ROOT/flowgraphs/target/release/$name"
}

run_variant fm_bench_max max 1e12 "$MAX_SAMPLES"
run_variant fm_bench_max max_2cores 1e12 "$MAX_SAMPLES" taskset -c 0,1
run_variant fm_bench_max max_1core 1e12 "$MAX_SAMPLES" taskset -c 0
for rate in "${PACED_RATES[@]}"; do
    samples=$(python3 -c "print(int($rate * $SECONDS_OF_INPUT))")
    tag=$(python3 -c "print(int($rate / 1e6))")
    run_variant "fm_bench_paced_$tag" paced "$rate" "$samples"
done
echo "results: $OUT"
