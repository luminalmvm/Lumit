use super::*;
use crate::draw::{CompLayerDraw, DrawSource};

fn chain(long: usize) -> (Arc<Document>, Uuid, Vec<Uuid>) {
    let mut doc = Document::new();
    let comps: Vec<Uuid> = (0..long)
        .map(|_| push_comp(&mut doc, "comp", 32, 32))
        .collect();
    let mut clips = Vec::new();
    for (at, &comp) in comps.iter().enumerate() {
        if let Some(&next) = comps.get(at + 1) {
            push_layer(&mut doc, comp, LayerKind::Precomp { comp: next });
        }
        let clip = push_footage_item(&mut doc, "clip.mp4");
        seed_has_audio(&doc, clip);
        push_layer(&mut doc, comp, LayerKind::Footage { item: clip });
        clips.push(clip);
    }
    (Arc::new(doc), comps[0], clips)
}

fn nested(draws: &[CompLayerDraw]) -> usize {
    let inside = draws.iter().filter_map(|draw| match &draw.source {
        DrawSource::Nested { draws, .. } => Some(nested(draws)),
        _ => None,
    });
    1 + inside.max().unwrap_or(0)
}

#[test]
fn a_picture_its_files_and_its_sound_all_stop_at_two_hundred_nested_comps() {
    let work = || {
        let (doc, first, clips) = chain(250);
        let comp = doc.comp(first).unwrap();

        let draws =
            crate::build::build_comp_draws(&doc, comp, 1.0, &HashMap::new(), &mut vec![first]);
        assert_eq!(nested(&draws), 200);

        let video = SourceProbe::Video {
            fps: 30.0,
            width: 32,
            height: 32,
            frames: 150,
            audio: true,
        };
        let probes: HashMap<Uuid, SourceProbe> = clips.iter().map(|&clip| (clip, video)).collect();
        let files = crate::plan::plan_comp_frame(&doc, comp, 1.0, Quality::default(), &probes);
        let sounds = AudioJobsBuilder::new().audio_jobs(&doc, comp);
        for (name, items) in [
            (
                "files",
                files.iter().map(|job| job.item).collect::<Vec<_>>(),
            ),
            ("sound", sounds.iter().map(|job| job.item).collect()),
        ] {
            assert!(
                clips[..200].iter().all(|clip| items.contains(clip)),
                "{name}"
            );
            assert!(
                !clips[200..].iter().any(|clip| items.contains(clip)),
                "{name}"
            );
        }
    };
    std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(work)
        .unwrap()
        .join()
        .unwrap();
}
