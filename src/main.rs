//! A flowgraph editor for FutureSDR: draw the graph, and it writes the Rust
//! program, builds it with cargo and runs it.
//!
//!     futuresdr-companion                 the editor
//!     futuresdr-companion --load FILE     the editor, open on a graph
//!     futuresdr-companion FILE            the same
//!     futuresdr-companion --print [FILE]  print the program for a graph
//!     futuresdr-companion --build [FILE]  write and build it, no window
//!     futuresdr-companion --run [FILE]    write, build and run it, no window
//!
//! FILE is a saved graph, a GNU Radio Companion `.grc` file to import, or a
//! built-in one. Without it, the commands use the
//! starting graph, `@tone`; `@every` is a graph
//! with every block in it, which checks every constructor in one build, and
//! `@gui` one that shows every kind of GUI display.

#![forbid(unsafe_code)]

mod blocks;
mod codegen;
mod grc;
mod runner;
mod sample;

use std::cell::RefCell;
use std::rc::Rc;

use nodez::app::{EditorApp, Preview};
use nodez::egui::{self, Color32, RichText};
use nodez::{EditorStyle, Graph, NodeLibrary, eframe};

use codegen::Project;
use runner::{LineKind, Phase, Runner};

fn main() -> eframe::Result {
    let defs = Rc::new(blocks::all());
    let library = blocks::library(&defs);

    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, file) = match args.first().map(String::as_str) {
        Some(flag) if flag.starts_with("--") => (Some(flag), args.get(1).map(String::as_str)),
        // A bare file opens in the editor, as `--load` does.
        file => (None, file),
    };
    let (graph, imported) = graph(file, &library, &defs);
    match command {
        None | Some("--load") => {}
        Some(command) => {
            let project = codegen::generate(&graph, &library, &defs);
            std::process::exit(headless(command, project));
        }
    }
    // Save goes back to the file the graph came from. A built-in graph has
    // none, so it saves to a file named after it, which `--load` opens; the
    // built-in itself is always the original.
    let path = match file {
        Some(builtin) if builtin.starts_with('@') => format!("{}.json", &builtin[1..]),
        // An import is saved beside the .grc, which is left as it was.
        Some(file) if imported.is_some() => std::path::Path::new(file).with_extension("json").display().to_string(),
        Some(file) => file.to_owned(),
        None => "flowgraph.json".to_owned(),
    };
    let opened = match file {
        Some(builtin) if builtin.starts_with('@') => {
            format!("Opened the built-in {builtin}. Save writes {path}; open it again with --load {path}.")
        }
        _ => match &imported {
            Some(summary) => format!("{summary} Save writes {path}."),
            None => String::new(),
        },
    };

    let project: Rc<RefCell<Project>> = Rc::default();
    let runner = Runner::default();
    // Closing the editor stops whatever it started, rather than leave a
    // program playing with no window to stop it from.
    let on_exit = runner.clone();
    // The window as it was left: its size and which panels were folded.
    let view = Rc::new(RefCell::new(View::load()));
    let layout_view = view.clone();
    let window = {
        let view = view.borrow();
        (view.size, view.maximized)
    };

    let generated = project.clone();
    let generate_defs = defs.clone();
    let layout_project = project.clone();

    let mut app = EditorApp::new(blocks::library(&defs))
        .graph(graph)
        .style(EditorStyle::blender_dark())
        .title("FutureSDR Companion")
        .file(path)
        .window_size(window.0, window.1)
        .fit_on_open(true)
        .groups_dir("groups")
        .json_files()
        .preview(move |graph, library| {
            let made = codegen::generate(graph, library, &generate_defs);
            let preview = Preview::text(made.main_rs.clone())
                .problems(made.problems.clone())
                .contributing(made.contributing.clone());
            *generated.borrow_mut() = made;
            preview
        })
        // A copy, not a borrow: an edit anywhere in the frame regenerates the
        // project, and that must not find it still borrowed.
        .layout(move |ui, app| {
            let project = layout_project.borrow().clone();
            layout(ui, app, &project, &runner, &mut layout_view.borrow_mut());
        });
    if !opened.is_empty() {
        app.status(opened);
    }
    let closed = app.run();
    on_exit.stop();
    view.borrow().save();
    closed
}

/// How the window is arranged: its size, which side panels are open, and
/// which file the code panel shows. The size and the panels are kept from
/// one session to the next.
struct View {
    tab: Tab,
    library: bool,
    code: bool,
    log: bool,
    /// The window's size in points when not maximized.
    size: [f32; 2],
    maximized: bool,
    /// The editor's own toggles for the data-type legend and for stubbed
    /// wires: set from here on the first frame, and read back after.
    legend: bool,
    stubs: bool,
    toggles_applied: bool,
    /// What the runner was doing last frame, to open the log when a build
    /// starts.
    phase: Phase,
}

impl Default for View {
    fn default() -> Self {
        Self {
            tab: Tab::Main,
            library: true,
            code: true,
            log: true,
            size: [1480.0, 920.0],
            maximized: false,
            legend: false,
            stubs: true,
            toggles_applied: false,
            phase: Phase::Idle,
        }
    }
}

impl View {
    /// Where the window's arrangement is kept: the user's config directory.
    fn path() -> Option<std::path::PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".config")))?;
        Some(config.join("futuresdr-companion").join("window.json"))
    }

    /// The arrangement saved last time, or the default where there is none.
    fn load() -> Self {
        let mut view = Self::default();
        let saved = Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        let Some(saved) = saved else { return view };
        let flag = |name: &str, default: bool| saved[name].as_bool().unwrap_or(default);
        view.library = flag("blocks", view.library);
        view.code = flag("code", view.code);
        view.log = flag("output", view.log);
        view.maximized = flag("maximized", view.maximized);
        view.legend = flag("legend", view.legend);
        view.stubs = flag("stubs", view.stubs);
        if let (Some(w), Some(h)) = (saved["width"].as_f64(), saved["height"].as_f64())
            && w >= 400.0
            && h >= 300.0
        {
            view.size = [w as f32, h as f32];
        }
        view
    }

    /// Keep the arrangement for next time. Failing to is not worth an error.
    fn save(&self) {
        let Some(path) = Self::path() else { return };
        let json = serde_json::json!({
            "width": self.size[0],
            "height": self.size[1],
            "maximized": self.maximized,
            "blocks": self.library,
            "code": self.code,
            "output": self.log,
            "legend": self.legend,
            "stubs": self.stubs,
        });
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, format!("{json:#}\n"));
    }
}

/// A small frameless button for folding a panel away or back.
fn fold(ui: &mut egui::Ui, arrow: &str, hover: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(arrow).size(14.0)).frame(false))
        .on_hover_text(hover)
        .clicked()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Main,
    Cargo,
}

fn layout(ui: &mut egui::Ui, app: &mut EditorApp, project: &Project, runner: &Runner, view: &mut View) {
    // Follow the window's size, to open at it next time. A maximized
    // window keeps the size it had before, to return to.
    let (inner, maximized, fullscreen, closing) = ui.ctx().input(|i| {
        let v = i.viewport();
        (v.inner_rect, v.maximized, v.fullscreen, v.close_requested())
    });
    // A closing window, or one not on screen, says nothing true about its
    // size or state, so the last good reading is kept.
    if let Some(inner) = inner
        && !closing
    {
        view.maximized = maximized.unwrap_or(false) || fullscreen.unwrap_or(false);
        if !view.maximized {
            view.size = [inner.width(), inner.height()];
        }
    }

    let style = &mut app.editor.style;
    if view.toggles_applied {
        view.legend = style.show_legend;
        view.stubs = style.stub_wires;
    } else {
        style.show_legend = view.legend;
        style.stub_wires = view.stubs;
        view.toggles_applied = true;
    }

    // A build that starts with the log folded away opens it.
    let phase = runner.phase();
    if view.phase == Phase::Idle && phase != Phase::Idle {
        view.log = true;
    }
    view.phase = phase;

    egui::Panel::top("toolbar").show(ui, |ui| {
        ui.add_space(3.0);
        // Build and Run come first, so a narrow window cannot push them off
        // the end of the row.
        ui.horizontal(|ui| {
            build_buttons(ui, app, project, runner);
            ui.separator();
            app.show_toolbar(ui);
        });
        ui.add_space(3.0);
    });
    egui::Panel::bottom("status").show(ui, |ui| app.show_status(ui));

    let strip = 26.0;
    let mut flip = false;
    egui::Panel::show_switched(
        ui,
        &mut view.log,
        egui::Panel::bottom("log-folded").exact_size(strip).resizable(false),
        egui::Panel::bottom("log").resizable(true).default_size(180.0).min_size(60.0),
        |ui, open| {
            if open {
                if show_log(ui, runner, project) {
                    flip = true;
                }
            } else {
                ui.horizontal_centered(|ui| {
                    if fold(ui, "\u{23F6}", "Show the output") {
                        flip = true;
                    }
                    ui.strong("Output");
                    // The latest line, so a folded log still says how things went.
                    let (_, lines) = runner.lines();
                    if let Some((_, last)) = lines.last() {
                        ui.label(RichText::new(last).small().weak().monospace());
                    }
                });
            }
        },
    );
    view.log ^= flip;
    let mut flip = false;
    egui::Panel::show_switched(
        ui,
        &mut view.library,
        egui::Panel::left("library-folded").exact_size(strip).resizable(false),
        egui::Panel::left("library").default_size(250.0).min_size(200.0),
        |ui, open| {
            if !open {
                ui.add_space(4.0);
                if fold(ui, "\u{00BB}", "Show the blocks and the inspector") {
                    flip = true;
                }
                return;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("Blocks");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fold(ui, "\u{00AB}", "Hide the blocks and the inspector") {
                        flip = true;
                    }
                });
            });
            ui.label(RichText::new("Click to add, or press Shift+A in the canvas.").small().weak());
            ui.add_space(4.0);
            let half = ui.available_height() * 0.55;
            egui::ScrollArea::vertical()
                .id_salt("palette")
                .max_height(half)
                .show(ui, |ui| app.show_palette(ui));
            ui.separator();
            app.show_inspector(ui);
        },
    );
    view.library ^= flip;
    let mut flip = false;
    egui::Panel::show_switched(
        ui,
        &mut view.code,
        egui::Panel::right("code-folded").exact_size(strip).resizable(false),
        egui::Panel::right("code").default_size(440.0).min_size(280.0),
        |ui, open| {
            if open {
                if show_code(ui, app, project, &mut view.tab) {
                    flip = true;
                }
            } else {
                ui.add_space(4.0);
                if fold(ui, "\u{00AB}", "Show the generated code") {
                    flip = true;
                }
                // Problems still show while the code is folded away.
                if !project.problems.is_empty() {
                    ui.colored_label(Color32::from_rgb(0xE0, 0xA0, 0x40), "\u{26A0}")
                        .on_hover_text(project.problems.join("\n"));
                }
            }
        },
    );
    view.code ^= flip;
    app.editor.notes.clone_from(&project.notes);
    app.editor.shown_types.clone_from(&project.socket_types);
    egui::CentralPanel::no_frame().show(ui, |ui| app.show_canvas(ui));
}

fn build_buttons(ui: &mut egui::Ui, app: &mut EditorApp, project: &Project, runner: &Runner) {
    let phase = runner.phase();
    let idle = phase == Phase::Idle;
    let ctx = ui.ctx().clone();
    let repaint = move || ctx.request_repaint();

    // GNU Radio Companion's keys: F5 generate, F6 execute, F7 kill.
    let (f5, f6, f7) = ui.input(|i| {
        (i.key_pressed(egui::Key::F5), i.key_pressed(egui::Key::F6), i.key_pressed(egui::Key::F7))
    });

    let run = egui::Button::new(RichText::new("\u{25B6} Run").strong().color(Color32::WHITE))
        .fill(Color32::from_rgb(0x2E, 0x7D, 0x32));
    let run = ui.add_enabled(idle, run).on_hover_text("Build, then run the program (F6)");
    if idle && (run.clicked() || f6) {
        runner.start(project.clone(), true, repaint.clone());
        app.status(format!("Building and running {}\u{2026}", project.name));
    }
    let build = ui.add_enabled(idle, egui::Button::new("\u{1F528} Build"));
    if idle && (build.on_hover_text("Write the cargo project and build it (F5)").clicked() || f5) {
        runner.start(project.clone(), false, repaint);
        app.status(format!("Building {}\u{2026}", project.name));
    }
    let stop = ui.add_enabled(!idle, egui::Button::new("\u{23F9} Stop"));
    if !idle && (stop.on_hover_text("Stop the build or the program (F7)").clicked() || f7) {
        runner.stop();
    }
    let state = match phase {
        Phase::Idle => "",
        Phase::Building => "building\u{2026}",
        Phase::Running => "running",
    };
    if !state.is_empty() {
        ui.spinner();
        ui.label(RichText::new(state).weak());
    }
}

/// The generated code. True if its fold button was clicked.
fn show_code(ui: &mut egui::Ui, app: &mut EditorApp, project: &Project, tab: &mut Tab) -> bool {
    ui.add_space(4.0);
    let mut current = *tab;
    let mut folded = false;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut current, Tab::Main, "src/main.rs");
        ui.selectable_value(&mut current, Tab::Cargo, "Cargo.toml");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            folded = fold(ui, "\u{00BB}", "Hide the generated code");
            if ui.button("Copy").clicked() {
                let text = match current {
                    Tab::Main => &project.main_rs,
                    Tab::Cargo => &project.cargo_toml,
                };
                ui.ctx().copy_text(text.clone());
                app.status("Copied to the clipboard.");
            }
            if ui.button("Write").on_hover_text("Write the cargo project without building it").clicked() {
                match runner::write_project(project) {
                    Ok(_) => app.status(format!("Wrote {}", project.dir.display())),
                    Err(e) => app.status_error(format!("Could not write {}: {e}", project.dir.display())),
                }
            }
        });
    });
    *tab = current;
    ui.label(RichText::new(project.dir.display().to_string()).small().weak().monospace());

    for problem in &project.problems {
        ui.colored_label(Color32::from_rgb(0xE0, 0xA0, 0x40), format!("\u{26A0} {problem}"));
    }
    ui.add_space(4.0);
    let text = match current {
        Tab::Main => &project.main_rs,
        Tab::Cargo => &project.cargo_toml,
    };
    egui::ScrollArea::both()
        .id_salt("code-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).monospace().color(Color32::from_rgb(0xCE, 0xD6, 0xC8)))
                    .selectable(true)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
        });
    folded
}

/// The build and program output. True if its fold button was clicked.
fn show_log(ui: &mut egui::Ui, runner: &Runner, project: &Project) -> bool {
    let mut folded = false;
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.strong("Output");
        ui.label(RichText::new(project.binary().display().to_string()).small().weak().monospace());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            folded = fold(ui, "\u{23F7}", "Hide the output");
            if ui.button("Clear").clicked() {
                runner.clear();
            }
        });
    });
    let (_, lines) = runner.lines();
    egui::ScrollArea::vertical()
        .id_salt("log-scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show_rows(ui, 14.0, lines.len(), |ui, rows| {
            for (kind, line) in &lines[rows] {
                let trimmed = line.trim_start();
                let color = if *kind == LineKind::Note {
                    Color32::from_rgb(0x7A, 0xB8, 0xE8)
                } else if trimmed.starts_with("error") {
                    Color32::from_rgb(0xE8, 0x7C, 0x6A)
                } else if trimmed.starts_with("warning") {
                    Color32::from_rgb(0xE0, 0xC0, 0x60)
                } else {
                    Color32::from_gray(0xB8)
                };
                ui.add(
                    egui::Label::new(RichText::new(line).monospace().size(12.0).color(color))
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
            }
        });
    folded
}

// ----------------------------------------------------------------- headless

/// The graph `file` names: a saved graph, `@every` or `@gui`, or with no
/// file the tone the editor opens on. An imported `.grc` comes with a line
/// saying what carried over.
fn graph(file: Option<&str>, library: &NodeLibrary, defs: &[blocks::BlockDef]) -> (Graph, Option<String>) {
    let graph = match file {
        None | Some("@tone") => sample::build(library),
        Some("@every") => sample::every_block(library),
        Some("@gui") => sample::gui_demo(library),
        Some(other) if other.starts_with('@') => {
            eprintln!("no built-in graph {other}; there are @tone, @gui and @every");
            std::process::exit(2);
        }
        Some(path) if path.ends_with(".grc") => {
            let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
                eprintln!("{path}: {e}");
                std::process::exit(2);
            });
            let imported = grc::import(&text, library, defs).unwrap_or_else(|e| {
                eprintln!("{path}: {e}");
                std::process::exit(2);
            });
            let summary = imported.summary();
            eprintln!("{path}: {summary}");
            return (imported.graph, Some(summary));
        }
        Some(path) => load(path, library),
    };
    (graph, None)
}

fn load(path: &str, library: &NodeLibrary) -> Graph {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(2);
    });
    let mut graph: Graph = serde_json::from_str(&text).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(2);
    });
    let repairs = graph.validate(library);
    if !repairs.is_clean() {
        eprintln!("{path}: repaired: {repairs:?}");
    }
    graph
}

fn headless(command: &str, project: Project) -> i32 {
    for problem in &project.problems {
        eprintln!("warning: {problem}");
    }
    let run = match command {
        "--print" => {
            print!("{}", project.main_rs);
            return 0;
        }
        "--build" => false,
        "--run" => true,
        other => {
            eprintln!("unknown option {other}; try --load, --print, --build or --run");
            return 2;
        }
    };
    let runner = Runner::default();
    let (tx, rx) = std::sync::mpsc::channel();
    runner.start(project, run, move || {
        let _ = tx.send(());
    });
    let mut shown = 0;
    loop {
        let _ = rx.recv_timeout(std::time::Duration::from_millis(200));
        let (_, lines) = runner.lines();
        for (_, line) in &lines[shown..] {
            eprintln!("{line}");
        }
        shown = lines.len();
        if runner.phase() == Phase::Idle {
            let failed = lines.iter().any(|(kind, line)| {
                *kind == LineKind::Note && (line.contains("failed") || line.contains("error"))
            });
            return i32::from(failed);
        }
    }
}
