use super::*;

/// What playback does about frames the card had no memory for: the coarsest
/// size after the second, a longer wait after each.
#[derive(Default)]
#[frb(ignore)]
pub(super) struct Pressure {
    pub(super) reduced: bool,
    once: bool,
    pub(super) yields: u32,
    pub(super) retry: Option<web_time::Instant>,
    pub(super) arrived: Option<u128>,
}

impl Playback {
    pub(super) fn ready_frames(&self) -> impl Iterator<Item = u64> + '_ {
        self.ring
            .iter()
            .take_while(|(_, picture)| picture.is_ready())
            .map(|(frame, _)| *frame)
    }

    /// The sound has just been moved: leave its clock alone for a moment.
    pub(super) fn settle_audio(&mut self) {
        const SETTLE: std::time::Duration = std::time::Duration::from_millis(100);
        self.audio_settles = Some(web_time::Instant::now() + SETTLE);
    }

    /// Where playback has actually got to, in seconds.
    ///
    /// The audio clock is master once a mix is loaded; until then — while it is
    /// still decoding, or on a machine with no sound device — the wall clock
    /// stands in, so silence never stops the picture.
    pub(super) fn elapsed_seconds(&self) -> f64 {
        // The sound is this run's own only once the run has started it and
        // the start has landed. Before that the clock may still be reading
        // the run before, which at a loop's turn is the far end of the span,
        // and a leg that believed it began on its last frame.
        let ours = self.pre_rolled
            && self
                .audio_settles
                .is_none_or(|at| web_time::Instant::now() >= at);
        match if self.loop_from.is_some() {
            seconds(true)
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

    pub(super) fn shuttling(&self) -> bool {
        self.reverse || self.rate.percent() > 100
    }

    /// The frame the clock has reached. Counting up from `from` on the audio
    /// clock, or away from it on the wall clock on a silent leg, at the
    /// shuttle's speed.
    pub(super) fn clock_frame(&self) -> u64 {
        if self.shuttling() {
            let ticks = (self.started.elapsed().as_secs_f64() * self.fps).floor() as u64;
            let passed = self.rate.frames(ticks);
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

    /// Which queued frame to present now — an index into `queued` (the ring's
    /// frame numbers, oldest first) — or `None` while nothing is due yet.
    ///
    /// **This is what keeps playback at the composition's rate.** Renders are
    /// free to run ahead into the ring; the PRESENT is what the user sees, so
    /// the present is what paces. Without this gate a comp cheaper than
    /// realtime would play as fast as the renderer managed — the frontend's
    /// `Ticker` used to supply the pacing for free by only asking once per
    /// vsync, and losing it made a 60 fps comp play at several hundred.
    ///
    /// * **Every-frame** shows every frame in order (the mode's promise), so it
    ///   is always the front — but no sooner than its due time on the present
    ///   grid ([`crate::playback::next_present_due`]). It may fall behind (a
    ///   heavy comp plays slow); it is never allowed to run ahead, however
    ///   full the cache fills the ring ("replays at full speed" means the
    ///   comp's own rate). The grid, not a stopwatch from the last actual
    ///   present: a stopwatch added every scrap of loop lateness to every
    ///   frame, so a 60 fps comp could never actually play at 60.
    /// * **Adaptive** keeps time: the NEWEST queued frame the clock has
    ///   reached (docs/impl/playback-scheduler.md §4). The caller drops the
    ///   older entries — the clock has passed them, and showing them would
    ///   mean playing late pictures instead of the current one.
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
                let (due, clock) = if self.shuttling() {
                    (
                        self.rate.ticks(self.from.abs_diff(front)) as f64 / self.fps,
                        self.started.elapsed().as_secs_f64(),
                    )
                } else {
                    (front as f64 / self.fps, self.elapsed_seconds())
                };
                (due > clock).then(|| std::time::Duration::from_secs_f64(due - clock))
            }
        }
    }

    /// The next frame to render, or `None` when playback has run off the end.
    ///
    /// The mode difference, and the policy that used to live in Dart:
    ///
    /// * **Every-frame** never skips — that is the mode's entire promise, since
    ///   the point of it is to render and cache every frame at full quality
    ///   however long that takes. It simply counts.
    /// * **Adaptive** keeps time, so it never schedules a frame the clock has
    ///   already passed — it jumps to where playback actually is. Running
    ///   *ahead* of the clock is fine now (that is what the ring is for);
    ///   how far ahead is [`Self::capacity`]'s business, not this one's.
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
        let distance = self.from.abs_diff(frame);
        let tick = self.rate.ticks(distance);
        self.skipped = tick.saturating_sub(self.rate.ticks(self.from.abs_diff(self.next)));
        let stride = self.rate.frames(tick + 1).saturating_sub(distance).max(1);
        if self.reverse {
            // Counting down never leaves the leg: it ends after its first
            // frame, which `next` cannot step below to say.
            let frame = frame.max(self.first);
            self.ended = frame == self.first;
            self.next = frame.saturating_sub(stride).max(self.first);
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
            frame.saturating_add(stride).min(self.last)
        } else {
            frame + 1
        };
        Some(frame)
    }

    pub(super) fn retry_frame(&mut self, frame: u64) {
        self.next = frame;
        self.ended = false;
    }

    pub(super) fn yield_frame(&mut self, frame: u64) {
        self.retry_frame(frame);
        self.pressure.reduced = std::mem::replace(&mut self.pressure.once, true);
        self.prefetched_to = None;
        self.cut_ahead_to = None;
        let backoff = self.pressure.yields;
        self.pressure.yields = backoff.saturating_add(1);
        self.pressure.retry = (backoff > 0).then(|| {
            web_time::Instant::now() + std::time::Duration::from_millis(250 << (backoff - 1).min(3))
        });
    }

    /// Whether the pictures go out on a thread of their own, so nothing this
    /// one does holds them up.
    pub(super) fn presents_itself(&self) -> bool {
        cfg!(all(
            any(windows, target_os = "linux"),
            feature = "desktop-vulkan"
        )) && matches!(self.mode, BridgePlaybackMode::EveryFrame)
    }

    pub(super) fn hold_for_present(&self) -> Option<std::time::Duration> {
        if !self.serving_cache || self.ring.is_empty() || self.presents_itself() {
            return None;
        }
        let left = self
            .next_present_due?
            .saturating_duration_since(web_time::Instant::now());
        let half = std::time::Duration::from_secs_f64(0.5 / self.fps.max(1.0));
        (left < self.ahead_cost.max(half)).then_some(left)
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

    /// What the last frame really cost, for the realtime controller.
    ///
    /// `busy` is what the worker itself measured — render plus hand-off. When
    /// playback is keeping up that is the honest number and lets the tier climb
    /// back. When frames are being skipped it is an *under*-estimate by
    /// definition: the skip proves the round trip took longer than its budget,
    /// and the part the worker cannot see is exactly the part that made it so.
    /// One skipped frame means the last one took about two budgets, two means
    /// about three, and so on — which is the cost to report if the tier is ever
    /// to come down over work the worker is blind to.
    pub(super) fn observed_cost(&self, busy: f64) -> f64 {
        let budget = 1.0 / self.fps;
        if self.skipped == 0 {
            busy
        } else {
            (self.skipped + 1) as f64 * budget
        }
    }
}

/// Start the sound for `comp` at `start` seconds, from the snapshot playback
/// captured. A build with no media support has nothing to start.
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
    if playback.shuttling() {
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
                .map_or(playback.next, |(frame, _)| *frame);
            let start = playback.sound_at(frame as f64 / playback.fps + heard_late());
            crate::audio::play_in(comp, start, document, playback.slow, playback.audio_span());
            playback.settle_audio();
        }
    }
    #[cfg(not(feature = "media"))]
    let _ = document;
}

/// Where the sound has got to, in seconds, or `None` when there is no mix to
/// follow. The audio module's own clock — read here rather than in Dart so the
/// frame it implies is chosen next to the renderer that has to make it.
#[frb(ignore)]
pub(super) fn clock_seconds() -> Option<f64> {
    #[cfg(feature = "media")]
    {
        let (seconds, playing, loaded) = crate::audio::clock();
        (loaded && playing).then_some(seconds)
    }
    #[cfg(not(feature = "media"))]
    None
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
pub(super) fn chase_audio(
    playback: &mut Playback,
    frame: u64,
    late: Option<std::time::Duration>,
    clock: Option<f64>,
) {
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
    let lead = clock
        .filter(|_| !settling)
        .map(|sound| sound * f64::from(playback.slow) - frame as f64 / fps);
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

#[frb(ignore)]
pub(super) fn seconds(timeline: bool) -> Option<f64> {
    #[cfg(feature = "media")]
    {
        let (seconds, playing, loaded) = crate::audio::clock_for(timeline);
        (loaded && playing).then_some(seconds)
    }
    #[cfg(not(feature = "media"))]
    {
        let _ = timeline;
        None
    }
}
