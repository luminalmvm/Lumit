use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};

use lumit_core::fx::effects::audio_spectrum::sound::{Blocks, Channel, Reach, Stretch};
use uuid::Uuid;

use super::{mix_fingerprint, DocumentAudio, TAP_RATE, TOUCH};

const CHUNK: i64 = 1 << 20;

const KEEP: usize = 32;

type Key = (
    u64,
    bool,
    Option<Uuid>,
    Option<Uuid>,
    (i64, i64),
    Channel,
    usize,
);

type Kept = (u64, Option<Arc<Vec<f32>>>);

static PEAKS: LazyLock<Mutex<HashMap<Key, Kept>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn pick(mixed: &[f32], channel: Channel, out: &mut Vec<f32>) {
    match channel {
        Channel::Both => out.extend(mixed.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5)),
        Channel::Left => out.extend(mixed.iter().step_by(2)),
        Channel::Right => out.extend(mixed.iter().skip(1).step_by(2)),
    }
}

impl DocumentAudio<'_> {
    fn whole(&self, layer: Option<Uuid>, clip: Option<Uuid>) -> Option<(f64, f64)> {
        let end = self.comp.duration.0.to_f64();
        if layer.is_none() && clip.is_none() {
            return (end > 0.0).then_some((0.0, end));
        }
        let (a, b) = self
            .jobs()
            .iter()
            .filter(|job| {
                layer.is_none_or(|id| job.layer == id) && clip.is_none_or(|id| job.clip == Some(id))
            })
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), job| {
                (a.min(job.in_s), b.max(job.out_s))
            });
        let (a, b) = (a.max(0.0), b.min(end));
        (b > a).then_some((a, b))
    }

    fn frames(&self, layer: Option<Uuid>, clip: Option<Uuid>, reach: Reach) -> Option<(i64, i64)> {
        let (from, to) = match reach {
            Reach::Around(half) => {
                if half <= 0.0 || half.is_nan() || !self.t_comp.is_finite() {
                    return None;
                }
                (self.t_comp - half, self.t_comp + half)
            }
            Reach::Whole => self.whole(layer, clip)?,
            Reach::Between(a, b) => {
                let (start, end) = self.whole(layer, clip)?;
                (start + a.max(0.0), (start + b.max(0.0)).min(end))
            }
        };
        if !from.is_finite() || !to.is_finite() {
            return None;
        }
        let rate = f64::from(TAP_RATE);
        let (first, last) = ((from * rate).ceil() as i64, (to * rate).ceil() as i64);
        (last > first).then_some((first, last))
    }

    pub(super) fn stretched(&self, want: Stretch, out: &mut Vec<f32>) -> Option<f64> {
        let Stretch {
            layer,
            clip,
            reach,
            channel,
        } = want;
        let (first, last) = self.frames(layer, clip, reach)?;
        let mixed = self.sum(
            &self.filtered(layer, clip),
            layer.is_none() && clip.is_none(),
            first,
            last,
        )?;
        pick(&mixed, channel, out);
        Some(f64::from(TAP_RATE))
    }

    fn read_peaks(
        &self,
        layer: Option<Uuid>,
        clip: Option<Uuid>,
        (first, last): (i64, i64),
        channel: Channel,
        count: usize,
    ) -> Option<Vec<f32>> {
        let mut blocks = Blocks::new((last - first) as usize, count);
        let mut mono = Vec::new();
        let mut heard = false;
        let mut at = first;
        while at < last {
            let end = (at + CHUNK).min(last);
            mono.clear();
            match self.sum(
                &self.filtered(layer, clip),
                layer.is_none() && clip.is_none(),
                at,
                end,
            ) {
                Some(mixed) => {
                    pick(&mixed, channel, &mut mono);
                    heard = true;
                }
                None => mono.resize((end - at) as usize, 0.0),
            }
            blocks.feed((at - first) as usize, &mono);
            at = end;
        }
        heard.then(|| blocks.peaks())
    }

    pub(super) fn peaks_of(&self, want: Stretch, count: usize, out: &mut Vec<f32>) -> bool {
        let Stretch {
            layer,
            clip,
            reach,
            channel,
        } = want;
        let Some(span) = self.frames(layer, clip, reach) else {
            return false;
        };
        if matches!(reach, Reach::Around(_)) {
            return self
                .read_peaks(layer, clip, span, channel, count)
                .is_some_and(|peaks| {
                    out.extend(peaks);
                    true
                });
        }
        let key = (
            mix_fingerprint(self.doc, self.comp),
            self.pre_duck,
            layer,
            clip,
            span,
            channel,
            count,
        );
        if let Ok(mut kept) = PEAKS.lock() {
            if let Some((touched, hit)) = kept.get_mut(&key) {
                *touched = TOUCH.fetch_add(1, Ordering::Relaxed);
                return hit.as_ref().is_some_and(|peaks| {
                    out.extend(peaks.iter());
                    true
                });
            }
        }
        let found = self
            .read_peaks(layer, clip, span, channel, count)
            .map(Arc::new);
        if let Ok(mut kept) = PEAKS.lock() {
            let touched = TOUCH.fetch_add(1, Ordering::Relaxed);
            kept.insert(key, (touched, found.clone()));
            while kept.len() > KEEP {
                let Some(oldest) = kept.iter().min_by_key(|(_, (t, _))| *t).map(|(k, _)| *k) else {
                    break;
                };
                kept.remove(&oldest);
            }
        }
        found.is_some_and(|peaks| {
            out.extend(peaks.iter());
            true
        })
    }
}
