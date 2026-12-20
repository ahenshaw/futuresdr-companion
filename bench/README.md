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
| max, all cores | 206.2 | 115.9 | 642% | 358% | 55 MB | 5.4 MB |
| max, 2 cores | 133.8 | 147.6 | 194% | 199% | 56 MB | 5.6 MB |
| max, 1 core | 95.2 | 66.2 | 100% | 100% | 56 MB | 5.5 MB |
| paced 4 MS/s | 3.9 | 4.0 | 56% | 606% | 55 MB | 5.4 MB |
| paced 16 MS/s | 15.7 | 16.0 | 153% | 670% | 55 MB | 5.5 MB |
| paced 32 MS/s | 31.3 | 32.0 | 188% | 708% | 55 MB | 5.5 MB |
| paced 48 MS/s | 47.1 | 48.0 | 198% | 723% | 55 MB | 5.4 MB |
| paced 64 MS/s | 62.8 | 64.0 | 231% | 696% | 55 MB | 5.5 MB |
| paced 96 MS/s | 94.1 | 96.0 | 297% | 390% | 55 MB | 5.4 MB |
| paced 128 MS/s | 125.5 | 117.5 | 388% | 360% | 55 MB | 5.4 MB |
| paced 160 MS/s | 156.9 | 117.5 | 481% | 361% | 55 MB | 5.4 MB |

How to read it:

- **GNU Radio's paced rates read about 2% low only because Python takes
  ~0.2 s to start.** Its run takes 10.2 s for 10 s of input, so it keeps up
  at every rate tried. FutureSDR keeps up to 96 MS/s and tops out near
  117 MS/s.
- **GNU Radio is faster on many cores and on one.** Its thread-per-block
  scheduler and VOLK kernels used 6.4 cores flat out. FutureSDR, with its
  default smol scheduler, used 3.6. On two cores FutureSDR is about 10% ahead.
- **FutureSDR's memory is a tenth of GNU Radio's.** About 5.5 MB, against
  55 MB for GNU Radio, most of it the Python interpreter and its libraries.
- **FutureSDR's paced CPU is its Throttle, not its DSP.** Source → Head →
  Throttle → Null Sink at 4 MS/s, with no processing at all, takes 4.2 cores
  on FutureSDR and 0.3 on GNU Radio. The Throttle passes on only the
  microseconds' worth of samples due at each wake-up, and it wakes on every
  buffer notification, so it and the blocks upstream keep waking each other.
  A real SDR source delivers samples in chunks, so this column says little
  about a hardware-paced FutureSDR flowgraph. It is the one number here not
  to generalize.

What it does not measure: buffer latency and jitter, which is what an
overrun ("O") or underrun ("U") really comes from. An SDR or sound card
needs its samples taken or given within its buffer's time, every time.
Average throughput only says whether there is headroom on average. Neither
runtime here had real hardware attached.
