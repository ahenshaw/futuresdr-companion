//! Controls: values set from the window while the flowgraph runs, like GNU
//! Radio's QT GUI Range, Chooser and Check Box.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futuresdr::runtime::Timer;
use futuresdr::runtime::dev::prelude::*;

use crate::{Gui, REFRESH};

/// A number the window can change while the flowgraph runs.
///
/// It is `&'static` and `Copy`, so a closure in any block can capture it and
/// read the newest value per sample with [`Live::get`].
#[derive(Debug)]
pub struct Live {
    bits: AtomicU64,
    /// Bumped on every change, so a reader can tell a new value from an old.
    generation: AtomicU64,
}

impl Live {
    /// Lives as long as the program; there is one per control.
    fn leak(value: f64) -> &'static Live {
        Box::leak(Box::new(Live {
            bits: AtomicU64::new(value.to_bits()),
            generation: AtomicU64::new(0),
        }))
    }

    pub fn get(&self) -> f64 {
        f64::from_bits(self.bits.load(Ordering::Relaxed))
    }

    pub(crate) fn set(&self, value: f64) {
        if value.to_bits() != self.bits.swap(value.to_bits(), Ordering::Relaxed) {
            self.generation.fetch_add(1, Ordering::Release);
        }
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
}

/// What the window draws for a control.
pub(crate) enum Widget {
    Slider { min: f64, max: f64, step: f64 },
    Chooser { options: Vec<(String, f64)> },
    CheckBox { on: f64, off: f64 },
}

pub(crate) struct Entry {
    pub title: String,
    pub widget: Widget,
    pub live: &'static Live,
}

/// A control in the window.
///
/// Its value is sent from the `out` message port as `Pmt::F64`, once at the
/// start and again whenever it changes, so it can drive a message input such
/// as an SDR source's `freq`. [`Control::value`] gives the value to read
/// directly, for a block whose closure should follow the control.
#[derive(Block)]
#[message_outputs(out)]
pub struct Control {
    live: &'static Live,
    sent: Option<u64>,
    timer: Option<Timer>,
}

impl Control {
    fn add(gui: &Gui, title: &str, widget: Widget, value: f64) -> Self {
        let live = Live::leak(value);
        crate::lock(&gui.controls).push(Arc::new(Entry {
            title: title.to_owned(),
            widget,
            live,
        }));
        Self { live, sent: None, timer: None }
    }

    /// A slider from `min` to `max`. A `step` of 0 lets it move freely.
    pub fn range(gui: &Gui, title: &str, min: f64, max: f64, step: f64, value: f64) -> Self {
        let (min, max) = if min <= max { (min, max) } else { (max, min) };
        Self::add(gui, title, Widget::Slider { min, max, step }, value.clamp(min, max))
    }

    /// One of several labelled values; `selected` is the index of the one
    /// chosen at the start.
    pub fn chooser(gui: &Gui, title: &str, options: &[(&str, f64)], selected: usize) -> Self {
        let options: Vec<(String, f64)> = options.iter().map(|(l, v)| ((*l).to_owned(), *v)).collect();
        let value = options.get(selected).or(options.first()).map_or(0.0, |(_, v)| *v);
        Self::add(gui, title, Widget::Chooser { options }, value)
    }

    /// `on` when checked, `off` when not.
    pub fn checkbox(gui: &Gui, title: &str, on: f64, off: f64, checked: bool) -> Self {
        Self::add(gui, title, Widget::CheckBox { on, off }, if checked { on } else { off })
    }

    /// The control's value, to read from inside other blocks.
    pub fn value(&self) -> &'static Live {
        self.live
    }
}

#[doc(hidden)]
impl Kernel for Control {
    type BlockOn = Timer;

    fn block_on(&mut self) -> Option<Pin<&mut Timer>> {
        self.timer.as_mut().map(Pin::new)
    }

    async fn work(&mut self, _io: &mut WorkIo, mo: &mut MessageOutputs, _meta: &BlockMeta) -> Result<()> {
        let generation = self.live.generation();
        if self.sent != Some(generation) {
            mo.post("out", Pmt::F64(self.live.get())).await?;
            self.sent = Some(generation);
        }
        self.timer = Some(Timer::after(REFRESH));
        Ok(())
    }
}
