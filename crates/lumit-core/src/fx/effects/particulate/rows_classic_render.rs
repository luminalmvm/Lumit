use super::{sprite_shape, sprite_time};
use crate::fx::points;
use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct ClassicRender {
    /// What a particle is drawn as. All three are the same instanced quad with
    /// a different coverage inside it ([`points::RenderMode`]).
    ///
    /// The option list is [`points::RenderMode::OPTIONS`] rather than a second
    /// copy of the words, so the labels and `RenderMode::from_code` cannot come
    /// to disagree about which index means what.
    #[choice(label = "Mode", options = *points::RenderMode::OPTIONS, default = 0)]
    pub mode: u32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub feather: f32,

    /// What Sprite mode stamps: the Sprite layer's picture, or a ready-made
    /// shape tinted by the particle's colour ([`sprite_shape`]).
    #[choice(label = "Sprite shape", options = *sprite_shape::SpriteShape::OPTIONS, default = 0)]
    pub sprite_shape: u32,

    /// How many points a Star sprite has.
    #[counter(
        label = "Star points",
        min = 4,
        max = 8,
        default = 5,
        hard_min = 4,
        hard_max = 8,
        unit = Raw
    )]
    pub sprite_star_points: i32,

    /// The layer drawn per particle in Sprite mode. **Unset
    /// draws discs** — a render mode must always draw something, which is this
    /// effect's documented deviation from the unset-is-identity convention.
    #[layer(label = "Sprite layer")]
    pub sprite_layer: bool,

    #[choice(label = "Sprite time", options = *sprite_time::OPTIONS, default = 0)]
    pub sprite_time: u32,

    #[counter(label = "Sprite frame", min = 0, max = 100, default = 0, hard_min = 0, unit = Raw)]
    pub sprite_frame: i32,

    /// How long a streak's tail is, seconds: the line runs from `p(t − length)`
    /// to `p(t)`, which is the closed form again and needs no history.
    #[slider(
        label = "Streak length",
        min = 0.0,
        max = 0.1,
        default = 0.02,
        hard_min = 0.0,
        unit = Seconds
    )]
    pub streak_length: f32,

    /// How particles combine with each other where they overlap, by the
    /// layer blend modes verbatim. They then go over the picture together,
    /// as Normal ones always did. An index into
    /// [`BlendMode::ALL`](crate::model::BlendMode::ALL).
    #[choice(
        label = "Particle blend",
        options = *crate::model::BlendMode::NAMES,
        default = 0,
        dividers_after = crate::fx::builtins::CHOICE_UNGROUPED
    )]
    pub particle_blend: u32,

    /// **The budget dial**: the most particles that may be live at
    /// once, and the peak scratch the governor grants against. Over budget the
    /// newest survive. Deliberately **not animatable** — it is a capacity
    /// declaration, like the flare's ray budget, and animating a
    /// capacity would re-key the governor every frame.
    #[counter(
        label = "Max particles",
        min = 1,
        max = 200_000,
        default = points::CAP_DEFAULT,
        hard_min = 1,
        hard_max = points::CAP_HARD,
        unit = Raw
    )]
    pub max_particles: i32,
}
