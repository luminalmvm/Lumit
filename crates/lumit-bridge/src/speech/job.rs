use super::*;
use lumit_ml::speech::{
    stages::{Draft, Step},
    Heard,
};

struct Item {
    plan: Plan,
    cached: Option<Heard>,
    draft: Draft,
    speakers: Vec<Uuid>,
}

impl Item {
    fn new(plan: Plan) -> Self {
        let cached = plan
            .cache
            .as_ref()
            .filter(|_| !plan.restart && plan.previous.is_none())
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self {
            plan,
            cached,
            draft: Draft::default(),
            speakers: Vec::new(),
        }
    }
}

/// How much sound goes through every pass before the next files start: twenty
/// minutes, so stopping a long list loses no more than that, and no model is
/// opened again for less.
const BATCH: f64 = 20.0 * 60.0;

fn batches(work: &[Option<Item>], passes: usize) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut held = 0.0;
    for (index, slot) in work.iter().enumerate() {
        let seconds = slot.as_ref().map_or(0.0, |item| item.plan.seconds);
        match out.last_mut() {
            Some(batch) if passes == 1 || held + seconds <= BATCH => {
                batch.end = index + 1;
                held += seconds;
            }
            _ => {
                out.push(index..index + 1);
                held = seconds;
            }
        }
    }
    out
}

pub(super) struct Plan {
    pub(super) item: Uuid,
    // Only read where the build can decode sound.
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    pub(super) path: PathBuf,
    pub(super) stream: u32,
    pub(super) seconds: f64,
    pub(super) from: u64,
    pub(super) to: Option<u64>,
    #[cfg(feature = "media")]
    pub(super) stamp: Option<(u64, std::time::SystemTime)>,
    pub(super) restart: bool,
    pub(super) previous: Option<Arc<Transcript>>,
    pub(super) cache: Option<PathBuf>,
}

pub(super) fn run(
    project: Uuid,
    items: &[Uuid],
    options: &BridgeTranscribeOptions,
    cancel: &AtomicBool,
    say: &mut dyn FnMut(BridgeTranscribeEvent),
    session: &mut super::session::Session,
) -> Result<BridgeTranscribeOutcome, BridgeError> {
    let mut outcome = BridgeTranscribeOutcome {
        done: 0,
        failed: 0,
        cancelled: false,
    };
    let event =
        |item: Uuid, fraction: f64, stage, speed: f64, remaining: f64| BridgeTranscribeEvent {
            item: item.to_string(),
            fraction: fraction.clamp(0.0, 1.0),
            stage,
            speed,
            remaining,
        };
    let first = items.first().copied().unwrap_or_else(Uuid::nil);
    say(event(first, 0.0, BridgeTranscribeStage::Loading, 0.0, 0.0));
    let Some(pack) =
        lumit_ml::speech::select(options.translate, options.language.trim(), &options.model)
    else {
        say(event(first, 1.0, BridgeTranscribeStage::Failed, 0.0, 0.0));
        return Err(BridgeError::AddonMissing);
    };
    let alignment = lumit_ml::speech::routes::alignment(
        options.language.trim(),
        options.aligner.as_deref(),
        &pack,
    )
    .map_err(|_| BridgeError::AddonMissing)?;
    let timing = alignment.as_ref().map_or_else(
        || "native".to_owned(),
        |p| format!("{} {}", p.manifest.id, p.manifest.version),
    );
    let model = format!("{} {} {timing}", pack.manifest.id, pack.manifest.version);
    if options.speakers != 1 && !lumit_ml::speech::supports_speakers(&pack) {
        return Err(BridgeError::AddonMissing);
    }
    let plans = plan(project, items, options, &pack, alignment.as_ref(), &model);

    let heard_options = lumit_ml::speech::Options {
        language: Some(options.language.trim().to_owned()).filter(|l| !l.is_empty()),
        translate: options.translate,
        vocabulary: options.vocabulary.trim().to_owned(),
        speakers: match options.speakers {
            n if n != 1 && options.separate_overlap == Some(false) => {
                lumit_ml::speech::Speakers::Turns(n)
            }
            0 => lumit_ml::speech::Speakers::Detect,
            n if n >= 2 => lumit_ml::speech::Speakers::Count(n),
            _ => lumit_ml::speech::Speakers::Off,
        },
    };
    let mut speech = lumit_ml::speech::Speech::with_alignment(&pack, alignment.as_ref())
        .map_err(|_| BridgeError::AddonMissing)?;
    let steps = speech
        .steps(&heard_options)
        .map_err(|_| BridgeError::AddonMissing)?;
    let count = steps.len();
    let total = (plans.iter().flatten().map(|plan| plan.seconds).sum::<f64>() * steps.len() as f64)
        .max(1e-6);
    let started = web_time::Instant::now();
    let mut behind = 0.0;
    let mut voices = super::voices::Voices::default();
    let mut work: Vec<_> = plans.into_iter().map(|plan| plan.map(Item::new)).collect();
    if work.iter().flatten().any(|item| item.cached.is_none()) {
        session.clear();
    }
    let batches = batches(&work, count);
    let passes = batches.iter().flat_map(|batch| {
        let steps = steps.iter().copied().enumerate();
        steps.map(move |(pass, step)| (batch.clone(), pass, step))
    });
    'steps: for (batch, pass, step) in passes {
        let finishes = step.last && batch.end == work.len();
        for index in batch {
            let slot = &mut work[index];
            let item = items.get(index).copied().unwrap_or_else(Uuid::nil);
            if cancel.load(Ordering::Relaxed) {
                outcome.cancelled = true;
                break 'steps;
            }
            let Some(mut pending) = slot.take() else {
                if step.first {
                    outcome.failed += 1;
                    say(event(
                        item,
                        behind / total,
                        BridgeTranscribeStage::Failed,
                        0.,
                        0.,
                    ));
                }
                continue;
            };
            let plan = &pending.plan;
            if pending.cached.is_some() && !step.last {
                behind += plan.seconds;
                *slot = Some(pending);
                continue;
            }
            use lumit_ml::speech::stages::Phase;
            let phase = match step.phase {
                Phase::Activity | Phase::Identity => BridgeTranscribeStage::Speakers,
                Phase::Separation => BridgeTranscribeStage::Separating,
                _ => BridgeTranscribeStage::Listening,
            };
            say(event(item, behind / total, phase, 0., 0.));
            let mut last_report = -1.0f64;
            let speakers = &mut pending.speakers;
            let mut landing = super::passage::Landing::new(project, plan, cancel);
            if step.last && plan.from > 0 {
                if let Some(old) = &plan.previous {
                    voices.remember(old);
                }
            }
            let mut report = |seconds_in: f64,
                              passage: Option<lumit_ml::speech::Checkpoint>|
             -> Result<(), Stop> {
                if let Some(part) = passage {
                    let mut transcript = transcript_of_heard(
                        plan,
                        part.heard,
                        &model,
                        options,
                        &mut voices,
                        speakers,
                    );
                    let cursor = plan.from.saturating_add(part.sample);
                    transcript
                        .extra
                        .insert("resume_sample".into(), cursor.into());
                    landing
                        .passage(transcript, &voices)
                        .map_err(|_| Stop::Failed)?;
                    say(event(
                        item,
                        (behind + seconds_in) / total,
                        BridgeTranscribeStage::Passage,
                        0.0,
                        0.0,
                    ));
                }
                let wall = started.elapsed().as_secs_f64();
                if wall - last_report < REPORT_EVERY {
                    return Ok(());
                }
                last_report = wall;
                let heard = behind + seconds_in;
                let speed = if wall > 0.0 {
                    heard / wall / count as f64
                } else {
                    0.0
                };
                let remaining = if speed > 0.0 {
                    (total - heard).max(0.0) / count as f64 / speed
                } else {
                    0.0
                };
                say(event(item, heard / total, phase, speed, remaining));
                Ok(())
            };
            let cached = pending.cached.is_some();
            let result = if cached {
                Ok(pending.cached.take())
            } else {
                decode_and_hear(
                    plan,
                    &mut pending.draft,
                    step,
                    &mut speech,
                    &heard_options,
                    cancel,
                    &mut report,
                )
            };
            let heard = match result {
                Ok(Some(heard)) => heard,
                Ok(None) => {
                    behind += plan.seconds;
                    *slot = Some(pending);
                    continue;
                }
                Err(Stop::Cancelled) => {
                    outcome.cancelled = true;
                    break 'steps;
                }
                Err(Stop::Failed) => {
                    outcome.failed += 1;
                    behind += plan.seconds * (count - pass) as f64;
                    say(event(
                        item,
                        behind / total,
                        BridgeTranscribeStage::Failed,
                        0.,
                        0.,
                    ));
                    continue;
                }
            };
            if !cached
                && pack
                    .manifest
                    .model
                    .as_ref()
                    .is_some_and(|model| speech.matches_provider(&model.arch))
            {
                save(plan, &heard);
            }
            behind += plan.seconds;
            let transcript =
                transcript_of_heard(plan, heard, &model, options, &mut voices, speakers);
            if landing.finish(transcript).is_ok() {
                outcome.done += 1;
                say(event(
                    item,
                    behind / total,
                    BridgeTranscribeStage::Done,
                    0.0,
                    0.0,
                ));
            } else {
                outcome.failed += 1;
                say(event(
                    item,
                    behind / total,
                    BridgeTranscribeStage::Failed,
                    0.0,
                    0.0,
                ));
            }
        }
        if finishes && outcome.done > 0 {
            if let Some(model) = speech.take_aligner() {
                session.retain(model);
            }
        }
        speech.end_step();
    }
    if outcome.cancelled {
        say(event(
            first,
            behind / total,
            BridgeTranscribeStage::Cancelled,
            0.0,
            0.0,
        ));
    }
    Ok(outcome)
}

/// What to hear for each item, or `None` for one that cannot be heard: not
/// footage, or a file that is not there.
fn plan(
    project: Uuid,
    items: &[Uuid],
    options: &BridgeTranscribeOptions,
    pack: &lumit_ml::store::Installed,
    alignment: Option<&lumit_ml::store::Installed>,
    model: &str,
) -> Vec<Option<Plan>> {
    // What can be read off the document, under the project's lock: each
    // file's path, how it is read, its stored fingerprint and its stream.
    let found: Vec<Option<Found>> = {
        let Ok(projects) = PROJECTS.read() else {
            return items.iter().map(|_| None).collect();
        };
        let Some(state) = projects.get(&project) else {
            return items.iter().map(|_| None).collect();
        };
        let Ok(state) = state.read() else {
            return items.iter().map(|_| None).collect();
        };
        let doc = state.store.snapshot();
        items
            .iter()
            .map(|id| {
                let Some(ProjectItem::Footage(footage)) = doc.item(*id) else {
                    return None;
                };
                Some(Found {
                    previous: doc.transcripts.get(id).cloned(),
                    item: *id,
                    path: FootageReference::resolve_path(&state, footage)?,
                    source: source_of(&state, footage),
                    fingerprint: footage.media.fingerprint.clone(),
                    stream: options.stream.unwrap_or_else(|| heard_stream(&doc, *id)),
                })
            })
            .collect()
    };
    // The file reads after the lock has gone: a fingerprint reads the
    // file's ends, and a probe may read much more.
    found
        .into_iter()
        .map(|found| {
            let found = found?;
            let fingerprint = found
                .fingerprint
                .or_else(|| lumit_project::fingerprint_path(&found.path).ok());
            let sample = |r: BridgeRational| -> Option<u64> {
                let v = time_of(r).ok()?;
                u64::try_from(i128::from(v.num()) * i128::from(RATE) / i128::from(v.den())).ok()
            };
            let restart = options.restart && options.start.is_none() && options.end.is_none();
            let from = match options.start {
                Some(t) => sample(t)?,
                None if restart => 0,
                None => found
                    .previous
                    .as_ref()
                    .filter(|t| t.stream == found.stream && t.model == model)
                    .and_then(|t| t.extra.get("resume_sample")?.as_u64())
                    .unwrap_or_default(),
            };
            let to = match options.end {
                Some(t) => Some(sample(t)?),
                None => None,
            };
            if to.is_some_and(|end| end <= from) {
                return None;
            }
            Some(Plan {
                from,
                to,
                restart,
                previous: found.previous,
                item: found.item,
                seconds: (to
                    .map_or_else(|| seconds_of(found.source), |t| t as f64 / f64::from(RATE))
                    - from as f64 / f64::from(RATE))
                .max(0.0),
                cache: fingerprint
                    .filter(|_| from == 0 && to.is_none())
                    .and_then(|f| cache_path(&f, found.stream, options, pack, alignment)),
                #[cfg(feature = "media")]
                stamp: stamp(&found.path),
                path: found.path,
                stream: found.stream,
            })
        })
        .collect()
}

struct Found {
    previous: Option<Arc<Transcript>>,
    item: Uuid,
    path: PathBuf,
    source: Option<Source>,
    fingerprint: Option<lumit_core::model::Fingerprint>,
    stream: u32,
}

#[cfg(feature = "media")]
type Source = lumit_media::sequence::MediaSource;
#[cfg(not(feature = "media"))]
type Source = ();

#[cfg(feature = "media")]
fn source_of(
    state: &crate::api::state::LumitBridgeState,
    footage: &lumit_core::model::FootageItem,
) -> Option<Source> {
    FootageReference::resolve_source(state, footage)
}

#[cfg(not(feature = "media"))]
fn source_of(
    _state: &crate::api::state::LumitBridgeState,
    _footage: &lumit_core::model::FootageItem,
) -> Option<Source> {
    None
}

#[cfg(feature = "media")]
fn seconds_of(source: Option<Source>) -> f64 {
    source
        .and_then(crate::probe::ensure_probed)
        .map_or(0.0, |p| p.duration_seconds)
}

#[cfg(not(feature = "media"))]
fn seconds_of(_source: Option<Source>) -> f64 {
    0.0
}

/// The audio stream the project's layers play of `item`: the first one a
/// layer or a clip of it sounds, or the file's first. A screen recording's
/// microphone is heard, not its game, when that is what the edit plays.
fn heard_stream(doc: &Document, item: Uuid) -> u32 {
    for entry in &doc.items {
        let ProjectItem::Composition(comp) = entry else {
            continue;
        };
        for layer in &comp.layers {
            match &layer.kind {
                lumit_core::model::LayerKind::Footage { item: own } if *own == item => {
                    return layer.audio_streams.places().first().copied().unwrap_or(0);
                }
                lumit_core::model::LayerKind::Sequence { clips } => {
                    let source = lumit_core::sequence::ClipSource::Footage(item);
                    if let Some(clip) = clips.iter().find(|c| c.source == source) {
                        return clip.audio_streams.places().first().copied().unwrap_or(0);
                    }
                }
                _ => {}
            }
        }
    }
    0
}

fn hash_in_a_name(fingerprint: &lumit_core::model::Fingerprint) -> Option<&str> {
    let hash = fingerprint.head_tail_hash.get(..32)?;
    hash.bytes().all(|b| b.is_ascii_hexdigit()).then_some(hash)
}

/// Where what the model heard of one file is kept: named by the file's
/// content, the stream, the pack, the processor it runs on and the
/// options, so any change asks the model again.
fn cache_path(
    fingerprint: &lumit_core::model::Fingerprint,
    stream: u32,
    options: &BridgeTranscribeOptions,
    pack: &lumit_ml::store::Installed,
    alignment: Option<&lumit_ml::store::Installed>,
) -> Option<PathBuf> {
    let model_key = |pack: &lumit_ml::store::Installed| {
        lumit_ml::speech::identity_for(pack, alignment)
            .into_iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |v, b| {
                (v ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
            })
    };
    let pack = model_key(pack)
        ^ if options.speakers == 1 {
            0
        } else {
            lumit_ml::store::find(lumit_ml::manifest::Task::Diarization)
                .as_ref()
                .map_or(0, model_key)
        };
    let hash = hash_in_a_name(fingerprint)?;
    let language = Some(options.language.trim())
        .filter(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("auto");
    // Words to expect change what is heard, so they are part of the name.
    let words = options
        .vocabulary
        .trim()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    // How many speakers were asked for decides how the voices are told
    // apart, and the processor can change what is heard in the last place.
    let secondary = if options.language.is_empty() {
        lumit_ml::store::pack("gigaam-v4")
            .filter(|p| !p.broken)
            .as_ref()
            .map_or(0, model_key)
    } else {
        0
    };
    let version = if options.speakers == 1 {
        15
    } else if options.separate_overlap == Some(false) {
        16
    } else {
        17
    };
    let name = format!(
        "v{version}-{secondary:x}-0-{end}-{hash}-{size}-{stream}-{pack:x}-{language}-{task}-{voices}-{words:016x}.json",
        end=u64::MAX,
        size = fingerprint.size,
        task = if options.translate { "t" } else { "x" },
        voices = options.speakers,
    );
    Some(lumit_project::cache_dir()?.join("speech").join(name))
}

pub(super) enum Stop {
    // Only heard where the build can decode sound.
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    Cancelled,
    Failed,
}

fn save(plan: &Plan, heard: &Heard) {
    if let Some(path) = plan.cache.as_ref() {
        // A cache that will not write costs the next run some time and
        // nothing else.
        if let (Some(dir), Ok(bytes)) = (path.parent(), serde_json::to_vec(heard)) {
            let _ = std::fs::create_dir_all(dir);
            let staged = path.with_extension("part");
            if std::fs::write(&staged, bytes).is_ok() {
                let _ = std::fs::rename(&staged, path);
            }
        }
    }
}

#[cfg(feature = "media")]
fn stamp(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

#[cfg(feature = "media")]
fn decode_and_hear(
    plan: &Plan,
    draft: &mut Draft,
    step: Step,
    speech: &mut lumit_ml::speech::Speech,
    options: &lumit_ml::speech::Options,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(f64, Option<lumit_ml::speech::Checkpoint>) -> Result<(), Stop>,
) -> Result<Option<Heard>, Stop> {
    if plan.stamp != stamp(&plan.path) {
        return Err(Stop::Failed);
    }
    let sound = lumit_media::audio::SoundSource::streams_of(&plan.path, &[plan.stream]);
    let mut reader =
        lumit_media::audio::SoundReader::open(&sound, RATE).map_err(|_| Stop::Failed)?;
    let failure = |e| {
        if matches!(e, lumit_ml::error::MlError::Cancelled) {
            Stop::Cancelled
        } else {
            Stop::Failed
        }
    };
    let mut run = speech
        .start_step(options, cancel, step, draft)
        .map_err(failure)?;
    if step.last
        && !plan.restart
        && plan
            .previous
            .as_ref()
            .is_none_or(|t| t.extra.contains_key("resume_sample"))
        && plan.to.is_none()
    {
        run.enable_checkpoints();
    }
    let padding = if plan.to.is_some() {
        u64::from(RATE)
    } else {
        0
    };
    let read_from = plan.from.saturating_sub(padding);
    let elapsed =
        |s: f64| (s - (plan.from - read_from) as f64 / f64::from(RATE)).clamp(0., plan.seconds);
    let mut notify = |s, part| {
        report(elapsed(s), part).map_err(|_| {
            if cancel.load(Ordering::Relaxed) {
                lumit_ml::error::MlError::Cancelled
            } else {
                lumit_ml::error::MlError::Busy
            }
        })
    };
    #[cfg(not(target_arch = "wasm32"))]
    let mut capture = (step.first && plan.to.is_none())
        .then(|| super::audio::Capture::new(&plan.path, plan.stream, read_from))
        .flatten();
    let mut at = read_from;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        let n = plan.to.map_or(BLOCK, |to| {
            to.saturating_add(padding)
                .saturating_sub(at)
                .min(BLOCK as u64) as _
        });
        if n == 0 {
            break;
        }
        let (block, _) = reader.read(at, n, true).map_err(|_| Stop::Failed)?;
        if block.is_empty() {
            break;
        }
        let mono = lumit_audio::mix::downmix_to_mono(&block);
        #[cfg(not(target_arch = "wasm32"))]
        if capture.as_mut().is_some_and(|c| !c.push(at, &mono)) {
            capture = None;
        }
        at += mono.len() as u64;
        run.feed_with_progress(&mono, &mut notify)
            .map_err(failure)?;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(capture) = capture {
        capture.finish();
    }
    let Some(mut heard) = run.finish_step(draft, &mut notify).map_err(failure)? else {
        return Ok(None);
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(Stop::Cancelled);
    }
    if let Some(to) = plan.to {
        let start = (plan.from - read_from) as f64 / f64::from(RATE);
        let end = (to - read_from) as f64 / f64::from(RATE);
        heard.words.retain_mut(|w| {
            if !(start..end).contains(&((w.start + w.end) * 0.5)) {
                return false;
            }
            w.start = w.start.max(start) - start;
            w.end = w.end.min(end) - start;
            true
        });
        if heard.words.is_empty() {
            return Err(Stop::Failed);
        }
    }
    Ok(Some(heard))
}

#[cfg(not(feature = "media"))]
fn decode_and_hear(
    _plan: &Plan,
    _draft: &mut Draft,
    _step: Step,
    _speech: &mut lumit_ml::speech::Speech,
    _options: &lumit_ml::speech::Options,
    _cancel: &AtomicBool,
    _report: &mut dyn FnMut(f64, Option<lumit_ml::speech::Checkpoint>) -> Result<(), Stop>,
) -> Result<Option<Heard>, Stop> {
    Err(Stop::Failed)
}

/// What the model heard, as the document keeps it: times on the model's
/// own sample grid, in start order, each word's voice
/// turned into the job's speaker for it.
fn transcript_of_heard(
    plan: &Plan,
    heard: lumit_ml::speech::Heard,
    model: &str,
    options: &BridgeTranscribeOptions,
    voices: &mut super::voices::Voices,
    known: &mut Vec<Uuid>,
) -> Transcript {
    if options.speakers != 1 {
        voices.speakers_for(heard.voices, &options.speaker_name, known);
    }
    let only = (options.speakers == 1).then(|| {
        let prior = plan
            .previous
            .as_ref()
            .filter(|t| !plan.restart && t.stream == plan.stream)
            .and_then(|t| match t.speakers.as_slice() {
                [one] => Some(one),
                _ => None,
            });
        voices.only(&options.speaker_name, prior)
    });
    let grid = |t: f64| {
        SourceTime(
            Rational::from_f64_on_grid(t.max(0.0), i64::from(RATE))
                .and_then(|v| {
                    v.checked_add(Rational::from_i128(
                        i128::from(plan.from),
                        i128::from(RATE),
                    )?)
                })
                .unwrap_or(Rational::ZERO),
        )
    };
    let mut words: Vec<Word> = Vec::with_capacity(heard.words.len());
    let mut ends = std::collections::BTreeMap::new();
    for w in heard.words {
        let text = w.text.trim().to_owned();
        if text.is_empty() {
            continue;
        }
        let mut start = grid(w.start);
        let mut end = grid(w.end);
        let speaker = only.or_else(|| w.voice.and_then(|v| known.get(v).copied()));
        let prior = ends.entry(speaker).or_insert(start);
        start = start.max(*prior);
        end = end.max(start);
        *prior = end;
        let confidence = if w.confidence == 0.0 {
            0.0
        } else {
            w.confidence.clamp(0.01, 1.0)
        };
        let mut word = Word::new(text, start, end, confidence);
        if confidence > 0.0 && confidence < 0.08 {
            word.extra.insert("review".into(), true.into());
        }
        word.speaker = speaker;
        word.paragraph = w.paragraph
            || words
                .last()
                .is_some_and(|last| last.speaker.is_some() && last.speaker != word.speaker);
        words.push(word);
    }
    words.sort_by_key(|w| w.start);
    let used: Vec<Uuid> = words.iter().filter_map(|w| w.speaker).collect();
    let speakers = voices.named(&used);
    Transcript {
        language: heard.language,
        stream: plan.stream,
        words,
        speakers,
        model: model.to_owned(),
        extra: serde_json::Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_heard_is_named_by_the_files_fingerprint() {
        let named = |hash: &str| {
            let print = lumit_core::model::Fingerprint {
                size: 1,
                mtime_secs: 1,
                head_tail_hash: hash.into(),
            };
            hash_in_a_name(&print).map(str::to_owned)
        };
        let real = "0123456789abcdef".repeat(4);
        assert_eq!(named(&real).as_deref(), Some(&real[..32]));
        for wrong in ["a/b", "not a hash", "", "é"] {
            assert_eq!(named(wrong), None);
            assert_eq!(named(&wrong.repeat(32)), None);
        }
    }
}
