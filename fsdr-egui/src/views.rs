//! Drawing what the sinks hand over.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, ColorImage, RichText, TextureHandle, TextureOptions, UiBuilder};
use egui_plot::{Corner, GridInput, Legend, Line, Plot, PlotImage, PlotPoint, PlotPoints, Points, uniform_grid_spacer};

use crate::{Gui, Panel, State, lock};

/// What a display shows, as last handed over by its sink.
pub(crate) enum View {
    /// Nothing has arrived yet.
    Empty,
    Time { re: Vec<f32>, im: Option<Vec<f32>>, sample_rate: f64 },
    /// Bin `i` is at `start + i * step` Hz.
    Freq { db: Vec<f32>, start: f64, step: f64 },
    /// Newest row first.
    Waterfall { rows: VecDeque<Vec<f32>>, start: f64, step: f64, version: u64 },
    Constellation { points: Vec<[f64; 2]> },
    Number { value: f64, min: f64, max: f64, unit: String },
}

/// What a waterfall keeps between frames.
struct Waterfall {
    texture: TextureHandle,
    version: u64,
    /// The dB range the colors span, followed smoothly so it does not flicker.
    range: (f32, f32),
}

pub(crate) struct App {
    gui: Gui,
    state: Arc<Mutex<State>>,
    waterfalls: HashMap<usize, Waterfall>,
}

impl App {
    pub(crate) fn new(gui: Gui, state: Arc<Mutex<State>>) -> Self {
        Self { gui, state, waterfalls: HashMap::new() }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let running = matches!(*lock(&self.state), State::Running);
        egui::Panel::bottom("status").show(ui, |ui| {
            let (text, color) = match &*lock(&self.state) {
                State::Running => ("Running".to_owned(), Color32::from_rgb(0x7A, 0xC8, 0x7A)),
                State::Finished => ("Flowgraph finished".to_owned(), Color32::GRAY),
                State::Failed(e) => (format!("Flowgraph failed: {e}"), Color32::from_rgb(0xE8, 0x7C, 0x6A)),
            };
            ui.label(RichText::new(text).color(color).small());
        });

        let controls = lock(&self.gui.controls).clone();
        if !controls.is_empty() {
            egui::Panel::top("controls").show(ui, |ui| {
                ui.add_space(4.0);
                egui::Grid::new("controls").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    for control in &controls {
                        ui.label(&control.title);
                        show_control(ui, control);
                        ui.end_row();
                    }
                });
                ui.add_space(2.0);
            });
        }

        let panels: Vec<Arc<Panel>> = lock(&self.gui.panels).clone();
        egui::CentralPanel::default().show(ui, |ui| {
            if panels.is_empty() {
                if controls.is_empty() {
                    ui.centered_and_justified(|ui| ui.label("No GUI sinks in this flowgraph."));
                }
                return;
            }
            // As square a grid as the number of displays allows.
            let columns = (panels.len() as f32).sqrt().ceil() as usize;
            let rows = panels.len().div_ceil(columns);
            let area = ui.available_rect_before_wrap();
            let gap = 8.0;
            let cell = egui::vec2(
                (area.width() - gap * (columns - 1) as f32) / columns as f32,
                (area.height() - gap * (rows - 1) as f32) / rows as f32,
            );
            for (i, panel) in panels.iter().enumerate() {
                let (row, column) = (i / columns, i % columns);
                let min = area.min + egui::vec2(column as f32 * (cell.x + gap), row as f32 * (cell.y + gap));
                let rect = egui::Rect::from_min_size(min, cell);
                ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        ui.label(RichText::new(&panel.title).strong());
                        self.show_panel(ui, i, panel);
                    });
                });
            }
        });

        if running {
            ui.ctx().request_repaint_after(crate::REFRESH);
        }
    }
}

impl App {
    fn show_panel(&mut self, ui: &mut egui::Ui, index: usize, panel: &Panel) {
        let id = ("fsdr-panel", index);
        let view = lock(&panel.view);
        match &*view {
            View::Empty => {
                ui.centered_and_justified(|ui| ui.label(RichText::new("waiting for samples\u{2026}").weak()));
            }
            View::Time { re, im, sample_rate } => {
                let dt = 1.0 / sample_rate.max(f64::MIN_POSITIVE);
                let series = |values: &[f32]| -> PlotPoints<'static> {
                    values.iter().enumerate().map(|(i, v)| [i as f64 * dt, *v as f64]).collect()
                };
                Plot::new(id)
                    .legend(Legend::default().position(Corner::RightTop))
                    .x_axis_label("time")
                    .x_axis_formatter(|mark, _| seconds(mark.value))
                    .x_grid_spacer(uniform_grid_spacer(steps))
                    .y_grid_spacer(uniform_grid_spacer(steps))
                    .y_axis_formatter(|mark, _| short(mark.value))
                    .show(ui, |plot| {
                        let label = if im.is_some() { "re" } else { "value" };
                        plot.line(Line::new(label, series(re)));
                        if let Some(im) = im {
                            plot.line(Line::new("im", series(im)));
                        }
                    });
            }
            View::Freq { db, start, step } => {
                let points: PlotPoints<'static> =
                    db.iter().enumerate().map(|(i, v)| [start + i as f64 * step, *v as f64]).collect();
                Plot::new(id)
                    .x_axis_label(axis_label(*step, db.len()))
                    .y_axis_label("dB")
                    .y_grid_spacer(uniform_grid_spacer(steps))
                    .x_axis_formatter(move |mark, _| frequency(mark.value))
                    .x_grid_spacer(uniform_grid_spacer(steps))
                    .show(ui, |plot| plot.line(Line::new("power", points)));
            }
            View::Waterfall { rows, start, step, version } => {
                let width = rows.front().map_or(0, Vec::len);
                if width == 0 {
                    return;
                }
                let state = self.waterfalls.entry(index).or_insert_with(|| Waterfall {
                    texture: ui.ctx().load_texture(
                        format!("waterfall-{index}"),
                        ColorImage::filled([1, 1], Color32::BLACK),
                        TextureOptions::LINEAR,
                    ),
                    version: 0,
                    range: initial_range(rows),
                });
                if state.version != *version {
                    state.version = *version;
                    let target = initial_range(rows);
                    state.range.0 += 0.1 * (target.0 - state.range.0);
                    state.range.1 += 0.1 * (target.1 - state.range.1);
                    state.texture.set(image(rows, width, state.range), TextureOptions::LINEAR);
                }
                let span = step * width as f64;
                let depth = crate::sinks::WATERFALL_ROWS as f64;
                // Newest row at 0, older ones below; the history fills downwards.
                let filled = rows.len() as f64;
                let center = PlotPoint::new(start + span / 2.0, -filled / 2.0);
                let image = PlotImage::new("waterfall", &state.texture, center, [span as f32, filled as f32]);
                Plot::new(id)
                    .x_axis_label(axis_label(*step, width))
                    .y_axis_label("refreshes ago")
                    .x_axis_formatter(move |mark, _| frequency(mark.value))
                    .x_grid_spacer(uniform_grid_spacer(steps))
                    .y_axis_formatter(|mark, _| format!("{:.0}", mark.value.abs()))
                    .include_x(*start)
                    .include_x(start + span)
                    .include_y(0.0)
                    .include_y(-depth)
                    .show_grid(false)
                    .show(ui, |plot| plot.image(image));
            }
            View::Constellation { points } => {
                let points: PlotPoints<'static> = points.iter().copied().collect();
                Plot::new(id)
                    .data_aspect(1.0)
                    .x_grid_spacer(uniform_grid_spacer(steps))
                    .y_grid_spacer(uniform_grid_spacer(steps))
                    .x_axis_formatter(|mark, _| short(mark.value))
                    .y_axis_formatter(|mark, _| short(mark.value))
                    .x_axis_label("I")
                    .y_axis_label("Q")
                    .show(ui, |plot| plot.points(Points::new("samples", points).radius(1.5)));
            }
            View::Number { value, min, max, unit } => {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.3).max(0.0));
                    ui.label(RichText::new(format!("{} {unit}", number(*value))).size(36.0).monospace());
                    let fraction = ((value - min) / (max - min).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
                    ui.add(egui::ProgressBar::new(fraction as f32).desired_width(ui.available_width() * 0.8));
                    ui.label(RichText::new(format!("{} \u{2026} {}", number(*min), number(*max))).weak().small());
                });
            }
        }
    }
}

fn show_control(ui: &mut egui::Ui, control: &crate::controls::Entry) {
    use crate::controls::Widget;
    let mut value = control.live.get();
    let changed = match &control.widget {
        Widget::Slider { min, max, step } => {
            ui.spacing_mut().slider_width = (ui.available_width() - 120.0).max(120.0);
            let mut slider = egui::Slider::new(&mut value, *min..=*max).clamping(egui::SliderClamping::Always);
            if *step > 0.0 {
                slider = slider.step_by(*step);
            }
            ui.add(slider).changed()
        }
        Widget::Chooser { options } => {
            // A row of buttons while they fit, a dropdown beyond that.
            let selected = options.iter().position(|(_, v)| *v == value);
            let mut chosen = selected;
            if options.len() <= 6 {
                ui.horizontal(|ui| {
                    for (i, (label, _)) in options.iter().enumerate() {
                        ui.selectable_value(&mut chosen, Some(i), label);
                    }
                });
            } else {
                let current = selected.map_or("", |i| options[i].0.as_str());
                egui::ComboBox::from_id_salt(("chooser", &control.title))
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (i, (label, _)) in options.iter().enumerate() {
                            ui.selectable_value(&mut chosen, Some(i), label);
                        }
                    });
            }
            match chosen {
                Some(i) if chosen != selected => {
                    value = options[i].1;
                    true
                }
                _ => false,
            }
        }
        Widget::CheckBox { on, off } => {
            let mut checked = value == *on;
            let changed = ui.checkbox(&mut checked, "").changed();
            value = if checked { *on } else { *off };
            changed
        }
    };
    if changed {
        control.live.set(value);
    }
}

/// The waterfall's colors span the strongest bin and a floor a little under
/// the typical one, so the noise shows as texture rather than as black.
fn initial_range(rows: &VecDeque<Vec<f32>>) -> (f32, f32) {
    let Some(row) = rows.front() else { return (-100.0, 0.0) };
    let mut sorted: Vec<f32> = row.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return (-100.0, 0.0);
    }
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 10] - 5.0;
    let peak = sorted[sorted.len() - 1] + 3.0;
    (floor, peak.max(floor + 10.0))
}

fn image(rows: &VecDeque<Vec<f32>>, width: usize, (low, high): (f32, f32)) -> ColorImage {
    let height = rows.len();
    let mut pixels = Vec::with_capacity(width * height);
    for row in rows {
        for i in 0..width {
            let v = row.get(i).copied().unwrap_or(low);
            pixels.push(colormap(((v - low) / (high - low)).clamp(0.0, 1.0)));
        }
    }
    ColorImage::new([width, height], pixels)
}

/// Black, through blue, purple, red and orange, to pale yellow.
fn colormap(t: f32) -> Color32 {
    const STOPS: [(f32, [u8; 3]); 6] = [
        (0.0, [0, 0, 4]),
        (0.2, [40, 11, 84]),
        (0.4, [101, 21, 110]),
        (0.6, [159, 42, 99]),
        (0.8, [237, 105, 37]),
        (1.0, [252, 255, 164]),
    ];
    let i = STOPS.iter().position(|(at, _)| *at >= t).unwrap_or(STOPS.len() - 1).max(1);
    let ((a, ca), (b, cb)) = (STOPS[i - 1], STOPS[i]);
    let f = ((t - a) / (b - a)).clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + f * (y as f32 - x as f32)) as u8;
    Color32::from_rgb(mix(ca[0], cb[0]), mix(ca[1], cb[1]), mix(ca[2], cb[2]))
}

/// A frequency for an axis tick: 100 MHz, 12.5 kHz, 440 Hz.
fn frequency(hz: f64) -> String {
    let (scale, unit) = match hz.abs() {
        a if a >= 1e9 => (1e9, "GHz"),
        a if a >= 1e6 => (1e6, "MHz"),
        a if a >= 1e3 => (1e3, "kHz"),
        _ => (1.0, "Hz"),
    };
    let value = hz / scale;
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {unit}")
}

/// Tick spacing in 1, 2, 5 steps, about five labels across, rather than
/// egui_plot's powers of ten, which leave a narrow plot with one label.
fn steps(input: GridInput) -> [f64; 3] {
    let (low, high) = input.bounds;
    let target = ((high - low) / 5.0).max(input.base_step_size).max(f64::MIN_POSITIVE);
    let decade = 10f64.powf(target.log10().floor());
    let label = [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * decade).find(|s| *s >= target).unwrap_or(10.0 * decade);
    [label / 5.0, label, label * 5.0]
}

/// A time for an axis tick: 2 s, 1.5 ms, 250 µs.
fn seconds(s: f64) -> String {
    let (scale, unit) = match s.abs() {
        0.0 => (1.0, "s"),
        a if a >= 1.0 => (1.0, "s"),
        a if a >= 1e-3 => (1e-3, "ms"),
        a if a >= 1e-6 => (1e-6, "\u{B5}s"),
        _ => (1e-9, "ns"),
    };
    let text = format!("{:.3}", s / scale);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {unit}")
}

fn axis_label(step: f64, bins: usize) -> String {
    format!("frequency ({} span, {} bins)", frequency(step * bins as f64), bins)
}

/// A tick label with no trailing zeros: 0.5, -1, 0.25.
fn short(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

fn number(value: f64) -> String {
    if value != 0.0 && (value.abs() >= 1e6 || value.abs() < 1e-3) {
        format!("{value:.3e}")
    } else {
        format!("{value:.3}")
    }
}
