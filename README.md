# FutureSDR Companion

A flowgraph editor for [FutureSDR](https://www.futuresdr.org/), built on
[nodez](https://github.com/ahenshaw/nodez). Draw a graph of blocks, and it
writes the Rust program, builds it with cargo, and runs it.

```
cargo run --release
```

The window opens on a small graph: a 440 Hz tone, throttled, scaled and sent
to the sound card. The right-hand panel shows the generated `src/main.rs` and
`Cargo.toml` as you edit. **Run** writes the project, builds it and starts
the program. **Stop** ends either the build or the program. The keys are
GNU Radio Companion's: F5 builds, F6 runs, F7 stops. The side panels fold away with the
arrows in their corners, and the output panel opens again by itself when a
build starts. Closing the editor stops a program it started. The window's size and which
panels are folded, and whether the data-type legend (the Legend checkbox) is
shown, are kept in `~/.config/futuresdr-companion/window.json`,
and a graph opens framed to fit the window. A Variable or control that feeds
several blocks has its wires drawn as short stubs labelled with its name; one
that feeds a single block keeps a plain wire. Hover either
block to see its wires whole, or untick Stubs in the toolbar to see them all.

## How it works

- **Each block becomes one `let`.** The variable is named after the node's
  title, so double-click a header to rename it. Each wire becomes one line of
  `connect!`. Stream wires are `>` and message wires are `|`.
- **Sample types are inferred.** Generic blocks like Head, Throttle, File Sink
  and the filters take their sample type from whatever they are wired to. A
  wire that joins a `Complex32` stream to an `f32` stream is reported. Sources
  that cannot infer a type have a Type dropdown.
- **Variables are wired in.** A Variable node becomes a `let samp_rate: f64`.
  Wire it into any numeric parameter to share it, and the generator adds the
  `as f32` / `as u32` casts.
- **The Options node** sets the project's name, the output directory and
  whether to build in release mode. Projects are written to
  `<directory>/<name>/`. They all share `<directory>/target`, so FutureSDR is
  compiled once, not once per graph.
- **Cargo features follow the blocks.** An Audio Sink adds `audio`, and an
  SDR Source with the HackRF driver adds `seify` and `hackrf`.
- **Problems are checked before cargo sees the program.** These are listed
  above the code: an unwired stream port (FutureSDR refuses to start with
  one), a type that cannot be inferred, or a loop.

The generated project carries a `rust-toolchain.toml` that asks for nightly,
because FutureSDR 0.10 uses unstable features.

## Blocks

| Category | Blocks |
|---|---|
| Program | Options, Variable, Note |
| Sources | Signal Source, Null Source, File Source, SDR Source (Seify), Audio Source |
| Flow | Throttle, Head, Delay |
| Math | Combine, Multiply Const, Complex to Real, Quadrature Demod, Apply (any Rust expression) |
| Filters | Low Pass Filter, FIR Filter, Rational Resampler, Xlating FIR, FFT |
| Sinks | Audio Sink, SDR Sink (Seify), File Sink, Null Sink, Tag Debug |
| GUI | Time Sink, Frequency Sink, Waterfall Sink, Constellation Sink, Number Sink, Range, Chooser, Check Box |
| Messages | Message Source, Message Sink |
| Import | GNU Radio Block (a placeholder; see below) |

## GUI sinks

The GUI blocks are displays like GNU Radio's Qt GUI sinks, drawn with egui.
They come from the [`fsdr-egui`](fsdr-egui) crate in this repository. A graph
with any of them generates a program that runs the flowgraph in the
background and opens a window with one panel per display. Closing the window
stops the flowgraph. If the flowgraph finishes on its own, the window stays
open with the last frames, as in GRC.

Each sink takes one frame of samples per refresh (20 per second) and drops
the rest, so a display costs little even on a fast stream. The frequency and
waterfall sinks show full scale at 0 dB. For real input they show 0 to
Nyquist, and for complex input the whole band around the center frequency.

### Controls

GRC's QT GUI controls appear across the top of the window:

- **Range** is a slider from Min to Max. A Step of 0 lets it move freely.
- **Chooser** picks one of several labelled values. Options are written
  `label=value, label=value`; a bare label is numbered from 0. Up to six
  options show as a row of buttons, and more as a dropdown.
- **Check Box** gives one value when checked and another when not (1 and 0
  by default).

Every control has the same two outputs:

- **`out`, a message output.** It sends the value as `Pmt::F64` at the start
  and whenever it changes. Wire it to a block's message input, such as the
  SDR source's `freq` or `gain`. This is how FutureSDR changes a running
  block.
- **`value`, a live number.** Wire it into a number parameter like a
  Variable. Multiply Const's constant and Quadrature Demod's gain are read
  per sample, so they follow the control as it changes. Most other
  parameters are read once, when the block is made, so there the control
  only sets the starting value, and the editor says so. An Apply expression
  can read a control directly: a control named `gain` is `gain_value.get()`.

```
futuresdr-companion --run @gui    # every display and every control, on two tones
```

The generated `Cargo.toml` finds `fsdr-egui` by path, at the place this
repository was when the editor was built.

## Throttle

The Throttle block is not FutureSDR's own. It comes from the
[`fsdr-blocks`](fsdr-blocks) crate in this repository, which the generated
`Cargo.toml` also finds by path. FutureSDR's Throttle passes on whatever is
due each time it is woken. On a fast chain that is a few samples at a time,
and the wakeups never stop. This one releases 10 ms of samples at a time and
sleeps on a timer in between. Pacing 4 MS/s through a null sink took 4.2
cores with the stock block, and takes 0.1 with this one. GNU Radio's
throttle takes 0.3.

## Adding a block

Every block is described once, as data, in [`src/blocks.rs`](src/blocks.rs):
its ports, its parameters, and its constructor as a template. Adding a block
means adding one entry, for example:

```rust
block("throttle", "Throttle", "Flow")
    .doc("Holds a stream to real time.", "rate, realtime, pace")
    .input("input", T)
    .output("output", T)
    .float("rate", "Sample Rate", "f64", 48000.0)
    .uses(&["fsdr_blocks::Throttle"])
    .code("Throttle::<$T>::new($rate)"),
```

`$rate` is replaced by the parameter, written as Rust (a literal, or the
Variable wired into it). `$T` is replaced by the inferred sample type.

## From the command line

```
futuresdr-companion --load graph.json      # open the editor on a graph
futuresdr-companion graph.json             # the same
futuresdr-companion --print [graph.json]   # print the program
futuresdr-companion --build [graph.json]   # write and build it
futuresdr-companion --run   [graph.json]   # write, build and run it
futuresdr-companion flowgraph.grc          # import a GNU Radio Companion file
```

In place of a file, `@tone` is the graph the editor opens with, `@gui` shows
every GUI display, and `@every` uses every block. Save writes back to the
file a graph was loaded from; a built-in is saved to a file named after it
(`@gui` to `gui.json`), since `@gui` itself always opens the original. `--build @every` checks every block's
constructor against the real FutureSDR crate in one go.

## Importing GNU Radio Companion flowgraphs

A `.grc` file can go wherever a graph can: `futuresdr-companion fm.grc`
opens it in the editor, and `--print`, `--build` and `--run` take one too.
Both GNU Radio 3.7's XML and the YAML of 3.8 and later are read. Save writes
`fm.json` beside it and leaves the `.grc` alone.

Each block becomes the FutureSDR block that does the same job, in GRC's
place on the canvas, spaced out where the taller nodes would overlap:

- **Variables and GUI controls carry over.** A QT GUI Range or WX slider
  becomes a Range, a chooser a Chooser, a check box a Check Box. A
  parameter that names one of them is wired to it.
- **GRC's Python is worked out where it can be.** `samp_rate / 2` becomes
  its value, with Python 2's integer division for 3.7 files. Literals,
  arithmetic, the flowgraph's variables and the `math` functions are
  understood. Firdes calls, strings and lists are not.
- **Virtual sinks and sources become plain wires.** A disabled block is
  muted.

What does not carry over is written in a comment under the node, as GRC
draws a block's comment:

- **⚠ lines, in amber, are something lost or changed.** For example, an
  expression that followed a slider and is now a fixed number, a waveform
  FutureSDR does not make, or a setting it has no place for. Each node with
  one is listed among the problems.
- **Plain lines are notes.** For example, a value worked out from
  `samp_rate / lpf_decim`, or a filter window that differs.
- **Placeholders.** A block with no FutureSDR equivalent becomes a **GNU
  Radio Block** placeholder. It keeps the block's wires, its key and its
  settings, so it can be replaced by hand. The program is built without it,
  and it stays among the problems until it is replaced or deleted.

Right-click a node and choose **Comment…** to edit or clear its comment
(Ctrl+Enter or a click elsewhere finishes), or double-click the comment.
Clearing the ⚠ lines takes the node off the problem list.

## Working on nodez alongside

nodez comes from its GitHub repository. To build against a local checkout
instead, so changes to it show up here before they are pushed, put nodez
beside this repository and add a `.cargo/config.toml` (it is gitignored):

```toml
[patch."https://github.com/ahenshaw/nodez"]
nodez = { path = "../nodez/nodez" }
```
