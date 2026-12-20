//! Import of GNU Radio Companion flowgraphs, `.grc` files: the XML GNU Radio
//! 3.7 wrote and the YAML of 3.8 and later.
//!
//! Each GRC block becomes the FutureSDR block that does the same job, with
//! its settings worked out from GRC's Python where that can be done here.
//! What does not carry over is said in a comment under the node: a line
//! starting with ⚠ for something lost or changed, which the generator lists
//! as a problem until the comment is cleared, and a plain line for a note.
//! A block with no FutureSDR equivalent becomes a placeholder that keeps its
//! wires and settings, so it can be replaced by hand.

mod expr;

use std::collections::{HashMap, HashSet};

use nodez::{Graph, NodeId, NodeLibrary, Value, egui::pos2};

use crate::blocks::{BlockDef, DRIVERS, ITEM_TYPES, ParamKind, PortKind};
use expr::Num;

/// GRC's canvas is denser than the editor's: its blocks are smaller.
const SCALE: f32 = 1.6;

/// What an import made, and a line about it for the status bar.
pub struct Imported {
    pub graph: Graph,
    pub blocks: usize,
    /// Blocks with no FutureSDR equivalent, kept as placeholders.
    pub placeholders: usize,
    /// Nodes with a ⚠ under them.
    pub warned: usize,
}

impl Imported {
    pub fn summary(&self) -> String {
        let mut text = format!("Imported {} GNU Radio blocks", self.blocks);
        if self.placeholders > 0 {
            text += &format!(", {} with no FutureSDR block yet", self.placeholders);
        }
        if self.warned > 0 {
            text += &format!("; {} nodes have a \u{26A0} under them saying what changed", self.warned);
        }
        text + "."
    }
}

/// Read a `.grc` file and make the editor's graph from it.
pub fn import(text: &str, library: &NodeLibrary, defs: &[BlockDef]) -> Result<Imported, String> {
    let mut flowgraph = parse(text)?;
    flowgraph.unvirtualize();
    let mut import = Import {
        library,
        defs,
        python2: flowgraph.python2,
        graph: Graph::new(),
        env: HashMap::new(),
        values: HashMap::new(),
        controls: HashSet::new(),
        nodes: HashMap::new(),
        notes: HashMap::new(),
        placeholders: 0,
    };
    import.work_out_variables(&flowgraph.blocks);
    // Values first, so the blocks that read them can be wired to them.
    let (values, rest): (Vec<&Block>, Vec<&Block>) = flowgraph.blocks.iter().partition(|b| is_value(&b.key));
    for block in &values {
        import.value_node(block);
    }
    for block in &values {
        import.value_settings(block);
    }
    for block in &rest {
        import.block(block);
    }
    // GRC lets a disabled block's wire share an input with a live one, and
    // ignores it. Wire the live ones first, so they are the ones kept.
    let off: HashSet<&str> =
        flowgraph.blocks.iter().filter(|b| b.state == State::Disabled).map(|b| b.id.as_str()).collect();
    let (live, dead): (Vec<&Link>, Vec<&Link>) =
        flowgraph.links.iter().partition(|l| !off.contains(l.from.as_str()) && !off.contains(l.to.as_str()));
    for link in live.into_iter().chain(dead) {
        import.link(link);
    }
    let warned = import.finish();
    settle(&mut import.graph, library);
    Ok(Imported {
        blocks: flowgraph.blocks.len(),
        placeholders: import.placeholders,
        warned,
        graph: import.graph,
    })
}

// ------------------------------------------------------------------ reading

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Enabled,
    Disabled,
    Bypassed,
}

#[derive(Clone, Debug, Default)]
struct Block {
    key: String,
    id: String,
    params: HashMap<String, String>,
    at: (f32, f32),
    state: State,
}

impl Block {
    /// A parameter as written, or `None` when it is missing or blank.
    fn get(&self, name: &str) -> Option<&str> {
        self.params.get(name).map(|v| v.trim()).filter(|v| !v.is_empty())
    }
}

#[derive(Clone, Debug)]
struct Link {
    from: String,
    from_port: String,
    to: String,
    to_port: String,
}

struct Flowgraph {
    blocks: Vec<Block>,
    links: Vec<Link>,
    /// Written by GNU Radio 3.7, whose Python was Python 2.
    python2: bool,
}

fn parse(text: &str) -> Result<Flowgraph, String> {
    if text.trim_start().starts_with('<') { parse_xml(text) } else { parse_yaml(text) }
}

fn parse_xml(text: &str) -> Result<Flowgraph, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("flow_graph") {
        return Err("not a GNU Radio Companion flowgraph: there is no <flow_graph>".into());
    }
    let child = |node: roxmltree::Node, name: &str| {
        node.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).unwrap_or("").to_owned()
    };
    let mut blocks = Vec::new();
    for node in root.children().filter(|n| n.has_tag_name("block")) {
        let mut params: HashMap<String, String> = node
            .children()
            .filter(|n| n.has_tag_name("param"))
            .map(|p| (child(p, "key"), child(p, "value")))
            .collect();
        let numbers: Vec<f32> = params
            .get("_coordinate")
            .map(|c| c.split(|ch: char| !(ch.is_ascii_digit() || ch == '.' || ch == '-')).filter_map(|n| n.parse().ok()).collect())
            .unwrap_or_default();
        let state = match params.get("_enabled").map(String::as_str) {
            Some("False" | "0") => State::Disabled,
            Some("2") => State::Bypassed,
            _ => State::Enabled,
        };
        blocks.push(Block {
            key: child(node, "key"),
            id: params.remove("id").unwrap_or_default(),
            at: (numbers.first().copied().unwrap_or(0.0), numbers.get(1).copied().unwrap_or(0.0)),
            state,
            params,
        });
    }
    let links = root
        .children()
        .filter(|n| n.has_tag_name("connection"))
        .map(|c| Link {
            from: child(c, "source_block_id"),
            from_port: child(c, "source_key"),
            to: child(c, "sink_block_id"),
            to_port: child(c, "sink_key"),
        })
        .collect();
    Ok(Flowgraph { blocks, links, python2: true })
}

fn parse_yaml(text: &str) -> Result<Flowgraph, String> {
    use yaml_rust2::{Yaml, YamlLoader};
    let docs = YamlLoader::load_from_str(text).map_err(|e| e.to_string())?;
    let doc = docs.first().ok_or("the file is empty")?;
    if doc["blocks"].as_vec().is_none() && doc["options"].is_badvalue() {
        return Err("not a GNU Radio Companion flowgraph: there are no blocks or options".into());
    }
    fn scalar(y: &Yaml) -> String {
        match y {
            Yaml::String(s) | Yaml::Real(s) => s.clone(),
            Yaml::Integer(i) => i.to_string(),
            Yaml::Boolean(b) => if *b { "True" } else { "False" }.to_owned(),
            Yaml::Array(items) => format!("[{}]", items.iter().map(scalar).collect::<Vec<_>>().join(", ")),
            _ => String::new(),
        }
    }
    let number = |y: &Yaml| y.as_f64().or_else(|| y.as_i64().map(|i| i as f64)).unwrap_or(0.0) as f32;
    let block = |key: String, id: String, y: &Yaml| {
        let params = y["parameters"]
            .as_hash()
            .map(|h| h.iter().map(|(k, v)| (scalar(k), scalar(v))).collect())
            .unwrap_or_default();
        let at = &y["states"]["coordinate"];
        let state = match y["states"]["state"].as_str() {
            Some("disabled") => State::Disabled,
            Some("bypassed") => State::Bypassed,
            _ => State::Enabled,
        };
        Block { key, id, params, at: (number(&at[0]), number(&at[1])), state }
    };
    let mut blocks = Vec::new();
    if !doc["options"].is_badvalue() {
        let options = &doc["options"];
        blocks.push(block("options".into(), scalar(&options["parameters"]["id"]), options));
    }
    for b in doc["blocks"].as_vec().into_iter().flatten() {
        blocks.push(block(scalar(&b["id"]), scalar(&b["name"]), b));
    }
    let links = doc["connections"]
        .as_vec()
        .into_iter()
        .flatten()
        .filter_map(|c| match c.as_vec()?.as_slice() {
            [a, b, c, d] => Some(Link { from: scalar(a), from_port: scalar(b), to: scalar(c), to_port: scalar(d) }),
            _ => None,
        })
        .collect();
    Ok(Flowgraph { blocks, links, python2: false })
}

impl Flowgraph {
    /// GRC's virtual sinks and sources are a wire drawn as two ends with a
    /// name: join the ends back into wires.
    fn unvirtualize(&mut self) {
        let stream = |b: &Block| b.get("stream_id").unwrap_or_default().to_owned();
        let sinks: HashMap<&str, String> =
            self.blocks.iter().filter(|b| b.key == "virtual_sink").map(|b| (b.id.as_str(), stream(b))).collect();
        let sources: HashMap<&str, String> =
            self.blocks.iter().filter(|b| b.key == "virtual_source").map(|b| (b.id.as_str(), stream(b))).collect();
        if sinks.is_empty() && sources.is_empty() {
            return;
        }
        let feeds: HashMap<&String, &Link> =
            self.links.iter().filter_map(|l| Some((sinks.get(l.to.as_str())?, l))).collect();
        let links = self
            .links
            .iter()
            .filter(|l| !sinks.contains_key(l.to.as_str()))
            .map(|l| match sources.get(l.from.as_str()).and_then(|s| feeds.get(s)) {
                Some(feed) => Link { from: feed.from.clone(), from_port: feed.from_port.clone(), ..l.clone() },
                None => l.clone(),
            })
            .collect();
        self.links = links;
        self.blocks.retain(|b| !matches!(b.key.as_str(), "virtual_sink" | "virtual_source"));
    }
}

// --------------------------------------------------------------- importing

/// GRC blocks whose job is to hold a value other blocks read by name.
fn is_value(key: &str) -> bool {
    matches!(
        key,
        "variable"
            | "parameter"
            | "variable_qtgui_range"
            | "variable_slider"
            | "variable_qtgui_chooser"
            | "variable_chooser"
            | "variable_qtgui_check_box"
            | "variable_check_box"
            | "variable_qtgui_push_button"
            | "variable_qtgui_entry"
            | "variable_text_box"
    )
}

/// The GRC parameter that holds a value block's value.
fn value_param(key: &str) -> &'static str {
    if key == "variable_qtgui_push_button" { "released" } else { "value" }
}

struct Import<'a> {
    library: &'a NodeLibrary,
    defs: &'a [BlockDef],
    python2: bool,
    graph: Graph,
    /// Every GRC variable worked out to a number.
    env: HashMap<String, Num>,
    /// The node holding each GRC variable, and the socket its value is on.
    values: HashMap<String, (NodeId, &'static str)>,
    /// Variables that change while the program runs: sliders and the like.
    controls: HashSet<String>,
    nodes: HashMap<String, NodeId>,
    /// Lines for the comment under each node.
    notes: HashMap<NodeId, Vec<String>>,
    placeholders: usize,
}

impl Import<'_> {
    fn def(&self, ours: &str) -> &BlockDef {
        self.defs.iter().find(|d| d.id == ours).unwrap_or_else(|| panic!("no block `{ours}`"))
    }

    fn def_of(&self, node: NodeId) -> Option<&BlockDef> {
        let template = self.graph.template_of(self.library, node)?;
        self.defs.iter().find(|d| d.id == template.id)
    }

    fn warn(&mut self, node: NodeId, line: impl Into<String>) {
        self.notes.entry(node).or_default().push(format!("\u{26A0} {}", line.into()));
    }

    fn info(&mut self, node: NodeId, line: impl Into<String>) {
        self.notes.entry(node).or_default().push(line.into());
    }

    /// Variables in dependency order: keep going round until none more can
    /// be worked out.
    fn work_out_variables(&mut self, blocks: &[Block]) {
        let values: Vec<&Block> = blocks.iter().filter(|b| is_value(&b.key)).collect();
        for b in &values {
            if !matches!(b.key.as_str(), "variable" | "parameter") {
                self.controls.insert(b.id.clone());
            }
        }
        loop {
            let mut more = false;
            for b in &values {
                if self.env.contains_key(&b.id) {
                    continue;
                }
                let Some(source) = b.get(value_param(&b.key)) else { continue };
                if let Ok(found) = expr::eval(source, &self.env, self.python2) {
                    self.env.insert(b.id.clone(), found.value);
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
    }

    /// Add a node for a GRC block, where GRC had it, and as GRC had it.
    fn add(&mut self, ours: &str, b: &Block) -> NodeId {
        let template = self.library.id(ours).unwrap_or_else(|| panic!("`{ours}` is registered"));
        let node = self.graph.add_node(self.library, template, pos2(b.at.0 * SCALE, b.at.1 * SCALE));
        // A block GRC named itself keeps its label; one the user named keeps
        // that, as the name in the program.
        if !is_automatic_id(&b.id, &b.key) {
            self.graph.node_mut(node).expect("just added").title = b.id.clone();
        }
        if let Some(comment) = b.get("comment") {
            for line in comment.lines() {
                self.info(node, line.to_owned());
            }
        }
        match b.state {
            State::Enabled => {}
            State::Disabled => self.graph.node_mut(node).expect("just added").muted = true,
            State::Bypassed => {
                self.graph.node_mut(node).expect("just added").muted = true;
                self.warn(node, "Bypassed in GNU Radio, which passes its input straight on. Here it is muted, which leaves a gap: wire round it.");
            }
        }
        self.nodes.insert(b.id.clone(), node);
        node
    }

    /// Set one of our parameters, in a socket or not as the block has it.
    fn set(&mut self, node: NodeId, ours: &str, value: Value) {
        let number = self.def_of(node).and_then(|d| d.param(ours)).is_some_and(|p| p.is_number());
        let n = self.graph.node_mut(node).expect("node exists");
        if number { n.set_input_value(ours, value) } else { n.set_param(ours, value) }
    }

    fn label(&self, node: NodeId, ours: &str) -> String {
        self.def_of(node).and_then(|d| d.param(ours)).map_or(ours, |p| p.label).to_owned()
    }

    fn set_number(&mut self, node: NodeId, ours: &str, value: Num) {
        let float = self.def_of(node).and_then(|d| d.param(ours)).is_some_and(|p| {
            matches!(p.kind, ParamKind::Number { rust, .. } if rust.starts_with('f'))
        });
        let value = if float { Value::Float(value.f64()) } else { Value::Int(value.f64().round() as i64) };
        self.set(node, ours, value);
    }

    /// A number from GRC's Python: a wire from the variable when it is one
    /// by name, its value when it can be worked out, and a ⚠ when not.
    fn number(&mut self, node: NodeId, ours: &str, b: &Block, grc: &str) {
        let Some(source) = b.get(grc) else { return };
        if let Some(&(from, socket)) = self.values.get(source)
            && self.graph.connect(self.library, (from, socket), (node, ours)).is_ok()
        {
            return;
        }
        let label = self.label(node, ours);
        match expr::eval(source, &self.env, self.python2) {
            Ok(found) => {
                self.set_number(node, ours, found.value);
                let shown = found.value.show();
                let live: Vec<&str> =
                    found.names.iter().map(String::as_str).filter(|n| self.controls.contains(*n)).collect();
                if !live.is_empty() {
                    let live = live.join(", ");
                    self.warn(node, format!("{label} was {source}, which follows {live} as it changes; here it is {shown}, fixed."));
                } else if !found.names.is_empty() {
                    self.info(node, format!("{label} was {source} = {shown}."));
                }
            }
            Err(why) => {
                let left = self.graph.node(node).and_then(|n| n.input_value(ours).map(|v| v.into_owned()));
                let left = match left {
                    Some(Value::Float(f)) => Num::Float(f).show(),
                    Some(Value::Int(i)) => i.to_string(),
                    _ => "its default".into(),
                };
                self.warn(node, format!("{label} was {source}: {why}. Left at {left}."));
            }
        }
    }

    /// Text from GRC's Python, which is usually a quoted string.
    fn text(&mut self, node: NodeId, ours: &str, b: &Block, grc: &str) {
        let Some(source) = b.get(grc) else { return };
        let text = match unquote(source) {
            Some(text) => text,
            None if source.contains(['"', '\'', '(', '+', '%']) => {
                let label = self.label(node, ours);
                self.warn(node, format!("{label} was the Python {source}; used as written."));
                source.to_owned()
            }
            // Some GRC text, a file name, is not Python at all.
            None => source.to_owned(),
        };
        self.set(node, ours, Value::Text(text));
    }

    fn flag(&mut self, node: NodeId, ours: &str, b: &Block, grc: &str) {
        if let Some(source) = b.get(grc) {
            let on = expr::eval(source, &self.env, self.python2).map(|f| f.value.f64() != 0.0);
            self.set(node, ours, Value::Bool(on.unwrap_or(false)));
        }
    }

    /// GRC's sample type, as one of ours.
    fn item_type(&mut self, node: NodeId, b: &Block, grc: &str) {
        let Some(source) = b.get(grc) else { return };
        let ty = match source.trim_matches(['"', '\'']) {
            "complex" | "fc32" | "c" => "Complex32",
            "float" | "f" => "f32",
            "short" | "s" | "sc16" => "i16",
            "byte" | "b" | "sc8" => "u8",
            other => {
                self.warn(node, format!("It carried {other} samples; this has {}. Set to f32.", ITEM_TYPES.join(", ")));
                "f32"
            }
        };
        self.set(node, "T", Value::Choice(ty.into()));
    }

    /// A ⚠ for a GRC setting that is dropped, when it is not its default.
    fn dropped(&mut self, node: NodeId, b: &Block, grc: &str, default: &str, what: &str) {
        if let Some(source) = b.get(grc)
            && source.trim_matches(['"', '\'']) != default
        {
            self.warn(node, format!("{what} was {source}; FutureSDR's block has no such setting."));
        }
    }

    /// GRC works on vectors as well as samples; these blocks do not.
    fn samples_only(&mut self, node: NodeId, b: &Block) {
        if let Some(vlen) = b.get("vlen").and_then(|v| expr::eval(v, &self.env, self.python2).ok())
            && vlen.value.f64() > 1.0
        {
            self.warn(node, format!("It worked on vectors of {} samples; this block takes them one at a time.", vlen.value.show()));
        }
    }

    fn placeholder(&mut self, b: &Block, why: impl Into<String>) -> NodeId {
        let node = self.add("grc_block", b);
        self.graph.node_mut(node).expect("just added").title = b.id.clone();
        self.set(node, "key", Value::Text(b.key.clone()));
        self.set(node, "settings", Value::Text(settings(b)));
        self.warn(node, why);
        self.placeholders += 1;
        node
    }

    // ---------------------------------------------------------- variables

    fn value_node(&mut self, b: &Block) {
        let (ours, socket) = match b.key.as_str() {
            "variable" | "parameter" | "variable_qtgui_entry" | "variable_text_box" => ("variable", "out"),
            "variable_qtgui_range" | "variable_slider" => ("range", "value"),
            "variable_qtgui_chooser" | "variable_chooser" => ("chooser", "value"),
            _ => ("checkbox", "value"),
        };
        let node = self.add(ours, b);
        if ours == "variable" {
            // A Variable's name is its own setting; its title stays.
            self.graph.node_mut(node).expect("added").title = self.def("variable").label.to_owned();
            self.set(node, "name", Value::Text(b.id.clone()));
        } else {
            // A control is named in the program by its title.
            self.graph.node_mut(node).expect("added").title = b.id.clone();
        }
        self.values.insert(b.id.clone(), (node, socket));
    }

    fn value_settings(&mut self, b: &Block) {
        let node = self.nodes[&b.id];
        let title = |b: &Block| b.get("label").and_then(unquote_or_raw).unwrap_or_else(|| b.id.clone());
        match b.key.as_str() {
            "variable" | "parameter" | "variable_qtgui_entry" | "variable_text_box" => {
                // Not the default rate: a value this cannot work out shows as 0.
                self.set(node, "value", Value::Float(0.0));
                self.number(node, "value", b, "value");
                match b.key.as_str() {
                    "parameter" => self.info(node, "A parameter of a GRC hier block; here a Variable."),
                    "variable" => {}
                    _ => self.warn(node, "A text box to type a new value into while it runs; here a fixed Variable."),
                }
            }
            "variable_qtgui_range" | "variable_slider" => {
                self.set(node, "title", Value::Text(title(b)));
                let (min, max) = if b.key == "variable_slider" { ("min", "max") } else { ("start", "stop") };
                self.number(node, "min", b, min);
                self.number(node, "max", b, max);
                self.number(node, "value", b, "value");
                if b.key == "variable_slider" {
                    let n = |k: &str| b.get(k).and_then(|v| expr::eval(v, &self.env, self.python2).ok()).map(|f| f.value.f64());
                    if let (Some(lo), Some(hi), Some(steps)) = (n("min"), n("max"), n("num_steps"))
                        && steps > 0.0
                    {
                        self.set(node, "step", Value::Float((hi - lo) / steps));
                    }
                } else {
                    self.number(node, "step", b, "step");
                }
            }
            "variable_qtgui_chooser" | "variable_chooser" => {
                self.set(node, "title", Value::Text(title(b)));
                self.chooser(node, b);
            }
            "variable_qtgui_check_box" | "variable_check_box" => {
                self.set(node, "title", Value::Text(title(b)));
                let (on, off) = if b.key == "variable_check_box" { ("true_value", "false_value") } else { ("true", "false") };
                self.number(node, "on", b, on);
                self.number(node, "off", b, off);
                let checked = self.env.get(&b.id).zip(b.get(on).and_then(|v| expr::eval(v, &self.env, self.python2).ok()));
                self.set(node, "checked", Value::Bool(checked.is_some_and(|(now, on)| now.f64() == on.value.f64())));
            }
            _ => {
                self.set(node, "title", Value::Text(title(b)));
                self.number(node, "on", b, "pressed");
                self.number(node, "off", b, "released");
                self.set(node, "checked", Value::Bool(false));
                self.warn(node, "A push button, whose value holds only while it is pressed; this Check Box holds it until clicked again.");
            }
        }
    }

    fn chooser(&mut self, node: NodeId, b: &Block) {
        let count = b.get("num_opts").and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
        let (values, labels): (Vec<String>, Vec<String>) = if count > 0 {
            (0..count)
                .map(|i| {
                    let value = b.get(&format!("option{i}")).unwrap_or_default().to_owned();
                    let label = b.get(&format!("label{i}")).and_then(unquote_or_raw).unwrap_or_default();
                    (value, label)
                })
                .unzip()
        } else {
            let list = b.get("options").or(b.get("choices")).unwrap_or_default();
            let labels = list_items(b.get("labels").unwrap_or_default());
            let values = expand_list(list, &self.env, self.python2).unwrap_or_default();
            let labels = (0..values.len()).map(|i| labels.get(i).and_then(|l| unquote_or_raw(l)).unwrap_or_default()).collect();
            (values, labels)
        };
        let mut options = Vec::new();
        let mut unreadable = Vec::new();
        let mut selected = 0;
        let start = self.env.get(&b.id).map(|n| n.f64());
        for (i, (value, label)) in values.iter().zip(&labels).enumerate() {
            match expr::eval(value, &self.env, self.python2) {
                Ok(found) => {
                    let shown = found.value.show();
                    let label = if label.is_empty() { shown.clone() } else { label.replace([',', '='], " ") };
                    options.push(format!("{label}={shown}"));
                    if start == Some(found.value.f64()) {
                        selected = i;
                    }
                }
                Err(_) => unreadable.push(value.clone()),
            }
        }
        if options.is_empty() {
            self.warn(node, format!("Its options could not be read as numbers: {}.", b.get("options").unwrap_or("none")));
        } else {
            self.set(node, "options", Value::Text(options.join(", ")));
            self.set(node, "selected", Value::Int(selected as i64));
        }
        if !unreadable.is_empty() {
            self.warn(node, format!("Options left out, not being numbers: {}.", unreadable.join(", ")));
        }
    }

    // ------------------------------------------------------------- blocks

    fn block(&mut self, b: &Block) {
        let key = b.key.as_str();
        match key {
            "options" => {
                let node = self.add("options", b);
                self.graph.node_mut(node).expect("added").title = self.def("options").label.to_owned();
                self.set(node, "name", Value::Text(b.id.clone()));
                if b.get("generate_options") == Some("hb") {
                    self.warn(node, "A hier block in GNU Radio, to use inside other flowgraphs; here it is a program of its own.");
                }
            }
            "note" => {
                let node = self.add("note", b);
                self.set(node, "text", Value::Text(b.get("note").unwrap_or_default().to_owned()));
            }
            "import" => {
                let node = self.add("note", b);
                let line = b.get("import").or(b.get("imports")).unwrap_or_default();
                self.set(node, "text", Value::Text(line.to_owned()));
                self.info(node, "A Python import; the Rust program needs none.");
            }
            "analog_sig_source_x" => {
                let node = self.add("signal_source", b);
                self.item_type(node, b, "type");
                let wave = b.get("waveform").unwrap_or("analog.GR_COS_WAVE");
                let shape = match wave.rsplit('.').next().unwrap_or(wave) {
                    "GR_SIN_WAVE" | "101" => "Sine",
                    "GR_SQR_WAVE" | "103" => "Square",
                    "GR_COS_WAVE" | "102" => "Cosine",
                    other => {
                        self.warn(node, format!("Its waveform was {other}; this makes sine, cosine or square. Set to Cosine."));
                        "Cosine"
                    }
                };
                self.set(node, "waveform", Value::Choice(shape.into()));
                self.number(node, "frequency", b, "freq");
                self.number(node, "sample_rate", b, "samp_rate");
                self.number(node, "amplitude", b, "amp");
                self.number(node, "phase", b, "phase");
                self.dropped(node, b, "offset", "0", "Its DC offset");
            }
            "blocks_null_source" => {
                let node = self.add("null_source", b);
                self.item_type(node, b, "type");
            }
            "blocks_file_source" => {
                let node = self.add("file_source", b);
                self.item_type(node, b, "type");
                self.text(node, "path", b, "file");
                self.flag(node, "repeat", b, "repeat");
                self.samples_only(node, b);
            }
            "osmosdr_source" | "osmosdr_sink" | "soapy_source" | "soapy_sink" | "uhd_usrp_source" | "uhd_usrp_sink" => {
                self.radio(b);
            }
            "audio_source" => {
                let node = self.add("audio_source", b);
                self.number(node, "sample_rate", b, "samp_rate");
                self.number(node, "channels", b, "num_outputs");
                self.dropped(node, b, "device_name", "", "Its sound device");
            }
            "blocks_throttle" | "blocks_throttle2" => {
                let node = self.add("throttle", b);
                self.number(node, "rate", b, "samples_per_second");
                self.samples_only(node, b);
            }
            "blocks_head" => {
                let node = self.add("head", b);
                self.number(node, "n_items", b, "num_items");
                self.samples_only(node, b);
            }
            "blocks_delay" => {
                let node = self.add("delay", b);
                self.number(node, "n", b, "delay");
                self.samples_only(node, b);
            }
            "blocks_add_xx" | "blocks_sub_xx" | "blocks_multiply_xx" => {
                let inputs = b.get("num_inputs").unwrap_or("2");
                if inputs != "2" {
                    self.placeholder(b, format!("It combined {inputs} streams; FutureSDR's Combine takes two: chain them."));
                    return;
                }
                let node = self.add("combine", b);
                let op = match key {
                    "blocks_add_xx" => "Add",
                    "blocks_sub_xx" => "Subtract",
                    _ => "Multiply",
                };
                self.set(node, "op", Value::Choice(op.into()));
                self.samples_only(node, b);
            }
            "blocks_multiply_const_vxx" | "blocks_multiply_const_xx" | "blocks_multiply_const_ff" | "blocks_multiply_const_cc" => {
                let node = self.add("multiply_const", b);
                self.number(node, "k", b, "const");
                self.samples_only(node, b);
            }
            "blocks_complex_to_mag" | "blocks_complex_to_mag_squared" | "blocks_complex_to_arg" | "blocks_complex_to_real" | "blocks_complex_to_imag" => {
                let node = self.add("complex_to_real", b);
                let part = match key {
                    "blocks_complex_to_mag" => "Magnitude",
                    "blocks_complex_to_mag_squared" => "Magnitude\u{B2}",
                    "blocks_complex_to_arg" => "Phase",
                    "blocks_complex_to_real" => "Real",
                    _ => "Imag",
                };
                self.set(node, "part", Value::Choice(part.into()));
                self.samples_only(node, b);
            }
            "analog_quadrature_demod_cf" => {
                let node = self.add("quad_demod", b);
                self.number(node, "gain", b, "gain");
            }
            "low_pass_filter" => {
                let node = self.add("low_pass", b);
                self.number(node, "cutoff", b, "cutoff_freq");
                self.number(node, "transition", b, "width");
                self.number(node, "sample_rate", b, "samp_rate");
                self.number(node, "decimation", b, "decim");
                if b.get("type").is_some_and(|t| t.starts_with("interp")) {
                    self.dropped(node, b, "interp", "1", "Its interpolation");
                }
                self.dropped(node, b, "gain", "1", "Its gain");
                if let Some(window) = b.get("win") {
                    self.info(node, format!("GNU Radio designed it with {window}; this uses a Kaiser window."));
                }
            }
            "fir_filter_xxx" | "fir_filter_ccf" | "fir_filter_fff" => {
                let node = self.add("fir", b);
                let taps = b.get("taps").unwrap_or("[]");
                match rust_taps(taps, &self.env, self.python2) {
                    Some(rust) => self.set(node, "taps", Value::Text(rust)),
                    None => self.warn(node, format!("Its taps were {taps}, which this cannot work out: write them in Rust.")),
                }
                self.dropped(node, b, "decim", "1", "Its decimation");
                if b.get("type").is_some_and(|t| t.len() == 3 && t.ends_with('c')) {
                    self.warn(node, "Its taps were complex; FutureSDR's FIR here takes real taps.");
                }
            }
            "rational_resampler_xxx" | "rational_resampler_base_xxx" => {
                let node = self.add("resampler", b);
                self.number(node, "interp", b, "interp");
                self.number(node, "decim", b, "decim");
                if b.get("taps").is_some_and(|t| t != "[]" && t != "None") {
                    self.warn(node, format!("Its taps were {}; FutureSDR designs its own.", b.get("taps").unwrap_or_default()));
                }
            }
            "freq_xlating_fir_filter_xxx" | "freq_xlating_fir_filter_ccc" | "freq_xlating_fir_filter_ccf" => {
                let node = self.add("xlating_fir", b);
                self.number(node, "decimation", b, "decim");
                self.number(node, "offset", b, "center_freq");
                self.number(node, "sample_rate", b, "samp_rate");
                if let Some(taps) = b.get("taps") {
                    self.info(node, format!("GNU Radio's taps were {taps}; FutureSDR's Xlating FIR designs its own."));
                }
            }
            "fft_vxx" => {
                let node = self.add("fft", b);
                self.number(node, "len", b, "fft_size");
                if b.get("forward") == Some("False") {
                    self.warn(node, "It was an inverse FFT; this one is forward.");
                }
                self.info(node, "GNU Radio's FFT takes vectors; this takes the stream, with no Stream to Vector before it.");
            }
            "audio_sink" => {
                let node = self.add("audio_sink", b);
                self.number(node, "sample_rate", b, "samp_rate");
                self.number(node, "channels", b, "num_inputs");
                self.dropped(node, b, "device_name", "", "Its sound device");
            }
            "blocks_file_sink" => {
                let node = self.add("file_sink", b);
                self.text(node, "path", b, "file");
                self.dropped(node, b, "append", "False", "Append");
                self.samples_only(node, b);
            }
            "blocks_null_sink" => {
                let node = self.add("null_sink", b);
                self.samples_only(node, b);
            }
            "blocks_tag_debug" => {
                let node = self.add("tag_debug", b);
                self.text(node, "name", b, "name");
            }
            "qtgui_time_sink_x" | "qtgui_time_sink_f" | "qtgui_time_sink_c" | "wxgui_scopesink2" => {
                if b.get("type").is_some_and(|t| t.starts_with("msg")) {
                    self.placeholder(b, "It plotted messages; FutureSDR's Time Sink plots a stream.");
                    return;
                }
                let node = self.add("time_sink", b);
                self.text(node, "title", b, if key.starts_with("wx") { "title" } else { "name" });
                self.number(node, "points", b, "size");
                self.number(node, "sample_rate", b, if key.starts_with("wx") { "samp_rate" } else { "srate" });
                self.one_input(node, b);
            }
            "qtgui_freq_sink_x" | "qtgui_freq_sink_f" | "qtgui_freq_sink_c" | "qtgui_sink_x" | "wxgui_fftsink2" => {
                let node = self.add("freq_sink", b);
                let wx = key.starts_with("wx");
                self.text(node, "title", b, if wx { "title" } else { "name" });
                self.number(node, "fft_size", b, if wx { "fft_size" } else { "fftsize" });
                self.number(node, "center", b, if wx { "baseband_freq" } else { "fc" });
                self.number(node, "sample_rate", b, if wx { "samp_rate" } else { "bw" });
                if wx {
                    if b.get("average") == Some("True") {
                        self.number(node, "average", b, "avg_alpha");
                    } else {
                        self.set(node, "average", Value::Float(1.0));
                    }
                } else {
                    self.number(node, "average", b, "average");
                }
                if key == "qtgui_sink_x" {
                    self.info(node, "A QT GUI Sink, which shows several views; this is its spectrum.");
                }
                self.one_input(node, b);
            }
            "qtgui_waterfall_sink_x" | "wxgui_waterfallsink2" => {
                let node = self.add("waterfall_sink", b);
                let wx = key.starts_with("wx");
                self.text(node, "title", b, if wx { "title" } else { "name" });
                self.number(node, "fft_size", b, if wx { "fft_size" } else { "fftsize" });
                self.number(node, "center", b, if wx { "baseband_freq" } else { "fc" });
                self.number(node, "sample_rate", b, if wx { "samp_rate" } else { "bw" });
                self.one_input(node, b);
            }
            "qtgui_const_sink_x" | "wxgui_constellationsink2" => {
                let node = self.add("constellation_sink", b);
                self.text(node, "title", b, if key.starts_with("wx") { "title" } else { "name" });
                self.number(node, "points", b, "size");
                self.one_input(node, b);
            }
            "qtgui_number_sink" | "wxgui_numbersink2" => {
                let node = self.add("number_sink", b);
                self.text(node, "title", b, if key.starts_with("wx") { "title" } else { "name" });
                self.text(node, "unit", b, "unit1");
                self.number(node, "min", b, "min");
                self.number(node, "max", b, "max");
                // GRC's 0 is no averaging, as this one's 1 is.
                match b.get("avg") {
                    Some("0" | "0.0") => self.set(node, "average", Value::Float(1.0)),
                    _ => self.number(node, "average", b, "avg"),
                }
                self.one_input(node, b);
            }
            "blocks_message_strobe" => {
                let node = self.add("message_source", b);
                let msg = b.get("msg").unwrap_or("pmt.PMT_T");
                match rust_pmt(msg) {
                    Some(rust) => self.set(node, "message", Value::Text(rust)),
                    None => self.warn(node, format!("Its message was {msg}, which this cannot write in Rust: it sends Pmt::Null.")),
                }
                self.number(node, "interval_ms", b, "period");
            }
            "blocks_message_debug" => {
                self.add("message_sink", b);
            }
            "pad_source" | "pad_sink" => {
                self.placeholder(b, "A port of a GRC hier block. Here a group of nodes has pads of its own: select nodes and press Ctrl+G.");
            }
            _ => {
                self.placeholder(b, format!("FutureSDR has no block for GNU Radio's {key} yet."));
            }
        }
    }

    /// GRC's sinks can show several inputs; FutureSDR's show one.
    fn one_input(&mut self, node: NodeId, b: &Block) {
        let inputs = b.get("nconnections").or(b.get("num_inputs")).unwrap_or("1");
        if inputs != "1" {
            self.warn(node, format!("It showed {inputs} inputs; this shows one, so add a sink for each of the others."));
        }
    }

    /// An SDR, through Seify. The driver comes from GRC's device arguments.
    fn radio(&mut self, b: &Block) {
        let key = b.key.as_str();
        let sink = key.ends_with("sink");
        let node = self.add(if sink { "seify_sink" } else { "seify_source" }, b);
        let args = b.get("args").or(b.get("dev_args")).or(b.get("dev_addr")).unwrap_or("");
        let args = unquote(args).unwrap_or_else(|| args.to_owned());
        let wanted = if key.starts_with("uhd") {
            Some("SoapySDR")
        } else {
            [("rtl", "RTL-SDR"), ("hackrf", "HackRF"), ("pluto", "Pluto"), ("bladerf", "bladeRF 1"), ("soapy", "SoapySDR"), ("driver=", "SoapySDR")]
                .iter()
                .find(|(arg, _)| args.contains(arg))
                .map(|(_, driver)| *driver)
        };
        let driver = wanted.unwrap_or(DRIVERS[0].0);
        self.set(node, "driver", Value::Choice(driver.into()));
        if key.starts_with("uhd") {
            self.warn(node, "A USRP, which Seify reaches through SoapySDR: check the driver and its arguments.");
        } else if wanted.is_none() {
            let shown = if args.is_empty() { "empty".to_owned() } else { args.clone() };
            self.warn(node, format!("Its device arguments were {shown}, which do not name a radio: pick the driver."));
        } else if !args.is_empty() {
            self.info(node, format!("Its device arguments were {args}."));
        }
        let (freq, rate) = if key.starts_with("uhd") { ("center_freq0", "samp_rate") } else { ("freq0", "sample_rate") };
        self.number(node, "frequency", b, freq);
        self.number(node, "rate", b, rate);
        self.number(node, "rf_gain", b, "gain0");
        self.dropped(node, b, "nchan", "1", "Its channel count");
        self.dropped(node, b, "if_gain0", "20", "Its IF gain");
        self.dropped(node, b, "bb_gain0", "20", "Its baseband gain");
    }

    // -------------------------------------------------------------- wires

    /// Our socket for GRC's port: a number is the stream port at that place,
    /// a name a message port.
    fn port(&self, node: NodeId, grc: &str, input: bool) -> Option<&'static str> {
        let def = self.def_of(node)?;
        let ports = if input { &def.inputs } else { &def.outputs };
        let streams = || ports.iter().filter(|p| matches!(p.kind, PortKind::Stream(_)));
        let messages = || ports.iter().filter(|p| p.kind == PortKind::Message);
        if def.placeholder {
            // One socket of each kind, that takes any number of wires.
            let stream = grc.parse::<usize>().is_ok();
            return ports.iter().find(|p| matches!(p.kind, PortKind::Stream(_)) == stream).map(|p| p.name);
        }
        if let Ok(index) = grc.parse::<usize>() {
            return streams().nth(index).map(|p| p.name);
        }
        let named = messages().find(|p| p.name == grc);
        named.or_else(|| if messages().count() == 1 { messages().next() } else { None }).map(|p| p.name)
    }

    fn link(&mut self, link: &Link) {
        let Some(&to) = self.nodes.get(&link.to) else { return };
        let Some(&from) = self.nodes.get(&link.from) else {
            self.warn(to, format!("Its input {} came from {}, which is not here.", link.to_port, link.from));
            return;
        };
        let what = format!("Its input {} from {} (output {})", link.to_port, link.from, link.from_port);
        match (self.port(from, &link.from_port, false), self.port(to, &link.to_port, true)) {
            (Some(out), Some(input)) => {
                // Connecting to a taken input would replace its wire.
                let multi = self
                    .graph
                    .template_of(self.library, to)
                    .and_then(|t| t.input_spec(input))
                    .is_some_and(|spec| spec.multi);
                let taken = self.graph.connections().find(|c| c.to.node == to && c.to.socket == input);
                if let (false, Some(taken)) = (multi, taken) {
                    let other = self.graph.node(taken.from.node).map(|n| n.title.clone()).unwrap_or_default();
                    self.warn(to, format!("{what} is left off: {other} is wired there already, and GRC had both."));
                } else if let Err(e) = self.graph.connect(self.library, (from, out), (to, input)) {
                    self.warn(to, format!("{what} could not be wired: {e}."));
                }
            }
            _ => self.warn(to, format!("{what} has no port to go to here.")),
        }
    }

    /// Write the comments, and count the nodes that warn.
    fn finish(&mut self) -> usize {
        let mut warned = 0;
        for (node, lines) in std::mem::take(&mut self.notes) {
            warned += usize::from(lines.iter().any(|l| l.starts_with('\u{26A0}')));
            if let Some(n) = self.graph.node_mut(node) {
                n.comment = lines.join("\n");
            }
        }
        warned
    }
}

/// GRC's blocks are smaller than these nodes, so where GRC stacked them
/// close the nodes overlap. Move each down, in GRC's order from the top,
/// until it is clear of those above it, its comment included.
fn settle(graph: &mut Graph, library: &NodeLibrary) {
    use nodez::egui::{Rect, vec2};
    const GAP: f32 = 16.0;
    let style = nodez::EditorStyle::blender_dark();
    let mut ids: Vec<NodeId> = graph.node_ids().collect();
    let at = |graph: &Graph, id: NodeId| graph.node(id).map(|n| (n.position.y, n.position.x)).unwrap_or_default();
    ids.sort_by(|a, b| at(graph, *a).partial_cmp(&at(graph, *b)).unwrap_or(std::cmp::Ordering::Equal));
    let mut placed: Vec<Rect> = Vec::new();
    for id in ids {
        let Some(node) = graph.node(id) else { continue };
        let size = nodez::node_size(graph, library, node, &style);
        let size = size + vec2(0.0, nodez::comment_height(node, size.x, &style));
        let mut rect = Rect::from_min_size(node.position, size);
        // Edges that only touch count as meeting, so look a little short.
        let near = GAP / 2.0 - 0.5;
        while let Some(hit) = placed.iter().find(|r| r.expand(near).intersects(rect.expand(near))) {
            rect = rect.translate(vec2(0.0, hit.bottom() + GAP - rect.top()));
        }
        if let Some(node) = graph.node_mut(id) {
            node.position = rect.min;
        }
        placed.push(rect);
    }
}

// ------------------------------------------------------------------ python

/// Whether GRC made this id up: its key and a number, `blocks_throttle_0`.
fn is_automatic_id(id: &str, key: &str) -> bool {
    id.is_empty()
        || id
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '_'))
}

/// A Python string literal's text, or `None` if it is not just one.
fn unquote(source: &str) -> Option<String> {
    let s = source.trim();
    let s = s.strip_prefix(['r', 'u', 'b']).filter(|s| s.starts_with(['"', '\''])).unwrap_or(s);
    let quote = s.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = s.strip_prefix(quote)?.strip_suffix(quote)?;
    (!inner.contains(quote)).then(|| inner.replace("\\n", "\n"))
}

fn unquote_or_raw(source: &str) -> Option<String> {
    let text = unquote(source).unwrap_or_else(|| source.trim().to_owned());
    (!text.is_empty()).then_some(text)
}

/// The items of a Python list as written, `[0, 1, 2]` to `["0", "1", "2"]`.
fn list_items(source: &str) -> Vec<String> {
    let inner = source.trim().trim_start_matches(['[', '(']).trim_end_matches([']', ')']);
    inner.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()
}

/// A list of numbers, as items: a list literal, or `range(a, b[, step])`.
fn expand_list(source: &str, env: &HashMap<String, Num>, python2: bool) -> Option<Vec<String>> {
    if let Some(args) = source.trim().strip_prefix("range(").and_then(|s| s.strip_suffix(')')) {
        let n: Vec<i64> = args
            .split(',')
            .map(|a| expr::eval(a, env, python2).ok().map(|f| f.value.f64() as i64))
            .collect::<Option<_>>()?;
        let (start, stop, step) = match n.as_slice() {
            [stop] => (0, *stop, 1),
            [start, stop] => (*start, *stop, 1),
            [start, stop, step] if *step != 0 => (*start, *stop, *step),
            _ => return None,
        };
        let mut out = Vec::new();
        let mut i = start;
        while (step > 0 && i < stop) || (step < 0 && i > stop) {
            out.push(i.to_string());
            i += step;
            if out.len() > 1000 {
                return None;
            }
        }
        return Some(out);
    }
    source.trim().starts_with('[').then(|| list_items(source))
}

/// FIR taps as Rust: a Python list of numbers becomes a `vec!`.
fn rust_taps(source: &str, env: &HashMap<String, Num>, python2: bool) -> Option<String> {
    let items = expand_list(source, env, python2)?;
    let taps: Vec<String> = items
        .iter()
        .map(|t| {
            let value = expr::eval(t, env, python2).ok()?.value.f64();
            Some(if value.fract() == 0.0 { format!("{value:.1}") } else { value.to_string() })
        })
        .collect::<Option<_>>()?;
    (!taps.is_empty()).then(|| format!("vec![{}]", taps.join(", ")))
}

/// A PMT as GRC's Python makes it, as FutureSDR's `Pmt`.
fn rust_pmt(source: &str) -> Option<String> {
    let s = source.trim();
    let arg = |name: &str| s.strip_prefix(name).and_then(|r| r.strip_prefix('(')).and_then(|r| r.strip_suffix(')'));
    if let Some(text) = arg("pmt.intern").or(arg("pmt.string_to_symbol")) {
        return unquote(text).map(|t| format!("Pmt::String({t:?}.into())"));
    }
    if let Some(n) = arg("pmt.from_long").or(arg("pmt.from_uint64")) {
        return n.trim().parse::<i64>().ok().map(|n| format!("Pmt::Isize({n})"));
    }
    if let Some(x) = arg("pmt.from_double").or(arg("pmt.from_float")) {
        return x.trim().parse::<f64>().ok().map(|x| format!("Pmt::F64({x:?})"));
    }
    match s {
        "pmt.PMT_T" => Some("Pmt::Bool(true)".into()),
        "pmt.PMT_F" => Some("Pmt::Bool(false)".into()),
        "pmt.PMT_NIL" => Some("Pmt::Null".into()),
        _ => None,
    }
}

/// A placeholder's settings, one per line: what was set, without GRC's
/// bookkeeping, and without the per-channel lists past the first channel.
fn settings(b: &Block) -> String {
    const SKIP: &[&str] = &["alias", "affinity", "minoutbuf", "maxoutbuf", "comment", "gui_hint", "showports"];
    let mut lines: Vec<String> = b
        .params
        .iter()
        .filter(|(k, v)| !k.starts_with('_') && !SKIP.contains(&k.as_str()) && !v.trim().is_empty())
        // Channel settings beyond the first: `freq1`, `gain12` beside `freq0`.
        .filter(|(k, _)| {
            let stem = k.trim_end_matches(|c: char| c.is_ascii_digit());
            stem == k.as_str() || k.ends_with('0') && stem.len() + 1 == k.len() || !b.params.contains_key(&format!("{stem}0"))
        })
        .map(|(k, v)| format!("{k}: {}", v.trim()))
        .collect();
    lines.sort();
    const MOST: usize = 16;
    if lines.len() > MOST {
        let more = lines.len() - MOST;
        lines.truncate(MOST);
        lines.push(format!("\u{2026} and {more} more"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests;
