use lumit_gpu::composite::{concat_place, invert_place, place_matrix};

type Place = [[f32; 4]; 4];

#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) texels: [u32; 2],
    natural: (f32, f32),
    inset: [f32; 2],
    raster: Place,
}

fn effect_room(
    frame: (f32, f32),
    raster: Place,
    natural: (f32, f32),
    tex: (u32, u32),
) -> Option<[u32; 2]> {
    let [a, c, _, g] = raster[0];
    let [b, d, _, h] = raster[1];
    let [tx, ty, _, k] = raster[3];
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() < 1e-9 {
        return None;
    }
    let leans = (g, h) != (0.0, 0.0);
    let whole = glam::Mat3::from_cols_array_2d(&[[a, c, g], [b, d, h], [tx, ty, k]]);
    let whole = leans.then(|| whole.inverse());
    let back = |x: f32, y: f32| match whole {
        Some(whole) => {
            let p = whole * glam::vec3(x, y, 1.0);
            let far = |v: f32, art: f32| match p.z > 0.0 {
                true => (v / p.z).clamp(-art, 2.0 * art),
                false => 2.0 * art * v.signum(),
            };
            (far(p.x, natural.0), far(p.y, natural.1))
        }
        None => {
            let (x, y) = (x - tx, y - ty);
            ((d * x - b * y) / det, (a * y - c * x) / det)
        }
    };
    let corners = [
        back(0.0, 0.0),
        back(frame.0, 0.0),
        back(0.0, frame.1),
        back(frame.0, frame.1),
    ];
    let reach = |at: fn(&(f32, f32)) -> f32, art: f32| {
        let lo = corners.iter().map(at).fold(f32::INFINITY, f32::min);
        let hi = corners.iter().map(at).fold(f32::NEG_INFINITY, f32::max);
        (-lo).max(hi - art).max(0.0)
    };
    let scale = tex.0 as f32 / natural.0.max(1.0);
    let texels = |px: f32, n: u32| lumit_core::largest_picture::room((px * scale).ceil() as u32, n);
    Some([
        texels(reach(|p| p.0, natural.0), tex.0),
        texels(reach(|p| p.1, natural.1), tex.1),
    ])
}

impl Room {
    fn onto(&self, place: Place) -> Place {
        let moved = place_matrix(
            (self.inset[0], self.inset[1]),
            (0.0, 0.0),
            (100.0, 100.0),
            0.0,
            0.0,
            0.0,
            0.0,
        );
        concat_place(moved, place)
    }

    pub(super) fn as_placed(&self, to_comp: Place) -> Option<Place> {
        Some(self.onto(concat_place(invert_place(self.raster)?, to_comp)))
    }

    pub(super) fn stretched(&self, size: [f32; 2]) -> Place {
        let scale = (
            self.natural.0 / size[0].max(1.0) * 100.0,
            self.natural.1 / size[1].max(1.0) * 100.0,
        );
        self.onto(place_matrix(
            (0.0, 0.0),
            (0.0, 0.0),
            scale,
            0.0,
            0.0,
            0.0,
            0.0,
        ))
    }
}

pub(super) fn raster(p: lumit_gpu::composite::MbSample, pre: Option<Place>) -> Place {
    let own = place_matrix(
        p.position,
        p.anchor,
        p.scale,
        p.rotation_deg,
        p.z,
        p.rotation_x_deg,
        p.rotation_y_deg,
    );
    pre.map_or(own, |pre| concat_place(pre, own))
}

pub(crate) fn round(
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    (natural, origin): ((f32, f32), (f32, f32)),
    (lt, tc): (f64, f64),
    context: &std::sync::Arc<lumit_core::expression::ExpressionContext>,
) -> [u32; 2] {
    let frame = (comp.width as f32, comp.height as f32);
    let tex = (natural.0.ceil() as u32, natural.1.ceil() as u32);
    let placed = crate::placement::drawn(layer, lt, context);
    let placed = super::kept_raster::lifted(placed, Some(origin));
    let pre = crate::placement::parent_world_placement(comp, layer, tc, context.clone());
    effect_room(frame, raster(placed, pre), natural, tex).unwrap_or_default()
}

pub(super) fn of(
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    ((tex_w, tex_h), bent): ((u32, u32), [u32; 2]),
    natural: (f32, f32),
    raster: Place,
) -> Option<Room> {
    let wanted = lumit_core::fx::room::wanted(layer);
    if !wanted && bent == [0; 2] || tex_w == 0 || tex_h == 0 {
        return None;
    }
    let frame = (comp.width as f32, comp.height as f32);
    let asked = match wanted {
        true => effect_room(frame, raster, natural, (tex_w, tex_h)),
        false => None,
    };
    if asked.is_none() && bent == [0; 2] {
        return None;
    }
    let asked = asked.unwrap_or_default();
    let texels = [asked[0].max(bent[0]), asked[1].max(bent[1])];
    let scale = tex_w as f32 / natural.0.max(1.0);
    Some(Room {
        texels,
        natural,
        inset: texels.map(|n| n as f32 / scale),
        raster,
    })
}

pub(super) fn texels(source: &crate::draw::DrawSource) -> Option<Texels> {
    match source {
        crate::draw::DrawSource::Pixels {
            rgba, tex_w, tex_h, ..
        } => Some(((*tex_w, *tex_h), rgba.margin())),
        crate::draw::DrawSource::Resident { texture, .. }
        | crate::draw::DrawSource::Video(texture, _) => {
            Some(((texture.width(), texture.height()), [0; 2]))
        }
        _ => None,
    }
}

type Texels = ((u32, u32), [u32; 2]);

pub(super) fn spare(
    layer: &lumit_core::model::Layer,
    source: &crate::draw::DrawSource,
) -> Option<Texels> {
    texels(source).or(match source {
        crate::draw::DrawSource::Nested { width, height, .. }
            if lumit_core::fx::room::wanted(layer) =>
        {
            Some(((*width, *height), [0; 2]))
        }
        _ => None,
    })
}

pub(super) fn give(
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    draw: &mut crate::draw::CompLayerDraw,
) {
    if !lumit_core::fx::room::wanted(layer) {
        return;
    }
    let placed = lumit_gpu::composite::MbSample {
        position: draw.position,
        anchor: draw.anchor,
        scale: draw.scale,
        rotation_deg: draw.rotation_deg,
        z: draw.z,
        rotation_x_deg: draw.rotation_x_deg,
        rotation_y_deg: draw.rotation_y_deg,
        pre: draw.pre,
    };
    let raster = raster(placed, draw.pre);
    let room =
        spare(layer, &draw.source).and_then(|at| of(comp, layer, at, draw.natural_size, raster));
    if let Some(room) = room {
        draw.fx.set_room(room.texels);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Host {
    pub(super) wrap: Option<Option<crate::placement::BakedPlace>>,
    pub(super) room: Option<Room>,
    pub(super) raster: Option<Place>,
}

impl Host {
    pub(super) fn placed(
        &self,
        how: lumit_core::fx::builtins::MapPlacement,
        size: [f32; 2],
        to_comp: impl FnOnce() -> Option<Place>,
    ) -> Option<Option<Place>> {
        use lumit_core::fx::builtins::MapPlacement;
        Some(match how {
            MapPlacement::Stretch => Some(match self.room {
                Some(room) => room.stretched(size),
                None => self.wrap??.stretched(size),
            }),
            MapPlacement::Centre => self.wrap.flatten().map(|place| place.centred(size)),
            MapPlacement::AsPlaced => {
                let to_comp = to_comp()?;
                Some(match (self.room, self.raster) {
                    (Some(room), _) => room.as_placed(to_comp)?,
                    (None, Some(raster)) => {
                        invert_place(raster).map_or(to_comp, |back| concat_place(back, to_comp))
                    }
                    (None, None) => to_comp,
                })
            }
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Raster {
    pub(super) size: (u32, u32),
    pub(super) natural: (f32, f32),
    pub(super) origin: (f32, f32),
    pub(super) room: Option<Room>,
}

#[derive(Clone, Copy)]
pub(super) struct Seat {
    pub(super) origin: (f32, f32),
    pub(super) to_comp: Place,
}

impl Seat {
    pub(super) fn put(self, d: &mut crate::draw::DofInputDraw, wrapped: bool, now: Option<Raster>) {
        let placed = if wrapped {
            self.to_comp
        } else {
            let Some(now) = now else { return };
            let past = now.room.map_or([0; 2], |r| r.texels);
            let same = d.natural == [now.natural.0, now.natural.1]
                && (d.tex_w, d.tex_h) == now.size
                && past == [0; 2]
                && d.room() == past
                && self.origin == now.origin;
            if same {
                return;
            }
            let inset = now.room.map_or([0.0; 2], |r| r.inset);
            let corner = (
                inset[0] + now.origin.0 - self.origin.0,
                inset[1] + now.origin.1 - self.origin.1,
            );
            place_matrix(corner, (0.0, 0.0), (100.0, 100.0), 0.0, 0.0, 0.0, 0.0)
        };
        d.place = Some(Box::new(crate::draw::MapPlace {
            placed: Some(placed),
            ground: [0.0; 4],
            part: false,
        }));
    }
}
