//! The graph the editor opens with: a tone on the sound card.

use nodez::{Graph, NodeId, NodeLibrary, Value, egui};

pub fn build(library: &NodeLibrary) -> Graph {
    let mut graph = Graph::new();
    let mut add = |id: &str, title: Option<&str>| -> NodeId {
        let template = library.id(id).unwrap_or_else(|| panic!("`{id}` is registered"));
        let node = graph.add_node(library, template, egui::pos2(0.0, 0.0));
        if let Some(title) = title {
            graph.node_mut(node).expect("just added").title = title.to_owned();
        }
        node
    };

    let options = add("options", None);
    let samp_rate = add("variable", None);
    let tone = add("signal_source", Some("Tone"));
    let throttle = add("throttle", None);
    let volume = add("multiply_const", Some("Volume"));
    let speaker = add("audio_sink", Some("Speaker"));

    graph.node_mut(options).expect("added").set_param("name", Value::from("tone"));
    let set = |graph: &mut Graph, node: NodeId, socket: &str, value: Value| {
        graph.node_mut(node).expect("added").set_input_value(socket, value);
    };
    set(&mut graph, tone, "frequency", Value::Float(440.0));
    set(&mut graph, volume, "k", Value::Float(0.3));

    for (from, out, to, input) in [
        (tone, "output", throttle, "input"),
        (throttle, "output", volume, "input"),
        (volume, "output", speaker, "input"),
        (samp_rate, "out", tone, "sample_rate"),
        (samp_rate, "out", throttle, "rate"),
        (samp_rate, "out", speaker, "sample_rate"),
    ] {
        graph
            .connect(library, (from, out), (to, input))
            .unwrap_or_else(|e| panic!("wiring {out} to {input}: {e}"));
    }

    let style = nodez::EditorStyle::blender_dark();
    let _ = nodez::layered(&mut graph, &nodez::LayoutOptions::default(), |graph, node| {
        nodez::node_size(graph, library, node, &style)
    });
    graph
}

/// Every block at least once, wired into something that type-checks. Not
/// meant to run: it exists so that one build checks every constructor.
pub fn every_block(library: &NodeLibrary) -> Graph {
    let mut graph = Graph::new();
    let mut add = |id: &str| -> NodeId {
        let template = library.id(id).unwrap_or_else(|| panic!("`{id}` is registered"));
        graph.add_node(library, template, egui::pos2(0.0, 0.0))
    };
    let options = add("options");
    add("note");
    let samp_rate = add("variable");
    let audio_rate = add("variable");
    let sdr = add("seify_source");
    let xlating = add("xlating_fir");
    let demod = add("quad_demod");
    let low_pass = add("low_pass");
    let resampler = add("resampler");
    let fir = add("fir");
    let volume = add("multiply_const");
    let delay = add("delay");
    let speaker = add("audio_sink");
    let fft = add("fft");
    let power = add("complex_to_real");
    let db = add("apply");
    let head = add("head");
    let zeros = add("null_source");
    let throttle = add("throttle");
    let sum = add("combine");
    let tags = add("tag_debug");
    let recording = add("file_source");
    let transmitter = add("seify_sink");
    let microphone = add("audio_source");
    let drop = add("null_sink");
    let tone = add("signal_source");
    let tone_file = add("file_sink");
    let retune = add("message_source");
    let ticks = add("message_source");
    let log = add("message_sink");
    let scope = add("time_sink");
    let spectrum = add("freq_sink");
    let waterfall = add("waterfall_sink");
    let iq = add("constellation_sink");
    let level = add("number_sink");
    let knob = add("range");
    let mode = add("chooser");
    let enable = add("checkbox");

    let param = |graph: &mut Graph, node: NodeId, name: &str, value: Value| {
        graph.node_mut(node).expect("added").set_param(name, value);
    };
    let input = |graph: &mut Graph, node: NodeId, name: &str, value: Value| {
        graph.node_mut(node).expect("added").set_input_value(name, value);
    };
    param(&mut graph, options, "name", Value::from("every_block"));
    param(&mut graph, audio_rate, "name", Value::from("audio_rate"));
    input(&mut graph, samp_rate, "value", Value::Float(2e6));
    for node in [sdr, transmitter] {
        param(&mut graph, node, "driver", Value::Choice("Dummy".into()));
    }
    input(&mut graph, xlating, "decimation", Value::Int(8));
    input(&mut graph, low_pass, "cutoff", Value::Float(75e3));
    input(&mut graph, low_pass, "transition", Value::Float(25e3));
    input(&mut graph, resampler, "interp", Value::Int(48));
    input(&mut graph, resampler, "decim", Value::Int(250));
    param(&mut graph, power, "part", Value::Choice("Magnitude²".into()));
    param(&mut graph, db, "expr", Value::from("10.0 * x.log10()"));
    param(&mut graph, tone, "T", Value::Choice("Complex32".into()));
    param(&mut graph, retune, "message", Value::from("Pmt::F64(101.1e6)"));
    input(&mut graph, retune, "count", Value::Int(1));
    param(&mut graph, ticks, "message", Value::from("Pmt::String(\"tick\".into())"));

    for (from, out, to, port) in [
        (samp_rate, "out", sdr, "rate"),
        (samp_rate, "out", xlating, "sample_rate"),
        (samp_rate, "out", throttle, "rate"),
        (audio_rate, "out", speaker, "sample_rate"),
        (sdr, "outputs[0]", xlating, "input"),
        (xlating, "output", demod, "input"),
        (demod, "output", low_pass, "input"),
        (low_pass, "output", resampler, "input"),
        (resampler, "output", fir, "input"),
        (fir, "output", volume, "input"),
        (volume, "output", delay, "input"),
        (delay, "output", speaker, "input"),
        (sdr, "outputs[0]", fft, "input"),
        (fft, "output", power, "input"),
        (power, "output", db, "input"),
        (db, "output", head, "input"),
        (head, "output", sum, "in0"),
        (zeros, "output", throttle, "input"),
        (throttle, "output", sum, "in1"),
        (sum, "output", tags, "input"),
        (recording, "output", transmitter, "inputs[0]"),
        (microphone, "output", drop, "input"),
        (tone, "output", tone_file, "input"),
        (retune, "out", sdr, "freq"),
        (ticks, "out", log, "in"),
        (tone, "output", scope, "input"),
        (tone, "output", spectrum, "input"),
        (tone, "output", waterfall, "input"),
        (tone, "output", iq, "input"),
        (demod, "output", level, "input"),
        (knob, "value", volume, "k"),
        (knob, "out", sdr, "gain"),
        (mode, "value", demod, "gain"),
        (enable, "out", delay, "new_value"),
    ] {
        graph
            .connect(library, (from, out), (to, port))
            .unwrap_or_else(|e| panic!("wiring {out} to {port}: {e}"));
    }
    graph
}

/// Two tones on every kind of display, with a check box for one, a chooser
/// for the other's level, and a slider for the gain of both.
pub fn gui_demo(library: &NodeLibrary) -> Graph {
    let mut graph = Graph::new();
    let mut add = |id: &str, title: &str| -> NodeId {
        let template = library.id(id).unwrap_or_else(|| panic!("`{id}` is registered"));
        let node = graph.add_node(library, template, egui::pos2(0.0, 0.0));
        graph.node_mut(node).expect("just added").title = title.to_owned();
        node
    };
    let options = add("options", "Options");
    let samp_rate = add("variable", "Variable");
    let carrier = add("signal_source", "Carrier");
    let tone = add("signal_source", "Tone");
    let mix = add("combine", "Mix");
    let throttle = add("throttle", "Throttle");
    let scope = add("time_sink", "Scope");
    let spectrum = add("freq_sink", "Spectrum");
    let waterfall = add("waterfall_sink", "Waterfall");
    let iq = add("constellation_sink", "IQ");
    let magnitude = add("complex_to_real", "Magnitude");
    let level = add("number_sink", "Level");
    let gain_knob = add("range", "Gain");
    let gain = add("multiply_const", "Amplify");
    let carrier_on = add("checkbox", "Carrier On");
    let carrier_level = add("multiply_const", "Carrier Level");
    let tone_choice = add("chooser", "Tone Choice");
    let tone_level = add("multiply_const", "Tone Level");

    let param = |graph: &mut Graph, node: NodeId, name: &str, value: Value| {
        graph.node_mut(node).expect("added").set_param(name, value);
    };
    let input = |graph: &mut Graph, node: NodeId, name: &str, value: Value| {
        graph.node_mut(node).expect("added").set_input_value(name, value);
    };
    param(&mut graph, options, "name", Value::from("gui_demo"));
    input(&mut graph, samp_rate, "value", Value::Float(32000.0));
    for node in [carrier, tone] {
        param(&mut graph, node, "T", Value::Choice("Complex32".into()));
    }
    input(&mut graph, carrier, "frequency", Value::Float(3000.0));
    input(&mut graph, tone, "frequency", Value::Float(-7000.0));
    input(&mut graph, tone, "amplitude", Value::Float(0.3));
    param(&mut graph, mix, "op", Value::Choice("Add".into()));
    input(&mut graph, scope, "points", Value::Int(256));
    input(&mut graph, spectrum, "fft_size", Value::Int(2048));
    input(&mut graph, level, "max", Value::Float(1.5));
    param(&mut graph, gain_knob, "title", Value::from("Gain"));
    input(&mut graph, gain_knob, "max", Value::Float(2.0));
    input(&mut graph, gain_knob, "value", Value::Float(1.0));
    param(&mut graph, carrier_on, "title", Value::from("Carrier"));
    param(&mut graph, tone_choice, "title", Value::from("Tone"));
    param(&mut graph, tone_choice, "options", Value::from("Off=0, Low=0.1, High=1"));
    input(&mut graph, tone_choice, "selected", Value::Int(2));

    for (from, out, to, port) in [
        (samp_rate, "out", carrier, "sample_rate"),
        (samp_rate, "out", tone, "sample_rate"),
        (samp_rate, "out", throttle, "rate"),
        (samp_rate, "out", scope, "sample_rate"),
        (samp_rate, "out", spectrum, "sample_rate"),
        (samp_rate, "out", waterfall, "sample_rate"),
        (carrier, "output", carrier_level, "input"),
        (carrier_on, "value", carrier_level, "k"),
        (carrier_level, "output", mix, "in0"),
        (tone, "output", tone_level, "input"),
        (tone_choice, "value", tone_level, "k"),
        (tone_level, "output", mix, "in1"),
        (mix, "output", throttle, "input"),
        (throttle, "output", gain, "input"),
        (gain_knob, "value", gain, "k"),
        (gain, "output", scope, "input"),
        (gain, "output", spectrum, "input"),
        (gain, "output", waterfall, "input"),
        (gain, "output", iq, "input"),
        (gain, "output", magnitude, "input"),
        (magnitude, "output", level, "input"),
    ] {
        graph
            .connect(library, (from, out), (to, port))
            .unwrap_or_else(|e| panic!("wiring {out} to {port}: {e}"));
    }
    let style = nodez::EditorStyle::blender_dark();
    let _ = nodez::layered(&mut graph, &nodez::LayoutOptions::default(), |graph, node| {
        nodez::node_size(graph, library, node, &style)
    });
    graph
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_generate_without_problems() {
        let defs = crate::blocks::all();
        let library = crate::blocks::library(&defs);
        for graph in [build(&library), every_block(&library), gui_demo(&library)] {
            let project = crate::codegen::generate(&graph, &library, &defs);
            assert!(project.problems.is_empty(), "{:#?}", project.problems);
        }
    }

    /// Generic stream sockets report the type they turned out to carry, so
    /// the editor can color them by it.
    #[test]
    fn generic_sockets_report_their_worked_out_type() {
        let defs = crate::blocks::all();
        let library = crate::blocks::library(&defs);
        let graph = gui_demo(&library);
        let throttle = graph.nodes().find(|n| n.title == "Throttle").unwrap().id;
        let types = crate::codegen::generate(&graph, &library, &defs).socket_types;
        let complex = library.types.id("Complex32").unwrap();
        for kind in [nodez::SocketKind::Input, nodez::SocketKind::Output] {
            let port = if kind == nodez::SocketKind::Input { "input" } else { "output" };
            assert_eq!(types.get(&(nodez::SocketRef::new(throttle, port), kind)), Some(&complex));
        }
    }

    /// A wired input has no value box, so its hover note says what it reads.
    #[test]
    fn wired_inputs_say_what_they_read() {
        let defs = crate::blocks::all();
        let library = crate::blocks::library(&defs);
        let notes: Vec<String> = crate::codegen::generate(&gui_demo(&library), &library, &defs)
            .notes
            .into_values()
            .collect();
        assert!(notes.contains(&"samp_rate = 32000".to_owned()), "{notes:#?}");
        assert!(notes.contains(&"gain_value.get(): follows the range \u{201C}Gain\u{201D}".to_owned()), "{notes:#?}");
    }

    /// A slider wired into a number the block reads once still builds, but
    /// says that it will not follow the slider.
    #[test]
    fn a_slider_on_a_fixed_parameter_is_reported() {
        let defs = crate::blocks::all();
        let library = crate::blocks::library(&defs);
        let mut graph = build(&library);
        let knob = graph.add_node(&library, library.id("range").unwrap(), egui::pos2(0.0, 0.0));
        let throttle = graph.nodes_of_template(library.id("throttle").unwrap()).next().unwrap().id;
        graph.disconnect_socket(&nodez::SocketRef::new(throttle, "rate"));
        graph.connect(&library, (knob, "value"), (throttle, "rate")).unwrap();
        let project = crate::codegen::generate(&graph, &library, &defs);
        assert!(project.main_rs.contains("Throttle::<f32>::new(range_value.get())"), "{}", project.main_rs);
        assert_eq!(project.problems.len(), 1, "{:#?}", project.problems);
        assert!(project.problems[0].contains("only sets where it starts"));
    }

    #[test]
    fn every_block_is_in_the_every_block_sample() {
        let defs = crate::blocks::all();
        let library = crate::blocks::library(&defs);
        let graph = every_block(&library);
        // A placeholder is never meant to be built.
        for def in defs.iter().filter(|def| !def.placeholder) {
            let id = library.id(def.id).expect("registered");
            assert!(graph.nodes_of_template(id).next().is_some(), "{} is missing", def.id);
        }
    }
}
