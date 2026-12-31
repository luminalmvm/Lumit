use super::*;

pub(crate) fn clock_of(comp: &lumit_core::model::Composition) -> BridgeCompClock {
    let rate = comp.frame_rate;
    BridgeCompClock {
        frames: rate.frame_at(lumit_core::time::CompTime(comp.duration.0)),
        start_frame: rate.frame_at(comp.start_timecode()),
        trimmed: rate.frame_at(comp.trimmed()),
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn frame_clock(&self) -> Result<BridgeCompClock, BridgeError> {
        Ok(clock_of(&*self.composition()?))
    }

    /// The comp's work area — the span the Viewer previews and the export
    /// writes — or `None` for the whole comp.
    #[frb(sync)]
    pub fn get_work_area(&self) -> Result<Option<BridgeSpan>, BridgeError> {
        Ok(self.composition()?.work_area.map(|(a, b)| BridgeSpan {
            in_point: BridgeRational {
                num: a.0.num(),
                den: a.0.den(),
            },
            out_point: BridgeRational {
                num: b.0.num(),
                den: b.0.den(),
            },
            // A work area has no content of its own to slip, so this is always
            // zero; the field is shared with a layer span for one type.
            start_offset: BridgeRational { num: 0, den: 1 },
        }))
    }

    /// Set the work area, or clear it with `None`.
    #[frb(sync)]
    pub fn set_work_area(&self, span: Option<BridgeSpan>) -> Result<(), BridgeError> {
        use lumit_core::time::{CompTime, Rational};
        let work_area = match span {
            None => None,
            Some(span) => {
                let a = Rational::new(span.in_point.num, span.in_point.den)
                    .map_err(|_| BridgeError::InvalidTime)?;
                let b = Rational::new(span.out_point.num, span.out_point.den)
                    .map_err(|_| BridgeError::InvalidTime)?;
                Some((CompTime(a), CompTime(b)))
            }
        };
        self.commit(lumit_core::ops::Op::SetWorkArea {
            comp: self.id,
            work_area,
        })
    }

    /// **Trim comp to work area**: the comp becomes as long as its work
    /// area, and everything on the timeline slides back with it.
    ///
    /// Takes nothing — the work area is in the document, so the engine reads
    /// what it is trimming to rather than being told a span that could have
    /// gone stale between the click and the commit. A comp with no work area is
    /// already its own work area and nothing happens.
    #[frb(sync)]
    pub fn trim_to_work_area(&self) -> Result<(), BridgeError> {
        self.commit(lumit_core::ops::Op::TrimCompToWorkArea { comp: self.id })
    }

    /// **Crop comp to region of interest**: the comp's frame becomes
    /// `region`, and every unparented layer moves back by its corner so the
    /// picture inside it stays put.
    ///
    /// `region` is the Viewer's own `[u0, v0, u1, v1]` in comp fractions, which
    /// is what the session holds; the conversion to pixels happens here, once,
    /// rather than in each caller. A region that is not four numbers, is not
    /// finite, or comes to less than a pixel either way is refused — there is
    /// no composition in it.
    #[frb(sync)]
    pub fn crop_to_region(&self, region: Vec<f64>) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let [u0, v0, u1, v1] = match region[..] {
            [u0, v0, u1, v1] if [u0, v0, u1, v1].iter().all(|v| v.is_finite()) => [u0, v0, u1, v1],
            _ => return Err(BridgeError::InvalidRegion),
        };
        let w = f64::from(comp.width);
        let h = f64::from(comp.height);
        let width = ((u1 - u0) * w).round();
        let height = ((v1 - v0) * h).round();
        if width < 1.0 || height < 1.0 {
            return Err(BridgeError::InvalidRegion);
        }
        self.commit(lumit_core::ops::Op::CropCompToRegion {
            comp: self.id,
            x: (u0 * w).round(),
            y: (v0 * h).round(),
            width: width as u32,
            height: height as u32,
        })
    }

    /// Every marker on this comp, in the order the document holds them.
    #[frb(sync)]
    pub fn get_markers(&self) -> Result<Vec<BridgeMarker>, BridgeError> {
        let comp = self.composition()?;
        Ok(comp
            .markers
            .iter()
            .map(|m| bridge_marker(m, comp.frame_rate))
            .collect())
    }

    /// Replace the whole marker list — one op, trivially invertible, which is
    /// also how beat detection commits a regenerated set.
    #[frb(sync)]
    pub fn set_markers(&self, markers: Vec<BridgeMarker>) -> Result<(), BridgeError> {
        // Merged onto what the comp already holds, so a dragged or renamed beat
        // marker stays a beat marker.
        let comp = self.composition()?;
        let markers = core_markers(markers, &comp.markers, comp.frame_rate)?;

        self.commit(lumit_core::ops::Op::SetCompMarkers {
            comp: self.id,
            markers,
        })
    }

    /// This composition's rate as a plain number, for turning frames into
    /// seconds. Falls back to 60 for a comp with a nonsense rate rather than
    /// dividing by zero.
    #[frb(sync)]
    pub fn fps(&self) -> f64 {
        self.composition()
            .map(|c| c.frame_rate.fps())
            .ok()
            .filter(|fps| *fps > 0.0)
            .unwrap_or(60.0)
    }

    /// The preview tier adaptive playback has settled on: 1 Full, 2 Half,
    /// 3 Third, 4 Quarter. Shown beside the mode so "why is it soft?" has an
    /// answer on screen rather than in a log.
    #[frb(sync)]
    pub fn playback_tier(&self) -> u32 {
        crate::realtime::tier()
    }

    /// The exact time frame `frame` starts at, as the rational the document
    /// stores.
    ///
    /// Exposed rather than left to Dart because keyframe times must be exact
    /// (docs/14 §2): at 29.97 fps a frame is 1001/30000 s, and a panel that
    /// worked that out in floating point would place keys that do not land on
    /// the frame they were set on. This is the engine's own
    /// `FrameRate::time_of_frame`, so there is one implementation of it.
    #[frb(sync)]
    pub fn time_of_frame(&self, frame: i64) -> Result<BridgeRational, BridgeError> {
        let comp = self.composition()?;
        // **Negative frames are real.** A layer may start before the composition
        // does, so this must answer for frames below zero rather than clamping
        // them to it — clamping here pinned a bar to the comp edge however far
        // left it was dragged.
        let time = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidComp)?;
        Ok(BridgeRational {
            num: time.0.num(),
            den: time.0.den(),
        })
    }

    /// The comp times of the `count` frames running from `first`, in **one**
    /// crossing: the same answers as calling [`Self::time_of_frame`] once per
    /// frame, for the price of one call instead of `count`.
    ///
    /// Why it exists: a scrub asks for the time of every frame it crosses, and
    /// each ask is ~0.6 ms of an 8.3 ms frame budget on a project this size
    /// (docs/impl/ui-performance.md §3.4) — a sweep across a span the session
    /// has not visited paid it per frame. The conversion cannot move to Dart,
    /// because keyframe times must be exact (docs/14 §2), so it moves *off the
    /// frame* instead: the frontend warms a page of frames in one call and
    /// reads every frame in it out of memory.
    ///
    /// `count` is capped at [`TIME_SPAN_MAX`] frames, so a frontend asking for
    /// a silly span gets a short answer rather than an allocation nobody
    /// budgeted for (docs/14). The answer also stops short at the first frame
    /// the rate cannot name, instead of failing the whole span — the caller
    /// falls back to the single call for that frame and gets its error.
    #[frb(sync)]
    pub fn times_of_frames(
        &self,
        first: i64,
        count: u32,
    ) -> Result<Vec<BridgeRational>, BridgeError> {
        let comp = self.composition()?;
        let count = (count as usize).min(TIME_SPAN_MAX);
        let mut out = Vec::with_capacity(count);
        for i in 0..count as i64 {
            let Some(frame) = first.checked_add(i) else {
                break;
            };
            let Ok(time) = comp.frame_rate.time_of_frame(frame) else {
                break;
            };
            out.push(BridgeRational {
                num: time.0.num(),
                den: time.0.den(),
            });
        }
        Ok(out)
    }

    /// The frame containing `time` (floored) — the inverse of
    /// [`Self::time_of_frame`], for drawing a key at a frame position.
    #[frb(sync)]
    pub fn frame_at_time(&self, time: BridgeRational) -> Result<i64, BridgeError> {
        let comp = self.composition()?;
        let rational = lumit_core::time::Rational::new(time.num, time.den)
            .map_err(|_| BridgeError::InvalidComp)?;
        Ok(comp
            .frame_rate
            .frame_at(lumit_core::time::CompTime(rational)))
    }

    /// The frame **nearest** `time` — the same inverse as
    /// [`Self::frame_at_time`], rounded instead of floored.
    ///
    /// What the playhead is moved by when this comp's frame rate changes. The
    /// moment it sits at is read as a time before the rate is written and asked
    /// for again after, so it stays where it was on the clock; the new grid
    /// rarely contains that moment exactly, and rounding keeps the playhead
    /// within half a frame of it instead of dragging it earlier every time the
    /// rate is touched.
    #[frb(sync)]
    pub fn nearest_frame_at_time(&self, time: BridgeRational) -> Result<i64, BridgeError> {
        let comp = self.composition()?;
        let rational = lumit_core::time::Rational::new(time.num, time.den)
            .map_err(|_| BridgeError::InvalidComp)?;
        Ok(comp
            .frame_rate
            .nearest_frame_at(lumit_core::time::CompTime(rational)))
    }
}
