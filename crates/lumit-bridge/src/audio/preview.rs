use super::{engine, ensure_device, forget, lock, send, Cmd, Device, Loaded};
use lumit_audio::plan::MixPlan;
use lumit_render::mix::graph::{GraphInfo, GraphNode};
use std::sync::Arc;
use uuid::Uuid;

/// Play one footage file's own sound from `start_s` seconds into it, with no
/// composition behind it, from wherever the Source viewer playhead is.
///
/// `sound` is the file and which of its audio streams are heard, mixed.
///
/// [`clock`] then reads **the file's own time**, seconds from the top of the
/// file, and so starts at `start_s` and not at zero. A start past the end of
/// the file is held to the end, and one that is not a number is the top.
///
/// The mix is a single clip at unity, loaded under the **item's** id. A footage
/// id is never a comp id, so a preview and a comp's mix cannot be taken for one
/// another, and starting either silences the other — which is what one pair of
/// speakers means. Stopping is [`stop`] and where it has got to is [`clock`],
/// exactly as for a comp.
///
/// Returns at once: the file is opened on its own thread, so a slow disk does
/// not hold the press.
pub(crate) fn preview(item: Uuid, sound: lumit_media::audio::SoundSource, start_s: f64) {
    listen(item, Some(sound), start_s, None, None, None)
}

pub(crate) fn passage(sound: lumit_media::audio::SoundSource, start: f64, end: f64) {
    listen(Uuid::now_v7(), Some(sound), start, Some(end), None, None)
}

pub(crate) fn composition(
    item: Uuid,
    comp: Uuid,
    doc: Arc<lumit_core::model::Document>,
    start: f64,
) {
    listen(item, None, start, None, Some((comp, doc)), None)
}

pub(crate) fn join(comp: Uuid, doc: Arc<lumit_core::model::Document>, at: f64) {
    listen(
        Uuid::now_v7(),
        None,
        (at - 1.25).max(0.),
        Some(at + 1.25),
        Some((comp, doc)),
        None,
    )
}

pub(crate) fn skim(sound: lumit_media::audio::SoundSource, frame: Option<u64>) {
    if let Some(frame) = frame {
        listen(
            Uuid::now_v7(),
            Some(sound),
            frame as f64 / 30.,
            None,
            None,
            Some(frame),
        );
        return;
    }
    let mut st = lock();
    if let Some((id, file, _)) = &st.skim {
        if *file == sound && st.wanted_preview == Some(*id) {
            st.wanted_preview = None;
            st.skim = None;
            send(&st, Cmd::EndScrub);
        }
    }
}

fn play_grain(st: &super::AudioState, frame: u64) {
    if let Ok(rate) = lumit_core::time::FrameRate::new(30, 1) {
        send(
            st,
            Cmd::Scrub {
                frame,
                rate,
                dragging: true,
            },
        );
    }
}

fn listen(
    item: Uuid,
    sound: Option<lumit_media::audio::SoundSource>,
    start_s: f64,
    until: Option<f64>,
    cut: Option<(Uuid, Arc<lumit_core::model::Document>)>,
    skim: Option<u64>,
) {
    let start_s = start_s.max(0.0);
    {
        let mut st = lock();
        if matches!(st.device, Device::Unavailable) {
            return;
        }
        if let (Some(frame), Some(file)) = (skim, sound.as_ref()) {
            if st.playing || st.start_held.is_some() {
                return;
            }
            if let Some((id, prev, _)) = &st.skim {
                if prev == file && st.wanted_preview == Some(*id) {
                    let id = *id;
                    st.skim = Some((id, file.clone(), frame));
                    if st.loaded_comp == Some(id) {
                        play_grain(&st, frame);
                    }
                    return;
                }
            }
            if st.loaded_preview.as_ref() == Some(file) {
                if let Some(id) = st.loaded_comp {
                    st.skim = Some((id, file.clone(), frame));
                    st.wanted_preview = Some(id);
                    play_grain(&st, frame);
                    return;
                }
            }
            st.skim = Some((item, file.clone(), frame));
        } else {
            st.skim = None;
        }
        st.wanted_preview = Some(item);
        st.slow = 1;
        send(&st, Cmd::Slow(1));
        // This file's preview is already in the engine: a second press is a
        // seek, not a second look at the file.
        if until.is_none() && st.loaded_comp == Some(item) && st.loaded_preview == sound {
            st.playing = true;
            let length = st
                .loaded_plan
                .as_ref()
                .map(|l| l.plan.total_frames as f64 / f64::from(l.rate));
            send(
                &st,
                Cmd::Start(length.map_or(start_s, |l| start_s.min(l)), None),
            );
            return;
        }
    }

    engine::spawn(move || {
        let Some((tx, rate, generation)) = ensure_device() else {
            return;
        };

        // The same source a comp's mix reads: previewing a clip and then
        // dropping it in a comp decodes each block of it once.
        let limit = until.map(|t| (t * f64::from(rate)).round() as usize);
        let (plan, info) = if let Some((comp, doc)) = cut {
            let Some(c) = doc.comp(comp) else { return };
            let jobs = lumit_render::headless::AudioJobsBuilder::new().audio_jobs(&doc, c);
            let pool = lumit_audio::stream::pool();
            let Ok((mut mix, info)) = lumit_render::mix::graph::build_graph(
                &doc,
                c,
                jobs,
                &|job| Some(pool.source(&job.sound, rate)),
                rate,
                c.duration.0.to_f64(),
                &mut lumit_render::mix::live::RackBakes::default(),
                None,
                false,
                &std::sync::atomic::AtomicBool::new(false),
                None,
            ) else {
                return;
            };
            mix.total_frames = mix.total_frames.min(limit.unwrap_or(usize::MAX));
            (Arc::new(mix), info)
        } else {
            let Some(source) = sound
                .as_ref()
                .map(|s| lumit_audio::stream::pool().source(s, rate))
            else {
                return;
            };
            // How long the preview is, is how long the file is. Finding that
            // reads the end of the file and not the whole of it.
            let frames = limit.unwrap_or_else(|| source.frames_exactly());
            if frames == 0 {
                return;
            }

            let plan = Arc::new(MixPlan::single(
                vec![lumit_audio::plan::PlacedClip {
                    source: Arc::clone(&source),
                    start_frame: 0,
                    src_start: 0,
                    len: frames,
                    gain: [1.0, 1.0],
                    envelope: None,
                    node: 0,
                    silent: false,
                }],
                frames,
            ));
            let info = GraphInfo {
                nodes: vec![GraphNode {
                    layer: item,
                    bus: false,
                    sends: Vec::new(),
                }],
            };
            // Decoded where it is about to start, so the press is heard from its
            // first sample.
            (plan, info)
        };
        let duration_s = plan.total_frames as f64 / f64::from(rate);
        let start_s = start_s.min(duration_s);
        let from = (start_s * f64::from(rate)) as usize;
        if skim.is_some() && lock().wanted_preview != Some(item) {
            return;
        }
        plan.warm(from, from.saturating_add(rate as usize));

        let mut st = lock();
        // The output moved, or something else took the engine while this file
        // was opened (a comp played, or another preview was pressed). Drop the
        // work rather than stamping it over what the user is listening to now.
        if st.device_gen != generation || st.wanted_preview != Some(item) {
            return;
        }
        if st.loaded_comp.is_some() {
            forget(&mut st);
        }
        let _ = tx.send(Cmd::Load {
            looping: None,
            plan: Arc::clone(&plan),
            start: Some(start_s),
            play: skim.is_none(),
        });
        st.loaded_comp = Some(item);
        st.loaded_preview = sound;
        // No signature: a preview is not a comp, so no edit can arrive that
        // would want to be recognised as the same mix.
        st.loaded_sig = None;
        st.playing = skim.is_none();
        if let Some((_, _, frame)) = &st.skim {
            play_grain(&st, *frame);
        }
        st.loaded_plan = Some(Loaded {
            plan,
            rate,
            info: Arc::new(info),
            effect_preview: Arc::new(super::RackPreview::default()),
            doc: None,
        });
    });
}
