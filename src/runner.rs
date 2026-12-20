//! Writing the generated project to disk, building it with cargo, and running
//! what comes out, without blocking the window.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::codegen::{Project, TOOLCHAIN};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Building,
    Running,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Something this tool says, rather than cargo or the program.
    Note,
    Out,
    Err,
}

#[derive(Default)]
struct Shared {
    phase: Option<Phase>,
    lines: Vec<(LineKind, String)>,
    child: Option<Child>,
    stop: bool,
    /// Bumped on every new line, so the log knows to scroll.
    generation: u64,
}

/// A background build or run, and its log.
#[derive(Clone, Default)]
pub struct Runner {
    shared: Arc<Mutex<Shared>>,
}

/// Run `f` with the shared state locked.
fn with<R>(shared: &Mutex<Shared>, f: impl FnOnce(&mut Shared) -> R) -> R {
    f(&mut shared.lock().unwrap_or_else(|e| e.into_inner()))
}

impl Runner {
    pub fn phase(&self) -> Phase {
        with(&self.shared, |s| s.phase.unwrap_or(Phase::Idle))
    }

    pub fn lines(&self) -> (u64, Vec<(LineKind, String)>) {
        with(&self.shared, |s| (s.generation, s.lines.clone()))
    }

    pub fn clear(&self) {
        with(&self.shared, |s| {
            s.lines.clear();
            s.generation += 1;
        });
    }

    /// Write the project and build it, then run it if `run`.
    pub fn start(&self, project: Project, run: bool, repaint: impl Fn() + Send + Sync + 'static) {
        if self.phase() != Phase::Idle {
            return;
        }
        with(&self.shared, |s| {
            s.phase = Some(Phase::Building);
            s.stop = false;
        });
        let shared = self.shared.clone();
        let repaint = Arc::new(repaint);
        thread::spawn(move || {
            let ok = build_and_run(&shared, &project, run, repaint.clone());
            with(&shared, |s| {
                s.phase = Some(Phase::Idle);
                s.child = None;
            });
            if !ok {
                note(&shared, "Stopped.");
            }
            repaint();
        });
    }

    /// Stop the build or the program.
    pub fn stop(&self) {
        with(&self.shared, |s| {
            s.stop = true;
            if let Some(child) = &mut s.child {
                let _ = child.kill();
            }
        });
    }
}

fn note(shared: &Mutex<Shared>, line: impl Into<String>) {
    push(shared, LineKind::Note, line.into());
}

fn push(shared: &Mutex<Shared>, kind: LineKind, line: String) {
    with(shared, |s| {
        s.lines.push((kind, line));
        s.generation += 1;
        // Enough for any build; a chatty program should not eat memory.
        if s.lines.len() > 20_000 {
            s.lines.drain(..5_000);
        }
    });
}

/// Write a file unless it already says exactly this, so cargo's incremental
/// build is not thrown away by an unchanged rewrite.
fn write_if_changed(path: &Path, content: &str) -> std::io::Result<bool> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == content) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(true)
}

/// The project as files: `Cargo.toml`, `rust-toolchain.toml`, `src/main.rs`.
/// Returns how many changed.
pub fn write_project(project: &Project) -> std::io::Result<usize> {
    let dir = &project.dir;
    let mut changed = 0;
    for (path, content) in [
        (dir.join("Cargo.toml"), project.cargo_toml.as_str()),
        (dir.join("rust-toolchain.toml"), TOOLCHAIN),
        (dir.join("src").join("main.rs"), project.main_rs.as_str()),
    ] {
        changed += usize::from(write_if_changed(&path, content)?);
    }
    Ok(changed)
}

fn build_and_run(
    shared: &Arc<Mutex<Shared>>,
    project: &Project,
    run: bool,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> bool {
    if let Err(e) = write_project(project) {
        note(shared, format!("Could not write {}: {e}", project.dir.display()));
        return true;
    }
    note(shared, format!("Wrote {}", project.dir.display()));

    // An absolute target dir: cargo resolves a relative one against the
    // project, not against where it was started.
    let target = std::path::absolute(&project.target_dir).unwrap_or(project.target_dir.clone());
    let mut cargo = Command::new("cargo");
    clean_toolchain_env(&mut cargo);
    cargo
        .arg("build")
        .args(project.release.then_some("--release"))
        .args(["--color", "never"])
        .current_dir(&project.dir)
        .env("CARGO_TARGET_DIR", &target);
    note(
        shared,
        format!("cargo build{} …", if project.release { " --release" } else { "" }),
    );
    let Some(ok) = supervise(shared, cargo, &repaint) else {
        return false;
    };
    if !ok {
        note(shared, "Build failed.");
        return true;
    }
    note(shared, "Build finished.");
    if !run {
        return true;
    }

    let binary = std::path::absolute(project.binary()).unwrap_or(project.binary());
    with(shared, |s| s.phase = Some(Phase::Running));
    repaint();
    note(shared, format!("Running {}", binary.display()));
    let mut program = Command::new(&binary);
    program.current_dir(&project.dir);
    match supervise(shared, program, &repaint) {
        None => false,
        Some(ok) => {
            note(shared, if ok { "Program finished." } else { "Program exited with an error." });
            true
        }
    }
}

/// Run a command to the end, copying its output into the log. `None` if it
/// was stopped.
fn supervise(
    shared: &Arc<Mutex<Shared>>,
    mut command: Command,
    repaint: &Arc<dyn Fn() + Send + Sync>,
) -> Option<bool> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            note(shared, format!("Could not start {:?}: {e}", command.get_program()));
            return Some(false);
        }
    };
    let readers = [
        child.stdout.take().map(|r| copy(shared.clone(), r, LineKind::Out, repaint.clone())),
        child.stderr.take().map(|r| copy(shared.clone(), r, LineKind::Err, repaint.clone())),
    ];
    with(shared, |s| s.child = Some(child));

    let status = loop {
        let done = with(shared, |s| match &mut s.child {
            Some(child) => child.try_wait().ok().flatten(),
            None => None,
        });
        if let Some(status) = done {
            break status;
        }
        thread::sleep(Duration::from_millis(50));
    };
    for reader in readers.into_iter().flatten() {
        let _ = reader.join();
    }
    let stopped = with(shared, |s| {
        s.child = None;
        s.stop
    });
    if stopped { None } else { Some(status.success()) }
}

fn copy(
    shared: Arc<Mutex<Shared>>,
    from: impl Read + Send + 'static,
    kind: LineKind,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            push(&shared, kind, line);
            repaint();
        }
    })
}

/// Forget the toolchain this app was started under.
///
/// Started by `cargo run`, the app inherits `RUSTUP_TOOLCHAIN` (and `CARGO`,
/// `RUSTC` and the `CARGO_*` build variables) from its own build. The first
/// outranks the generated project's `rust-toolchain.toml`, so a stable-built
/// editor would build FutureSDR with stable and fail on its `#![feature]`s.
fn clean_toolchain_env(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        let Some(key) = key.to_str() else { continue };
        let inherited = matches!(key, "RUSTUP_TOOLCHAIN" | "RUSTUP_TOOLCHAIN_SOURCE" | "CARGO" | "RUSTC" | "RUSTDOC")
            || (key.starts_with("CARGO_") && key != "CARGO_HOME");
        if inherited {
            command.env_remove(key);
        }
    }
}
