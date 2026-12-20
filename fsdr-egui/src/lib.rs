//! GUI sinks for FutureSDR, drawn with egui.
//!
//! The displays GNU Radio's Qt GUI blocks give, as FutureSDR blocks: a time
//! sink, a frequency sink, a waterfall, a constellation and a number display;
//! and [`Control`]s (a slider, a chooser, a check box) to change values
//! while the flowgraph runs.
//!
//! ```ignore
//! let gui = Gui::new("FM receiver");
//! let mut fg = Flowgraph::new();
//! let src = /* ... */;
//! let spectrum = FreqSink::<Complex32>::new(&gui, "Spectrum", 2048, 100e6, 2e6, 0.2);
//! connect!(fg, src > spectrum);
//! fsdr_egui::run(gui, fg)?;
//! ```
//!
//! Each sink is an ordinary block. It keeps only what its display needs (one
//! frame every refresh), hands that to the window, and drops everything else,
//! so a display costs little even on a fast stream. [`run`] starts the
//! flowgraph in the background and opens the window; closing the window
//! stops the flowgraph.

#![forbid(unsafe_code)]

mod controls;
mod sinks;
mod views;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futuresdr::prelude::*;

pub use controls::{Control, Live};
pub use sinks::{ConstellationSink, FreqSink, NumberSink, Sample, TimeSink, WaterfallSink};

/// How often a sink hands the window a new frame.
pub(crate) const REFRESH: Duration = Duration::from_millis(50);

/// The window the GUI sinks draw in. Make one, hand it to every sink's
/// constructor, then give it to [`run`] with the flowgraph.
#[derive(Clone)]
pub struct Gui {
    title: String,
    panels: Arc<Mutex<Vec<Arc<Panel>>>>,
    controls: Arc<Mutex<Vec<Arc<controls::Entry>>>>,
}

impl Gui {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            panels: Arc::default(),
            controls: Arc::default(),
        }
    }

    pub(crate) fn add(&self, title: &str, view: views::View) -> Arc<Panel> {
        let panel = Arc::new(Panel {
            title: title.to_owned(),
            view: Mutex::new(view),
        });
        lock(&self.panels).push(panel.clone());
        panel
    }
}

/// One display: what its sink last handed over.
pub(crate) struct Panel {
    pub title: String,
    pub view: Mutex<views::View>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start the flowgraph and show its displays until the window is closed.
///
/// The window stays open after the flowgraph finishes, showing the last
/// frames, the way GNU Radio Companion's does. Closing it stops a flowgraph
/// that is still running.
pub fn run(gui: Gui, fg: Flowgraph) -> anyhow::Result<()> {
    let runtime = Runtime::new();
    let running = runtime.start(fg)?;
    let handle = running.handle();

    let state = Arc::new(Mutex::new(State::Running));
    let finished = Arc::new(AtomicBool::new(false));
    {
        let state = state.clone();
        let finished = finished.clone();
        std::thread::spawn(move || {
            let result = running.wait();
            *lock(&state) = match result {
                Ok(_) => State::Finished,
                Err(e) => State::Failed(e.to_string()),
            };
            finished.store(true, Ordering::Release);
        });
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(&gui.title)
            .with_inner_size([1100.0, 760.0]),
        ..Default::default()
    };
    let app = views::App::new(gui.clone(), state);
    eframe::run_native(&gui.title, options, Box::new(|_| Ok(Box::new(app))))
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    if !finished.load(Ordering::Acquire) {
        let _ = block_on(handle.stop());
    }
    Ok(())
}

pub(crate) enum State {
    Running,
    Finished,
    Failed(String),
}
