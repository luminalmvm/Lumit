use super::*;

/// Playback in progress: what is being played, and where it has got to.
///
/// The scheduler shape (docs/impl/playback-scheduler.md §5): renders run AHEAD
/// of the clock into `ring`, a bounded queue of finished frames still on the
/// graphics card, and each is PRESENTED — one cheap GPU copy — only when it is
/// due. The slack is the point: a span of cheap or cached frames fills the
/// ring, and an expensive frame then spends the banked time instead of
/// stalling the picture. How far ahead is `capacity()`, adapted from the
/// measured p95 render cost. Dropping this struct (stop, seek, a new play)
/// drops the ring and every in-flight frame with it — the cancellation edge.
// ponytail: renders are still serial on this one worker thread, so a stop, a
// seek or a new play waits for the frame already in flight. The ceiling is that
// one frame's render — 200 ms for the reference comp at 32 animated layers, by
// the measurement recorded in docs/TODO.md's deferred worker-pool entry —
// against the 15 ms docs/impl/playback-scheduler.md §1 asks for. The trigger is
// that gap seen by hand: dragging the playhead during playback of a heavy comp
// and watching the picture finish the old frame before it follows. The upgrade
// is in-render epoch tokens, the open item under docs/TODO.md "Next -
// engine/bridge follow-ups → Playback scheduler - what remains".
/// How many banked frames count as a full pre-roll, and how long the sound is
/// ever made to wait for them (docs/impl/playback-scheduler.md §5).
const PRE_ROLL_FRAMES: usize = 3;
const DRAWN_AT_ONCE: usize = 3;
const PRE_ROLL_BUDGET: std::time::Duration = std::time::Duration::from_millis(150);

impl Playback {
    pub(super) fn settle_audio(&mut self) {
        const SETTLE: std::time::Duration = std::time::Duration::from_millis(100);
        self.audio_settles = Some(web_time::Instant::now() + SETTLE);
    }

    pub(super) fn report_pace(&mut self) {
        const PACE_REPORT_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
        if self.pace_reported.elapsed() < PACE_REPORT_EVERY {
            return;
        }
        self.pace_reported = web_time::Instant::now();
        let ms = |cost: Option<f64>| cost.map_or(0.0, |secs| secs * 1000.0);
        note!(
            "Playback pace: present p95 {:.2} ms, render p95 {:.2} ms, ring {}, budget {:.2} ms",
            ms(self.present_costs.p95()),
            ms(self.costs.p95()),
            self.ring.len(),
            1000.0 / self.fps.max(1.0),
        );
    }

    /// Where playback has actually got to, in seconds.
    ///
    fn elapsed_seconds(&self) -> f64 {
        // The sound is this run's own only once the run has started it and
        // the start has landed. Before that the clock may still be reading
        // the run before, which at a loop's turn is the far end of the span,
        // and a leg that believed it began on its last frame.
        let ours = self.pre_rolled
            && self
                .audio_settles
                .is_none_or(|at| web_time::Instant::now() >= at);
        match if self.loop_from.is_some() {
            playback_clock::seconds(true)
        } else {
            clock_seconds()
        } {
            Some(seconds) if ours => seconds * f64::from(self.slow),
            _ => self.started.elapsed().as_secs_f64() + self.from as f64 / self.fps,
        }
    }

    /// Where the sound is to be for `seconds` into this leg: the comp's own
    /// seconds, which a slowed leg takes longer to play.
    pub(super) fn sound_at(&self, seconds: f64) -> f64 {
        seconds / f64::from(self.slow)
    }

    /// Whether the leg has no mix to follow, so the wall clock times it and
    /// the jog sounds it ([`shuttle`]): a reverse leg, or a fast shuttle.
    pub(super) fn silent(&self) -> bool {
        self.reverse || self.speed > 1
    }

    /// The frame the clock has reached. Counting up from `from` on the audio
    /// clock, or away from it on the wall clock on a silent leg, at the
    /// shuttle's speed.
    fn clock_frame(&self) -> u64 {
        if self.silent() {
            let rate = self.fps * self.speed as f64;
            let passed = (self.started.elapsed().as_secs_f64() * rate).floor() as u64;
            if self.reverse {
                self.from.saturating_sub(passed)
            } else {
                self.from.saturating_add(passed)
            }
        } else {
            (self.elapsed_seconds() * self.fps).floor().max(0.0) as u64
        }
    }

    /// Whether the clock has reached `frame`, in whichever direction the leg
    /// runs.
    pub(super) fn clock_reached(&self, frame: u64) -> bool {
        let clock = self.clock_frame();
        if self.reverse {
            frame >= clock
        } else {
            frame <= clock
        }
    }

    /// How many frames ahead of the clock to render — the ring's capacity,
    /// adapted from the measured p95 render cost (the impl note's pinned
    /// formula, [`crate::playback::lookahead_frames`]).
    pub(super) fn capacity(&self) -> usize {
        crate::playback::lookahead_frames(self.costs.p95(), self.fps)
    }

    /// Whether the sound may start: the ring holds a few frames, or the
    /// pre-roll budget is spent.
    ///
    /// **Why the sound waits at all.** Starting the audio stream at the moment
    /// play is pressed means it runs while the first frame is still being
    /// composited — the sound is already a few tens of milliseconds in before
    /// there is anything to see, and in adaptive mode the picture then *skips*
    /// to catch the clock up, so a press of play began with a jump. Filling the
    /// ring first (docs/impl/playback-scheduler.md §5) starts the two together.
    ///
    /// The budget is the other half: a comp too heavy to bank three frames
    /// quickly must not sit in silence waiting: at 150 ms the sound starts
    /// regardless and the picture does what it can.
    pub(super) fn pre_roll_done(&self, queued: usize) -> bool {
        // Every-frame shows its first picture as soon as there is one, so
        // that is when its sound starts. Waiting for more made the sound
        // start behind a picture already running, and it stayed behind.
        if matches!(self.mode, BridgePlaybackMode::EveryFrame) {
            return queued >= 1
                && self
                    .next_present_due
                    .is_none_or(|due| web_time::Instant::now() >= due);
        }
        queued >= PRE_ROLL_FRAMES.min(self.capacity()).max(1)
            || self.started.elapsed() >= PRE_ROLL_BUDGET
    }

    pub(super) fn may_draw_on(&self) -> bool {
        self.ring.len() < DRAWN_AT_ONCE && self.has_more()
    }

    pub(super) fn present_choice(&self, queued: &[u64]) -> Option<usize> {
        if queued.is_empty() {
            return None;
        }
        match self.mode {
            BridgePlaybackMode::EveryFrame => match self.next_present_due {
                Some(due) if web_time::Instant::now() < due => None,
                _ => Some(0),
            },
            BridgePlaybackMode::Adaptive => {
                queued.iter().rposition(|&frame| self.clock_reached(frame))
            }
        }
    }

    /// How long until the ring's front is due to present, or `None` when it is
    /// due now (or nothing is queued). The worker sleeps this out — in short
    /// slices, so a stop arriving mid-wait is still acted on promptly — when
    /// the ring is full and there is nothing else to do.
    pub(super) fn wait_until_present(&self, queued: &[u64]) -> Option<std::time::Duration> {
        let &front = queued.first()?;
        match self.mode {
            BridgePlaybackMode::EveryFrame => {
                let due = self.next_present_due?;
                let now = web_time::Instant::now();
                (due > now).then(|| due - now)
            }
            BridgePlaybackMode::Adaptive => {
                // A silent leg is due however far `front` is from `from`, at
                // the shuttle's speed, after it started.
                let (due, clock) = if self.silent() {
                    (
                        self.from.abs_diff(front) as f64 / (self.fps * self.speed as f64),
                        self.started.elapsed().as_secs_f64(),
                    )
                } else {
                    (front as f64 / self.fps, self.elapsed_seconds())
                };
                (due > clock).then(|| std::time::Duration::from_secs_f64(due - clock))
            }
        }
    }

    pub(super) fn hold_for_present(&self) -> Option<std::time::Duration> {
        if !self.serving_cache || self.ring.is_empty() {
            return None;
        }
        let left = self
            .next_present_due?
            .saturating_duration_since(web_time::Instant::now());
        let half = std::time::Duration::from_secs_f64(0.5 / self.fps.max(1.0));
        (left < self.ahead_cost.max(half)).then_some(left)
    }

    pub(super) fn advance(&mut self) -> Option<u64> {
        if !self.has_more() {
            return None;
        }
        let frame = match self.mode {
            BridgePlaybackMode::EveryFrame => self.next,
            BridgePlaybackMode::Adaptive => {
                let wanted = self.clock_frame();
                // Never go against the leg. A clock reading behind the frame
                // just drawn (a resync, or a mix loading part-way through)
                // would otherwise play a short stretch twice.
                if self.reverse {
                    wanted.min(self.next)
                } else {
                    wanted.max(self.next)
                }
            }
        };
        // Counted in steps of the leg, so a shuttle's own stride is not
        // mistaken for falling behind.
        self.skipped = frame.abs_diff(self.next) / self.speed;
        if self.reverse {
            // Counting down never leaves the leg: it ends after its first
            // frame, which `next` cannot step below to say.
            let frame = frame.max(self.first);
            self.ended = frame == self.first;
            self.next = frame.saturating_sub(self.speed).max(self.first);
            return Some(frame);
        }
        // A shuttle strides over frames and a clock can run past them, and
        // either would end the leg without showing its last frame. The
        // frontend's loop turns on seeing the end, so every leg is held to it.
        if self.loop_from.is_some() {
            self.next = frame.saturating_add(1);
            return Some(frame);
        }
        let frame = frame.min(self.last);
        self.next = if frame < self.last {
            (frame + self.speed).min(self.last)
        } else {
            frame + 1
        };
        Some(frame)
    }

    /// Whether the leg has frames left to render.
    pub(super) fn has_more(&self) -> bool {
        !self.ended && (self.loop_from.is_some() || self.next <= self.last)
    }

    pub(super) fn audio_span(&self) -> Option<(f64, f64)> {
        self.loop_from
            .map(|first| (first as f64 / self.fps, (self.last + 1) as f64 / self.fps))
    }

    pub(super) fn source_frame(&self, frame: u64) -> u64 {
        match self.loop_from {
            Some(first) if frame > self.last => {
                first + (frame - self.last - 1) % (self.last - first + 1)
            }
            _ => frame,
        }
    }

    pub(super) fn observed_cost(&self, busy: f64) -> f64 {
        let budget = 1.0 / self.fps;
        if self.skipped == 0 {
            busy
        } else {
            (self.skipped + 1) as f64 * budget
        }
    }
}

#[frb(ignore)]
pub(super) fn start_audio(
    comp: Uuid,
    start: f64,
    document: Option<std::sync::Arc<lumit_core::model::Document>>,
    slow: u32,
    looping: Option<(f64, f64)>,
) {
    let Some(document) = document else {
        return;
    };
    #[cfg(feature = "media")]
    crate::audio::play_in(comp, start, document, slow, looping);
    #[cfg(not(feature = "media"))]
    let _ = (comp, start, document, slow, looping);
}

/// Bring the sound up to date with an edit that landed while `playback` runs:
/// a fader, the audio switch, an effect in the chain.
///
/// A mix that is loaded is swapped under its running clock, so the edit is
/// heard on the next callback and nothing seeks. A mix the edit did not change
/// is recognised by its signature and costs nothing. A comp that was silent
/// until this edit has no clock to keep, so its sound starts at the picture.
#[frb(ignore)]
pub(super) fn refresh_audio(
    playback: &mut Playback,
    document: &std::sync::Arc<lumit_core::model::Document>,
) {
    // A reverse leg or a shuttle has no sound to bring up to date.
    if playback.silent() {
        return;
    }
    #[cfg(feature = "media")]
    {
        let comp = playback.comp.id;
        let document = std::sync::Arc::clone(document);
        if let Some(pending) = &mut playback.pending_audio {
            // Still in the pre-roll: the sound starts from this document
            // instead of the one play was pressed on.
            *pending = std::sync::Arc::clone(&document);
            crate::audio::prepare(comp, document);
        } else if held_clock_seconds().is_some() {
            crate::audio::prepare(comp, document);
        } else {
            let frame = playback
                .ring
                .front()
                .map_or(playback.next, |(frame, ..)| *frame);
            let start = playback.sound_at(frame as f64 / playback.fps + heard_late());
            crate::audio::play_in(comp, start, document, playback.slow, playback.audio_span());
            playback.settle_audio();
        }
    }
    #[cfg(not(feature = "media"))]
    let _ = document;
}

#[frb(ignore)]
fn clock_seconds() -> Option<f64> {
    playback_clock::seconds(false)
}

/// Keep the sound level with the picture, in every-frame playback.
///
/// Every-frame shows every frame and never runs faster than the composition,
/// so a picture that falls behind stays behind, and the sound has to be the
/// one that gives way. It is stopped once it is further in front of the
/// picture than [`sync_slack`], and started again, at the frame on screen,
/// once [`AUDIO_REALTIME_FRAMES`] pictures in a row have gone out on time.
/// Nothing can be done while a frame is still being made, so a long one is
/// heard over until its picture goes out.
///
/// # What is measured
///
/// How far the sound is in front of the picture, read off the audio clock.
/// That is the fault itself. The rule before this one measured the gap
/// between two pictures instead and stopped the sound over a single late
/// one. A picture ten milliseconds late is a thing the next one makes up,
/// since the pictures are due on a grid, and it cost a third of a second of
/// silence each time. On a span played from the cache that was most of the
/// silence anybody heard. The same rule never stopped the sound over a
/// picture running a tenth slow, where every gap is inside the allowance and
/// the sound walks away from the picture for as long as it plays.
///
/// # Starting again
///
/// Counted in pictures that went out when they were due, not in how far
/// apart they were. A picture running slow is late by a little more each
/// time, so it never makes the count, and the sound stays off until the
/// picture holds the rate. Starting on less than that made the sound stutter.
///
/// `late` is how long after it was due this picture went out, `None` for the
/// first of a run.
#[frb(ignore)]
pub(super) fn chase_audio(playback: &mut Playback, frame: u64, late: Option<std::time::Duration>) {
    let fps = playback.fps.max(1.0);
    let period = std::time::Duration::from_secs_f64(1.0 / fps);
    let on_time = late.is_none_or(|late| late <= on_time_slack(period));
    playback.on_time_run = if on_time {
        playback.on_time_run.saturating_add(1)
    } else {
        0
    };
    // A seek is a message to the audio thread. Until it has landed the clock
    // still reads where the sound was, which is not a thing to act on.
    let settling = playback
        .audio_settles
        .is_some_and(|at| web_time::Instant::now() < at);
    let lead = sound_lead(frame, fps, playback.slow).filter(|_| !settling);
    let slack = sync_slack(period).as_secs_f64();
    match audio_chase(
        playback.audio_held_for_picture,
        lead,
        slack,
        playback.on_time_run,
    ) {
        AudioChase::Hold => {
            playback.audio_held_for_picture = true;
            crate::api::audio::audio_hold_for_picture();
        }
        AudioChase::Start => {
            playback.audio_held_for_picture = false;
            crate::api::audio::audio_resync(playback.sound_at(frame as f64 / fps + heard_late()));
            resume_audio();
            playback.settle_audio();
        }
        AudioChase::Catch => {
            crate::api::audio::audio_resync(playback.sound_at(frame as f64 / fps + heard_late()));
            playback.settle_audio();
        }
        AudioChase::Leave => {}
    }
}

/// How far the sound is in front of the picture showing `frame`, in seconds
/// of a leg played `slow` times slower than the comp, and behind it when
/// negative. `None` when no sound is running.
#[frb(ignore)]
fn sound_lead(frame: u64, fps: f64, slow: u32) -> Option<f64> {
    clock_seconds().map(|sound| sound * f64::from(slow) - frame as f64 / fps)
}

/// What to do with the sound this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[frb(ignore)]
pub(super) enum AudioChase {
    /// Stop it: it has got in front of the picture.
    Hold,
    /// Start it, at the frame on screen: the picture has held the rate.
    Start,
    /// Move it up to the frame on screen without stopping it: it is behind,
    /// as a mix that finished loading after the picture started is.
    Catch,
    /// Neither.
    Leave,
}

/// The rule [`chase_audio`] applies, with no sound device in it so the rule can
/// be tested on its own.
///
/// `held` is whether the sound is stopped for the picture's sake. `lead` is how
/// far the running sound is in front of the picture, in seconds, and `slack`
/// how far it may be. `run` is how many pictures have gone out on time without
/// a break, this one included.
#[frb(ignore)]
pub(super) fn audio_chase(held: bool, lead: Option<f64>, slack: f64, run: u32) -> AudioChase {
    if held {
        return if run >= AUDIO_REALTIME_FRAMES {
            AudioChase::Start
        } else {
            AudioChase::Leave
        };
    }
    match lead {
        Some(lead) if lead > slack => AudioChase::Hold,
        Some(lead) if lead < -slack => AudioChase::Catch,
        _ => AudioChase::Leave,
    }
}

/// How far the sound may be from the picture before something is done about
/// it: a frame and a quarter of the composition, and never less than 40 ms.
///
/// More than a frame, because a picture that went out most of a frame late
/// has lost nothing: the next one is still due on the grid and makes it up,
/// and the quarter keeps that case clear of the line. The floor because the
/// ear judges slip in milliseconds, not in frames, and below about 40 it does
/// not hear one: at 120 fps a frame is 8 ms, which is inside what an ordinary
/// scheduler wake costs.
#[frb(ignore)]
fn sync_slack(period: std::time::Duration) -> std::time::Duration {
    period
        .mul_f64(1.25)
        .max(std::time::Duration::from_millis(40))
}

/// How long after it was due a picture may go out and still count as on time:
/// a quarter of the frame period, and never less than 5 ms, which a scheduler
/// wake alone can cost.
#[frb(ignore)]
fn on_time_slack(period: std::time::Duration) -> std::time::Duration {
    period
        .mul_f64(0.25)
        .max(std::time::Duration::from_millis(5))
}

/// How many pictures in a row must go out on time before the sound starts again.
///
/// Eight is a third of a second at 24 fps: enough that one picture landing on
/// time by chance does not start the sound, short enough that a run which has
/// genuinely recovered is not left silent.
pub(super) const AUDIO_REALTIME_FRAMES: u32 = 8;

/// Where the sound has got to **whether or not it is running** — the number
/// [`clock_seconds`] hides once the sound stops.
///
/// Every-frame playback stops the sound when the picture falls behind, and the
/// clock then holds its position. Deciding when the picture has caught up needs
/// exactly that held position, thus it cannot be read through a function that
/// answers `None` for a stopped clock. `None` here means there is no mix at all.
#[frb(ignore)]
fn held_clock_seconds() -> Option<f64> {
    #[cfg(feature = "media")]
    {
        let (seconds, _playing, loaded) = crate::audio::clock();
        loaded.then_some(seconds)
    }
    #[cfg(not(feature = "media"))]
    None
}

/// How late the sound is heard, from the Audio settings: where the sound goes
/// under a picture is this far past it.
#[frb(ignore)]
fn heard_late() -> f64 {
    #[cfg(feature = "media")]
    {
        crate::audio::offset_seconds()
    }
    #[cfg(not(feature = "media"))]
    0.0
}

/// Start the sound again where it stopped (see [`crate::audio::resume`]).
#[frb(ignore)]
fn resume_audio() {
    #[cfg(feature = "media")]
    crate::audio::resume();
}

/// Begin playing, reading the composition's rate and length once up front.
///
/// Playing from the last frame plays from the start, which is what a transport
/// has to do: pressing play at the end otherwise showed itself playing while
/// nothing moved.
#[frb(ignore)]
pub(super) fn start_playback(req: PlayRequest, state: &mut WorkerState) -> Result<(), BridgeError> {
    // One view plays and the others are asked for as it goes, so the run is
    // named and looked at through the playing view from here. The chip is the
    // active view's, so another view plays without it.
    if state.last_shown.as_ref().is_some_and(|s| s.0 != req.view) {
        set_prefix(state, None);
    }
    state.set_view_id(req.view);
    // The run's frames are presented on their own path, so the still last
    // shown says nothing about what is on screen from here.
    state.presented = None;
    look_at(state, req.view);
    let (document, revision) = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        document.store.snapshot_and_revision()
    };
    // The pre-roll names the frames it is about to ask the disk for, so it has
    // to name them under the picture the run will actually play.
    let document = viewed_through(state.prefix, state.camera_view(), document);
    let comp = document.comp(req.comp.id).ok_or(BridgeError::InvalidComp)?;
    let comp_id = req.comp.id;
    let fps = comp.frame_rate.fps();
    // The same derivation `CompositionReference::duration_frames` uses: the
    // document stores a length in seconds, and the count is that read at the
    // comp's current rate.
    let frames = comp
        .frame_rate
        .frame_at(lumit_core::time::CompTime(comp.duration.0));
    let last = frames.max(1).saturating_sub(1) as u64;
    // A leg stops where it was told to, inside the composition.
    let (first, last) = match req.until {
        Some(until) if req.reverse => (until.min(last), last),
        Some(until) => (0, until.min(last)),
        None => (0, last),
    };

    // A forward leg asked for at the end starts over; a reverse one starts
    // at the end, and counts down from wherever it was asked for.
    let from = if req.reverse {
        req.from.min(last)
    } else if req.from >= last {
        0
    } else {
        req.from
    };

    // Ask the disk tier for the first stretch NOW, before the first render
    // turn. The ring fills by rendering back-to-back at the start of a run, so
    // a lead measured from the render head is no lead at all there — a parked
    // span's copies always arrived just after their frames had been composited
    // from scratch, and the start of every pass was paid for twice. Asked
    // here, the IO thread works through the span while the pre-roll runs, and
    // every-frame's bounded grace bridges the first few frames. A fresh run
    // starts at Full (the reset below), so the names are at the plain scale.
    let quality = quality_for(req.scale);
    let bgra = zero_copy_wants_bgra();
    // The config the document names, before a single frame is named under
    // it: the colour choice folds into every frame's key (§5.5), so a
    // name worked out against a stale config would be one the render is
    // about to disagree with. Cheap when nothing changed — one file read
    // and a hash comparison — and the reason a config edited on disk
    // retires the frames it made.
    state.renderer.sync_colour(&document);
    // The engine clamps the shuttle: a speed of zero would never leave `from`.
    let speed = req.speed.clamp(1, 8) as usize;
    let slow = req.slow.clamp(1, 8);
    // The same leg twice running is a loop, and a third is on its way.
    let leg = (comp_id, from, last);
    let loop_from = req.loop_from.filter(|&first| {
        first < last
            && !req.reverse
            && speed == 1
            && slow == 1
            && matches!(req.mode, BridgePlaybackMode::Adaptive)
    });
    let from = if req.from == last {
        loop_from.unwrap_or(from)
    } else {
        from
    };
    let loops_to = (state.last_leg == Some(leg) && !req.reverse && speed == 1).then_some(from);
    let loops_to = loop_from.or(loops_to);
    state.last_leg = Some(leg);
    // The stretch the leg is about to play, nearest first.
    let asks: Vec<u64> = if req.reverse {
        (from.saturating_sub(DISK_PRE_ASK)..=from)
            .rev()
            .step_by(speed)
            .collect()
    } else {
        (from..=from.saturating_add(DISK_PRE_ASK).min(last))
            .step_by(speed)
            .collect()
    };
    let preflight = web_time::Instant::now();
    let on_disk = state.disk.stats().1 > 0;
    for frame in asks {
        if !on_disk || preflight.elapsed() >= std::time::Duration::from_millis(2) {
            break;
        }
        let name = frame_name(state, &document, revision, comp_id, frame, quality);
        let Some(key) = name else { continue };
        if wants_disk_lead(
            state.renderer.has_frame_texture(key, bgra),
            crate::framecache::contains(key),
            state.disk.contains(key),
            state.disk_wanted.contains_key(&key),
        ) {
            state.disk_wanted.insert(
                key,
                DiskWant {
                    provenance: lumit_render::headless::FrameProvenance {
                        comp: comp_id,
                        frame,
                        scale_q: lumit_render::headless::preview_scale_q(quality),
                        quality,
                    },
                    asked: web_time::Instant::now(),
                },
            );
            _ = state
                .disk
                .tx
                .send(lumit_render::diskio::Cmd::Load { hash: key, bgra });
        }
    }

    state.sharpen = None;
    state.playback = Some(Playback {
        comp: req.comp,
        view: req.view,
        pending_audio: req.audio,
        next: from,
        last,
        first,
        reverse: req.reverse,
        speed: speed as u64,
        slow,
        ended: false,
        pre_rolled: false,
        // A shuttle follows its clock and skips what it cannot make in time,
        // which is adaptive's rule whatever the setting says.
        mode: if speed > 1 {
            BridgePlaybackMode::Adaptive
        } else {
            req.mode
        },
        scale: req.scale,
        fps: if fps > 0.0 { fps } else { 60.0 } / f64::from(slow),
        from,
        started: web_time::Instant::now(),
        last_presented: None,
        // Where the run before left off. One long past is due at once.
        next_present_due: state.present_due.take(),
        ring: std::collections::VecDeque::new(),
        pressure: Default::default(),
        revision,
        heard: revision,
        costs: crate::playback::CostWindow::default(),
        prefetched_to: None,
        serving_cache: false,
        ahead_cost: std::time::Duration::ZERO,
        cut_ahead_to: None,
        loops_to,
        loop_from,
        turn_lined_to: None,
        audio_held_for_picture: false,
        on_time_run: 0,
        catching_up: None,
        held_up: false,
        audio_settles: None,
        skipped: 0,
        present_costs: crate::playback::CostWindow::default(),
        showing: None,
        tracing: false,
        pace_reported: web_time::Instant::now(),
    });
    // A fresh run starts optimistic at Full and walks down to whatever this
    // machine can actually hold, rather than inheriting the last run's verdict
    // on a comp that may since have got lighter.
    crate::realtime::reset();
    Ok(())
}
