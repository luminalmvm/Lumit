//! Opening a frame: reserving its video memory first.

use super::Realiser;
use crate::draw::{CompLayerDraw, DrawSource, LayerInputDraw};
use lumit_core::fx::effects::film_strip::MATCH_NAME;
use lumit_gpu::fx::temporal::ECHOES_A_PASS;

impl Realiser<'_> {
    /// Reserve this frame's video memory and open its command batch, stepping
    /// down the degradation ladder (docs/13 §4) if the governor says no.
    ///
    /// # In plain terms
    ///
    /// The two rungs the renderer owns are here, in order and cheapest first:
    /// stop filling the intermediate cache, then give the cold half of it back.
    /// Both are invisible — the picture that comes out is identical, only made
    /// again rather than read back — which is exactly why they are the rungs
    /// that may be taken on a memory reading. The rungs that *are* visible (the
    /// preview resolution tier, tiling, the flow swap, the calm banner) change
    /// what is drawn, so they belong to the caller, which reads the denial
    /// count and steps down deliberately; export never takes them at all.
    ///
    /// A frame that is still refused after both is **rendered anyway** by an
    /// export: a texture cannot be refused half way through a pass, and a black
    /// frame is a worse answer than a slow one. The Viewer's context yields it
    /// instead, so the last picture stays up and the frame is asked again
    /// smaller. Nested frames take this path
    /// too and reserve nothing: they are already inside their parent's
    /// reservation, and counting them again would refuse a frame that fits.
    ///
    /// The one exception is a frame that needs more than the whole budget, on
    /// a context that refuses those (the Viewer's): false, and the caller
    /// draws nothing ([`lumit_gpu::GpuContext::skip_over_budget`]).
    pub(super) fn open_frame(&self, tw: u32, th: u32, layers: &[CompLayerDraw]) -> bool {
        if self.ctx.inside_frame() {
            self.ctx.begin_frame();
            return true;
        }
        let estimate = self.need(tw, th, layers);
        if self.ctx.try_begin_frame(estimate).is_ok() {
            return true;
        }
        // Rung one is already taken and takes itself back: the effect walk
        // reads the same pressure and stops filing while it lasts
        // ([`crate::fxops::run_ops`]), so there is no flag here to set and
        // later remember to clear. Rung two is this.
        self.fx_cache.borrow_mut().trim_under_pressure();
        self.fx_cache.borrow_mut().make_room(estimate);
        self.let_go_of_kept(estimate);
        crate::sim::room::free_up(&self.ctx, estimate);
        if self.ctx.try_begin_frame(estimate).is_ok()
            || (!self.ctx.yields_to_export()
                && self
                    .ctx
                    .wait_for_frame_room(estimate, crate::cancel::requested))
        {
            return true;
        }
        self.ctx.begin_frame();
        if !self.ctx.yields_to_export() && self.ctx.skip_over_budget(estimate) {
            return false;
        }
        if self.ctx.yields_to_export() {
            self.ctx.note_yield();
            return false;
        }
        if self.ctx.gives_way(estimate) {
            self.ctx.give_way(estimate);
            return false;
        }
        true
    }

    /// What this frame is expected to hold on the card at its **peak** — not
    /// its total, which is a far larger and far less useful number.
    ///
    /// Layers are composited one at a time into one accumulator and the effect
    /// walk ping-pongs through the frame's texture pool, so a hundred-layer
    /// comp peaks at a handful of pictures rather than a hundred. What does
    /// grow with the project is the layers that stage through a comp-sized
    /// intermediate of their own — an adjustment layer, which needs everything
    /// below it composited first, and a motion-blurred one, which holds an
    /// accumulator across its shutter. They are the same two the region
    /// window steps aside for ([`region_is_safe`]), and for the same reason.
    fn frame_estimate(&self, tw: u32, th: u32, render_scale: f32, layers: &[CompLayerDraw]) -> u64 {
        /// The accumulator, the layer being drawn, the two the effect walk
        /// passes between, and headroom for the matte or plate an effect reads
        /// beside them.
        const FRAME_PEAK_TEXTURES: u64 = 6;
        let staged = layers
            .iter()
            .filter(|l| {
                matches!(l.source, DrawSource::Adjust | DrawSource::Haze(_)) || !l.mb.is_empty()
            })
            .count() as u64;
        let one = lumit_gpu::texture_bytes(self.ctx.working(), tw, th);
        let deepest = layers
            .iter()
            .map(|l| self.inner_peak(l, one, tw, th, render_scale))
            .max()
            .unwrap_or(0);
        one.saturating_mul(FRAME_PEAK_TEXTURES.saturating_add(staged))
            .saturating_add(deepest)
            .saturating_add(super::shadows::many_need(layers))
    }

    pub(crate) fn frame_need(&self, width: u32, height: u32, layers: &[CompLayerDraw]) -> u64 {
        if let Some(fitted) = self.within_limit(width, height) {
            return fitted.frame_need(width, height, layers);
        }
        let (tw, th) = lumit_gpu::composite::scaled_size(width, height, self.render_scale);
        self.need(tw, th, layers)
    }

    fn need(&self, tw: u32, th: u32, layers: &[CompLayerDraw]) -> u64 {
        self.frame_estimate(tw, th, self.render_scale, layers)
            .saturating_add(self.kept_scratch(tw, th, layers))
    }

    fn kept_scratch(&self, tw: u32, th: u32, layers: &[CompLayerDraw]) -> u64 {
        let one = lumit_gpu::texture_bytes(self.ctx.working(), tw, th);
        let msaa = if self.samples > 1 {
            one.saturating_mul(u64::from(self.samples))
        } else {
            0
        };
        let blur = if layers.iter().any(blurs) {
            one.saturating_mul(5)
        } else {
            0
        };
        msaa.saturating_add(blur)
    }

    fn inner_peak(&self, l: &CompLayerDraw, one: u64, tw: u32, th: u32, render_scale: f32) -> u64 {
        let (w, h, k, nested_draws) = match &l.source {
            DrawSource::Nested {
                width,
                height,
                scale,
                draws,
                ..
            } => {
                let k = (render_scale * scale)
                    .min(crate::build::raster_scale::most(*width, *height) as f32);
                let (w, h) = lumit_gpu::composite::scaled_size(*width, *height, k);
                (w, h, k, Some(draws.as_slice()))
            }
            _ => (tw, th, render_scale, None),
        };
        let nested = |draws: &[CompLayerDraw]| self.frame_estimate(w, h, k, draws);
        let own = nested_draws.map_or(0, nested);
        let picture = lumit_gpu::texture_bytes(self.ctx.working(), w, h);
        let one_by_one = super::neighbour_textures::one_at_a_time(l);
        let at_once = |n: usize| if one_by_one { n.min(1) } else { n };
        let held = |n: usize, each: u64| (at_once(n) as u64).saturating_mul(each);
        let rebuilt = l
            .flow_below
            .iter()
            .map(|(_, draws, _, _)| nested(draws))
            .max()
            .unwrap_or(0)
            .saturating_add(held(l.flow_below.len(), picture));
        let most = if one_by_one {
            ECHOES_A_PASS
        } else {
            usize::MAX
        };
        let decoded = l
            .neighbours
            .iter()
            .take(most)
            .map(|(_, _, nw, nh)| lumit_gpu::texture_bytes(self.ctx.working(), *nw, *nh))
            .sum::<u64>();
        let shutter = l.accumulation_below.as_ref().map_or(0, |ab| {
            ab.samples
                .iter()
                .map(|s| nested(&s.draws))
                .max()
                .unwrap_or(0)
                .saturating_add(held(2, one))
        });
        let posterised = l
            .temporal_below
            .as_ref()
            .map_or(0, |tb| nested(&tb.draws).saturating_add(one));
        own.saturating_add(rebuilt)
            .max(own.saturating_add(self.strip_peak(l, picture, (w, h, k))))
            .max(self.film_peak(l, (w, h, k)))
            .max(decoded)
            .max(shutter)
            .max(posterised)
    }

    fn strip_peak(&self, l: &CompLayerDraw, picture: u64, (w, h, k): (u32, u32, f32)) -> u64 {
        let mut names = l.fx.iter().map(|op| op.def.schema().match_name);
        if !names.any(|name| name == MATCH_NAME) {
            return 0;
        }
        let lists = l.dof_inputs.iter().filter_map(|input| match input {
            LayerInputDraw::Several(list) => Some(list),
            _ => None,
        });
        let shown = lists.flatten().filter_map(|input| match input {
            LayerInputDraw::Layer(d) => Some(d),
            _ => None,
        });
        let (held, most) = shown.fold((0_u64, 0_u64), |(held, most), d| {
            let nested = d.nested.as_ref();
            let drawn = nested.map_or(0, |n| self.frame_estimate(w, h, k, &n.draws));
            (held.saturating_add(picture), most.max(drawn))
        });
        held.saturating_add(most)
    }

    fn film_peak(&self, l: &CompLayerDraw, (w, h, k): (u32, u32, f32)) -> u64 {
        let DrawSource::Model(m) = &l.source else {
            return 0;
        };
        let most = self.ctx.device.limits().max_texture_dimension_2d;
        let films = m.looks.iter().filter_map(|look| look.film.as_ref());
        let held = films.map(|film| {
            let sides = film.holds(k, most);
            let sides = sides.map(|[w, h]| lumit_gpu::texture_bytes(self.ctx.working(), w, h));
            let nested = film.pictures().iter().filter_map(|input| match input {
                LayerInputDraw::Layer(d) => d.nested.as_ref(),
                _ => None,
            });
            let drawn = nested.map(|n| self.frame_estimate(w, h, k, &n.draws));
            let drawn = drawn.max().unwrap_or(0);
            sides.into_iter().fold(drawn, u64::saturating_add)
        });
        held.fold(0, u64::saturating_add)
    }

    pub(super) fn handle_after_flush(&self) -> lumit_gpu::GpuContext {
        self.ctx.flush();
        self.ctx.child_composite()
    }
}

fn blurs(l: &CompLayerDraw) -> bool {
    let inner = |draws: &[CompLayerDraw]| draws.iter().any(blurs);
    !l.mb.is_empty()
        || matches!(&l.source, DrawSource::Nested { draws, .. } if inner(draws))
        || l.flow_below.iter().any(|(_, draws, _, _)| inner(draws))
        || l.temporal_below.as_ref().is_some_and(|tb| inner(&tb.draws))
        || l.accumulation_below
            .as_ref()
            .is_some_and(|ab| ab.samples.iter().any(|s| inner(&s.draws)))
}
