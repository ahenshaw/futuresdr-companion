use super::*;

/// A GNU Radio 3.7 flowgraph, as GRC wrote them, cut down to what is read:
/// a tone whose frequency a slider sets, through a virtual sink and source
/// to a throttle, and on through a block FutureSDR has none of to a scope.
const XML: &str = r#"<?xml version='1.0' encoding='ASCII'?>
<?grc format='1' created='3.7.13'?>
<flow_graph>
  <block><key>options</key>
    <param><key>id</key><value>tone_test</value></param>
    <param><key>_coordinate</key><value>(8, 8)</value></param></block>
  <block><key>variable</key>
    <param><key>id</key><value>samp_rate</value></param>
    <param><key>value</key><value>32000</value></param>
    <param><key>_coordinate</key><value>(200, 8)</value></param></block>
  <block><key>variable_qtgui_range</key>
    <param><key>id</key><value>freq</value></param>
    <param><key>label</key><value>Frequency</value></param>
    <param><key>value</key><value>1000</value></param>
    <param><key>start</key><value>0</value></param>
    <param><key>stop</key><value>samp_rate/2</value></param>
    <param><key>step</key><value>10</value></param>
    <param><key>_coordinate</key><value>(320, 8)</value></param></block>
  <block><key>analog_sig_source_x</key>
    <param><key>id</key><value>analog_sig_source_x_0</value></param>
    <param><key>type</key><value>complex</value></param>
    <param><key>waveform</key><value>analog.GR_COS_WAVE</value></param>
    <param><key>freq</key><value>freq</value></param>
    <param><key>samp_rate</key><value>samp_rate</value></param>
    <param><key>amp</key><value>freq / 1000</value></param>
    <param><key>offset</key><value>0</value></param>
    <param><key>comment</key><value>The test tone.</value></param>
    <param><key>_coordinate</key><value>(8, 120)</value></param></block>
  <block><key>virtual_sink</key>
    <param><key>id</key><value>virtual_sink_0</value></param>
    <param><key>stream_id</key><value>tone</value></param>
    <param><key>_coordinate</key><value>(200, 120)</value></param></block>
  <block><key>virtual_source</key>
    <param><key>id</key><value>virtual_source_0</value></param>
    <param><key>stream_id</key><value>tone</value></param>
    <param><key>_coordinate</key><value>(8, 300)</value></param></block>
  <block><key>blocks_throttle</key>
    <param><key>id</key><value>blocks_throttle_0</value></param>
    <param><key>samples_per_second</key><value>samp_rate/2</value></param>
    <param><key>_coordinate</key><value>(200, 300)</value></param></block>
  <block><key>blocks_vco_c</key>
    <param><key>id</key><value>blocks_vco_c_0</value></param>
    <param><key>sensitivity</key><value>1</value></param>
    <param><key>_coordinate</key><value>(400, 300)</value></param></block>
  <block><key>qtgui_time_sink_x</key>
    <param><key>id</key><value>scope</value></param>
    <param><key>name</key><value>"Tone"</value></param>
    <param><key>size</key><value>1024</value></param>
    <param><key>srate</key><value>samp_rate</value></param>
    <param><key>nconnections</key><value>1</value></param>
    <param><key>_coordinate</key><value>(600, 300)</value></param></block>
  <block><key>blocks_null_sink</key>
    <param><key>id</key><value>blocks_null_sink_0</value></param>
    <param><key>_enabled</key><value>False</value></param>
    <param><key>_coordinate</key><value>(600, 500)</value></param></block>
  <connection><source_block_id>analog_sig_source_x_0</source_block_id><sink_block_id>virtual_sink_0</sink_block_id><source_key>0</source_key><sink_key>0</sink_key></connection>
  <connection><source_block_id>virtual_source_0</source_block_id><sink_block_id>blocks_throttle_0</sink_block_id><source_key>0</source_key><sink_key>0</sink_key></connection>
  <connection><source_block_id>blocks_throttle_0</source_block_id><sink_block_id>blocks_vco_c_0</sink_block_id><source_key>0</source_key><sink_key>0</sink_key></connection>
  <connection><source_block_id>blocks_vco_c_0</source_block_id><sink_block_id>scope</sink_block_id><source_key>0</source_key><sink_key>0</sink_key></connection>
</flow_graph>
"#;

/// The same kind of thing as GNU Radio 3.8 and later write it.
const YAML: &str = r#"options:
  parameters:
    id: lowpass
    generate_options: qt_gui
  states:
    coordinate: [8, 8]
    state: enabled
blocks:
- name: samp_rate
  id: variable
  parameters:
    value: '48000'
  states:
    coordinate: [216, 12.0]
    state: enabled
- name: analog_sig_source_x_0
  id: analog_sig_source_x
  parameters:
    type: float
    waveform: analog.GR_TRI_WAVE
    freq: '440'
    samp_rate: samp_rate
    amp: '0.5'
    offset: '0'
    phase: '0'
  states:
    coordinate: [8, 120]
    state: enabled
- name: blocks_throttle_0
  id: blocks_throttle
  parameters:
    samples_per_second: samp_rate
    type: float
  states:
    coordinate: [200, 120]
    state: bypassed
- name: import_0
  id: import
  parameters:
    imports: import numpy as np
  states:
    coordinate: [8, 300]
    state: enabled
- name: null_source_0
  id: blocks_null_source
  parameters:
    type: float
  states:
    coordinate: [8, 400]
    state: disabled
- name: audio_sink_0
  id: audio_sink
  parameters:
    samp_rate: samp_rate
    num_inputs: '1'
  states:
    coordinate: [400, 120]
    state: enabled
connections:
- [null_source_0, '0', audio_sink_0, '0']
- [analog_sig_source_x_0, '0', blocks_throttle_0, '0']
- [blocks_throttle_0, '0', audio_sink_0, '0']
"#;

struct Fixture {
    defs: Vec<BlockDef>,
    library: NodeLibrary,
}

fn fixture() -> Fixture {
    let defs = crate::blocks::all();
    let library = crate::blocks::library(&defs);
    Fixture { defs, library }
}

fn find<'g>(graph: &'g Graph, library: &NodeLibrary, template: &str) -> Vec<&'g nodez::Node> {
    let id = library.id(template).expect("registered");
    graph.nodes_of_template(id).collect()
}

fn wired(graph: &Graph, from: NodeId, to: NodeId, socket: &str) -> bool {
    graph.connections().any(|c| c.from.node == from && c.to.node == to && c.to.socket == socket)
}

#[test]
fn a_37_flowgraph_comes_across() {
    let Fixture { defs, library } = fixture();
    let imported = import(XML, &library, &defs).unwrap();
    let graph = &imported.graph;
    assert_eq!(imported.blocks, 8, "the virtual sink and source are joined into a wire, not kept");
    assert_eq!(imported.placeholders, 1);

    let variable = find(graph, &library, "variable")[0];
    assert_eq!(variable.param("name").unwrap().as_str(), Some("samp_rate"));
    assert_eq!(variable.input_value("value").unwrap().into_owned(), Value::Float(32000.0));

    // The slider is a Range named as GRC named it, so the program reads it
    // by the same name.
    let range = find(graph, &library, "range")[0];
    assert_eq!(range.title, "freq");
    assert_eq!(range.param("title").unwrap().as_str(), Some("Frequency"));
    assert_eq!(range.input_value("max").unwrap().into_owned(), Value::Float(16000.0));

    // A parameter that names a variable is wired to it; one worked out
    // from a slider is fixed, and says so.
    let tone = find(graph, &library, "signal_source")[0];
    assert!(wired(graph, variable.id, tone.id, "sample_rate"));
    assert!(wired(graph, range.id, tone.id, "frequency"));
    assert_eq!(tone.input_value("amplitude").unwrap().into_owned(), Value::Float(1.0));
    assert_eq!(tone.param("T").unwrap().into_owned(), Value::Choice("Complex32".into()));
    assert!(tone.comment.starts_with("The test tone."), "GRC's own comment comes first: {}", tone.comment);
    assert!(tone.comment.contains("\u{26A0} Amplitude was freq / 1000, which follows freq"), "{}", tone.comment);

    // Worked out from a plain variable, it is a note, not a warning.
    let throttle = find(graph, &library, "throttle")[0];
    assert_eq!(throttle.input_value("rate").unwrap().into_owned(), Value::Float(16000.0));
    assert_eq!(throttle.comment, "Sample Rate was samp_rate/2 = 16000.");
    assert!(wired(graph, tone.id, throttle.id, "input"), "joined through the virtual sink and source");

    // The VCO has no FutureSDR block: it stays, wired as it was.
    let vco = find(graph, &library, "grc_block")[0];
    assert_eq!(vco.title, "blocks_vco_c_0");
    assert_eq!(vco.param("key").unwrap().as_str(), Some("blocks_vco_c"));
    assert_eq!(vco.param("settings").unwrap().as_str(), Some("sensitivity: 1"));
    assert!(vco.comment.starts_with('\u{26A0}'));
    let scope = find(graph, &library, "time_sink")[0];
    assert!(wired(graph, throttle.id, vco.id, "in"));
    assert!(wired(graph, vco.id, scope.id, "input"));
    assert_eq!(scope.title, "scope", "a name the user gave is kept");
    assert_eq!(scope.param("title").unwrap().as_str(), Some("Tone"));

    assert!(find(graph, &library, "null_sink")[0].muted, "disabled in GRC");

    let problems = crate::codegen::generate(graph, &library, &defs).problems;
    assert!(problems.iter().any(|p| p.contains("blocks_vco_c_0") && p.contains("no FutureSDR block")), "{problems:#?}");
    assert!(problems.iter().any(|p| p.contains("Signal Source") && p.contains("\u{26A0}")), "{problems:#?}");
}

#[test]
fn a_38_flowgraph_comes_across() {
    let Fixture { defs, library } = fixture();
    let imported = import(YAML, &library, &defs).unwrap();
    let graph = &imported.graph;
    assert_eq!((imported.blocks, imported.placeholders), (7, 0));
    let note = find(graph, &library, "note")[0];
    assert_eq!(note.param("text").unwrap().as_str(), Some("import numpy as np"));
    let options = find(graph, &library, "options")[0];
    assert_eq!(options.param("name").unwrap().as_str(), Some("lowpass"));

    let tone = find(graph, &library, "signal_source")[0];
    assert_eq!(tone.param("waveform").unwrap().into_owned(), Value::Choice("Cosine".into()));
    assert!(tone.comment.contains("GR_TRI_WAVE"), "{}", tone.comment);
    assert_eq!(tone.param("T").unwrap().into_owned(), Value::Choice("f32".into()));

    let throttle = find(graph, &library, "throttle")[0];
    assert!(throttle.muted);
    assert!(throttle.comment.starts_with("\u{26A0} Bypassed"), "{}", throttle.comment);

    // GRC let the disabled source share the speaker's input; the live
    // wire is the one kept, though it comes second in the file.
    let speaker = find(graph, &library, "audio_sink")[0];
    assert!(wired(graph, throttle.id, speaker.id, "input"));
    assert!(speaker.comment.contains("is left off"), "{}", speaker.comment);
    let variable = find(graph, &library, "variable")[0];
    assert!(wired(graph, variable.id, speaker.id, "sample_rate"));
}

#[test]
fn nodes_that_grc_stacked_close_do_not_overlap() {
    let Fixture { defs, library } = fixture();
    let style = nodez::EditorStyle::blender_dark();
    let graph = import(XML, &library, &defs).unwrap().graph;
    let rects: Vec<nodez::egui::Rect> = graph
        .nodes()
        .map(|n| {
            let size = nodez::node_size(&graph, &library, n, &style);
            let size = size + nodez::egui::vec2(0.0, nodez::comment_height(n, size.x, &style));
            nodez::egui::Rect::from_min_size(n.position, size)
        })
        .collect();
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn what_is_not_grc_is_refused() {
    let Fixture { defs, library } = fixture();
    let Err(why) = import("<html></html>", &library, &defs) else { panic!("HTML was imported") };
    assert!(why.contains("flow_graph"), "{why}");
    assert!(import("name: not a flowgraph\n", &library, &defs).is_err());
}

#[test]
fn python_literals_become_rust() {
    let env = HashMap::from([("k".to_owned(), Num::Int(2))]);
    assert_eq!(rust_taps("[1, 0.5, k/4]", &env, false).as_deref(), Some("vec![1.0, 0.5, 0.5]"));
    assert_eq!(rust_taps("firdes.low_pass(1, 1, 1, 1)", &env, false), None);
    assert_eq!(rust_pmt("pmt.intern(\"TEST\")").as_deref(), Some("Pmt::String(\"TEST\".into())"));
    assert_eq!(rust_pmt("pmt.PMT_T").as_deref(), Some("Pmt::Bool(true)"));
    assert_eq!(expand_list("range(1,4)", &env, false), Some(vec!["1".into(), "2".into(), "3".into()]));
    assert_eq!(unquote("'FM'").as_deref(), Some("FM"));
    assert_eq!(unquote("\"a\" + str(x)"), None);
    assert!(is_automatic_id("blocks_throttle_0_1", "blocks_throttle"));
    assert!(!is_automatic_id("scope", "qtgui_time_sink_x"));
}
