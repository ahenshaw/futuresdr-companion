# GNU Radio vs FutureSDR: one flowgraph, both runtimes

`fm_bench.grc` is a GNU Radio Companion 3.10 flowgraph that runs headless on
both runtimes. GNU Radio runs it through `grcc`. FutureSDR runs it through
this companion's importer, which brings it across with no placeholders and no
⚠ markers.

```
Signal Source (complex, 4 MS/s, 250 kHz) → Head (nsamples) → Throttle (rate)
  → Xlating FIR (÷10, 250 kHz) → Quadrature Demod → Low Pass (15 kHz)
  → Rational Resampler (3/25, to 48 kS/s) → Multiply Const → Null Sink
```

GNU Radio's filters are set to Kaiser windows at 80 dB, which is what
FutureSDR designs for itself, so the two do comparable DSP work. Swapping the
Null Sink for a File Sink gives about 480,000 output samples from 40 M input
on both, so neither skips work.

```
bench/bench.sh [seconds] [repeats]     # from the repository root
```

It writes `bench/results.csv`. The table below is the median of 3 runs on a
16-thread desktop (KDE neon), with GNU Radio 3.10.9.2 from Ubuntu and
FutureSDR 0.10 in release mode. "max" pushes 400 M samples with the Throttle
at 1e12. "paced" is 10 s of input at the rate shown. CPU is (user + sys) /
wall. RSS is peak resident memory.

| Case | GNU Radio MS/s | FutureSDR MS/s | GNU Radio CPU | FutureSDR CPU | GNU Radio RSS | FutureSDR RSS |
|---|---|---|---|---|---|---|
| max, all cores | 163.3 | 108.1 | 581% | 319% | 57 MB | 5.6 MB |
| max, 2 cores | 122.7 | 129.9 | 193% | 200% | 57 MB | 5.8 MB |
| max, 1 core | 77.4 | 65.4 | 100% | 100% | 57 MB | 5.7 MB |
| paced 4 MS/s | 3.9 | 4.0 | 58% | 28% | 57 MB | 5.6 MB |
| paced 16 MS/s | 15.6 | 16.0 | 141% | 96% | 57 MB | 5.6 MB |
| paced 32 MS/s | 31.3 | 32.0 | 200% | 178% | 57 MB | 5.8 MB |
| paced 48 MS/s | 46.9 | 48.0 | 246% | 218% | 57 MB | 5.5 MB |
| paced 64 MS/s | 62.5 | 64.0 | 287% | 258% | 57 MB | 5.7 MB |
| paced 96 MS/s | 93.8 | 95.8 | 372% | 328% | 57 MB | 5.6 MB |
| paced 128 MS/s | 125.0 | 100.6 | 472% | 321% | 56 MB | 5.5 MB |
| paced 160 MS/s | 156.4 | 98.5 | 560% | 319% | 57 MB | 5.6 MB |

The max rates vary by 20% or so from one session to the next on a desktop
with other work running; compare within a table, not across tables.

How to read it:

- **GNU Radio's paced rates read about 2% low only because Python takes
  ~0.2 s to start.** Its run takes 10.24 s for 10 s of input, so it keeps up
  at every rate tried. FutureSDR keeps up to 96 MS/s and tops out near
  100–110 MS/s.
- **GNU Radio is faster on many cores and on one.** Its thread-per-block
  scheduler and VOLK kernels used 5.8 cores flat out. FutureSDR, with its
  default smol scheduler, used 3.2. On two cores FutureSDR is about 6% ahead.
- **FutureSDR's memory is a tenth of GNU Radio's.** About 5.6 MB, against
  57 MB for GNU Radio, most of it the Python interpreter and its libraries.
- **When paced, FutureSDR takes less CPU than GNU Radio at every rate it
  keeps up with.** That is with the companion's own Throttle (see the main
  README). FutureSDR's stock Throttle took 600–720% here at every rate: it
  passes on the microseconds' worth of samples due at each wake-up and wakes
  on every buffer notification, so it and the blocks around it keep waking
  each other. With no DSP at all (Source → Head → Throttle → Null Sink at
  4 MS/s) the stock block takes 4.2 cores, this one 0.1, and GNU Radio's 0.3.

What it does not measure: buffer latency and jitter, which is what an
overrun ("O") or underrun ("U") really comes from. An SDR or sound card
needs its samples taken or given within its buffer's time, every time.
Average throughput only says whether there is headroom on average. Neither
runtime here had real hardware attached.
