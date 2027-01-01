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
//! and drawn over. They are charged to the governor while kept, and the oldest
//! go back first when it is short of memory, then Denoise's own spare pictures.
//!
//! Also the field a rebuilt neighbour is handed, which for Follow motion off
//! is one of no motion rather than a measurement.

use std::sync::{Arc, Weak};

use lumit_core::fx::temporal::FlowWant;
use lumit_gpu::fx::temporal::{Fetching, ECHOES_A_PASS};

type TextureSamples = Vec<(i32, wgpu::Texture)>;
use crate::draw::pixels::{Raster, WeakRaster};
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
    pub(super) fn decoded_fields(&self, layer: &CompLayerDraw) -> TextureSamples {
        layer
            .flow_fields
            .iter()
            .filter_map(|(offset, field)| {
                Some((*offset, self.decoded_field(layer, *offset, field)?))
            })
            .collect()
    }

    pub(super) fn resident_neighbours(
        &self,
        layer: &CompLayerDraw,
        now: &wgpu::Texture,
        neighbours: &[(i32, wgpu::Texture)],
        motion: &[i32],
        colour_space: &Option<String>,
    ) -> (TextureSamples, TextureSamples) {
        let mut fields = self.decoded_fields(layer);
        let same = lumit_gpu::same_read::asked();
        let kept = |raw: &wgpu::Texture| {
            let make = || self.resident_picture(raw, colour_space, None, true);
            match self.flow.and_then(|f| f.try_borrow_mut().ok()) {
                Some(mut kept) => kept.neighbours.resident_picture(
                    &self.ctx,
                    self.colour_config,
                    raw,
                    colour_space,
                    make,
                ),
                None => make(),
            }
        };
        let plain = self.input_transform(colour_space).is_none();
        let light = |raw: &wgpu::Texture| {
            if same && plain {
                return kept(raw);
            }
            if same || raw.format() == wgpu::TextureFormat::Rgba16Float {
                return self.engine.linearise_video(&self.ctx, raw, None);
            }
            raw.clone()
        };
        let now = (!motion.is_empty()).then(|| light(now));
        let samples = neighbours
            .iter()
            .map(|(offset, raw)| {
                if let Some(now) = now.as_ref().filter(|_| motion.contains(offset)) {
                    if let Some(field) = self.measure_flow(now, &light(raw), 1.0) {
                        fields.push((*offset, field));
                    }
                }
                if *offset == -1 && fields.iter().any(|(at, _)| at == offset) {
                    if let crate::draw::DrawSource::Resident {
                        coverage: Some(mask),
                        ..
                    } = &layer.source
                    {
                        return (
                            *offset,
                            self.resident_picture(raw, colour_space, Some(mask), true),
                        );
                    }
                }
                (*offset, kept(raw))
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
                self.measure_flow(now, then, if turned { -1.0 } else { 1.0 })
            }
        }
    }

    /// `pixels` as a picture, read as `format` in `colour_space`: the one kept
    /// from before where it is the same frame read the same way, otherwise
    /// one `upload` makes now. `raw` is the eight-bit upload that goes
    /// straight to the composite, a different picture from the linear one.
    /// Uploaded and not kept when the store is in use or there is none.
    pub(super) fn kept_source(
        &self,
        layer: &CompLayerDraw,
        (pixels, name): (&PicturePixels, Option<u128>),
        w: u32,
        h: u32,
        raw: bool,
    ) -> wgpu::Texture {
        let (format, colour_space) = match &layer.source {
            DrawSource::Pixels {
                format,
                colour_space,
                ..
            } => (*format, colour_space),
            _ => (lumit_media::decode::PixelFormat::Srgb8, &None),
        };
        let premultiply = !layer.fx.is_empty() && !layer.premultiplied();
        let upload = || {
            let rgba = self.made(pixels);
            let _upload = lumit_gpu::GpuContext::trace_cpu_phase("source upload");
            if raw {
                return self.upload_codes(&rgba, w, h);
            }
            self.upload_raster(&rgba, w, h, format, colour_space, premultiply)
        };
        let same = SHARED.filter(|_| !raw && lumit_gpu::same_read::asked());
        let read = (w, h, format, colour_space.clone(), raw, premultiply, same);
        self.kept_picture((pixels, name), read, upload)
    }

    fn made(&self, pixels: &PicturePixels) -> Raster {
        let _raster = lumit_gpu::GpuContext::trace_cpu_phase("source pixels");
        pixels.transient()
    }

    fn upload_codes(&self, raster: &Raster, w: u32, h: u32) -> wgpu::Texture {
        match raster {
            Raster::Spans(spans) => self.engine.draw_spans(&self.ctx, spans.runs(), w, h),
            Raster::Bytes(bytes) => self.engine.upload_srgb8(&self.ctx, bytes, w, h),
        }
    }

    fn upload_raster(
        &self,
        raster: &Raster,
        w: u32,
        h: u32,
        format: lumit_media::decode::PixelFormat,
        colour_space: &Option<String>,
        premultiply: bool,
    ) -> wgpu::Texture {
        if !matches!(raster, Raster::Spans(_))
            || !matches!(format, lumit_media::decode::PixelFormat::Srgb8)
        {
            return self.upload_source(&raster.bytes(), w, h, format, colour_space, premultiply);
        }
        let src = self.upload_codes(raster, w, h);
        let ocio = self.input_transform(colour_space);
        match premultiply {
            true => self
                .engine
                .linearise_premultiplied(&self.ctx, &src, ocio, false),
            false => self.engine.linearise_through(&self.ctx, &src, ocio),
        }
    }

    fn kept_picture(
        &self,
        named: (&PicturePixels, Option<u128>),
        read: Read,
        upload: impl FnOnce() -> wgpu::Texture,
    ) -> wgpu::Texture {
        match self.flow.map(|f| f.try_borrow_mut()) {
            Some(Ok(mut flow)) => {
                flow.neighbours
                    .picture(&self.ctx, self.colour_config, named, read, upload)
            }
            _ => upload(),
        }
    }

    pub(super) fn held_picture(
        &self,
        known: (&PicturePixels, Option<u128>),
        read: &Read,
    ) -> Option<wgpu::Texture> {
        let mut flow = self.flow?.try_borrow_mut().ok()?;
        flow.neighbours.sync_config(&self.ctx, self.colour_config);
        flow.neighbours.held(known, read)
    }

    pub(super) fn keep_shrunk(
        &self,
        known: (&PicturePixels, Option<u128>),
        read: Read,
        picture: &wgpu::Texture,
    ) {
        if let Some(Ok(mut flow)) = self.flow.map(|f| f.try_borrow_mut()) {
            let whole = |k: &Kept| matches!(k.read.6, None | SHARED) && k.shows(known);
            flow.neighbours.kept.retain(|k| !whole(k));
            flow.neighbours.keep(&self.ctx, known, read, picture);
        }
    }

    pub(super) fn kept_codes(&self, rgba: &PicturePixels, w: u32, h: u32) -> wgpu::Texture {
        let format = lumit_media::decode::PixelFormat::Srgb8;
        let read = (w, h, format, None, true, false, None);
        self.kept_picture((rgba, None), read, || {
            self.upload_codes(&self.made(rgba), w, h)
        })
    }

    pub(super) fn kept_input(
        &self,
        rgba: &PicturePixels,
        (w, h): (u32, u32),
        format: lumit_media::decode::PixelFormat,
        colour_space: &Option<String>,
        premultiply: bool,
    ) -> wgpu::Texture {
        let same = SHARED.filter(|_| lumit_gpu::same_read::asked());
        let read = (w, h, format, colour_space.clone(), false, premultiply, same);
        self.kept_picture((rgba, rgba.name()), read, || {
            self.upload_raster(&self.made(rgba), w, h, format, colour_space, premultiply)
        })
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
        Some(self.kept_source(l, (&Arc::clone(&n.1).into(), None), n.2, n.3, false))
    }

    pub(super) fn let_go_of_kept(&self, need: u64) {
        if let Some(Ok(mut flow)) = self.flow.map(|f| f.try_borrow_mut()) {
            let frame = flow.neighbours.frame;
            let ledger = self.ctx.ledger();
            if ledger.free(lumit_budget::Tier::Vram) < need {
                flow.neighbours.fields.clear();
                flow.neighbours.resident.clear();
                flow.auxiliary_textures.clear();
            }
            let kept = &mut flow.neighbours.kept;
            kept.sort_by_key(|k| std::cmp::Reverse(k.used));
            let mut trusted = false;
            while ledger.free(lumit_budget::Tier::Vram) < need {
                let Some(k) = kept.pop() else { break };
                trusted |= k.used == frame;
            }
            let all = kept.is_empty();
            flow.neighbours.let_go |= trusted || all;
            if !all {
                return;
            }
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
    pixels: Option<WeakRaster>,
    name: Option<u128>,
    raster: Option<u128>,
    read: Read,
    picture: wgpu::Texture,
    charge: lumit_budget::Reservation,
    used: u64,
    asks: u64,
}

impl Kept {
    fn loose(&self) -> bool {
        self.name.is_none() && self.raster.is_none()
    }

    fn marks(&self) -> [Option<u128>; 3] {
        let address = self.pixels.as_ref().map(WeakRaster::address);
        [address, self.name, self.raster]
    }

    fn held(&self) -> bool {
        self.name.is_some()
            || self.raster.is_some()
            || self.pixels.as_ref().is_some_and(WeakRaster::alive)
    }

    fn shows(&self, (pixels, name): (&PicturePixels, Option<u128>)) -> bool {
        pixels.made().is_some_and(|p| self.made_of(p))
            || name.is_some_and(|n| self.name == Some(n))
            || pixels.name().is_some_and(|n| self.raster == Some(n))
    }

    fn made_of(&self, raster: &Raster) -> bool {
        self.pixels.as_ref().is_some_and(|held| held.is(raster))
    }

    fn saves(&self, frame: u64) -> u64 {
        match self.used == frame {
            true => self.asks.saturating_mul(self.charge.bytes()),
            false => 0,
        }
    }
}

struct KeptResident {
    source: wgpu::Texture,
    colour_space: Option<String>,
    same_read: bool,
    picture: wgpu::Texture,
    _held: lumit_budget::Reservation,
    used: u64,
}

struct KeptField {
    between: [wgpu::Texture; 2],
    share: f32,
    field: wgpu::Texture,
    held: lumit_budget::Reservation,
    last: u64,
}

const SHARED: Option<u128> = Some(1);

type Read = (
    u32,
    u32,
    lumit_media::decode::PixelFormat,
    Option<String>,
    bool,
    bool,
    Option<u128>,
);

/// The kept pictures. One stays while its frame is held or its picture is
/// named, and it was used in one of the last three frames, which covers a
/// window of neighbours, a still and a raster made again alike.
#[derive(Default)]
pub struct NeighbourTextures {
    kept: Vec<Kept>,
    resident: Vec<KeptResident>,
    fields: Vec<KeptField>,
    frame: u64,
    /// The colour config and the working format the pictures were made under.
    /// When either changes, nothing kept is the picture it would make now.
    made_under: Option<(Weak<crate::colour::Loaded>, wgpu::TextureFormat)>,
    let_go: bool,
    pressed: bool,
    drawn: Option<(uuid::Uuid, u64)>,
    turned_away: std::collections::HashMap<u128, u64>,
    marks: std::collections::HashSet<u128>,
    at_most: u64,
    loose: bool,
}

impl super::CompositeFlow {
    pub fn next_frame(&mut self, at: (uuid::Uuid, u64)) {
        if self.neighbours.next_frame(at) {
            self.auxiliary_textures.next_frame();
        }
    }

    pub(crate) fn holds_raster(&mut self, name: u128) -> bool {
        let n = &mut self.neighbours;
        if n.pressed || !n.marks.contains(&name) {
            return false;
        }
        let mut held = false;
        for k in n.kept.iter_mut().filter(|k| k.raster == Some(name)) {
            k.used = n.frame;
            held = true;
        }
        held
    }

    #[cfg(test)]
    pub(crate) fn film_cells(&self) -> Vec<u128> {
        let kept = self.neighbours.kept.iter();
        kept.filter(|k| !matches!(k.read.6, None | SHARED))
            .map(|k| k.id)
            .collect()
    }

    /// Fail a frame whose model will not paint rather than draw it with the
    /// built-in engine. Set on the renderer an export writes through.
    pub fn refuse_substitution(&mut self) {
        self.refuse = true;
    }

    pub fn take_refusal(&mut self) -> Option<String> {
        let unopened = crate::model::take_unopened().filter(|_| self.refuse);
        self.refused.take().or(unopened)
    }

    pub fn let_go_of_flow(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.let_go_of_scratch();
        }
    }

    pub fn let_go_of_pictures(&mut self) {
        self.neighbours.kept.clear();
        self.neighbours.resident.clear();
        self.neighbours.fields.clear();
        self.auxiliary_textures.clear();
    }
}

impl NeighbourTextures {
    fn next_frame(&mut self, at: (uuid::Uuid, u64)) -> bool {
        self.pressed = std::mem::take(&mut self.let_go);
        self.turned_away.clear();
        if self.drawn.replace(at) == Some(at) {
            return false;
        }
        self.frame += 1;
        let frame = self.frame;
        self.resident.retain(|k| k.used + 1 >= frame);
        self.kept.retain(|k| k.used + 2 >= frame && k.held());
        self.fields.retain(|f| f.last >= frame);
        self.marks.clear();
        self.marks
            .extend(self.kept.iter().flat_map(Kept::marks).flatten());
        self.at_most = self.kept_bytes();
        self.loose = self.kept.iter().any(Kept::loose);
        true
    }

    pub(super) fn field(
        &mut self,
        (now, then): (&wgpu::Texture, &wgpu::Texture),
        share: f32,
    ) -> Option<wgpu::Texture> {
        let same = |f: &&mut KeptField| f.share.to_bits() == share.to_bits();
        let mut fields = self.fields.iter_mut().filter(same);
        let f = fields.find(|f| f.between[0] == *now && f.between[1] == *then)?;
        f.last = f.last.max(self.frame);
        Some(f.field.clone())
    }

    pub(super) fn keep_field(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        between: [&wgpu::Texture; 2],
        (field, share): (&wgpu::Texture, f32),
    ) {
        let kept = |t: &&wgpu::Texture| self.kept.iter().any(|k| k.picture == **t);
        if between.iter().all(kept) {
            self.keep_rebuilt(ctx, between, (field, share), 1);
        }
    }

    pub(super) fn keep_rebuilt(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        between: [&wgpu::Texture; 2],
        (field, share): (&wgpu::Texture, f32),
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
                share,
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
        make: impl FnOnce() -> wgpu::Texture,
    ) -> wgpu::Texture {
        self.sync_config(ctx, config);
        let same_read = lumit_gpu::same_read::asked();
        if let Some(kept) = self.resident.iter_mut().find(|k| {
            k.source == *source && k.colour_space == *colour_space && k.same_read == same_read
        }) {
            kept.used = self.frame;
            return kept.picture.clone();
        }
        let picture = make();
        if !ctx.vram_pressure().should_trim() {
            let bytes =
                lumit_gpu::texture_bytes(picture.format(), picture.width(), picture.height());
            if let Some(held) = ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes) {
                self.resident.push(KeptResident {
                    source: source.clone(),
                    colour_space: colour_space.clone(),
                    same_read,
                    picture: picture.clone(),
                    _held: held,
                    used: self.frame,
                });
            }
        }
        picture
    }

    /// The picture of `pixels` read as `read` says: one kept from before
    /// where it is the same frame read the same way, otherwise one `upload`
    /// makes now, which is kept if the governor has room and no pressure.
    fn picture(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        config: Option<&Arc<crate::colour::Loaded>>,
        known: (&PicturePixels, Option<u128>),
        read: Read,
        upload: impl FnOnce() -> wgpu::Texture,
    ) -> wgpu::Texture {
        self.sync_config(ctx, config);
        if let Some(held) = self.held(known, &read) {
            return held;
        }
        let picture = upload();
        self.keep(ctx, known, read, &picture);
        picture
    }

    fn held(
        &mut self,
        known: (&PicturePixels, Option<u128>),
        read: &Read,
    ) -> Option<wgpu::Texture> {
        let marks = [known.0.made().map(Raster::address), known.1, known.0.name()];
        if !marks.iter().flatten().any(|m| self.marks.contains(m)) {
            return None;
        }
        let frame = self.frame;
        let mut kept = self.kept.iter_mut();
        let k = kept.find(|k| k.shows(known) && k.read == *read)?;
        k.asks = if k.used == frame { k.asks + 1 } else { 1 };
        k.used = frame;
        Some(k.picture.clone())
    }

    fn keep(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        (pixels, name): (&PicturePixels, Option<u128>),
        read: Read,
        picture: &wgpu::Texture,
    ) {
        let (raster, w, h) = (pixels.name(), read.0, read.1);
        // A frame nobody holds any more will never be asked for again.
        if self.loose {
            self.kept.retain(Kept::held);
        }
        // Under pressure nothing new is kept until one frame asks for it twice.
        let bytes = lumit_gpu::texture_bytes(picture.format(), w, h);
        let most = ctx.ledger().budget(lumit_budget::Tier::Vram) / KEPT_SHARE;
        let mut kept = self.at_most;
        if kept + bytes > most {
            kept = self.kept_bytes();
        }
        if bytes <= most && kept + bytes > most {
            self.kept.sort_by_key(|k| std::cmp::Reverse(k.used));
            while kept + bytes > most {
                let Some(k) = self.kept.pop() else { break };
                kept = kept.saturating_sub(k.charge.bytes());
            }
        }
        let asks = 1 + raster.map_or(0, |n| self.turned_away.get(&n).copied().unwrap_or(0));
        let short = ctx.vram_pressure().should_trim() || kept + bytes > most;
        let reserve = || ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes);
        let mut held = match short && asks == 1 {
            true => None,
            false => reserve(),
        };
        if held.is_none() && asks > 1 && self.swap_for(ctx.ledger(), bytes, asks) {
            held = reserve();
        }
        if let (None, Some(name)) = (&held, raster) {
            self.turned_away.insert(name, asks);
        }
        if let Some(held) = held {
            let new = Kept {
                id: uuid::Uuid::now_v7().as_u128(),
                pixels: pixels.made().map(Raster::downgrade),
                name,
                raster,
                read,
                picture: picture.clone(),
                charge: held,
                used: self.frame,
                asks,
            };
            self.at_most = kept + bytes;
            self.marks.extend(new.marks().into_iter().flatten());
            self.loose |= new.loose();
            self.kept.push(new);
        } else {
            self.at_most = kept;
        }
    }

    fn kept_bytes(&self) -> u64 {
        self.kept.iter().map(|k| k.charge.bytes()).sum()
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
            if let (true, Some(name)) = (k.used == frame, k.raster) {
                self.turned_away.insert(name, k.asks);
            }
        }
        true
    }
}
