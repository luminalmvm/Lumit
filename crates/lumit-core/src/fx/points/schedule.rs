use super::*;
use crate::fx::drivers::ring_wave::{RingWave, Rings};
use std::sync::Arc;

/// The most frames [`Schedule::scan`] records births for.
///
/// The scan itself is scalar work over every frame since the layer's in point;
/// what is *recorded* is only the window a frame can still see particles from,
/// and that record is an allocation, so it is budgeted (14-ENGINEERING-RULES
/// §6). A hundred thousand frames is nearly half an hour at 60 fps — well past
/// any lifetime a particle is given — and a Life typed past it simply stops
/// producing older particles rather than growing the allocation without bound.
pub const MAX_WINDOW_FRAMES: i64 = 100_000;

/// The most frames [`Schedule::scan`] will **walk**, as against record.
///
/// # In plain terms
///
/// The scan starts at the layer's in point and steps one frame at a time to the
/// frame being drawn, because the birth count carries a fraction forward and a
/// fraction cannot be jumped over. Each step also asks the Emit rate what it is
/// — through keyframes, expressions and driver wires — so a step is not free.
///
/// How many steps that is comes from the layer's own time, and a layer's time is
/// a *retime curve*: a keyframe saying "at frame 10, this layer is at ten
/// million seconds" is a thing a project file can say, and it used to mean a
/// loop of six hundred million expression evaluations on the render thread. Not
/// slow — stopped. That is the whole of this finding: a project file must not be
/// able to hang the application, however unlikely the project.
///
/// A million frames is four and a half hours at 60 fps, which no layer's time
/// legitimately reaches; below it nothing changes at all. Above it the walk
/// starts late and [`Schedule::is_exact`] says so, so the effect can be badged
/// rather than quietly drawing a different picture.
///
/// **On determinism** (docs/14 §3). A clamped scan gives a different answer from
/// an unclamped one, because the births before the clamp would have shifted
/// every later particle's birth *index*, and the index is what seeds its
/// randomness. What §3 requires is that the same project gives the same pixels
/// on every machine and every run, and a clamp at a fixed frame count does
/// exactly that. What it cannot give is the answer an infinitely patient
/// renderer would reach — and that renderer would take an hour a frame, so it is
/// not an answer anybody was going to see either.
pub const MAX_SCAN_FRAMES: i64 = 1_000_000;

/// The birth schedule: which particles exist, and when each was born
/// (particulate.md §3.1).
///
/// # In plain terms
///
/// Emit rate is "particles per second", and a frame is a sixtieth of a second,
/// so most frames are owed a *fraction* of a particle. The carry is the change
/// left over: add `rate × Δt` each frame, hand out whole particles, keep the
/// remainder. That makes the schedule a pure function of the rate curve, the
/// in point and the comp rate — no state, no history, the same answer from any
/// scrub direction — and it is the reason frame 500's particles can be
/// enumerated without rendering frame 499.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Schedule {
    /// The comp frame's length in seconds of layer time.
    dt: f64,
    /// The first frame `counts` describes, counted from the layer's in point.
    first_frame: i64,
    first_birth: u64,
    counts: Vec<u32>,
    total: u64,
    /// Whether the walk reached the layer's in point, or started late because
    /// the layer's time was carried past [`MAX_SCAN_FRAMES`].
    exact: bool,
    /// The bursts inside the recorded frames, oldest first: the frame each
    /// went off on and how many it threw. Empty with Burst off.
    bursts: Vec<(i64, u32)>,
}

#[must_use]
pub fn frame_at(t: f64, dt: f64) -> (i64, f64) {
    let near = (t / dt).round();
    if (t / dt - near).abs() < 1e-6 {
        return (near as i64, near * dt);
    }
    ((t / dt).floor() as i64, t)
}

impl Schedule {
    /// Walk the rate curve from the layer's in point to `upto_frame`
    /// inclusive, recording the births of the last `window_frames` frames.
    ///
    /// `rate_at` is handed each frame's **start** in layer-time seconds and
    /// answers the Emit rate there — keyframes, expressions and driver wires
    /// already applied, which is what makes "sparks burst on the beat" one
    /// wire and no new machinery. A negative rate reads as none.
    ///
    /// O(frames since the in point) of scalar arithmetic — a 60 s comp at
    /// 60 fps is 3 600 iterations, microseconds — and a pure function of its
    /// inputs, which is what lets a caller cache it ([`ScheduleCache`]).
    pub fn scan(
        dt: f64,
        upto_frame: i64,
        window_frames: i64,
        rate_at: &dyn Fn(f64) -> f64,
    ) -> Self {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 1.0 };
        let window = window_frames.clamp(1, MAX_WINDOW_FRAMES);
        let first_frame = (upto_frame - window + 1).max(0);
        let mut sched = Schedule {
            dt,
            first_frame,
            first_birth: 0,
            counts: Vec::new(),
            total: 0,
            exact: true,
            bursts: Vec::new(),
        };
        if upto_frame < 0 {
            return sched;
        }
        // Where the walk starts. Normally the in point; on a layer whose time
        // has been carried somewhere absurd, [`MAX_SCAN_FRAMES`] back from the
        // frame being drawn — which is still far enough back to cover the whole
        // recorded window, so every particle that can be *seen* is computed
        // from a walk that reached it.
        let from = upto_frame.saturating_sub(MAX_SCAN_FRAMES).max(0);
        sched.exact = from == 0;
        sched
            .counts
            .reserve((upto_frame - first_frame + 1).clamp(0, MAX_WINDOW_FRAMES) as usize);
        let mut carry = 0.0f64;
        for f in from..=upto_frame {
            let rate = rate_at(f as f64 * dt);
            // A rate that is not a number is no rate at all; an engine crate
            // renders such a document rather than reporting it (docs/14 §4).
            let rate = if rate.is_finite() { rate.max(0.0) } else { 0.0 };
            carry += rate * dt;
            // `floor` of a carry that can never be negative, saturating so a
            // nonsense rate cannot wrap the count.
            let n = carry.floor().clamp(0.0, u32::MAX as f64) as u32;
            carry -= f64::from(n);
            if f == first_frame {
                sched.first_birth = sched.total;
            }
            if f >= first_frame {
                sched.counts.push(n);
            }
            sched.total = sched.total.saturating_add(u64::from(n));
        }
        sched
    }

    #[must_use]
    pub fn total(&self) -> u64 {
        self.total
    }

    #[must_use]
    pub fn dt(&self) -> f64 {
        self.dt
    }

    /// Whether the walk reached the layer's in point.
    ///
    /// False only when the layer's own time is more than [`MAX_SCAN_FRAMES`]
    /// past its in point — four and a half hours at 60 fps, which a retime
    /// curve can reach and a timeline cannot. The particles that can be seen
    /// are still computed properly; what differs from an unclamped walk is
    /// their birth *indices*, and so their seeds.
    ///
    /// Read by the renderer so this can be said rather than left to be noticed:
    /// silent degradation is a bug (docs/14 §8).
    #[must_use]
    pub fn is_exact(&self) -> bool {
        self.exact
    }

    /// Let go of the oldest recorded frames until at most `max` births remain.
    ///
    /// **Why a scan needs a second ceiling.** The window is Life plus its
    /// jitter, and how many births fall inside it is Emit rate times that —
    /// both open-ended controls, so a rate of a million and a life of an hour
    /// is a document somebody can type and a buffer sized off it is an
    /// allocation with no ceiling (14-ENGINEERING-RULES §6). What this drops is
    /// what the **cap rule** drops first anyway: the oldest candidates, when
    /// there are already many times the cap of newer ones in play. Both render
    /// paths read the trimmed schedule, so they see one candidate set and
    /// agree.
    /// **Worked out in one pass, not one frame at a time.** The loop this
    /// replaced summed the whole `counts` vector to ask "am I under yet?" and
    /// then used `Vec::remove(0)`, which shifts everything left — so both
    /// halves were linear inside a loop that could run once per frame. With the
    /// hundred thousand frames [`MAX_WINDOW_FRAMES`] permits and a Life typed
    /// long enough to fill them, that is 10¹⁰ operations for a trim, from a
    /// number somebody can type into a control. It is a quadratic hiding behind
    /// two innocent-looking lines, which is where they usually are.
    pub fn trim_to_newest(&mut self, max: u64) {
        let mut live = self.candidates();
        if live <= max {
            return;
        }
        let mut drop_frames = 0usize;
        let mut dropped_births = 0u64;
        // Never the last frame: a schedule with no recorded frame at all has
        // nothing to hand the renderer, and the old loop guarded that too.
        let keepable = self.counts.len().saturating_sub(1);
        for n in self.counts.iter().take(keepable) {
            if live <= max {
                break;
            }
            live = live.saturating_sub(u64::from(*n));
            dropped_births = dropped_births.saturating_add(u64::from(*n));
            drop_frames = drop_frames.saturating_add(1);
        }
        // Burst particles count after the steady flow, so they go last and
        // oldest first, as the cap rule would drop them.
        let mut drop_bursts = 0usize;
        for (_, n) in &self.bursts {
            if live <= max {
                break;
            }
            live = live.saturating_sub(u64::from(*n));
            drop_bursts += 1;
        }
        self.bursts.drain(..drop_bursts);
        if drop_frames == 0 {
            return;
        }
        self.counts.drain(..drop_frames);
        self.first_frame = self
            .first_frame
            .saturating_add(i64::try_from(drop_frames).unwrap_or(i64::MAX));
        self.first_birth = self.first_birth.saturating_add(dropped_births);
    }

    /// Add the bursts that went off inside the recorded frames.
    ///
    /// `count_at`, `interval_at` and `trigger_at` answer Burst count, Burst
    /// interval and Trigger at a frame's start in layer-time seconds, wires
    /// included. Only the recorded frames are asked, and the one before them
    /// for Trigger's edge, so a burst costs the window and never the history.
    pub fn add_bursts(
        &mut self,
        burst: Burst,
        count_at: &dyn Fn(f64) -> f64,
        interval_at: &dyn Fn(f64) -> f64,
        trigger_at: &dyn Fn(f64) -> f64,
    ) {
        self.bursts.clear();
        if burst == Burst::Off || self.counts.is_empty() {
            return;
        }
        let dt = self.dt;
        let first = self.first_frame;
        let last = first.saturating_add(self.counts.len() as i64 - 1);
        let high = |lt: f64| trigger_at(lt) > 0.5;
        // Up on the frame before the window counts, so a level held across
        // the window's first frame is not a rise.
        let mut was = burst == Burst::Trigger && first > 0 && high((first - 1) as f64 * dt);
        for f in first..=last {
            let lt = f as f64 * dt;
            let fires = match burst {
                Burst::Off => false,
                Burst::Once => f == 0,
                Burst::Every => {
                    let n = interval_at(lt);
                    let n = if n.is_finite() {
                        n.round().max(1.0) as i64
                    } else {
                        1
                    };
                    f % n == 0
                }
                Burst::Trigger => {
                    let up = high(lt);
                    let rose = up && !was;
                    was = up;
                    rose
                }
            };
            if !fires {
                continue;
            }
            let n = count_at(lt);
            let n = if n.is_finite() {
                n.round().clamp(0.0, f64::from(BURST_MAX)) as u32
            } else {
                0
            };
            if n > 0 {
                self.bursts.push((f, n));
            }
        }
    }

    #[must_use]
    pub fn bursts(&self) -> &[(i64, u32)] {
        &self.bursts
    }

    #[must_use]
    pub fn first_frame(&self) -> i64 {
        self.first_frame
    }

    #[must_use]
    pub fn first_birth(&self) -> u64 {
        self.first_birth
    }

    /// Births per recorded frame, oldest first.
    ///
    /// The GPU twin walks candidates rather than births: candidate *c* is birth
    /// [`first_birth`](Self::first_birth)` + c`, and which frame owed it — and
    /// so its birth time — is a search over the running sum of this. Handing
    /// the counts over rather than a birth time per candidate is what keeps the
    /// per-frame upload the size of the *window* instead of the size of the
    /// particle set.
    #[must_use]
    pub fn counts(&self) -> &[u32] {
        &self.counts
    }

    #[must_use]
    pub fn candidates(&self) -> u64 {
        self.counts
            .iter()
            .chain(self.bursts.iter().map(|(_, n)| n))
            .map(|n| u64::from(*n))
            .sum()
    }

    /// Every birth the schedule recorded, **newest first**: its birth index and
    /// its birth time in layer-time seconds.
    ///
    /// Births are spread evenly inside the frame that owed them —
    /// `t_b = frame start + (j + ½)·Δt/n` — so a rate of one per frame does not
    /// stack every particle on the frame boundary. A burst is all born at its
    /// frame's start, and its indices sit above the steady flow's, so it comes
    /// first here.
    pub(super) fn newest_first(&self) -> impl Iterator<Item = (u64, f64)> + '_ {
        let dt = self.dt;
        let bursts = self.bursts.iter().rev().flat_map(move |&(f, n)| {
            let base = burst_base(f);
            (0..n)
                .rev()
                .map(move |j| (base + u64::from(j), f as f64 * dt))
        });
        bursts.chain(self.steady_newest_first())
    }

    fn steady_newest_first(&self) -> impl Iterator<Item = (u64, f64)> + '_ {
        let mut starts: Vec<u64> = Vec::with_capacity(self.counts.len());
        let mut b = self.first_birth;
        for n in &self.counts {
            starts.push(b);
            b = b.saturating_add(u64::from(*n));
        }
        let dt = self.dt;
        let first_frame = self.first_frame;
        (0..self.counts.len()).rev().flat_map(move |i| {
            let n = self.counts[i];
            let start = starts[i];
            let frame_start = (first_frame + i as i64) as f64 * dt;
            (0..n).rev().map(move |j| {
                let t_b = frame_start + (f64::from(j) + 0.5) * dt / f64::from(n);
                (start + u64::from(j), t_b)
            })
        })
    }
}

type Ring = (u64, u32, [u32; 3]);

type Wave = (RingWave, [f32; 2], f64, Arc<Rings>);

#[derive(Debug, Default)]
pub struct Cloud {
    cell: f32,
    bins: std::collections::HashMap<(i32, i32), Vec<[f32; 2]>>,
    places: std::sync::RwLock<std::collections::HashMap<Ring, [f32; 2]>>,
    waves: std::sync::RwLock<Vec<Wave>>,
}

impl Cloud {
    /// The bin size, px@comp.
    const CELL: f32 = 32.0;
    const WAVES: usize = 8;

    /// The points at `positions` (px@comp).
    #[must_use]
    pub fn new(positions: impl IntoIterator<Item = [f32; 2]>) -> Self {
        let mut cloud = Self {
            cell: Self::CELL,
            ..Self::default()
        };
        for p in positions {
            if p.iter().all(|v| v.is_finite()) {
                cloud.bins.entry(cloud.bin(p)).or_default().push(p);
            }
        }
        cloud
    }

    #[allow(clippy::cast_possible_truncation)]
    fn bin(&self, p: [f32; 2]) -> (i32, i32) {
        (
            (p[0] / self.cell).floor().clamp(-1e6, 1e6) as i32,
            (p[1] / self.cell).floor().clamp(-1e6, 1e6) as i32,
        )
    }

    pub(crate) fn place(&self, ring: Ring, find: impl FnOnce() -> [f32; 2]) -> [f32; 2] {
        let known = self.places.read().ok();
        if let Some(at) = known.and_then(|places| places.get(&ring).copied()) {
            return at;
        }
        let at = find();
        if let Ok(mut places) = self.places.write() {
            places.insert(ring, at);
        }
        at
    }

    pub(crate) fn rings(
        &self,
        wave: &RingWave,
        frame: [f32; 2],
        t: f64,
        make: impl FnOnce() -> Rings,
    ) -> Arc<Rings> {
        let wave = RingWave {
            minimum: 0.0,
            maximum: 0.0,
            add_up: false,
            spin: 0.0,
            ..*wave
        };
        let same = |w: &&Wave| (w.0, w.1, w.2) == (wave, frame, t);
        let known = self.waves.read().ok();
        if let Some(found) = known.and_then(|ws| ws.iter().find(same).map(|w| Arc::clone(&w.3))) {
            return found;
        }
        let made = Arc::new(make());
        if let Ok(mut waves) = self.waves.write() {
            if waves.len() < Self::WAVES {
                waves.push((wave, frame, t, Arc::clone(&made)));
            }
        }
        made
    }

    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn near(&self, at: [f32; 2], within: f32) -> bool {
        let reach = (within.max(0.0) / self.cell).ceil().min(64.0) as i32;
        let (bx, by) = self.bin(at);
        let within2 = within * within;
        (-reach..=reach).any(|dy| {
            (-reach..=reach).any(|dx| {
                self.bins.get(&(bx + dx, by + dy)).is_some_and(|ps| {
                    ps.iter().any(|p| {
                        let (x, y) = (p[0] - at[0], p[1] - at[1]);
                        x * x + y * y < within2
                    })
                })
            })
        })
    }
}

/// What a consumer's wired drivers write into a stream that is
/// made on the card ([`PointsSchedule::late_drive`]). Carried, never compared:
/// the drivers and the time it reads are already in the frame key.
#[derive(Clone)]
pub struct LateDrive(pub Arc<dyn Fn(&mut PointsStream) + Send + Sync>);

impl std::fmt::Debug for LateDrive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LateDrive")
    }
}

impl PartialEq for LateDrive {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// **The schedule, threaded beside the op** (points-stream.md §3.3): one
/// producer's birth scan and the layer time it was scanned for.
///
/// **In plain terms.** Everything else a kernel needs arrives in the resolved
/// parameter bag, because everything else is a number somebody typed. These two
/// are not: the layer's own clock is not a control, and the birth schedule is
/// the *whole history* of the Emit rate track rather than its value now. So
/// they ride beside the op the way a mask's flattened polyline does —
/// built once by the draw builder, which is the only place that holds a layer's
/// timing and its stored tracks, and handed to whichever render path runs.
///
/// A default one — no births, time zero — is the documented no-op: the effect
/// passes its picture through, exactly as an empty polyline does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointsSchedule {
    pub schedule: Schedule,
    /// Layer time in seconds, the moment the stream is evaluated at. The
    /// *sample* time for a sub-frame re-render, so accumulation motion blur
    /// gets true particle motion for free.
    pub t: f64,
    /// Where the composition's camera puts a particle off the layer's plane,
    /// in **px@comp** — the third thing the bag cannot carry, and for
    /// the same reason as the other two: the comp's camera and the layer's own
    /// placement are not controls on this effect. `None` is a 2D layer, and is
    /// what every project saved before the axis existed answers.
    pub projection: Option<Projection>,
    pub input: Vec<PointsStream>,
    /// Which effect in the layer's stack the wire came from, by index — folded
    /// into the frame key, and read for nothing else.
    ///
    /// The stream is a pure function of the producer's parameters, the time and
    /// the camera; the producer sits strictly earlier in the stack (the
    /// downstream-only rule), so its bag is already inside this op's
    /// cumulative key. What is *not* in that key is which of two producers the
    /// wire names, or whether it is drawn at all. An index rather than an id,
    /// so a duplicated layer still hits the per-effect cache: a key
    /// names content, never which row it came from.
    pub input_from: Option<u32>,
    /// The entries of `input` that could not be made before the render,
    /// because their points depend on a picture: which entry, and the slot in
    /// this list of the op that makes it. The walk asks that op for it on the
    /// card and fills the entry in.
    pub late: Vec<(u32, u32)>,
    /// The per-point driver step for the first of those entries,
    /// run by the walk once it has filled it in. A stream made only on the
    /// card (a Pick points by Image, say) is not there when the drivers
    /// wired into a consumer's rows are resolved per point, so they are
    /// resolved when it arrives.
    pub late_drive: Option<LateDrive>,
    /// For an effect with several Points inputs: which effect in the stack
    /// each input after the first is wired from, by index, and `u32::MAX` for
    /// none. Folded into the frame key as `input_from` is. `input` then holds
    /// one stream per input instead of a history.
    pub ports_from: Vec<u32>,
    /// For Text to points: the letters of the Text layer its row names, laid
    /// out at this frame's time. The text engine sits above this crate, so
    /// the draw builder lays them out and the effect reads them here.
    pub text: Vec<TextGlyph>,
    /// For Label points: the Text layer its row names, with `text` already
    /// the words it reads at this frame's time. Folded into the frame key.
    pub label: Option<Box<crate::model::TextDocument>>,
    /// How many texels of empty room this op's picture has on each side of
    /// the layer's art, across and down. A Shape or Text layer's picture is
    /// only as big as its art, and a point may fall anywhere, so the walk adds
    /// the room before the first op that asks and cuts it away again before
    /// one that does not. `projection` already carries the points the same
    /// distance in. Only the points effects a stack ends on are given any,
    /// and it is nought on every other layer.
    pub grow: [u32; 2],
    /// The particles a Particulate that walks got to, in px@comp
    /// ([`stepped`]). The card draws these instead of working its own
    /// out from `schedule`. `None` everywhere else.
    pub stepped: Option<PointsStream>,
    pub trails: Option<trails::Trails>,
    /// For a Clone deformer: the copies the Clone to points above stamped, as
    /// outlines, px@comp. Only the first Vector deformer under a Clone to
    /// points of Shape layers has them. Folded into the frame key.
    pub clone_shapes: Option<Arc<crate::fx::effects::clone_deformer::CloneShapes>>,
    pub boolean_shape: Option<Arc<crate::fx::effects::clone_deformer::BooleanShape>>,
}

/// One letter of a Text layer as it is laid out, in the layer's own px. A
/// line break is not one, and a space only when the effect asks for spaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextGlyph {
    pub origin: [f32; 2],
    pub end: [f32; 2],
    /// From the baseline to the middle of the line's height. Straight up for
    /// a straight line, and turned with the curve for text on a path.
    pub up: [f32; 2],
    /// Which word it is in and which line it is on, counted from 0.
    pub word: u32,
    pub line: u32,
}

/// One producer's cached birth scan (particulate.md §3.1,
/// points-stream.md §3.3).
///
/// A single slot, because that is the shape both callers want: Particulate
/// re-scans when its own rate curve or timing changes, and the driver walk
/// memoises one stream per producer within one frame's walk. The key is the
/// caller's — a hash of exactly the scan's inputs (the rate track, the in
/// point, the comp rate) — and a key that changes is a scan that runs again.
#[derive(Debug, Default)]
pub struct ScheduleCache {
    key: Option<u64>,
    schedule: Schedule,
}

impl ScheduleCache {
    pub fn get_or_scan(&mut self, key: u64, scan: impl FnOnce() -> Schedule) -> &Schedule {
        if self.key != Some(key) {
            self.schedule = scan();
            self.key = Some(key);
        }
        &self.schedule
    }
}

#[cfg(test)]
mod tests {
    use super::frame_at;

    #[test]
    fn a_frames_own_time_is_in_that_frame_at_every_rate() {
        for (num, den) in [
            (24_000.0, 1001.0),
            (30_000.0, 1001.0),
            (60_000.0, 1001.0),
            (24.0, 1.0),
        ] {
            let dt = 1.0 / (num / den);
            for k in 0..20_000i64 {
                let (frame, t) = frame_at(k as f64 * den / num, dt);
                assert_eq!(frame, k, "{num}/{den}");
                assert!(t >= frame as f64 * dt, "a burst on {k} is not yet born");
            }
            assert_eq!(frame_at(10.5 * dt, dt), (10, 10.5 * dt));
        }
    }
}
