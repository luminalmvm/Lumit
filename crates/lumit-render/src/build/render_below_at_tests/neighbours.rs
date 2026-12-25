use super::*;

// A plugin on a **Precomp** layer that reads the previous frame must be
// handed the nested comp as it was a frame ago, footage and all. The
// nested rebuild used to draw the clip inside from the one decode in
// hand, so the plugin compared a frame with itself, saw no motion and
// gave the picture back unchanged. The footage is tried on a footage
// layer, as a clip on a Sequence layer, read by a node graph and by one
// inside another, since each is planned by its own arm. The Sequence layer has an edit point
// at this frame, so its frame before is another clip's footage, and it
// is tried again with the plugin on the layer itself.
#[test]
fn a_plugin_on_a_precomp_reads_the_nested_footage_a_frame_back() {
    use crate::decode::Cut;
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};
    use lumit_core::model::ProjectItem;
    use lumit_core::sequence::{Clip, ClipSource};
    let mut doc = Document::new();
    let (footage, mut probes) = clip(&mut doc);
    let LayerKind::Footage { item } = footage.kind else {
        panic!("a footage layer");
    };
    let (earlier, more) = clip(&mut doc);
    let LayerKind::Footage { item: other } = earlier.kind else {
        panic!("a footage layer");
    };
    probes.extend(more);
    let at = |n, d| Rational::new(n, d).unwrap();
    let mut cut = footage.clone();
    cut.id = Uuid::now_v7();
    cut.kind = LayerKind::Sequence {
        clips: vec![
            Clip::new(
                ClipSource::Footage(other),
                at(0, 1),
                at(1, 2),
                at(0, 1),
                at(1, 2),
            ),
            Clip::new(
                ClipSource::Footage(item),
                at(1, 2),
                at(10, 1),
                at(1, 2),
                at(19, 2),
            ),
        ]
        .into(),
    };
    let sequence = cut.clone();
    let (read, out) = (Uuid::now_v7(), Uuid::now_v7());
    let mut graph = comp_with(10, Vec::new());
    graph.graph = Some(CompGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        nodes: vec![
            GraphNode::Read {
                id: read,
                item,
                custom_name: None,
            },
            GraphNode::Output { id: out },
        ],
        edges: vec![GraphEdge {
            from: read,
            from_port: "output".into(),
            to: out,
            to_port: "input".into(),
        }],
        layout: Vec::new(),
        exposed: Vec::new(),
        groups: Vec::new(),
    });
    let mut over = graph.clone();
    over.id = Uuid::now_v7();
    if let Some(g) = over.graph.as_mut() {
        let (id, custom_name) = (Uuid::now_v7(), None);
        g.nodes[0] = GraphNode::Read {
            id,
            item: graph.id,
            custom_name,
        };
        g.edges[0].from = id;
    }
    let cases = [
        (
            "a footage layer",
            footage.id,
            item,
            comp_with(10, vec![footage]),
        ),
        ("a Sequence layer", cut.id, other, comp_with(10, vec![cut])),
        ("a node graph", read, item, graph),
        ("a graph inside a graph", read, item, over),
    ]
    .map(|(what, clip_id, before, nested)| {
        let nested_id = nested.id;
        doc.items.push(ProjectItem::Composition(nested.into()));
        (what, clip_id, before, nested_id)
    });
    let rig = FlowRig::new();
    let precomp = |nested_id: Uuid, effects: Vec<lumit_core::model::EffectInstance>| {
        let mut l = text_layer(0.0);
        l.kind = LayerKind::Precomp { comp: nested_id };
        l.transform.position_y = Property::fixed(0.0);
        l.effects = effects;
        comp_with(10, vec![l])
    };
    let moments = |job: &crate::decode::CompJob| -> Vec<(f64, Uuid, usize)> {
        let own = job.shutter.iter();
        own.map(|s| (s.offset.round(), job.item, s.source_frame))
            .chain(job.cuts.iter().filter_map(|c| match c {
                Cut::Moment(o, Some(clip)) => Some((o.round(), clip.item, clip.source_frame)),
                _ => None,
            }))
            .collect()
    };

    for (what, clip_id, before, nested_id) in cases {
        let outer = precomp(nested_id, vec![previous_frame_effect()]);

        let jobs = crate::plan::plan_comp_frame(
            &doc,
            &outer,
            0.5,
            crate::plan::Quality::default(),
            &probes,
        );
        let job = jobs.iter().find(|j| j.layer == clip_id).expect("planned");
        assert_eq!(job.source_frame, 5, "{what}");
        assert_eq!(
            moments(job),
            vec![(-1.0, before, 4), (1.0, item, 6)],
            "{what}: the clip is planned a frame either side"
        );

        let lp = decoded(job);
        let pixels: HashMap<Uuid, &CompLayerPixels> = [(clip_id, &lp)].into_iter().collect();
        let mut v = vec![outer.id];
        let draws = build_comp_draws(
            &std::sync::Arc::new(doc.clone()),
            &outer,
            0.5,
            &pixels,
            &mut v,
        );
        let d = draws.first().expect("the Precomp draws");
        match &d.source {
            DrawSource::Nested { draws, .. } => assert_eq!(clip_colour(draws), GREY),
            _ => panic!("a Precomp layer draws a nested comp"),
        }
        assert_eq!(
            d.flow_below
                .iter()
                .map(|(o, inner, _, measure)| (*o, clip_colour(inner), measure.clone()))
                .collect::<Vec<_>>(),
            vec![(-1, ORANGE, vec![]), (1, ORANGE, vec![])],
            "{what}: each neighbour is the clip at its own moment, with no flow asked for"
        );

        let Some(rig) = &rig else {
            continue;
        };
        let plain = rig.render_with(&doc, &precomp(nested_id, Vec::new()), 0.5, &pixels);
        let read = rig.render_with(&doc, &outer, 0.5, &pixels);
        assert!(
            centre_red(&read) > centre_red(&plain).saturating_add(60),
            "{what}: the plugin was handed the previous frame ({} → {})",
            centre_red(&plain),
            centre_red(&read)
        );
    }

    let mut direct = sequence.clone();
    direct.effects = vec![previous_frame_effect()];
    let comp = comp_with(10, vec![direct]);
    let jobs = crate::plan::plan_comp_frame(
        &doc,
        &comp,
        0.5,
        crate::plan::Quality::default(),
        &probes,
    );
    let job = jobs.first().expect("planned");
    assert_eq!(job.temporal, vec![(1, 6)]);
    assert!(
        matches!(&job.cuts[..], [Cut::Neighbour(-1, n)] if n.item == other && n.source_frame == 4),
        "the frame before the cut is the other clip's"
    );
    if let Some(rig) = &rig {
        let lp = decoded(job);
        let pixels: HashMap<Uuid, &CompLayerPixels> =
            [(sequence.id, &lp)].into_iter().collect();
        let plain = comp_with(10, vec![sequence.clone()]);
        let (plain, read) = (
            rig.render_with(&doc, &plain, 0.5, &pixels),
            rig.render_with(&doc, &comp, 0.5, &pixels),
        );
        assert!(
            centre_red(&read) > centre_red(&plain).saturating_add(60),
            "a plugin on the Sequence layer was handed the previous frame ({} → {})",
            centre_red(&plain),
            centre_red(&read)
        );
    }

    let mut alone = sequence;
    if let LayerKind::Sequence { clips } = &mut alone.kind {
        clips.remove(0);
    }
    let alone_id = alone.id;
    let nested = comp_with(10, vec![alone]);
    let outer = precomp(nested.id, vec![previous_frame_effect()]);
    doc.items.push(ProjectItem::Composition(nested.into()));
    let jobs = crate::plan::plan_comp_frame(
        &doc,
        &outer,
        0.5,
        crate::plan::Quality::default(),
        &probes,
    );
    let lp = decoded(jobs.first().expect("planned"));
    let pixels: HashMap<Uuid, &CompLayerPixels> = [(alone_id, &lp)].into_iter().collect();
    let mut v = vec![outer.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &outer,
        0.5,
        &pixels,
        &mut v,
    );
    assert_eq!(
        draws[0]
            .flow_below
            .iter()
            .map(|(o, inner, ..)| (*o, inner.len()))
            .collect::<Vec<_>>(),
        vec![(-1, 0), (1, 1)],
        "a gap a frame back is empty"
    );
}

#[test]
fn a_plugin_on_an_adjustment_reads_the_footage_below_a_frame_back() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let footage_id = footage.id;
    let mut adjust = flow_adjustment(&[]);
    adjust.effects = vec![previous_frame_effect()];
    let plain = comp_with(10, vec![footage.clone()]);
    // The frame before a cut: a shot that starts on the next frame is not
    // on screen yet, and is planned all the same, for the frame the
    // plugin reads ahead. Without it that frame is drawn with a hole
    // where the next shot is.
    let mut next = footage.clone();
    next.id = Uuid::now_v7();
    next.in_point = lumit_core::time::CompTime(Rational::new(6, 10).unwrap());
    let cut = comp_with(10, vec![adjust.clone(), next.clone(), footage.clone()]);
    let jobs =
        crate::plan::plan_comp_frame(&doc, &cut, 0.5, crate::plan::Quality::default(), &probes);
    assert!(
        jobs.iter().any(|j| j.layer == next.id),
        "the shot after the cut is planned for the neighbour it is in"
    );
    let LayerKind::Footage { item } = footage.kind else {
        panic!("a footage layer");
    };
    let at = |n, d| Rational::new(n, d).unwrap();
    let mut gap = footage.clone();
    gap.id = Uuid::now_v7();
    gap.kind = LayerKind::Sequence {
        clips: vec![lumit_core::sequence::Clip::new(
            lumit_core::sequence::ClipSource::Footage(item),
            at(0, 1),
            at(94, 10),
            at(6, 10),
            at(94, 10),
        )]
        .into(),
    };
    let gap_id = gap.id;
    let cut = comp_with(10, vec![adjust.clone(), gap]);
    let jobs =
        crate::plan::plan_comp_frame(&doc, &cut, 0.5, crate::plan::Quality::default(), &probes);
    let lp = decoded(jobs.first().expect("the clip after the gap is planned"));
    let pixels: HashMap<Uuid, &CompLayerPixels> = [(gap_id, &lp)].into_iter().collect();
    let mut v = vec![cut.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &cut,
        0.5,
        &pixels,
        &mut v,
    );
    assert_eq!(draws.len(), 1, "a layer in a gap draws nothing");
    assert_eq!(
        draws[0]
            .flow_below
            .iter()
            .map(|(o, below, ..)| (*o, below.len()))
            .collect::<Vec<_>>(),
        vec![(-1, 0), (1, 1)],
        "the clip after the gap is in the neighbour it starts in"
    );
    let comp = comp_with(10, vec![adjust, footage]);

    let jobs = crate::plan::plan_comp_frame(
        &doc,
        &comp,
        0.5,
        crate::plan::Quality::default(),
        &probes,
    );
    let job = jobs
        .iter()
        .find(|j| j.layer == footage_id)
        .expect("planned");
    assert_eq!(
        job.shutter
            .iter()
            .map(|s| (s.offset.round(), s.source_frame, s.blend))
            .collect::<Vec<_>>(),
        vec![(-1.0, 4, None), (1.0, 6, None)],
        "the clip below is planned a frame either side"
    );

    let lp = decoded(job);
    let pixels: HashMap<Uuid, &CompLayerPixels> = [(footage_id, &lp)].into_iter().collect();
    let mut v = vec![comp.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &comp,
        0.5,
        &pixels,
        &mut v,
    );
    let adj = draws
        .iter()
        .find(|d| matches!(d.source, DrawSource::Adjust))
        .expect("the adjustment draws");
    assert_eq!(
        adj.flow_below
            .iter()
            .map(|(o, below, _, measure)| (*o, clip_colour(below), measure.clone()))
            .collect::<Vec<_>>(),
        vec![(-1, ORANGE, vec![]), (1, ORANGE, vec![])],
        "each neighbour is the clip below at its own moment"
    );

    let Some(rig) = FlowRig::new() else {
        return;
    };
    let before = rig.render_with(&doc, &plain, 0.5, &pixels);
    let read = rig.render_with(&doc, &comp, 0.5, &pixels);
    assert!(
        centre_red(&read) > centre_red(&before).saturating_add(60),
        "the plugin was handed the previous frame ({} → {})",
        centre_red(&before),
        centre_red(&read)
    );
}

// What it costs, and who pays. A Precomp whose stack reads only its own
// frame plans one decode and builds no neighbour, and a held frame still
// saves its decodes. A temporal stack rebuilds once per frame of its
// window, and only a flow consumer's offset is measured.
#[test]
fn only_a_temporal_stack_on_a_precomp_pays_for_neighbours() {
    use lumit_core::fx::temporal::FlowWant;
    use lumit_core::model::ProjectItem;
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let footage_id = footage.id;
    let mut clip_layer = footage.clone();
    let nested = comp_with(10, vec![footage]);
    let nested_id = nested.id;
    doc.items.push(ProjectItem::Composition(nested.into()));
    let precomp = |names: &[&str]| {
        let mut l = text_layer(0.0);
        l.kind = LayerKind::Precomp { comp: nested_id };
        l.effects = names
            .iter()
            .map(|n| lumit_core::fx::builtins::instantiate(n).unwrap())
            .collect();
        comp_with(10, vec![l])
    };
    let shared = Arc::new(doc.clone());
    let plan = |comp: &Composition, held: bool| {
        crate::plan::plan_comp_frame_held(
            &shared,
            comp,
            0.5,
            crate::plan::Quality::default(),
            &probes,
            Some(&|_, _, _, _, _| held),
        )
    };
    let rebuilds = |comp: &Composition| -> Vec<(i32, Vec<(i32, FlowWant)>)> {
        let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
        let mut v = vec![comp.id];
        build_comp_draws(
            &std::sync::Arc::new(doc.clone()),
            comp,
            0.5,
            &pixels,
            &mut v,
        )
        .first()
        .expect("the Precomp draws")
        .flow_below
        .iter()
        .map(|(o, _, _, measure)| (*o, measure.clone()))
        .collect()
    };

    let bare = precomp(&[]);
    let blurred = precomp(&["blur"]);
    let jobs = plan(&blurred, false);
    let job = jobs
        .iter()
        .find(|j| j.layer == footage_id)
        .expect("planned");
    assert!(job.shutter.is_empty(), "one frame, no other moment");
    assert_eq!(
        job.source_key(),
        plan(&bare, false)[0].source_key(),
        "and the decode keeps its name"
    );
    assert!(rebuilds(&blurred).is_empty(), "no neighbour is built");
    assert!(
        plan(&blurred, true).is_empty(),
        "a held frame wants no decodes"
    );

    let echoed = precomp(&["echo"]);
    let trail = rebuilds(&echoed);
    assert_eq!(trail.len(), 4, "one rebuild per echo it shows");
    assert!(trail.iter().all(|(o, m)| *o < 0 && m.is_empty()));
    // A rebuild is made from pixels, so its footage is decoded even
    // where the frame itself is held.
    let jobs = plan(&echoed, true);
    let job = jobs
        .iter()
        .find(|j| j.layer == footage_id)
        .expect("planned");
    assert!(!job.shutter.is_empty());

    let full = FlowWant::Full;
    assert_eq!(
        rebuilds(&precomp(&["motion_blur"])),
        vec![(1, vec![(1, full)])]
    );

    clip_layer.effects = vec![lumit_core::fx::builtins::instantiate("echo").unwrap()];
    let footage_comp = comp_with(10, vec![clip_layer]);
    let jobs = plan(&footage_comp, false);
    let job = jobs
        .iter()
        .find(|j| j.layer == footage_id)
        .expect("planned");
    let mut offsets: Vec<f64> = job.shutter.iter().map(|s| s.offset).collect();
    offsets.sort_by(f64::total_cmp);
    assert_eq!(offsets.len(), 4, "one decode per echo");
    let step = -0.0333 * 10.0;
    for (k, offset) in offsets.iter().rev().enumerate() {
        let want = step * (k + 1) as f64;
        assert!(
            (offset - want).abs() < 1e-4,
            "echo {k} at {offset}, not {want}"
        );
    }
}

#[test]
fn a_magnified_precomp_is_held_by_the_scale_it_is_drawn_at() {
    use lumit_core::model::ProjectItem;
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let footage_id = footage.id;
    let nested = comp_with(10, vec![footage]);
    let nested_id = nested.id;
    doc.items.push(ProjectItem::Composition(nested.into()));
    let precomp = |percent: f64| {
        let mut l = text_layer(0.0);
        l.kind = LayerKind::Precomp { comp: nested_id };
        l.transform.scale_x = Property::fixed(percent);
        l.transform.scale_y = Property::fixed(percent);
        comp_with(10, vec![l])
    };
    let shared = Arc::new(doc.clone());
    let asked = std::cell::RefCell::new(Vec::new());
    let held = |_: &Arc<Document>,
                _: &Composition,
                _: f64,
                _: Option<&lumit_core::model::EffectInstance>,
                chain: &[f32]| {
        asked.replace(chain.to_vec());
        chain.iter().fold(1.0, |s, k| s * k) == 1.0
    };
    let plan = |comp: &Composition| {
        let q = crate::plan::Quality::default();
        crate::plan::plan_comp_frame_held(&shared, comp, 0.5, q, &probes, Some(&held))
    };
    assert!(plan(&precomp(100.0)).is_empty(), "held at its own size");

    let big = precomp(300.0);
    let jobs = plan(&big);
    assert!(
        jobs.iter().any(|j| j.layer == footage_id),
        "not held at 300%"
    );
    let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let draws = build_comp_draws(&shared, &big, 0.5, &pixels, &mut vec![big.id]);
    let DrawSource::Nested { scale, .. } = draws[0].source else {
        panic!("the Precomp draws its comp");
    };
    assert!(scale >= 3.0);
    assert_eq!(*asked.borrow(), vec![scale]);
}

#[test]
fn an_echo_on_a_precomp_trails_the_comp_inside_it() {
    use lumit_core::model::ProjectItem;
    let Some(rig) = FlowRig::new() else {
        return;
    };
    let nested = comp_with(10, vec![sweeping_text(400.0)]);
    let nested_id = nested.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(nested.into()));
    let precomp = |names: &[&str]| {
        let mut l = text_layer(0.0);
        l.kind = LayerKind::Precomp { comp: nested_id };
        l.transform.position_y = Property::fixed(0.0);
        l.effects = names
            .iter()
            .map(|n| lumit_core::fx::builtins::instantiate(n).unwrap())
            .collect();
        comp_with(10, vec![l])
    };
    assert_ne!(
        rig.render(&doc, &precomp(&[]), 0.5),
        rig.render(&doc, &precomp(&["echo"]), 0.5),
        "Echo on a Precomp layer must trail the comp inside it"
    );
}
