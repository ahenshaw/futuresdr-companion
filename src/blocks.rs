//! The FutureSDR blocks the editor offers, as data.
//!
//! One [`BlockDef`] says everything about a block: its ports, its parameters,
//! the Rust that constructs it, and what that Rust needs (imports, cargo
//! features). The node templates in the editor's palette are built from this
//! table, and so is the generated program, so a block is described once.
//!
//! The constructor is a template: `$name` is replaced by the parameter of that
//! name, written as Rust, and `$T` / `$U` by the block's item types once they
//! are known. Every constructor here was checked by building what it emits
//! against FutureSDR 0.10.

use nodez::{
    DataTypeBuilder, NodeLibrary, NodeTemplate, ParamSpec, SocketShape, SocketSpec, Value, Widget,
};

/// The sample types a stream can carry.
pub const ITEM_TYPES: &[&str] = &["Complex32", "f32", "u8", "i16"];

/// The item type of a stream port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// A fixed sample type, one of [`ITEM_TYPES`].
    Fixed(&'static str),
    /// One of the block's type variables, `"T"` or `"U"`: worked out from the
    /// wires, or set with the block's type parameter of the same name.
    Var(&'static str),
}

pub const C32: Item = Item::Fixed("Complex32");
pub const F32: Item = Item::Fixed("f32");
pub const T: Item = Item::Var("T");
pub const U: Item = Item::Var("U");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortKind {
    Stream(Item),
    Message,
}

#[derive(Clone, Debug)]
pub struct Port {
    /// FutureSDR's own name for the port, which `connect!` is told.
    pub name: &'static str,
    pub kind: PortKind,
}

#[derive(Clone, Debug)]
pub enum ParamKind {
    /// A number, written as a Rust literal of `rust` type. Drawn as an input
    /// socket so a Variable can drive it.
    /// With `optional`, the Rust is an `Option`, and 0 means `None`.
    ///
    /// With `live`, the block reads the value per sample, so a Range wired in
    /// is followed as it moves; otherwise it is read once, when the block is
    /// made.
    Number { rust: &'static str, min: f64, max: f64, optional: bool, live: bool },
    /// A string literal.
    Text,
    /// Rust source, pasted in as written.
    Code,
    /// Several lines of text, for a node that only shows it.
    LongText,
    Bool,
    /// A dropdown of (label, Rust) pairs: the label is shown and saved, the
    /// Rust is emitted.
    Choice(&'static [(&'static str, &'static str)]),
    /// An SDR driver from [`DRIVERS`]. Emitted as the Seify args string,
    /// together with the block's `args` parameter, and it adds the driver's
    /// cargo feature.
    Driver,
    /// A chooser's options, written `label=value, label=value`. A bare label
    /// is numbered from 0; a bare number is its own label.
    Options,
    /// Pins a type variable to one of [`ITEM_TYPES`]. With `auto`, the first
    /// choice is "auto" and leaves the variable to the wires.
    Type { var: &'static str, auto: bool },
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: ParamKind,
    pub default: Value,
    /// What the parameter is for, shown on hover.
    pub help: &'static str,
}

impl Param {
    pub fn is_number(&self) -> bool {
        matches!(self.kind, ParamKind::Number { .. })
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlockDef {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub params: Vec<Param>,
    /// `use` lines the constructor needs, without `use` and `;`.
    pub uses: Vec<&'static str>,
    /// Cargo features of `futuresdr` the block needs.
    pub features: Vec<&'static str>,
    /// The constructor, as a template. Empty for nodes that are not blocks.
    pub code: &'static str,
    /// Draws in the program's window: the program gets a `gui` to hand it,
    /// and runs with `fsdr_egui::run`.
    pub gui: bool,
    /// A Float output carrying the node's value, as a Variable or a Range
    /// has, under this socket name.
    pub value_output: Option<&'static str>,
    /// A control in the program's window: its live value is `<name>_value`.
    pub control: bool,
    /// Stands in for a GNU Radio block that has no FutureSDR one: its inputs
    /// and outputs take any number of wires, to keep the ones it had.
    pub placeholder: bool,
}

impl BlockDef {
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.name == name)
    }

    pub fn port(&self, name: &str) -> Option<&Port> {
        self.inputs
            .iter()
            .chain(&self.outputs)
            .find(|p| p.name == name)
    }

    /// Whether this is a FutureSDR block, rather than a node that only
    /// configures the program.
    pub fn is_block(&self) -> bool {
        !self.code.is_empty()
    }
}

// ------------------------------------------------------------------ builder

fn block(id: &'static str, label: &'static str, category: &'static str) -> BlockDef {
    BlockDef {
        id,
        label,
        category,
        ..BlockDef::default()
    }
}

impl BlockDef {
    fn doc(mut self, description: &'static str, keywords: &'static str) -> Self {
        self.description = description;
        self.keywords = keywords;
        self
    }
    fn input(mut self, name: &'static str, item: Item) -> Self {
        self.inputs.push(Port { name, kind: PortKind::Stream(item) });
        self
    }
    fn output(mut self, name: &'static str, item: Item) -> Self {
        self.outputs.push(Port { name, kind: PortKind::Stream(item) });
        self
    }
    fn msg_in(mut self, name: &'static str) -> Self {
        self.inputs.push(Port { name, kind: PortKind::Message });
        self
    }
    fn msg_out(mut self, name: &'static str) -> Self {
        self.outputs.push(Port { name, kind: PortKind::Message });
        self
    }
    fn with_param(mut self, name: &'static str, label: &'static str, kind: ParamKind, default: Value) -> Self {
        self.params.push(Param { name, label, kind, default, help: "" });
        self
    }
    /// Says what the last parameter is for, shown on hover.
    fn help(mut self, help: &'static str) -> Self {
        if let Some(param) = self.params.last_mut() {
            param.help = help;
        }
        self
    }
    /// A floating-point parameter of Rust type `rust`.
    fn float(self, name: &'static str, label: &'static str, rust: &'static str, default: f64) -> Self {
        let kind = ParamKind::Number { rust, min: f64::MIN, max: f64::MAX, optional: false, live: false };
        self.with_param(name, label, kind, Value::Float(default))
    }
    /// An integer parameter of Rust type `rust`.
    fn int(self, name: &'static str, label: &'static str, rust: &'static str, default: i64, min: i64, max: i64) -> Self {
        let kind = ParamKind::Number { rust, min: min as f64, max: max as f64, optional: false, live: false };
        self.with_param(name, label, kind, Value::Int(default))
    }
    fn text(self, name: &'static str, label: &'static str, default: &str) -> Self {
        self.with_param(name, label, ParamKind::Text, Value::Text(default.into()))
    }
    fn long_text(self, name: &'static str, label: &'static str, default: &str) -> Self {
        self.with_param(name, label, ParamKind::LongText, Value::Text(default.into()))
    }
    fn code_param(self, name: &'static str, label: &'static str, default: &str) -> Self {
        self.with_param(name, label, ParamKind::Code, Value::Text(default.into()))
    }
    fn flag(self, name: &'static str, label: &'static str, default: bool) -> Self {
        self.with_param(name, label, ParamKind::Bool, Value::Bool(default))
    }
    fn choice(self, name: &'static str, label: &'static str, options: &'static [(&'static str, &'static str)]) -> Self {
        let first = Value::Choice(options[0].0.into());
        self.with_param(name, label, ParamKind::Choice(options), first)
    }
    /// A dropdown that pins the type variable `var`.
    fn item_type(self, var: &'static str, label: &'static str, auto: bool, default: &str) -> Self {
        self.with_param(var, label, ParamKind::Type { var, auto }, Value::Choice(default.into()))
    }
    fn uses(mut self, uses: &[&'static str]) -> Self {
        self.uses.extend_from_slice(uses);
        self
    }
    fn features(mut self, features: &[&'static str]) -> Self {
        self.features.extend_from_slice(features);
        self
    }
    /// A display from `fsdr-egui`.
    /// Mark the last parameter as one the block reads per sample.
    fn live(mut self) -> Self {
        if let Some(Param { kind: ParamKind::Number { live, .. }, .. }) = self.params.last_mut() {
            *live = true;
        }
        self
    }
    fn value_output(mut self, socket: &'static str) -> Self {
        self.value_output = Some(socket);
        self
    }
    /// A control from `fsdr-egui`: a message output and a live value.
    fn control(mut self) -> Self {
        self.control = true;
        self.msg_out("out").value_output("value").gui("fsdr_egui::Control")
    }
    fn gui(mut self, name: &'static str) -> Self {
        self.gui = true;
        self.uses.push(name);
        self
    }
    fn code(mut self, code: &'static str) -> Self {
        self.code = code;
        self
    }
}

/// The SDR drivers Seify can be built with, as (label, cargo feature, `driver=`).
pub const DRIVERS: &[(&str, &str, &str)] = &[
    ("RTL-SDR", "rtlsdr", "rtlsdr"),
    ("HackRF", "hackrf", "hackrf"),
    ("SoapySDR", "soapy", "soapy"),
    ("Pluto", "pluto", "pluto"),
    ("bladeRF 1", "bladerf1", "bladerf1"),
    ("HydraSDR", "hydrasdr", "hydrasdr"),
    ("Aaronia HTTP", "aaronia_http", "aaronia_http"),
    ("Dummy", "seify_dummy", "dummy"),
];


// -------------------------------------------------------------------- table

/// Every node kind, in palette order.
pub fn all() -> Vec<BlockDef> {
    vec![
        // ---------------------------------------------------------- program
        block("options", "Options", "Program")
            .doc(
                "Names the generated project and where it is written. One per graph.",
                "project, settings, name, output",
            )
            .text("name", "Project", "flowgraph")
            .help("The generated crate's name, which is also the program's.")
            .text("out_dir", "Directory", "flowgraphs")
            .help(
                "Where the crate is written, relative to where the editor was started. \
                 Projects here share one target directory, so FutureSDR compiles once.",
            )
            .flag("release", "Release Build", true)
            .help("Build with optimizations. Slower to compile, and much faster to run."),
        block("variable", "Variable", "Program")
            .doc(
                "A `let` the program declares once and blocks share by wire.",
                "samp_rate, constant, binding",
            )
            .text("name", "Name", "samp_rate")
            .help("The variable's name in the generated Rust.")
            .float("value", "Value", "f64", 48000.0)
            .value_output("out"),
        block("note", "Note", "Program")
            .doc("Text on the canvas, for whoever reads the graph. Not part of the program.", "comment, text, label, remark")
            .long_text("text", "Text", ""),
        // ----------------------------------------------------------- source
        block("signal_source", "Signal Source", "Sources")
            .doc("A tone, from SignalSourceBuilder.", "tone, oscillator, nco, sine, cosine")
            .output("output", T)
            .item_type("T", "Type", false, "f32")
            .choice("waveform", "Waveform", &[("Sine", "sin"), ("Cosine", "cos"), ("Square", "square")])
            .float("frequency", "Frequency", "f32", 440.0)
            .float("sample_rate", "Sample Rate", "f32", 48000.0)
            .float("amplitude", "Amplitude", "f32", 0.5)
            .float("phase", "Phase", "f32", 0.0)
            .uses(&["futuresdr::blocks::SignalSourceBuilder"])
            .code("SignalSourceBuilder::<$T>::$waveform($frequency, $sample_rate, $amplitude, $phase)"),
        block("null_source", "Null Source", "Sources")
            .doc("An endless stream of zeros.", "zero, empty")
            .output("output", T)
            .item_type("T", "Type", false, "f32")
            .uses(&["futuresdr::blocks::NullSource"])
            .code("NullSource::<$T>::new()"),
        block("file_source", "File Source", "Sources")
            .doc("Raw samples read from a file.", "read, playback, capture, iq")
            .output("output", T)
            .item_type("T", "Type", false, "Complex32")
            .text("path", "File", "input.cf32")
            .flag("repeat", "Repeat", false)
            .uses(&["futuresdr::blocks::FileSource"])
            .code("FileSource::<$T>::new($path, $repeat)"),
        block("seify_source", "SDR Source", "Sources")
            .doc(
                "Receives from an SDR through Seify. The driver decides the cargo feature.",
                "rtlsdr, hackrf, soapy, receive, rx, radio",
            )
            .msg_in("freq")
            .msg_in("gain")
            .msg_in("sample_rate")
            .output("outputs[0]", C32)
            .with_param("driver", "Driver", ParamKind::Driver, Value::Choice(DRIVERS[0].0.into()))
            .text("args", "Extra Args", "")
            .float("frequency", "Frequency", "f64", 100e6)
            .float("rate", "Sample Rate", "f64", 2e6)
            .float("rf_gain", "Gain", "f64", 30.0)
            .uses(&["futuresdr::blocks::seify::Builder as SeifyBuilder"])
            .features(&["seify"])
            .code(
                "SeifyBuilder::new($driver)?\n        .frequency($frequency)\n        \
                 .sample_rate($rate)\n        .gain($rf_gain)\n        .build_source()?",
            ),
        block("audio_source", "Audio Source", "Sources")
            .doc("Records from the default sound card.", "microphone, sound, record")
            .output("output", F32)
            .int("sample_rate", "Sample Rate", "u32", 48000, 1, 1_000_000)
            .int("channels", "Channels", "u16", 1, 1, 8)
            .uses(&["futuresdr::blocks::audio::AudioSource"])
            .features(&["audio"])
            .code("AudioSource::new($sample_rate, $channels)?"),
        // ------------------------------------------------------------- flow
        block("throttle", "Throttle", "Flow")
            .doc("Holds a stream to real time. One per chain, and none with hardware.", "rate, realtime, pace")
            .input("input", T)
            .output("output", T)
            .float("rate", "Sample Rate", "f64", 48000.0)
            .uses(&["futuresdr::blocks::Throttle"])
            .code("Throttle::<$T>::new($rate)"),
        block("head", "Head", "Flow")
            .doc("Passes a fixed number of samples, then ends the flowgraph.", "limit, count, stop")
            .input("input", T)
            .output("output", T)
            .int("n_items", "Items", "u64", 1_000_000, 1, i64::MAX)
            .uses(&["futuresdr::blocks::Head"])
            .code("Head::<$T>::new($n_items)"),
        block("delay", "Delay", "Flow")
            .doc("Delays a stream by a number of samples; negative skips them.", "shift, offset, latency")
            .input("input", T)
            .output("output", T)
            .msg_in("new_value")
            .int("n", "Samples", "isize", 0, -1_000_000_000, 1_000_000_000)
            .uses(&["futuresdr::blocks::Delay"])
            .code("Delay::<$T>::new($n)"),
        // ------------------------------------------------------------- math
        block("combine", "Combine", "Math")
            .doc("Two streams into one, sample by sample.", "add, multiply, mix, sum, subtract")
            .input("in0", T)
            .input("in1", T)
            .output("output", T)
            .choice("op", "Operation", &[("Add", "+"), ("Subtract", "-"), ("Multiply", "*")])
            .uses(&["futuresdr::blocks::Combine"])
            .code("Combine::new(|a: &$T, b: &$T| *a $op *b)"),
        block("multiply_const", "Multiply Const", "Math")
            .doc("Scales every sample by a constant.", "gain, scale, attenuate")
            .input("input", T)
            .output("output", T)
            .float("k", "Constant", "f32", 1.0)
            .live()
            .uses(&["futuresdr::blocks::Apply"])
            .code("Apply::<_, $T, $T>::new(move |x: &$T| {\n        let k: f32 = $k;\n        *x * k\n    })"),
        block("complex_to_real", "Complex to Real", "Math")
            .doc("One real number from each complex sample.", "magnitude, abs, phase, arg, real, imag")
            .input("input", C32)
            .output("output", F32)
            .choice(
                "part",
                "Part",
                &[("Magnitude", "x.norm()"), ("Magnitude²", "x.norm_sqr()"), ("Phase", "x.arg()"), ("Real", "x.re"), ("Imag", "x.im")],
            )
            .uses(&["futuresdr::blocks::Apply", "futuresdr::num_complex::Complex32"])
            .code("Apply::<_, Complex32, f32>::new(|x: &Complex32| $part)"),
        block("quad_demod", "Quadrature Demod", "Math")
            .doc("FM demodulation: the phase step between successive samples, times a gain.", "fm, demodulate, discriminator")
            .input("input", C32)
            .output("output", F32)
            .float("gain", "Gain", "f32", 1.0)
            .live()
            .uses(&["futuresdr::blocks::Apply", "futuresdr::num_complex::Complex32"])
            .code(
                "{\n        let mut last = Complex32::new(1.0, 0.0);\n        \
                 Apply::<_, Complex32, f32>::new(move |x: &Complex32| {\n            \
                 let step = (*x * last.conj()).arg();\n            last = *x;\n            \
                 let gain: f32 = $gain;\n            step * gain\n        })\n    }",
            ),
        block("apply", "Apply", "Math")
            .doc("Any Rust expression of `x`, the incoming sample, giving the outgoing one.", "map, closure, function, custom")
            .input("input", T)
            .output("output", U)
            .item_type("U", "Output Type", false, "f32")
            .code_param("expr", "x \u{2192}", "x")
            .uses(&["futuresdr::blocks::Apply"])
            .code("Apply::<_, $T, $U>::new(move |x: &$T| -> $U { let x = *x; $expr })"),
        // ---------------------------------------------------------- filters
        block("low_pass", "Low Pass Filter", "Filters")
            .doc("A Kaiser-window low pass FIR, optionally decimating.", "lpf, fir, filter, decimate")
            .input("input", T)
            .output("output", T)
            .float("cutoff", "Cutoff", "f64", 4000.0)
            .float("transition", "Transition", "f64", 1000.0)
            .float("sample_rate", "Sample Rate", "f64", 48000.0)
            .int("decimation", "Decimation", "usize", 1, 1, 1 << 20)
            .uses(&["futuresdr::blocks::FirBuilder", "futuresdr::futuredsp::firdes"])
            .code(
                "FirBuilder::decimating_with_taps::<$T, $T, _>(\n        $decimation,\n        \
                 firdes::kaiser::lowpass::<f32>($cutoff / $sample_rate, $transition / $sample_rate, 0.0001),\n    )",
            ),
        block("fir", "FIR Filter", "Filters")
            .doc("An FIR filter with taps written as a Rust expression.", "taps, filter, convolve")
            .input("input", T)
            .output("output", T)
            .code_param("taps", "Taps", "vec![0.25, 0.5, 0.25]")
            .uses(&["futuresdr::blocks::FirBuilder"])
            .code("FirBuilder::fir::<$T, $T, Vec<f32>>($taps)"),
        block("resampler", "Rational Resampler", "Filters")
            .doc("Changes the sample rate by interpolation / decimation.", "interpolate, decimate, rate, polyphase")
            .input("input", T)
            .output("output", T)
            .int("interp", "Interpolation", "usize", 1, 1, 1 << 20)
            .int("decim", "Decimation", "usize", 1, 1, 1 << 20)
            .uses(&["futuresdr::blocks::FirBuilder"])
            .code("FirBuilder::resampling::<$T, $T>($interp, $decim)"),
        block("xlating_fir", "Xlating FIR", "Filters")
            .doc("Shifts a channel to baseband, low-pass filters and decimates it.", "tune, channel, frequency shift, ddc")
            .input("input", C32)
            .output("output", C32)
            .int("decimation", "Decimation", "usize", 10, 1, 1 << 20)
            .float("offset", "Offset", "f32", 0.0)
            .float("sample_rate", "Sample Rate", "f32", 2e6)
            .uses(&["futuresdr::blocks::XlatingFir"])
            .code("XlatingFir::new($decimation, $offset, $sample_rate)"),
        block("fft", "FFT", "Filters")
            .doc("A forward FFT over successive blocks of samples.", "spectrum, fourier, frequency")
            .input("input", C32)
            .output("output", C32)
            .msg_in("fft_size")
            .int("len", "Length", "usize", 1024, 2, 1 << 24)
            .uses(&["futuresdr::blocks::Fft"])
            .code("Fft::new($len)"),
        // ------------------------------------------------------------ sinks
        block("audio_sink", "Audio Sink", "Sinks")
            .doc("Plays f32 samples on the default sound card.", "speaker, sound, listen")
            .input("input", F32)
            .int("sample_rate", "Sample Rate", "u32", 48000, 1, 1_000_000)
            .int("channels", "Channels", "u16", 1, 1, 8)
            .uses(&["futuresdr::blocks::audio::AudioSink"])
            .features(&["audio"])
            .code("AudioSink::new($sample_rate, $channels)?"),
        block("seify_sink", "SDR Sink", "Sinks")
            .doc("Transmits through an SDR with Seify.", "hackrf, pluto, transmit, tx, radio")
            .input("inputs[0]", C32)
            .msg_in("freq")
            .msg_in("gain")
            .msg_in("sample_rate")
            .with_param("driver", "Driver", ParamKind::Driver, Value::Choice(DRIVERS[0].0.into()))
            .text("args", "Extra Args", "")
            .float("frequency", "Frequency", "f64", 100e6)
            .float("rate", "Sample Rate", "f64", 2e6)
            .float("rf_gain", "Gain", "f64", 0.0)
            .uses(&["futuresdr::blocks::seify::Builder as SeifyBuilder"])
            .features(&["seify"])
            .code(
                "SeifyBuilder::new($driver)?\n        .frequency($frequency)\n        \
                 .sample_rate($rate)\n        .gain($rf_gain)\n        .build_sink()?",
            ),
        block("file_sink", "File Sink", "Sinks")
            .doc("Writes raw samples to a file.", "write, capture, record, iq")
            .input("input", T)
            .text("path", "File", "output.bin")
            .uses(&["futuresdr::blocks::FileSink"])
            .code("FileSink::<$T>::new($path)"),
        block("null_sink", "Null Sink", "Sinks")
            .doc("Discards a stream.", "discard, terminate, drop")
            .input("input", T)
            .uses(&["futuresdr::blocks::NullSink"])
            .code("NullSink::<$T>::new()"),
        block("tag_debug", "Tag Debug", "Sinks")
            .doc("Prints the tags on a stream, and drops the samples.", "tags, print, debug, inspect")
            .input("input", T)
            .text("name", "Name", "tags")
            .uses(&["futuresdr::blocks::TagDebug"])
            .code("TagDebug::<$T>::new($name)"),
        // -------------------------------------------------------------- gui
        block("time_sink", "Time Sink", "GUI")
            .doc("Samples against time, in the program's window.", "scope, oscilloscope, plot, qt, display")
            .input("input", T)
            .text("title", "Title", "Time")
            .int("points", "Points", "usize", 1024, 2, 1 << 20)
            .float("sample_rate", "Sample Rate", "f64", 48000.0)
            .gui("fsdr_egui::TimeSink")
            .code("TimeSink::<$T>::new(&gui, $title, $points, $sample_rate)"),
        block("freq_sink", "Frequency Sink", "GUI")
            .doc("A spectrum, averaged, in the program's window.", "fft, spectrum, psd, plot, qt, display")
            .input("input", T)
            .text("title", "Title", "Spectrum")
            .int("fft_size", "FFT Size", "usize", 1024, 2, 1 << 20)
            .float("center", "Center Freq", "f64", 0.0)
            .float("sample_rate", "Sample Rate", "f64", 48000.0)
            .float("average", "Average (1 = off)", "f32", 0.2)
            .gui("fsdr_egui::FreqSink")
            .code("FreqSink::<$T>::new(&gui, $title, $fft_size, $center, $sample_rate, $average)"),
        block("waterfall_sink", "Waterfall Sink", "GUI")
            .doc("A spectrum over time, in the program's window.", "spectrogram, fft, plot, qt, display")
            .input("input", T)
            .text("title", "Title", "Waterfall")
            .int("fft_size", "FFT Size", "usize", 1024, 2, 1 << 20)
            .float("center", "Center Freq", "f64", 0.0)
            .float("sample_rate", "Sample Rate", "f64", 48000.0)
            .gui("fsdr_egui::WaterfallSink")
            .code("WaterfallSink::<$T>::new(&gui, $title, $fft_size, $center, $sample_rate)"),
        block("constellation_sink", "Constellation Sink", "GUI")
            .doc("Complex samples in the I/Q plane, in the program's window.", "iq, scatter, plot, qt, display")
            .input("input", C32)
            .text("title", "Title", "Constellation")
            .int("points", "Points", "usize", 1024, 2, 1 << 20)
            .gui("fsdr_egui::ConstellationSink")
            .code("ConstellationSink::new(&gui, $title, $points)"),
        block("number_sink", "Number Sink", "GUI")
            .doc("The stream's level as a number and a bar, in the program's window.", "value, meter, level, qt, display")
            .input("input", T)
            .text("title", "Title", "Level")
            .text("unit", "Unit", "")
            .float("min", "Min", "f64", 0.0)
            .float("max", "Max", "f64", 1.0)
            .float("average", "Average (1 = off)", "f64", 0.2)
            .gui("fsdr_egui::NumberSink")
            .code("NumberSink::<$T>::new(&gui, $title, $unit, $min, $max, $average)"),
        block("range", "Range", "GUI")
            .doc(
                "A slider in the program's window, like QT GUI Range. Its value goes out as a message \
                 whenever it moves, and wired into a number it is followed live.",
                "slider, qt, control, tune, variable, knob",
            )
            .text("title", "Title", "Value")
            .float("min", "Min", "f64", 0.0)
            .float("max", "Max", "f64", 1.0)
            .float("step", "Step (0 = free)", "f64", 0.0)
            .float("value", "Start", "f64", 0.5)
            .control()
            .code("Control::range(&gui, $title, $min, $max, $step, $value)"),
        block("chooser", "Chooser", "GUI")
            .doc(
                "A choice between labelled values in the program's window, like QT GUI Chooser. \
                 Options are written `label=value, label=value`.",
                "choice, select, radio, combo, qt, control, mode",
            )
            .text("title", "Title", "Choice")
            .with_param("options", "Options", ParamKind::Options, Value::Text("Low=0.25, Medium=0.5, High=1".into()))
            .int("selected", "Start (index)", "usize", 0, 0, 1000)
            .control()
            .code("Control::chooser(&gui, $title, $options, $selected)"),
        block("checkbox", "Check Box", "GUI")
            .doc(
                "An on/off switch in the program's window, like QT GUI Check Box: one value when \
                 checked, another when not.",
                "toggle, switch, enable, mute, qt, control",
            )
            .text("title", "Title", "Enable")
            .float("on", "Checked", "f64", 1.0)
            .float("off", "Unchecked", "f64", 0.0)
            .flag("checked", "Start Checked", true)
            .control()
            .code("Control::checkbox(&gui, $title, $on, $off, $checked)"),
        // --------------------------------------------------------- messages
        block("message_source", "Message Source", "Messages")
            .doc("Sends a message at a fixed interval.", "pmt, timer, periodic, strobe")
            .msg_out("out")
            .code_param("message", "Message", "Pmt::Null")
            .int("interval_ms", "Interval (ms)", "u64", 1000, 1, i64::MAX)
            .with_param(
                "count",
                "Count (0 = forever)",
                ParamKind::Number { rust: "usize", min: 0.0, max: i64::MAX as f64, optional: true, live: false },
                Value::Int(0),
            )
            .uses(&["futuresdr::blocks::MessageSource", "std::time::Duration"])
            .code("MessageSource::new($message, Duration::from_millis($interval_ms), $count)"),
        block("message_sink", "Message Sink", "Messages")
            .doc("Receives messages and logs them.", "pmt, print, debug")
            .msg_in("in")
            .uses(&["futuresdr::blocks::MessageSink"])
            .code("MessageSink::new()"),
        // ----------------------------------------------------------- import
        BlockDef { placeholder: true, ..block("grc_block", "GNU Radio Block", "Import") }
            .doc(
                "A GNU Radio block an imported flowgraph had, which FutureSDR has no block for yet. \
                 It keeps the block's wires and settings, so it can be replaced by hand; the \
                 program is built without it.",
                "grc, gnuradio, import, unsupported, placeholder",
            )
            .input("in", T)
            .msg_in("msg in")
            .output("out", T)
            .msg_out("msg out")
            .text("key", "GRC Block", "")
            .help("The block's key in GNU Radio Companion.")
            .long_text("settings", "Settings", ""),
    ]
}

// ---------------------------------------------------------------- library

/// Socket type names. A stream type is named after its Rust type; `T` is a
/// generic stream that fits any of them.
pub const GENERIC: &str = "T";
pub const MESSAGE: &str = "Message";
pub const FLOAT: &str = "Float";
pub const INT: &str = "Int";

/// The editor's library, built from [`all`].
pub fn library(defs: &[BlockDef]) -> NodeLibrary {
    let mut library = NodeLibrary::new();
    let types = &mut library.types;

    let generic = types.register(
        DataTypeBuilder::new(GENERIC, nodez::egui::Color32::from_gray(0xB0))
            .label("Any stream")
            .shape(SocketShape::Square)
            .description("A stream whose sample type comes from what it is wired to."),
    );
    for name in ITEM_TYPES {
        let id = types.register(
            DataTypeBuilder::new(*name, nodez::auto_color(name))
                .shape(SocketShape::Square)
                .description(format!("A stream of {name} samples.")),
        );
        types.allow_cast_both(id, generic);
    }
    types.register(
        DataTypeBuilder::new(MESSAGE, nodez::egui::Color32::from_rgb(0xD0, 0xD0, 0xD0))
            .shape(SocketShape::Diamond)
            .description("Messages (Pmt values), not samples."),
    );
    // Numbers come from Variables and controls that many blocks share, so
    // their wires are drawn as labelled stubs rather than across the graph.
    let float = types.register(DataTypeBuilder::new(FLOAT, nodez::auto_color(FLOAT)).stub(true));
    let int = types.register(DataTypeBuilder::new(INT, nodez::auto_color(INT)).stub(true));
    types.allow_cast_both(float, int);

    for def in defs {
        let template = template(&mut library, def);
        library.register(template);
    }
    nodez::group::register_pads(&mut library);
    library
}

fn template(library: &mut NodeLibrary, def: &BlockDef) -> NodeTemplate {
    let types = &library.types;
    let port_type = |kind: PortKind| match kind {
        PortKind::Stream(Item::Fixed(name)) => types.id(name),
        PortKind::Stream(Item::Var(_)) => types.id(GENERIC),
        PortKind::Message => types.id(MESSAGE),
    }
    .expect("registered above");

    let mut template = NodeTemplate::new(def.id, def.label)
        .category(def.category)
        .description(def.description)
        .keywords(def.keywords.split(',').map(str::trim).filter(|k| !k.is_empty()));

    for port in &def.inputs {
        let mut socket = SocketSpec::new(port.name, port_type(port.kind)).label(port.name);
        if port.kind == PortKind::Message || def.placeholder {
            socket = socket.multi().optional();
        }
        template = template.input(socket);
    }
    // Numbers are sockets, so a Variable can be wired into them.
    for param in def.params.iter().filter(|p| p.is_number()) {
        let ParamKind::Number { rust, min, max, .. } = param.kind else { unreachable!() };
        let float = rust.starts_with('f');
        let ty = types.id(if float { FLOAT } else { INT }).expect("registered above");
        let widget = if float {
            Widget::float_range(min, max)
        } else {
            Widget::int_range(min as i64, max as i64)
        };
        template = template.input(
            SocketSpec::new(param.name, ty)
                .label(param.label)
                .widget(widget, param.default.clone())
                .description(match param.kind {
                    ParamKind::Number { live: true, .. } => {
                        format!("{rust}; wire a Variable here to share it, or a Range to change it while running.")
                    }
                    _ => format!("{rust}; wire a Variable here to share it."),
                }),
        );
    }
    for port in &def.outputs {
        template = template.output(SocketSpec::new(port.name, port_type(port.kind)).label(port.name));
    }
    if let Some(socket) = def.value_output {
        let float = types.id(FLOAT).expect("registered above");
        template = template.output(SocketSpec::new(socket, float).label("value"));
    }

    for param in def.params.iter().filter(|p| !p.is_number()) {
        let widget = match &param.kind {
            // A text box shows its label only as the hint when it is empty.
            ParamKind::Text => Widget::text(),
            ParamKind::Code => Widget::text_hint(format!("{} (Rust)", param.label)),
            ParamKind::LongText => Widget::Text { multiline: true, hint: param.label.to_owned() },
            ParamKind::Bool => Widget::Checkbox,
            ParamKind::Choice(options) => Widget::combo(options.iter().map(|(label, _)| *label)),
            ParamKind::Driver => Widget::combo(DRIVERS.iter().map(|(label, ..)| *label)),
            ParamKind::Options => Widget::text_hint("label=value, \u{2026}"),
            ParamKind::Type { auto, .. } => {
                let auto = auto.then_some("auto");
                Widget::combo(auto.into_iter().chain(ITEM_TYPES.iter().copied()))
            }
            ParamKind::Number { .. } => unreachable!(),
        };
        let help = match (param.help, &param.kind) {
            ("", ParamKind::Code) => "Rust, pasted into the generated program as it is.",
            ("", ParamKind::Options) => "label=value, label=value. A bare label is numbered from 0.",
            (help, _) => help,
        };
        template = template.param(
            ParamSpec::new(param.name, widget)
                .label(param.label)
                .description(help)
                // Code needs the whole row; its hint and hover say what it is.
                .show_label(!matches!(param.kind, ParamKind::Code | ParamKind::LongText))
                .default_value(param.default.clone()),
        );
    }
    template
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message port and a parameter both become input sockets, so they
    /// must not share a name.
    #[test]
    fn no_two_inputs_share_a_name() {
        for def in all() {
            let mut names: Vec<&str> = def.inputs.iter().map(|p| p.name).collect();
            names.extend(def.params.iter().filter(|p| p.is_number()).map(|p| p.name));
            let count = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), count, "{} has two inputs with one name", def.id);
        }
    }

    /// Every `$name` in a constructor is a parameter or a type variable.
    #[test]
    fn templates_name_real_parameters() {
        for def in all() {
            for piece in def.code.split('$').skip(1) {
                let key: String = piece.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                assert!(
                    def.param(&key).is_some() || key == "T" || key == "U",
                    "{}: ${key} is not a parameter",
                    def.id
                );
            }
        }
    }
}
