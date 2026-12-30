#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectDef;
use lumit_core::fx::schema::{CostClass, EffectSchema, EffectTraits, FxCategory, MatteRole, Roi};
use lumit_core::model::{Document, LayerKind, LinearColour, ProjectItem, SolidDef};
use lumit_core::ops::{apply, Op};
use lumit_render::headless::HeadlessRenderer;
use lumit_render::plan::Quality;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 64;

struct Blackens {
    schema: &'static EffectSchema,
    fails: AtomicU32,
}

thread_local! {
    static FAILED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl EffectDef for Blackens {
    fn schema(&self) -> &'static EffectSchema {
        self.schema
    }
    fn apply_cpu(&self, rgba: &mut [f32], _: u32, _: u32, _: Params<'_>) {
        let fails = self
            .fails
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        FAILED.set(fails);
        if !fails {
            rgba.chunks_exact_mut(4).for_each(|p| p[..3].fill(0.0));
        }
    }
    fn last_error(&self) -> Option<String> {
        if OFF.get() {
            return Some("plugin_disabled".to_owned());
        }
        FAILED.get().then(|| "the plugin stopped".to_owned())
    }
}

fn project(name: &'static str) -> (&'static Blackens, Arc<Document>, Uuid) {
    let schema = Box::leak(Box::new(EffectSchema {
        match_name: name,
        label: "Blackens",
        version: 1,
        category: FxCategory::Utility,
        traits: EffectTraits {
            cost: CostClass::Heavy,
            roi: Roi::FullFrame,
            temporal: &[0],
            premultiplied: true,
            seeded: false,
            beat_input: false,
        },
        params: &[],
        groups: &[],
        enabled_when: &[],
        matte: MatteRole::None,
    }));
    let plugin: &Blackens = Box::leak(Box::new(Blackens {
        schema,
        fails: AtomicU32::new(0),
    }));
    assert!(lumit_render::gpufx::ofx::register(plugin));
    let mut doc = Document::new();
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "White".into(),
        colour: LinearColour([1.0; 4]),
        width: SIZE,
        height: SIZE,
        extra: serde_json::Map::new(),
    }));
    let half = f64::from(SIZE);
    let mut layer = base_layer(
        "White".into(),
        LayerKind::Solid { def },
        doc.comp(comp).unwrap().duration.0,
        centred_transform(half, half, SIZE, SIZE),
    );
    layer.effects = vec![lumit_core::fx::builtins::instantiate(name).unwrap()];
    let layer = Box::new(layer);
    apply(
        &mut doc,
        &Op::AddLayer {
            comp,
            index: 0,
            layer,
        },
    )
    .unwrap();
    (plugin, Arc::new(doc), comp)
}

fn exported(doc: &Arc<Document>, comp: Uuid) -> Result<u8, String> {
    use lumit_media::encode::ImageFormat;
    use lumit_render::export::{self, format::ExportFormat, ExportEvent, ExportSpec};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.png");
    let spec = ExportSpec {
        format: ExportFormat::Images(ImageFormat::Png),
        range: Some((0, 1)),
        include_audio: false,
        ..ExportSpec::default()
    };
    let handle = export::start(Arc::clone(doc), comp, vec![], path.clone(), spec);
    handle
        .events
        .iter()
        .find_map(|event| match event {
            ExportEvent::Done(_) => Some(Ok(())),
            ExportEvent::Failed(why) => Some(Err(why)),
            _ => None,
        })
        .unwrap()?;
    let file = std::fs::File::open(lumit_media::encode::sequence_frame_path(&path, 1)).unwrap();
    let mut png = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; png.output_buffer_size().unwrap()];
    png.next_frame(&mut pixels).unwrap();
    Ok(pixels[0])
}

#[test]
fn a_frame_a_plugin_missed_is_not_kept() {
    let Ok(mut r) = HeadlessRenderer::new() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (plugin, doc, comp) = project("ofx:test.missed.kept");
    r.set_frame_texture_budget(64 << 20);
    let mut kept = |fails: u32| {
        plugin.fails.store(fails, Ordering::SeqCst);
        r.render_prepared(&doc, comp, 0, Quality::default(), false, true)
            .unwrap();
        r.frame_texture_stats().2
    };
    assert_eq!(kept(1), 0);
    assert_eq!(kept(0), 1);
}

#[test]
fn a_picture_a_plugin_missed_is_told_apart_and_drawn_again() {
    let Ok(mut r) = HeadlessRenderer::new() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (plugin, doc, comp) = project("ofx:test.missed.read");
    let mut read = |fails: u32| {
        plugin.fails.store(fails, Ordering::SeqCst);
        let before = r.flare_substitutions();
        let (rgba, ..) = r
            .render_preview(&doc, comp, 0, Quality::default(), 1.0)
            .unwrap();
        (rgba[0], r.flare_substitutions() != before)
    };
    assert_eq!(read(1), (255, true));
    assert_eq!(read(0), (0, false));
}

#[test]
fn an_effect_on_a_precomp_does_not_keep_what_a_plugin_inside_it_missed() {
    let Ok(mut r) = HeadlessRenderer::new() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (plugin, doc, inner) = project("ofx:test.missed.nested");
    let mut doc = (*doc).clone();
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        ..CompSettings::default()
    };
    let (outer, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let middle = f64::from(SIZE) / 2.0;
    let mut layer = base_layer(
        "Inside".into(),
        LayerKind::Precomp { comp: inner },
        doc.comp(outer).unwrap().duration.0,
        centred_transform(middle, middle, SIZE, SIZE),
    );
    layer.effects = vec![lumit_core::fx::builtins::instantiate("invert").unwrap()];
    let layer = Box::new(layer);
    let add = Op::AddLayer {
        comp: outer,
        index: 0,
        layer,
    };
    apply(&mut doc, &add).unwrap();
    let doc = Arc::new(doc);
    let mut read = |fails: u32| {
        plugin.fails.store(fails, Ordering::SeqCst);
        let (rgba, w, h) = r
            .render_preview(&doc, outer, 0, Quality::default(), 1.0)
            .unwrap();
        rgba[((h / 2 * w + w / 2) * 4) as usize]
    };
    assert_eq!(read(1), 0);
    assert_eq!(read(0), 255);
}

#[test]
fn a_plugin_that_is_switched_off_misses_nothing() {
    let (plugin, ..) = project("ofx:test.missed.off");
    let before = lumit_render::gpufx::ofx::missed();
    OFF.set(true);
    lumit_render::gpufx::ofx::apply_and_note(
        plugin,
        Uuid::now_v7(),
        0.0,
        &mut [1.0; 4],
        1,
        1,
        lumit_core::fx::params::Params::EMPTY,
        &[],
    );
    assert_eq!(lumit_render::gpufx::ofx::missed(), before);
}

#[test]
fn an_export_draws_a_frame_a_plugin_missed_again() {
    if HeadlessRenderer::new().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let (plugin, doc, comp) = project("ofx:test.missed.export");
    plugin.fails.store(1, Ordering::SeqCst);
    assert_eq!(exported(&doc, comp), Ok(0));
    plugin.fails.store(u32::MAX, Ordering::SeqCst);
    let why = exported(&doc, comp).unwrap_err();
    assert!(why.contains("Blackens: the plugin stopped"), "{why}");
    assert!(
        why.starts_with("Blackens on White could not draw frame 0"),
        "{why}"
    );
}
