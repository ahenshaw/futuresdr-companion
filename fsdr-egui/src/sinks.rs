//! The sink blocks. Each takes what its display needs from the stream, once
//! per refresh, and drops the rest.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use futuresdr::num_complex::Complex32;
use futuresdr::runtime::dev::prelude::*;
use rustfft::{Fft, FftPlanner};

use crate::views::View;
use crate::{Gui, Panel, REFRESH, lock};

/// A sample a display can show.
pub trait Sample: CpuSample {
    /// Whether the sample has an imaginary part worth drawing.
    const COMPLEX: bool;
    fn re(self) -> f32;
    fn im(self) -> f32;
    fn complex(self) -> Complex32 {
        Complex32::new(self.re(), self.im())
    }
}

impl Sample for Complex32 {
    const COMPLEX: bool = true;
    fn re(self) -> f32 {
        self.re
    }
    fn im(self) -> f32 {
        self.im
    }
}

macro_rules! real_sample {
    ($($t:ty),*) => {$(
        impl Sample for $t {
            const COMPLEX: bool = false;
            fn re(self) -> f32 { self as f32 }
            fn im(self) -> f32 { 0.0 }
        }
    )*};
}
real_sample!(f32, f64, u8, i8, i16, u16, i32, u32);

/// Collects one frame of `len` samples per refresh.
struct Framer<T> {
    frame: Vec<T>,
    len: usize,
    next: Instant,
}

impl<T: Copy> Framer<T> {
    fn new(len: usize) -> Self {
        let len = len.max(1);
        Self {
            frame: Vec::with_capacity(len),
            len,
            next: Instant::now(),
        }
    }

    /// Take what the frame still needs from `input`. A whole frame comes back
    /// when it is full; between frames the input is skipped.
    fn push(&mut self, input: &[T]) -> Option<Vec<T>> {
        if self.frame.is_empty() && Instant::now() < self.next {
            return None;
        }
        let wanted = (self.len - self.frame.len()).min(input.len());
        self.frame.extend_from_slice(&input[..wanted]);
        if self.frame.len() < self.len {
            return None;
        }
        self.next = Instant::now() + REFRESH;
        Some(std::mem::replace(&mut self.frame, Vec::with_capacity(self.len)))
    }
}

/// The work every sink does: hand each slice of input to `take`, consume it
/// all, and finish when the stream does.
macro_rules! drain {
    ($self:ident, $io:ident, |$input:ident| $take:block) => {{
        let $input = $self.input.slice();
        let n = $input.len();
        if n > 0 {
            $take
            $self.input.consume(n);
        }
        if $self.input.finished() {
            $io.finished = true;
        }
        Ok(())
    }};
}

// ------------------------------------------------------------------- time

/// Samples against time. Complex samples draw their real and imaginary parts.
#[derive(Block)]
pub struct TimeSink<T: Sample, I: CpuBufferReader<Item = T> = DefaultCpuReader<T>> {
    #[input]
    input: I,
    framer: Framer<T>,
    sample_rate: f64,
    panel: Arc<Panel>,
}

impl<T: Sample> TimeSink<T> {
    /// `points` samples are shown at a time; `sample_rate` labels the axis.
    pub fn new(gui: &Gui, title: &str, points: usize, sample_rate: f64) -> Self {
        Self {
            input: DefaultCpuReader::default(),
            framer: Framer::new(points),
            sample_rate,
            panel: gui.add(title, View::Empty),
        }
    }
}

impl<T: Sample, I: CpuBufferReader<Item = T>> Kernel for TimeSink<T, I> {
    async fn work(&mut self, io: &mut WorkIo, _mo: &mut MessageOutputs, _meta: &BlockMeta) -> Result<()> {
        drain!(self, io, |input| {
            if let Some(frame) = self.framer.push(input) {
                let re = frame.iter().map(|s| s.re()).collect();
                let im = T::COMPLEX.then(|| frame.iter().map(|s| s.im()).collect());
                *lock(&self.panel.view) = View::Time { re, im, sample_rate: self.sample_rate };
            }
        })
    }
}

// --------------------------------------------------------------- spectrum

/// A windowed FFT, in dB, with full scale at 0 dB.
struct Spectrum {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    gain: f32,
    buffer: Vec<Complex32>,
    complex: bool,
}

impl Spectrum {
    fn new(size: usize, complex: bool) -> Self {
        let size = size.max(2);
        // Blackman-Harris: low sidelobes, which is what a spectrum display wants.
        let window: Vec<f32> = (0..size)
            .map(|i| {
                let x = 2.0 * std::f32::consts::PI * i as f32 / (size - 1) as f32;
                0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
            })
            .collect();
        let sum: f32 = window.iter().sum();
        // A real tone splits between two bins, so it reads 6 dB low without this.
        let gain = if complex { 1.0 / sum } else { 2.0 / sum };
        Self {
            fft: FftPlanner::new().plan_fft_forward(size),
            window,
            gain,
            buffer: vec![Complex32::default(); size],
            complex,
        }
    }

    /// Linear power per bin, in display order: negative to positive
    /// frequencies for complex input, 0 to Nyquist for real.
    fn power<T: Sample>(&mut self, frame: &[T]) -> Vec<f32> {
        for ((out, sample), w) in self.buffer.iter_mut().zip(frame).zip(&self.window) {
            *out = sample.complex() * *w;
        }
        self.fft.process(&mut self.buffer);
        let n = self.buffer.len();
        let power = |c: &Complex32| (c * self.gain).norm_sqr();
        if self.complex {
            let half = n / 2;
            self.buffer[half..].iter().chain(&self.buffer[..half]).map(power).collect()
        } else {
            self.buffer[..n / 2].iter().map(power).collect()
        }
    }

    /// The frequency of the first bin shown, and the spacing of the bins.
    fn axis(&self, center: f64, sample_rate: f64) -> (f64, f64) {
        let step = sample_rate / self.buffer.len() as f64;
        let start = if self.complex { center - sample_rate / 2.0 } else { center };
        (start, step)
    }
}

fn db(power: f32) -> f32 {
    10.0 * power.max(1e-20).log10()
}

/// A spectrum, averaged over frames.
#[derive(Block)]
pub struct FreqSink<T: Sample, I: CpuBufferReader<Item = T> = DefaultCpuReader<T>> {
    #[input]
    input: I,
    framer: Framer<T>,
    spectrum: Spectrum,
    average: f32,
    averaged: Vec<f32>,
    axis: (f64, f64),
    panel: Arc<Panel>,
}

impl<T: Sample> FreqSink<T> {
    /// `average` is how much each new frame counts, from 1.0 (no averaging)
    /// down towards 0 (a long average). `center` labels the axis.
    pub fn new(gui: &Gui, title: &str, fft_size: usize, center: f64, sample_rate: f64, average: f32) -> Self {
        let spectrum = Spectrum::new(fft_size, T::COMPLEX);
        Self {
            input: DefaultCpuReader::default(),
            framer: Framer::new(fft_size.max(2)),
            axis: spectrum.axis(center, sample_rate),
            spectrum,
            average: average.clamp(0.001, 1.0),
            averaged: Vec::new(),
            panel: gui.add(title, View::Empty),
        }
    }
}

impl<T: Sample, I: CpuBufferReader<Item = T>> Kernel for FreqSink<T, I> {
    async fn work(&mut self, io: &mut WorkIo, _mo: &mut MessageOutputs, _meta: &BlockMeta) -> Result<()> {
        drain!(self, io, |input| {
            if let Some(frame) = self.framer.push(input) {
                let power = self.spectrum.power(&frame);
                if self.averaged.len() == power.len() {
                    let a = self.average;
                    for (avg, p) in self.averaged.iter_mut().zip(&power) {
                        *avg += a * (p - *avg);
                    }
                } else {
                    self.averaged = power;
                }
                let (start, step) = self.axis;
                let db = self.averaged.iter().map(|p| db(*p)).collect();
                *lock(&self.panel.view) = View::Freq { db, start, step };
            }
        })
    }
}

/// How many rows of history a waterfall keeps.
pub(crate) const WATERFALL_ROWS: usize = 300;

/// A spectrum over time: one row per refresh, newest at the top.
#[derive(Block)]
pub struct WaterfallSink<T: Sample, I: CpuBufferReader<Item = T> = DefaultCpuReader<T>> {
    #[input]
    input: I,
    framer: Framer<T>,
    spectrum: Spectrum,
    axis: (f64, f64),
    panel: Arc<Panel>,
}

impl<T: Sample> WaterfallSink<T> {
    pub fn new(gui: &Gui, title: &str, fft_size: usize, center: f64, sample_rate: f64) -> Self {
        let spectrum = Spectrum::new(fft_size, T::COMPLEX);
        Self {
            input: DefaultCpuReader::default(),
            framer: Framer::new(fft_size.max(2)),
            axis: spectrum.axis(center, sample_rate),
            spectrum,
            panel: gui.add(title, View::Empty),
        }
    }
}

impl<T: Sample, I: CpuBufferReader<Item = T>> Kernel for WaterfallSink<T, I> {
    async fn work(&mut self, io: &mut WorkIo, _mo: &mut MessageOutputs, _meta: &BlockMeta) -> Result<()> {
        drain!(self, io, |input| {
            if let Some(frame) = self.framer.push(input) {
                let row: Vec<f32> = self.spectrum.power(&frame).into_iter().map(db).collect();
                let (start, step) = self.axis;
                let mut view = lock(&self.panel.view);
                if let View::Waterfall { rows, version, .. } = &mut *view {
                    rows.push_front(row);
                    rows.truncate(WATERFALL_ROWS);
                    *version += 1;
                } else {
                    *view = View::Waterfall { rows: VecDeque::from([row]), start, step, version: 1 };
                }
            }
        })
    }
}

// ---------------------------------------------------------- constellation

/// Complex samples as points in the I/Q plane.
#[derive(Block)]
pub struct ConstellationSink<I: CpuBufferReader<Item = Complex32> = DefaultCpuReader<Complex32>> {
    #[input]
    input: I,
    framer: Framer<Complex32>,
    panel: Arc<Panel>,
}

impl ConstellationSink {
    pub fn new(gui: &Gui, title: &str, points: usize) -> Self {
        Self {
            input: DefaultCpuReader::default(),
            framer: Framer::new(points),
            panel: gui.add(title, View::Empty),
        }
    }
}

impl<I: CpuBufferReader<Item = Complex32>> Kernel for ConstellationSink<I> {
    async fn work(&mut self, io: &mut WorkIo, _mo: &mut MessageOutputs, _meta: &BlockMeta) -> Result<()> {
        drain!(self, io, |input| {
            if let Some(frame) = self.framer.push(input) {
                let points = frame.iter().map(|c| [c.re as f64, c.im as f64]).collect();
                *lock(&self.panel.view) = View::Constellation { points };
            }
        })
    }
}

// ----------------------------------------------------------------- number

/// One number, large, with a bar between `min` and `max`: the mean of the
/// stream since the last refresh, smoothed by `average` (1.0 = none).
#[derive(Block)]
pub struct NumberSink<T: Sample, I: CpuBufferReader<Item = T> = DefaultCpuReader<T>> {
    #[input]
    input: I,
    sum: f64,
    count: usize,
    value: Option<f64>,
    average: f64,
    next: Instant,
    unit: String,
    range: (f64, f64),
    panel: Arc<Panel>,
}

impl<T: Sample> NumberSink<T> {
    pub fn new(gui: &Gui, title: &str, unit: &str, min: f64, max: f64, average: f64) -> Self {
        Self {
            input: DefaultCpuReader::default(),
            sum: 0.0,
            count: 0,
            value: None,
            average: average.clamp(0.001, 1.0),
            next: Instant::now(),
            unit: unit.to_owned(),
            range: (min, max),
            panel: gui.add(title, View::Empty),
        }
    }
}

impl<T: Sample, I: CpuBufferReader<Item = T>> Kernel for NumberSink<T, I> {
    async fn work(&mut self, io: &mut WorkIo, _mo: &mut MessageOutputs, _meta: &BlockMeta) -> Result<()> {
        drain!(self, io, |input| {
            self.sum += input.iter().map(|s| s.re() as f64).sum::<f64>();
            self.count += input.len();
            if Instant::now() >= self.next {
                let mean = self.sum / self.count as f64;
                let value = match self.value {
                    Some(old) => old + self.average * (mean - old),
                    None => mean,
                };
                self.value = Some(value);
                (self.sum, self.count) = (0.0, 0);
                self.next = Instant::now() + REFRESH;
                let (min, max) = self.range;
                *lock(&self.panel.view) = View::Number { value, min, max, unit: self.unit.clone() };
            }
        })
    }
}
