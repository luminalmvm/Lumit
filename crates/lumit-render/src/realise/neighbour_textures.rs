//! The pictures made of a layer's neighbour frames and of its own source, kept
//! from one frame to the next.
//!
//! Playing forward, a temporal effect reads nearly the same frames either side
//! as it did a frame ago: Denoise at two frames either side reads four, three
//! of which it read last time, and an Echo reads up to sixteen. The decode
//! hands each over as the very frame the cache holds, so a frame met again is
//! known by that alone and the picture made of it last time is used again
//! rather than uploaded and converted a second time. A layer's own source is
//! kept the same way, so a still, a text or a shape that has not changed is
//! uploaded once, and a frame made as a neighbour is found again as the next
//! frame's own source.
//!
//! A kept picture is only ever read. Every effect that reads neighbours writes
//! a picture of its own, so none of them is handed back to the frame's pool
//! and drawn over. They are charged to the governor while kept, and all go
//! back when it is short of memory, with Denoise's own spare pictures.
//!
//! Also the field a rebuilt neighbour is handed, which for Follow motion off
//! is one of no motion rather than a measurement.

use std::sync::{Arc, Weak};

use lumit_core::fx::temporal::FlowWant;
use lumit_gpu::fx::temporal::{Fetching, ECHOES_A_PASS};

type TextureSamples = Vec<(i32, wgpu::Texture)>;
use crate::draw::{CompLayerDraw, DrawSource, PicturePixels};
use crate::gpufx::{AuxData, AuxKind, AuxSlot};

const KEPT_SHARE: u64 = 4;
const FIELDS_SHARE: u64 = 8;

impl AuxSlot<'_> {
    pub fn neighbour(self, offset: i32) -> Option<wgpu::Texture> {
        match self.data {
            AuxData::Fetch(fetch) => (fetch.frame)(offset),
            _ => self
                .neighbours()
                .iter()
                .find(|(o, _)| *o == offset)
                .map(|(_, t)| t.clone()),
        }
    }

    pub fn neighbours_at_once(self) -> usize {
        match self.data {
            AuxData::Fetch(fetch) => fetch.at_once,
            _ => ECHOES_A_PASS,
        }
    }
}

pub(super) fn fetching<'a>(
    l: &CompLayerDraw,
    frame: &'a dyn Fn(i32) -> Option<wgpu::Texture>,
) -> Fetching<'a> {
    let rebuilt = !l.flow_below.is_empty();
    let at_once = if rebuilt { 1 } else { ECHOES_A_PASS };
    Fetching { frame, at_once }
}

pub(super) fn one_at_a_time(l: &CompLayerDraw) -> bool {
    (!l.flow_below.is_empty() || !l.neighbours.is_empty())
        && l.flow_below.iter().all(|n| n.3.is_empty())
        && l.fx.iter().all(|op| {
            let name = op.def.schema().match_name;
            name == "echo"
                || crate::gpufx::gpu_effect(name).is_some_and(|g| {
                    !matches!(
                        g.aux(),
                        AuxKind::Neighbours | AuxKind::FlowField | AuxKind::FlowFields
                    )
                })
        })
}

impl super::Realiser<'_> {
    pub(super) fn prepare_sources(&self, layers: &[CompLayerDraw]) {
        use rayon::prelude::*;

        if layers.len() < 2 || crate::cancel::requested() {
            return;
        }
        let Some(flow) = self.flow.and_then(|f| f.try_borrow().ok()) else {
            return;
        };
        let mut pending = Vec::new();
        let mut names = std::collections::HashSet::new();
        for layer in layers {
            let DrawSource::Pixels { rgba, .. } = &layer.source else {
                continue;
            };
            let Some(name) = rgba.name() else { continue };
            if names.insert(name) && !flow.neighbours.kept.iter().any(|k| k.name == Some(name)) {
                pending.push(rgba);
            }
        }
        drop(flow);
        if pending.len() < 2 {
            return;
        }
        let _phase = lumit_gpu::GpuContext::trace_cpu_phase("shape batch");
        for batch in pending.chunks(4) {
            if crate::cancel::requested()
                || self
                    .ctx
                    .ledger()
                    .pressure(lumit_budget::Tier::Ram)
                    .should_trim()
            {
                return;
            }
            batch.par_iter().for_each(|pixels| pixels.prepare());
        }
    }

    pub(super) fn raw_picture(&self, rgba: &Arc<Vec<u8>>, w: u32, h: u32) -> wgpu::Texture {
        self.kept_source(
            &Arc::clone(rgba).into(),
            w,
            h,
            lumit_media::decode::PixelFormat::Srgb8,
            &None,
            true,
            |bytes, w, h| self.engine.upload_srgb8(&self.ctx, bytes, w, h),
        )
    }

    pub(super) fn measure_below_flow(
        &self,
        l: &CompLayerDraw,
        now: &wgpu::Texture,
        width: u32,
        height: u32,
        background: [f64; 4],
    ) -> (TextureSamples, TextureSamples) {
        let mut neighbours = Vec::with_capacity(l.flow_below.len());
        let mut fields = Vec::with_capacity(l.flow_below.len());
        for (offset, draws, camera, measure) in &l.flow_below {
            let then = self.realise(*camera, width, height, background, draws);
            for &(under, want) in measure {
                if let Some(field) = self.field_to(now, &then, under != *offset, want) {
                    fields.push((under, field));
                }
            }
            neighbours.push((*offset, then));
        }
        (neighbours, fields)
    }

    pub(super) fn measure_flow(
        &self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        turned: bool,
    ) -> Option<wgpu::Texture> {
        let cell = self.flow?;
        self.ctx.flush();
        let mut held = cell.borrow_mut();
        let engine = held.engine.get_or_insert_with(|| {
            lumit_flow::FlowEngine::with_context(&self.ctx).stopping(crate::cancel::requested)
        });
        let set = lumit_flow::FlowSettings {
            divisor: 2,
            ..lumit_flow::FlowSettings::default()
        };
        engine.field_texture(&self.ctx, a, b, &set, if turned { -1.0 } else { 1.0 })
    }

    pub(super) fn decoded_fields(&self, layer: &CompLayerDraw) -> TextureSamples {
        layer.flow_fields.iter().filter_map(|(offset, field)| {
            Some((*offset, self.decoded_field(layer, *offset, field)?))
        }).collect()
    }

    pub(super) fn resident_neighbours(
        &self,
        layer: &crate::draw::CompLayerDraw,
        now: &wgpu::Texture,
        neighbours: &[(i32, wgpu::Texture)],
        motion: &[i32],
        colour_space: &Option<String>,
    ) -> (TextureSamples, TextureSamples) {
        let mut fields = self.decoded_fields(layer);
        let samples = neighbours
            .iter()
            .map(|(offset, raw)| {
                if motion.contains(offset) {
                    if let Some(field) = self.measure_flow(now, raw, false) {
                        fields.push((*offset, field));
                    }
                }
                let make = || {
                    let linear = self.linear_resident(raw, colour_space, None);
                    self.fx.premultiply(&self.ctx, &linear)
                };
                let picture = match self.flow.and_then(|f| f.try_borrow_mut().ok()) {
                    Some(mut kept) => kept.neighbours.resident_picture(
                        &self.ctx,
                        self.colour_config,
                        raw,
                        colour_space,
                        make,
                    ),
                    None => make(),
                };
                (*offset, picture)
            })
            .collect();
        (samples, fields)
    }

    /// The motion from `now` to `then` as `want` asks for it: measured, or
    /// for Follow motion off one of no motion at full trust, which says only
    /// that the neighbour is usable where it is.
    pub(super) fn field_to(
        &self,
        now: &wgpu::Texture,
        then: &wgpu::Texture,
        turned: bool,
        want: FlowWant,
    ) -> Option<wgpu::Texture> {
        match want {
            FlowWant::Still => Some(lumit_gpu::fx::common::upload_flow_texels(
                &self.ctx,
                &[0.0, 0.0, 1.0, 0.0],
                1,
                1,
            )),
            FlowWant::Measured | FlowWant::Full => {
                self.measure_flow(now, then, turned)
            }
        }
    }

    /// `pixels` as a picture, read as `format` in `colour_space`: the one kept
    /// from before where it is the same frame read the same way, otherwise
    /// one `upload` makes now. `raw` is the eight-bit upload that goes
    /// straight to the composite, a different picture from the linear one.
    /// Uploaded and not kept when the store is in use or there is none.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn kept_source(
        &self,
        pixels: &PicturePixels,
        w: u32,
        h: u32,
        format: lumit_media::decode::PixelFormat,
        colour_space: &Option<String>,
        raw: bool,
        upload: impl Fn(&[u8], u32, u32) -> wgpu::Texture,
    ) -> wgpu::Texture {
        let make = || {
            {
                let _raster = lumit_gpu::GpuContext::trace_cpu_phase("source pixels");
                pixels.prepare();
            }
            let _upload = lumit_gpu::GpuContext::trace_cpu_phase("source upload");
            if matches!(format, lumit_media::decode::PixelFormat::Srgb8) {
                if let Some(spans) = pixels.spans() {
                    let src = self.engine.draw_spans(&self.ctx, spans, w, h);
                    return if raw {
                        src
                    } else {
                        self.engine.linearise_through(
                            &self.ctx,
                            &src,
                            self.input_transform(colour_space),
                        )
                    };
                }
            }
            upload(pixels, w, h)
        };
        match self.flow.map(|f| f.try_borrow_mut()) {
            Some(Ok(mut flow)) => {
                let read = (w, h, format, colour_space.clone(), raw);
                flow.neighbours
                    .picture(&self.ctx, self.colour_config, pixels, read, make)
            }
            _ => make(),
        }
    }

    pub(super) fn kept_name(&self, picture: &wgpu::Texture) -> Option<u128> {
        let held = self.flow?.try_borrow().ok()?;
        let mut kept = held.neighbours.kept.iter();
        kept.find(|k| k.picture == *picture).map(|k| k.id)
    }

    pub(super) fn rebuilt_neighbour(
        &self,
        l: &CompLayerDraw,
        offset: i32,
        size: (u32, u32),
        background: [f64; 4],
    ) -> Option<wgpu::Texture> {
        let (_, draws, camera, _) = l.flow_below.iter().find(|n| n.0 == offset)?;
        Some(self.realise_moment(*camera, size, background, draws))
    }

    pub(super) fn decoded_neighbour(
        &self,
        l: &CompLayerDraw,
        offset: i32,
    ) -> Option<wgpu::Texture> {
        let n = l.neighbours.iter().find(|n| n.0 == offset)?;
        let (format, colour_space) = match &l.source {
            DrawSource::Pixels {
                format,
                colour_space,
                ..
            } => (*format, colour_space.clone()),
            _ => (lumit_media::decode::PixelFormat::Srgb8, None),
        };
        let upload = |rgba: &[u8], nw, nh| self.upload_source(rgba, nw, nh, format, &colour_space,false);
        let picture = match self.flow.map(|f| f.try_borrow_mut()) {
            Some(Ok(mut kept)) => kept
                .neighbours
                .pictures(
                    &self.ctx,
                    self.colour_config,
                    std::slice::from_ref(n),
                    format,
                    &colour_space,
                    upload,
                )
                .pop()
                .map(|(_, t)| t),
            _ => Some(upload(&n.1, n.2, n.3)),
        };
        match l.premultiplied() {
            true => picture,
            false => picture.map(|t| self.fx.premultiply(&self.ctx, &t)),
        }
    }

    pub(super) fn let_go_of_kept(&self) {
        if let Some(Ok(mut flow)) = self.flow.map(|f| f.try_borrow_mut()) {
            flow.neighbours = NeighbourTextures::default();
            flow.auxiliary_textures.clear();
        }
        crate::gpufx_timewarp::let_go(self.fx);
        lumit_gpu::fx::denoise::DenoiseKernels::let_go(self.fx);
        lumit_gpu::fx::clone_deformer::CloneDeformerKernels::let_go(self.fx);
        self.fx.let_go_of_lens_scatter();
    }
}

struct Kept {
    id: u128,
    /// The decoded frame. Held weakly, so keeping a picture never keeps a
    /// frame the cache has let go; while the handle lives, no other frame can
    /// be at its address, so the address is the frame's name.
    pixels: Weak<Vec<u8>>,
    name: Option<u128>,
    read: Read,
    picture: wgpu::Texture,
    charge: lumit_budget::Reservation,
    used: u64,
    asks: u64,
}

struct KeptResident {
    source: wgpu::Texture,
    colour_space: Option<String>,
    picture: wgpu::Texture,
    _held: lumit_budget::Reservation,
    used: u64,
}
impl Kept {
    fn held(&self) -> bool {
        self.name.is_some() || self.pixels.strong_count() > 0
    }

    fn saves(&self, frame: u64) -> u64 {
        match self.used == frame {
            true => self.asks.saturating_mul(self.charge.bytes()),
            false => 0,
        }
    }
}

struct KeptField {
    between: [wgpu::Texture; 2],
    field: wgpu::Texture,
    held: lumit_budget::Reservation,
    last: u64,
}

type Read = (
    u32,
    u32,
    lumit_media::decode::PixelFormat,
    Option<String>,
    bool,
);

/// The kept pictures. One stays while its frame is held and it was used in
/// this frame or the one before, which covers a window of neighbours and a
/// still alike.
#[derive(Default)]
pub struct NeighbourTextures {
    kept: Vec<Kept>,
    resident: Vec<KeptResident>,
    fields: Vec<KeptField>,
    last: Option<(uuid::Uuid, u64)>,
    frame: u64,
    /// The colour config and the working format the pictures were made under.
    /// When either changes, nothing kept is the picture it would make now.
    made_under: Option<(Weak<crate::colour::Loaded>, wgpu::TextureFormat)>,
    let_go: bool,
    pressed: bool,
    drawn: Option<(uuid::Uuid, u64)>,
    turned_away: std::collections::HashMap<u128, u64>,
}

impl super::CompositeFlow {
    pub fn next_frame(&mut self, now: (uuid::Uuid, u64)) {
        if self.neighbours.last.replace(now) == Some(now) { return; }
        self.neighbours.next_frame(now);
        self.auxiliary_textures.next_frame();
    }

    /// Fail a frame whose model will not paint rather than draw it with the
    /// built-in engine. Set on the renderer an export writes through.
    pub fn refuse_substitution(&mut self) {
        self.refuse = true;
    }

    pub fn take_refusal(&mut self) -> Option<String> {
        self.refused.take()
    }

    pub fn let_go_of_flow(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.let_go_of_scratch();
        }
    }

    pub fn let_go_of_pictures(&mut self) {
        self.neighbours.resident.clear();
        self.neighbours.kept.clear();
        self.neighbours.fields.clear();
    }
}

impl NeighbourTextures {
    fn next_frame(&mut self, at: (uuid::Uuid, u64)) {
        self.pressed = std::mem::take(&mut self.let_go);
        self.turned_away.clear();
        if self.drawn.replace(at) == Some(at) {
            return;
        }
        self.frame += 1;
        let frame = self.frame;
        self.resident.retain(|k| k.used + 1 >= frame);
        self.kept.retain(|k| k.used + 2 >= frame && k.held());
        self.fields.retain(|f| f.last >= frame);
    }

    pub(super) fn field(
        &mut self,
        now: &wgpu::Texture,
        then: &wgpu::Texture,
    ) -> Option<wgpu::Texture> {
        let mut fields = self.fields.iter_mut();
        let f = fields.find(|f| f.between[0] == *now && f.between[1] == *then)?;
        f.last = f.last.max(self.frame);
        Some(f.field.clone())
    }

    pub(super) fn keep_field(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        between: [&wgpu::Texture; 2],
        field: &wgpu::Texture,
    ) {
        let kept = |t: &&wgpu::Texture| self.kept.iter().any(|k| k.picture == **t);
        if between.iter().all(kept) {
            self.keep_rebuilt(ctx, between, field, 1);
        }
    }

    pub(super) fn keep_rebuilt(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        between: [&wgpu::Texture; 2],
        field: &wgpu::Texture,
        frames: u64,
    ) {
        let bytes = lumit_gpu::texture_bytes(field.format(), field.width(), field.height());
        let most = ctx.ledger().budget(lumit_budget::Tier::Vram) / FIELDS_SHARE;
        let kept: u64 = self.fields.iter().map(|f| f.held.bytes()).sum();
        if ctx.vram_pressure().should_trim() || kept + bytes > most {
            return;
        }
        if let Some(held) = ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes) {
            self.fields.push(KeptField {
                between: between.map(Clone::clone),
                field: field.clone(),
                held,
                last: self.frame + frames,
            });
        }
    }

    fn sync_config(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        config: Option<&Arc<crate::colour::Loaded>>,
    ) {
        let under = (config.map_or_else(Weak::new, Arc::downgrade), ctx.working());
        let same = self
            .made_under
            .as_ref()
            .is_some_and(|(c, f)| c.ptr_eq(&under.0) && *f == under.1);
        if !same {
            self.kept.clear();
            self.resident.clear();
            self.fields.clear();
            self.made_under = Some(under);
        }
    }

    fn resident_picture(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        config: Option<&Arc<crate::colour::Loaded>>,
        source: &wgpu::Texture,
        colour_space: &Option<String>,
        upload: impl FnOnce() -> wgpu::Texture,
    ) -> wgpu::Texture {
        self.sync_config(ctx, config);
        if let Some(kept) = self
            .resident
            .iter_mut()
            .find(|k| k.source == *source && k.colour_space == *colour_space)
        {
            kept.used = self.frame;
            return kept.picture.clone();
        }
        let picture = upload();
        if !ctx.vram_pressure().should_trim() {
            let bytes =
                lumit_gpu::texture_bytes(picture.format(), picture.width(), picture.height());
            if let Some(held) = ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes) {
                self.resident.push(KeptResident {
                    source: source.clone(),
                    colour_space: colour_space.clone(),
                    picture: picture.clone(),
                    _held: held,
                    used: self.frame,
                });
            }
        }
        picture
    }

    pub(super) fn pictures(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        config: Option<&Arc<crate::colour::Loaded>>,
        frames: &[(i32, Arc<Vec<u8>>, u32, u32)],
        format: lumit_media::decode::PixelFormat,
        colour_space: &Option<String>,
        upload: impl Fn(&[u8], u32, u32) -> wgpu::Texture,
    ) -> TextureSamples {
        frames
            .iter()
            .map(|(offset, pixels, w, h)| {
                let read = (*w, *h, format, colour_space.clone(), false);
                (
                    *offset,
                    self.picture(ctx, config, &Arc::clone(pixels).into(), read, || {
                        upload(pixels, *w, *h)
                    }),
                )
            })
            .collect()
    }

    /// The picture of `pixels` read as `read` says: one kept from before
    /// where it is the same frame read the same way, otherwise one `upload`
    /// makes now, which is kept if the governor has room and no pressure.
    fn picture(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        config: Option<&Arc<crate::colour::Loaded>>,
        pixels: &PicturePixels,
        read: Read,
        upload: impl FnOnce() -> wgpu::Texture,
    ) -> wgpu::Texture {
        self.sync_config(ctx, config);
        let found = self.kept.iter_mut().find(|k| {
            k.read == read
                && k.name == pixels.name()
                && (k.name.is_some() || std::ptr::eq(k.pixels.as_ptr(), Arc::as_ptr(pixels)))
        });
        if let Some(k) = found {
            k.asks = if k.used == self.frame { k.asks + 1 } else { 1 };
            k.used = self.frame;
            return k.picture.clone();
        }
        let (w, h) = (read.0, read.1);
        let picture = upload();
        // A frame nobody holds any more will never be asked for again.
        self.kept.retain(Kept::held);
        // Under pressure nothing new is kept until one frame asks for it twice.
        let bytes = lumit_gpu::texture_bytes(picture.format(), w, h);
        let most = ctx.ledger().budget(lumit_budget::Tier::Vram) / KEPT_SHARE;
        let mut kept: u64 = self.kept.iter().map(|k| k.charge.bytes()).sum();
        if bytes <= most && kept + bytes > most {
            self.kept.sort_by_key(|k| std::cmp::Reverse(k.used));
            while kept + bytes > most {
                let Some(k) = self.kept.pop() else { break };
                kept = kept.saturating_sub(k.charge.bytes());
            }
        }
        let name = pixels.name();
        let asks = 1 + name.map_or(0, |n| self.turned_away.get(&n).copied().unwrap_or(0));
        let short = ctx.vram_pressure().should_trim() || kept + bytes > most;
        let reserve = || ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes);
        let mut held = match short && asks == 1 {
            true => None,
            false => reserve(),
        };
        if held.is_none() && asks > 1 && self.swap_for(ctx.ledger(), bytes, asks) {
            held = reserve();
        }
        if let (None, Some(name)) = (&held, name) {
            self.turned_away.insert(name, asks);
        }
        if let Some(held) = held {
            self.kept.push(Kept {
                id: uuid::Uuid::now_v7().as_u128(),
                pixels: if name.is_some() {Weak::new()} else {Arc::downgrade(pixels)},
                name,
                read,
                picture: picture.clone(),
                charge: held,
                used: self.frame,
                asks,
            });
        }
        picture
    }

    fn swap_for(&mut self, ledger: &lumit_budget::Ledger, bytes: u64, asks: u64) -> bool {
        let frame = self.frame;
        let mut room = ledger.free(lumit_budget::Tier::Vram);
        let mut lost = 0u64;
        self.kept.sort_by_key(|k| std::cmp::Reverse(k.saves(frame)));
        let mut stay = self.kept.len();
        while room < bytes {
            let Some(k) = stay.checked_sub(1).and_then(|i| self.kept.get(i)) else {
                return false;
            };
            room = room.saturating_add(k.charge.bytes());
            lost = lost.saturating_add(k.saves(frame));
            stay -= 1;
        }
        if lost >= asks.saturating_mul(bytes) {
            return false;
        }
        for k in self.kept.drain(stay..) {
            if let (true, Some(name)) = (k.used == frame, k.name) {
                self.turned_away.insert(name, k.asks);
            }
        }
        true
    }
}
