//! A graph in, a cargo project out.
//!
//! Every block node becomes one `let`, every wire one line of `connect!`, and
//! every Variable a `let` of its own ahead of them. A generic block's sample
//! type is worked out from what it is wired to, so a Head between a complex
//! source and a complex sink is a `Head::<Complex32>` without being told.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use nodez::{Graph, Node, NodeId, NodeLibrary, Value};

use crate::blocks::{BlockDef, DRIVERS, Item, ParamKind, PortKind};

/// FutureSDR uses unstable features, so it builds only on nightly.
pub const TOOLCHAIN: &str = "[toolchain]\nchannel = \"nightly\"\n";

/// The version of FutureSDR the blocks were checked against.
pub const FUTURESDR: &str = "0.10";

/// Where the GUI sinks' crate is: beside this one, in the same repository.
pub const FSDR_EGUI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fsdr-egui");

/// Where the crate of blocks used in place of stock ones is: beside this one.
pub const FSDR_BLOCKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fsdr-blocks");

/// What a graph generates.
#[derive(Clone, Debug, Default)]
pub struct Project {
    /// The crate's name, which is also the binary's.
    pub name: String,
    /// The directory the crate is written to.
    pub dir: PathBuf,
    /// A target directory shared by every project in the same output
    /// directory, so FutureSDR is compiled once rather than once per graph.
    pub target_dir: PathBuf,
    pub release: bool,
    pub main_rs: String,
    pub cargo_toml: String,
    pub problems: Vec<String>,
    /// The nodes that end up in the program.
    pub contributing: HashSet<NodeId>,
    /// What each wired number input reads, for the editor to show on hover,
    /// since a wired input has no value box of its own.
    pub notes: HashMap<nodez::SocketRef, String>,
    /// The sample type each generic stream port turned out to carry, for
    /// the editor to color it by.
    pub socket_types: HashMap<(nodez::SocketRef, nodez::SocketKind), nodez::DataTypeId>,
}

impl Project {
    /// The built executable.
    pub fn binary(&self) -> PathBuf {
        let profile = if self.release { "release" } else { "debug" };
        let exe = format!("{}{}", self.name, std::env::consts::EXE_SUFFIX);
        self.target_dir.join(profile).join(exe)
    }
}

pub fn generate(shown: &Graph, library: &NodeLibrary, defs: &[BlockDef]) -> Project {
    let graph = shown.flatten(library);
    Generator::new(&graph, library, defs).run(shown)
}

/// One end of a type constraint: a fixed type, or a block's type variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Term {
    Fixed(&'static str),
    Var(NodeId, &'static str),
}

struct Generator<'a> {
    graph: &'a Graph,
    library: &'a NodeLibrary,
    defs: &'a [BlockDef],
    problems: Vec<String>,
    /// Nodes in the program, upstream first.
    order: Vec<NodeId>,
    names: HashMap<NodeId, String>,
    notes: HashMap<nodez::SocketRef, String>,
    /// Union-find over type variables, and what each class is bound to.
    parent: HashMap<Term, Term>,
    bound: HashMap<Term, &'static str>,
}

impl<'a> Generator<'a> {
    fn new(graph: &'a Graph, library: &'a NodeLibrary, defs: &'a [BlockDef]) -> Self {
        Self {
            graph,
            library,
            defs,
            problems: Vec::new(),
            order: Vec::new(),
            names: HashMap::new(),
            notes: HashMap::new(),
            parent: HashMap::new(),
            bound: HashMap::new(),
        }
    }

    fn def(&self, node: NodeId) -> Option<&'a BlockDef> {
        let template = self.graph.template_of(self.library, node)?;
        self.defs.iter().find(|def| def.id == template.id)
    }

    fn node(&self, node: NodeId) -> &'a Node {
        self.graph.node(node).expect("ids come from the graph")
    }

    fn label(&self, node: NodeId) -> String {
        match self.names.get(&node) {
            Some(name) => name.clone(),
            None => format!("\u{201C}{}\u{201D}", self.node(node).title),
        }
    }

    fn run(mut self, shown: &Graph) -> Project {
        let mut project = self.options();
        self.imported();
        self.order();
        self.name_nodes();
        self.infer_types();
        self.check_ports();

        let mut uses: Vec<&str> = vec!["anyhow::Result"];
        let mut features: Vec<&str> = Vec::new();
        let mut gui = false;
        let mut variables = String::new();
        let mut blocks = String::new();
        for &id in &self.order.clone() {
            let def = self.def(id).expect("ordered nodes have defs");
            let name = self.names[&id].clone();
            if def.id == "variable" {
                let value = self.param_code(id, def, def.param("value").expect("has value"));
                let _ = writeln!(variables, "    let {name}: f64 = {value};");
                continue;
            }
            let code = self.construct(id, def);
            let _ = writeln!(blocks, "    let {name} = {code};");
            if def.control && self.value_used(id, &name) {
                // Read before `connect!` takes the block.
                let _ = writeln!(blocks, "    let {name}_value = {name}.value();");
            }
            uses.extend(&def.uses);
            features.extend(&def.features);
            gui |= def.gui;
            if def.param("driver").is_some() {
                features.push(self.driver(id).1);
            }
        }
        uses.push("futuresdr::prelude::*");
        if gui {
            uses.push("fsdr_egui::Gui");
        }
        uses.sort_unstable();
        uses.dedup();
        features.sort_unstable();
        features.dedup();

        let mut main = String::new();
        main.push_str("// Generated by futuresdr-companion. Edits here are overwritten.\n\n");
        for line in &uses {
            let _ = writeln!(main, "use {line};");
        }
        main.push_str("\nfn main() -> Result<()> {\n");
        if !variables.is_empty() {
            main.push_str(&variables);
            main.push('\n');
        }
        if gui {
            let _ = writeln!(main, "    let gui = Gui::new({:?});", project.name);
        }
        main.push_str("    let mut fg = Flowgraph::new();\n\n");
        if blocks.is_empty() {
            self.problems
                .push("There are no blocks yet: add some from the palette or with Shift+A.".into());
        } else {
            main.push_str(&blocks);
            main.push('\n');
            let _ = writeln!(main, "    connect!(fg,\n{}    );\n", self.connections());
        }
        if gui {
            // The window runs on this thread and the flowgraph beside it.
            main.push_str("    fsdr_egui::run(gui, fg)?;\n    Ok(())\n}\n");
        } else {
            main.push_str("    Runtime::new().run(fg)?;\n    Ok(())\n}\n");
        }

        let blocks_crate = uses.iter().any(|u| u.starts_with("fsdr_blocks::"));
        project.cargo_toml = cargo_toml(&project.name, &features, gui, blocks_crate);
        project.main_rs = main;
        let socket_types = self.resolved_ports();
        project.problems = self.problems;
        // Groups are flattened before generating, so the nodes in the program
        // carry new ids; light up the ones that are on the canvas as drawn.
        project.contributing = self
            .order
            .iter()
            .copied()
            .filter(|id| shown.contains_node(*id))
            .collect();
        project.socket_types = socket_types
            .into_iter()
            .filter(|((socket, _), _)| shown.contains_node(socket.node))
            .collect();
        project.notes = self.notes.into_iter().filter(|(socket, _)| shown.contains_node(socket.node)).collect();
        project
    }

    /// The project's name and place, from the Options node.
    fn options(&mut self) -> Project {
        let options: Vec<&Node> = self
            .graph
            .nodes()
            .filter(|node| self.def(node.id).is_some_and(|def| def.id == "options"))
            .collect();
        if options.len() > 1 {
            self.problems
                .push(format!("{} Options nodes; only the first is used.", options.len()));
        }
        let text = |name: &str, default: &str| {
            options
                .first()
                .and_then(|node| node.param(name))
                .and_then(|value| value.as_str().map(str::to_owned))
                .filter(|text| !text.trim().is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        let release = options
            .first()
            .and_then(|node| node.param("release"))
            .and_then(|value| value.as_bool())
            .unwrap_or(true);

        let name = crate_name(&text("name", "flowgraph"));
        let out = PathBuf::from(text("out_dir", "flowgraphs"));
        Project {
            dir: out.join(&name),
            target_dir: out.join("target"),
            name,
            release,
            ..Project::default()
        }
    }

    /// What an import of a GNU Radio flowgraph left to do: its placeholders
    /// and its warnings, until they are dealt with.
    fn imported(&mut self) {
        for node in self.graph.nodes() {
            let Some(def) = self.def(node.id) else { continue };
            let title = &node.title;
            if def.placeholder {
                self.problems.push(format!(
                    "\u{201C}{title}\u{201D} is a GNU Radio block with no FutureSDR block yet: replace it, or delete it."
                ));
            } else if node.comment.lines().any(|line| line.starts_with('\u{26A0}')) {
                self.problems.push(format!(
                    "\u{201C}{title}\u{201D} has a \u{26A0} under it: check it, then right-click \u{203A} Comment\u{2026} to clear it."
                ));
            }
        }
    }

    /// Blocks and variables, upstream first, leaving out muted nodes and
    /// those that are not part of the program.
    fn order(&mut self) {
        let order = self.topological_by_position();
        self.order = order
            .into_iter()
            .filter(|&id| !self.node(id).muted)
            .filter(|&id| self.def(id).is_some_and(|def| def.is_block() || def.id == "variable"))
            .collect();
    }

    /// Upstream first, and otherwise left to right as drawn, so the program
    /// reads in the order the canvas does.
    fn topological_by_position(&mut self) -> Vec<NodeId> {
        let mut waiting: HashMap<NodeId, usize> = self.graph.node_ids().map(|id| (id, 0)).collect();
        for c in self.graph.connections() {
            *waiting.entry(c.to.node).or_default() += 1;
        }
        let key = |id: NodeId| {
            let p = self.node(id).position;
            (p.x, p.y, id.0)
        };
        let mut ready: Vec<NodeId> = waiting.iter().filter(|(_, n)| **n == 0).map(|(id, _)| *id).collect();
        let mut order = Vec::new();
        while !ready.is_empty() {
            // Few enough nodes that a sort per step costs nothing.
            ready.sort_by(|a, b| key(*b).partial_cmp(&key(*a)).unwrap_or(std::cmp::Ordering::Equal));
            let next = ready.pop().expect("not empty");
            order.push(next);
            for c in self.graph.connections().filter(|c| c.from.node == next) {
                let n = waiting.get_mut(&c.to.node).expect("every node counted");
                *n -= 1;
                if *n == 0 {
                    ready.push(c.to.node);
                }
            }
        }
        if order.len() < waiting.len() {
            self.problems.push("Some blocks feed themselves in a loop: a flowgraph cannot.".into());
            let placed: HashSet<NodeId> = order.iter().copied().collect();
            order.extend(self.graph.node_ids().filter(|id| !placed.contains(id)));
        }
        order
    }

    /// A Rust name for every block and variable: the node's title, which can
    /// be renamed by double-clicking it, or a Variable's Name.
    fn name_nodes(&mut self) {
        let mut taken: HashSet<String> = ["fg", "gui", "main", "Result"].map(String::from).into();
        // A control's live value is `<name>_value`, so that name is taken too.
        let controls: HashSet<NodeId> =
            self.order.iter().copied().filter(|&id| self.def(id).is_some_and(|d| d.control)).collect();
        for &id in &self.order {
            let def = self.def(id).expect("ordered nodes have defs");
            let node = self.node(id);
            let wanted = if def.id == "variable" {
                let name = node
                    .param("name")
                    .and_then(|value| value.as_str().map(rust_name))
                    .unwrap_or_default();
                if taken.contains(&name) {
                    self.problems
                        .push(format!("Two variables are called {name}; the second is renamed."));
                }
                name
            } else {
                rust_name(&node.title)
            };
            let wanted = if wanted.is_empty() { "block".to_owned() } else { wanted };
            let is_range = controls.contains(&id);
            let free = |name: &String| !taken.contains(name) && !(is_range && taken.contains(&format!("{name}_value")));
            let mut name = wanted.clone();
            let mut n = 1;
            while !free(&name) {
                n += 1;
                name = format!("{wanted}_{n}");
            }
            if is_range {
                taken.insert(format!("{name}_value"));
            }
            taken.insert(name.clone());
            self.names.insert(id, name);
        }
    }

    /// Whether a control's live value is read: wired into a number, or named
    /// in some block's Rust.
    fn value_used(&self, control: NodeId, name: &str) -> bool {
        let value = format!("{name}_value");
        let wired = self.graph.connections().any(|c| {
            c.from.node == control && c.from.socket == "value" && self.in_program(c.to.node)
        });
        wired
            || self.order.iter().any(|&id| {
                let (node, def) = (self.node(id), self.def(id).expect("ordered nodes have defs"));
                def.params.iter().filter(|p| matches!(p.kind, ParamKind::Code)).any(|p| {
                    node.param(p.name).and_then(|v| v.as_str().map(|code| code.contains(&value))).unwrap_or(false)
                })
            })
    }

    // ------------------------------------------------------------- types

    fn find(&mut self, term: Term) -> Term {
        let parent = *self.parent.get(&term).unwrap_or(&term);
        if parent == term {
            return term;
        }
        let root = self.find(parent);
        self.parent.insert(term, root);
        root
    }

    fn resolved(&mut self, term: Term) -> Option<&'static str> {
        match term {
            Term::Fixed(ty) => Some(ty),
            Term::Var(..) => match self.find(term) {
                Term::Fixed(ty) => Some(ty),
                root => self.bound.get(&root).copied(),
            },
        }
    }

    /// Say that `a` and `b` carry the same samples, or explain why not.
    fn unify(&mut self, a: Term, b: Term, why: String) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb {
            return;
        }
        match (self.resolved(ra), self.resolved(rb)) {
            (Some(x), Some(y)) if x != y => {
                self.problems.push(format!("{why}: {x} does not fit {y}."));
                return;
            }
            _ => {}
        }
        let ty = self.resolved(ra).or(self.resolved(rb));
        // A fixed type is always its own root, so it stays one.
        let (child, root) = if matches!(ra, Term::Fixed(_)) { (rb, ra) } else { (ra, rb) };
        self.parent.insert(child, root);
        if let (Some(ty), Term::Var(..)) = (ty, root) {
            self.bound.insert(root, ty);
        }
    }

    fn term(&self, node: NodeId, port: &str) -> Option<Term> {
        match self.def(node)?.port(port)?.kind {
            PortKind::Stream(Item::Fixed(ty)) => Some(Term::Fixed(ty)),
            PortKind::Stream(Item::Var(var)) => Some(Term::Var(node, var)),
            PortKind::Message => None,
        }
    }

    fn infer_types(&mut self) {
        // Types set on the blocks themselves.
        for &id in &self.order.clone() {
            let def = self.def(id).expect("ordered nodes have defs");
            for param in &def.params {
                let ParamKind::Type { var, .. } = param.kind else { continue };
                let chosen = self.choice(id, param.name);
                if let Some(ty) = crate::blocks::ITEM_TYPES.iter().find(|ty| **ty == chosen) {
                    let why = format!("the type set on {}", self.label(id));
                    self.unify(Term::Var(id, var), Term::Fixed(ty), why);
                }
            }
        }
        // And the wires between them.
        for connection in self.stream_links() {
            let (from, to) = (connection.from.clone(), connection.to.clone());
            let (Some(a), Some(b)) = (self.term(from.node, &from.socket), self.term(to.node, &to.socket)) else {
                continue;
            };
            let why = format!("{} \u{2192} {}", self.label(from.node), self.label(to.node));
            self.unify(a, b, why);
        }
        // Whatever is left could not be worked out.
        for &id in &self.order.clone() {
            let def = self.def(id).expect("ordered nodes have defs");
            let vars: HashSet<&str> = def
                .inputs
                .iter()
                .chain(&def.outputs)
                .filter_map(|port| match port.kind {
                    PortKind::Stream(Item::Var(var)) => Some(var),
                    _ => None,
                })
                .collect();
            for var in vars {
                if self.resolved(Term::Var(id, var)).is_none() {
                    self.problems.push(format!(
                        "Can't tell what samples {} carries: wire it to a block with a type, or set one.",
                        self.label(id)
                    ));
                }
            }
        }
    }

    /// Every generic stream port whose type was worked out, with the socket
    /// type of what it carries.
    fn resolved_ports(&mut self) -> Vec<((nodez::SocketRef, nodez::SocketKind), nodez::DataTypeId)> {
        let mut found = Vec::new();
        for &id in &self.order.clone() {
            let def = self.def(id).expect("ordered nodes have defs");
            let sides = [(&def.inputs, nodez::SocketKind::Input), (&def.outputs, nodez::SocketKind::Output)];
            for (ports, kind) in sides {
                for port in ports {
                    let PortKind::Stream(Item::Var(var)) = port.kind else { continue };
                    let Some(ty) = self.resolved(Term::Var(id, var)) else { continue };
                    if let Some(ty) = self.library.types.id(ty) {
                        found.push(((nodez::SocketRef::new(id, port.name), kind), ty));
                    }
                }
            }
        }
        found
    }

    fn var_type(&mut self, node: NodeId, var: &str) -> String {
        let var = if var == "U" { "U" } else { "T" };
        self.resolved(Term::Var(node, var)).unwrap_or("_").to_owned()
    }

    // ------------------------------------------------------------- ports

    /// What a wired number reads, in a line: `samp_rate = 48000`, or a
    /// control's live value.
    fn source_note(&self, source: NodeId, code: &str, live: bool) -> String {
        let Some(def) = self.def(source) else { return code.to_owned() };
        if def.control {
            let title = self.node(source).param("title").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
            let kind = def.label.to_lowercase();
            let how = if live { "follows" } else { "starts at" };
            return format!("{code}: {how} the {kind} \u{201C}{title}\u{201D}");
        }
        if def.id == "variable" {
            let fed = self.graph.connections().find(|c| c.to.node == source && c.to.socket == "value");
            let value = match fed.and_then(|c| self.names.get(&c.from.node)) {
                Some(other) => other.clone(),
                None => {
                    let value = self.node(source).input_value("value").map(|v| v.into_owned());
                    number(&value.unwrap_or(Value::Float(0.0)), "f64").trim_end_matches(".0").to_owned()
                }
            };
            return format!("{code} = {value}");
        }
        code.to_owned()
    }

    fn in_program(&self, node: NodeId) -> bool {
        self.names.contains_key(&node)
    }

    /// Wires between blocks in the program, upstream first.
    fn links(&self) -> Vec<&'a nodez::Connection> {
        let position: HashMap<NodeId, usize> =
            self.order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let mut links: Vec<&nodez::Connection> = self
            .graph
            .connections()
            .filter(|c| self.in_program(c.from.node) && self.in_program(c.to.node))
            .collect();
        links.sort_by_key(|c| (position[&c.from.node], position[&c.to.node], c.order));
        links
    }

    fn stream_links(&self) -> Vec<&'a nodez::Connection> {
        self.links()
            .into_iter()
            .filter(|c| self.term(c.to.node, &c.to.socket).is_some())
            .collect()
    }

    /// FutureSDR refuses to start with a stream port left unwired.
    fn check_ports(&mut self) {
        let links = self.stream_links();
        for &id in &self.order {
            let def = self.def(id).expect("ordered nodes have defs");
            let streams = |ports: &'a [crate::blocks::Port]| {
                ports.iter().filter(|p| matches!(p.kind, PortKind::Stream(_)))
            };
            for port in streams(&def.inputs) {
                if !links.iter().any(|c| c.to.node == id && c.to.socket == port.name) {
                    let label = self.label(id);
                    self.problems.push(format!("{label}'s input {} is not connected.", port.name));
                }
            }
            for port in streams(&def.outputs) {
                if !links.iter().any(|c| c.from.node == id && c.from.socket == port.name) {
                    let label = self.label(id);
                    self.problems.push(format!(
                        "{label}'s output {} is not connected (end it in a Null Sink if it is unused).",
                        port.name
                    ));
                }
            }
        }
    }

    /// The body of `connect!`: one line per wire, and a line of its own for a
    /// block wired to nothing, so it is still added to the flowgraph.
    fn connections(&self) -> String {
        let mut out = String::new();
        let mut wired: HashSet<NodeId> = HashSet::new();
        for c in self.links() {
            let Some(kind) = self.def(c.to.node).and_then(|d| d.port(&c.to.socket)).map(|p| p.kind)
            else {
                continue; // a Variable into a parameter
            };
            let (from, to) = (&self.names[&c.from.node], &self.names[&c.to.node]);
            let (arrow, out_default, in_default) = match kind {
                PortKind::Stream(_) => (">", "output", "input"),
                PortKind::Message => ("|", "out", "in"),
            };
            let source = if c.from.socket == out_default {
                from.clone()
            } else {
                format!("{from}.{}", c.from.socket)
            };
            // The macro reads a destination as `port.block`.
            let target = if c.to.socket == in_default {
                to.clone()
            } else {
                format!("{}.{to}", c.to.socket)
            };
            let _ = writeln!(out, "        {source} {arrow} {target};");
            wired.insert(c.from.node);
            wired.insert(c.to.node);
        }
        for id in &self.order {
            if self.def(*id).is_some_and(BlockDef::is_block) && !wired.contains(id) {
                let _ = writeln!(out, "        {};", self.names[id]);
            }
        }
        out
    }

    // ------------------------------------------------------------ values

    fn choice(&self, node: NodeId, param: &str) -> String {
        self.node(node)
            .param(param)
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    /// The node's driver, as (label, cargo feature, `driver=` value).
    fn driver(&self, node: NodeId) -> (&'static str, &'static str, &'static str) {
        let chosen = self.choice(node, "driver");
        *DRIVERS
            .iter()
            .find(|(label, ..)| *label == chosen)
            .unwrap_or(&DRIVERS[0])
    }

    /// The block's constructor, with every `$name` filled in.
    fn construct(&mut self, node: NodeId, def: &BlockDef) -> String {
        let mut out = String::new();
        let mut rest = def.code;
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            let tail = &rest[at + 1..];
            let len = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(tail.len());
            let key = &tail[..len];
            let value = match def.param(key) {
                Some(param) => self.param_code(node, def, param),
                None if key == "T" || key == "U" => self.var_type(node, key),
                None => format!("${key}"),
            };
            out.push_str(&value);
            rest = &tail[len..];
        }
        out.push_str(rest);
        out
    }

    /// One parameter as Rust.
    fn param_code(&mut self, node: NodeId, def: &BlockDef, param: &crate::blocks::Param) -> String {
        let value = |name: &str| self.node(node).param(name).map(|v| v.into_owned());
        match &param.kind {
            ParamKind::Number { rust, optional, live, .. } => {
                let wire = self
                    .graph
                    .connections()
                    .find(|c| c.to.node == node && c.to.socket == param.name);
                if let Some(c) = wire
                    && let Some(name) = self.names.get(&c.from.node)
                {
                    let from_range = self.def(c.from.node).is_some_and(|d| d.control);
                    let name = if from_range { format!("{name}_value.get()") } else { name.clone() };
                    if from_range && !live {
                        let label = self.label(node);
                        self.problems.push(format!(
                            "{label} reads its {} once, when it is made, so the control only sets where it starts. \
                             Wire the control's message output to a message input instead, if the block has one.",
                            param.label
                        ));
                    }
                    let note = self.source_note(c.from.node, &name, *live);
                    self.notes.insert(nodez::SocketRef::new(node, param.name), note);
                    // The source is labelled by its name in the program, which
                    // is what a stubbed wire shows at each end.
                    let source = self.names[&c.from.node].clone();
                    self.notes.insert(c.from.clone(), source);
                    let value = if *rust == "f64" { name } else { format!("{name} as {rust}") };
                    return if *optional { format!("Some({value}).filter(|n| *n != 0)") } else { value };
                }
                let value = self.node(node).input_value(param.name).map(|v| v.into_owned());
                let literal = number(value.as_ref().unwrap_or(&param.default), rust);
                match (*optional, literal.as_str()) {
                    (false, _) => literal,
                    (true, "0") => "None".to_owned(),
                    (true, _) => format!("Some({literal})"),
                }
            }
            ParamKind::Text | ParamKind::LongText => {
                let text = value(param.name).and_then(|v| v.as_str().map(str::to_owned));
                format!("{:?}", text.unwrap_or_default())
            }
            ParamKind::Code => {
                let code = value(param.name)
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                if code.trim().is_empty() {
                    let label = self.label(node);
                    self.problems.push(format!("{label} needs its {} filled in.", param.label));
                }
                code
            }
            ParamKind::Bool => {
                let on = value(param.name).and_then(|v| v.as_bool()).unwrap_or(false);
                on.to_string()
            }
            ParamKind::Choice(options) => {
                let chosen = self.choice(node, param.name);
                let (_, code) = options
                    .iter()
                    .find(|(label, _)| *label == chosen)
                    .unwrap_or(&options[0]);
                (*code).to_owned()
            }
            ParamKind::Options => {
                let text = self.choice(node, param.name);
                let (options, bad) = options(&text);
                if options.is_empty() {
                    let label = self.label(node);
                    self.problems.push(format!("{label} has no options."));
                }
                for item in bad {
                    let label = self.label(node);
                    self.problems.push(format!("{label}: \u{201C}{item}\u{201D} is not label=number."));
                }
                let items: Vec<String> = options
                    .iter()
                    .map(|(label, value)| format!("({label:?}, {})", number(&Value::Float(*value), "f64")))
                    .collect();
                format!("&[{}]", items.join(", "))
            }
            ParamKind::Driver => {
                let (.., driver) = self.driver(node);
                let extra = self.choice(node, "args");
                let args = match extra.trim() {
                    "" => format!("driver={driver}"),
                    extra => format!("driver={driver},{extra}"),
                };
                format!("{args:?}")
            }
            ParamKind::Type { var, .. } => {
                let _ = def;
                self.var_type(node, var)
            }
        }
    }
}

/// A chooser's options: `label=value` pairs, bare labels numbered from 0,
/// bare numbers labelled with themselves. Also the items that did not parse.
fn options(text: &str) -> (Vec<(String, f64)>, Vec<String>) {
    let mut options = Vec::new();
    let mut bad = Vec::new();
    for item in text.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        let index = options.len() as f64;
        match item.split_once('=') {
            Some((label, value)) => match value.trim().parse::<f64>() {
                Ok(value) => options.push((label.trim().to_owned(), value)),
                Err(_) => bad.push(item.to_owned()),
            },
            None => match item.parse::<f64>() {
                Ok(value) => options.push((item.to_owned(), value)),
                Err(_) => options.push((item.to_owned(), index)),
            },
        }
    }
    (options, bad)
}

/// A number as a Rust literal for a parameter of type `rust`. Literals are
/// left unsuffixed: the constructor's signature gives them their type.
fn number(value: &Value, rust: &str) -> String {
    let float = match value {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        _ => 0.0,
    };
    if rust.starts_with('f') {
        let text = format!("{float:?}");
        if text.contains(['.', 'e', 'E']) || text.contains("inf") || text.contains("NaN") {
            text
        } else {
            format!("{text}.0")
        }
    } else {
        format!("{}", float.round() as i64)
    }
}

fn cargo_toml(name: &str, features: &[&str], gui: bool, blocks: bool) -> String {
    let futuresdr = if features.is_empty() {
        format!("\"{FUTURESDR}\"")
    } else {
        let list: Vec<String> = features.iter().map(|f| format!("\"{f}\"")).collect();
        format!("{{ version = \"{FUTURESDR}\", features = [{}] }}", list.join(", "))
    };
    let mut extra = String::new();
    if blocks {
        let _ = writeln!(extra, "fsdr-blocks = {{ path = '{FSDR_BLOCKS}' }}");
    }
    if gui {
        let _ = writeln!(extra, "fsdr-egui = {{ path = '{FSDR_EGUI}' }}");
    }
    format!(
        "# Generated by futuresdr-companion. Edits here are overwritten.\n\
         [package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\nanyhow = \"1\"\nfuturesdr = {futuresdr}\n{extra}\n\
         # Not part of any enclosing workspace.\n[workspace]\n"
    )
}

/// A cargo package name: lowercase letters, digits, `_` and `-`.
fn crate_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '_' })
        .collect();
    match cleaned.chars().next() {
        None => "flowgraph".to_owned(),
        Some(c) if c.is_ascii_digit() => format!("fg_{cleaned}"),
        Some(_) => cleaned,
    }
}

/// A snake_case Rust identifier.
fn rust_name(title: &str) -> String {
    let mut out = String::new();
    for c in title.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let out = out.trim_end_matches('_').to_owned();
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        return format!("_{out}");
    }
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "box", "break", "const", "continue", "crate", "dyn", "else",
        "enum", "extern", "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match",
        "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super",
        "trait", "true", "type", "unsafe", "use", "where", "while", "yield",
    ];
    if KEYWORDS.contains(&out.as_str()) { format!("{out}_") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(rust_name("Signal Source"), "signal_source");
        assert_eq!(rust_name("  FM -> audio! "), "fm_audio");
        assert_eq!(rust_name("type"), "type_");
        assert_eq!(rust_name("2nd"), "_2nd");
        assert_eq!(crate_name("My Radio"), "my_radio");
    }

    #[test]
    fn chooser_options() {
        let (parsed, bad) = options("AM=0, FM = 1.5, USB");
        assert_eq!(parsed, vec![("AM".into(), 0.0), ("FM".into(), 1.5), ("USB".into(), 2.0)]);
        assert!(bad.is_empty());
        let (parsed, bad) = options("8, 16, x=y");
        assert_eq!(parsed, vec![("8".into(), 8.0), ("16".into(), 16.0)]);
        assert_eq!(bad, vec!["x=y".to_owned()]);
    }

    #[test]
    fn numbers() {
        assert_eq!(number(&Value::Float(48000.0), "f32"), "48000.0");
        assert_eq!(number(&Value::Float(1e9), "f64"), "1000000000.0");
        assert_eq!(number(&Value::Int(1024), "usize"), "1024");
        assert_eq!(number(&Value::Int(-3), "isize"), "-3");
        assert_eq!(number(&Value::Float(2.6), "u32"), "3");
    }
}
