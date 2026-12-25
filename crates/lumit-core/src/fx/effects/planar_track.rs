//! Planar track (docs/08 §3.87): the handle for a flat surface being
//! followed through a shot.
//!
//! **In plain terms.** Something flat in the shot — a phone screen, a poster, a
//! sign, a laptop lid — is to have your own picture put on it. Drop this on the
//! footage, put the four points round the flat thing, press Analyse. The
//! tracker follows the specks *inside* the quad and works out, frame by frame,
//! how that surface is being stretched by the camera. Then **Create corner
//! pin** puts a Corner pin on whichever layer you name, with its four corners
//! keyframed to sit exactly where the surface is on every frame.
//!
//! **Why it is not a mode on Camera track.** A Camera track gives one answer
//! for a whole clip, keyed to the media file. A Planar track answers *where
//! this surface is*, which is a property of the quad the user drew and not of
//! the file: two of them on one shot are two different answers, and the second
//! would overwrite the first if they shared a store entry.
//!
//! **What is not here.** The status readout is not a parameter, for the reason
//! the Camera track's is not: "tracking, frame 214 of 900" is live job state,
//! and a parameter is something the document saves and the timeline animates.

use crate::fx::{registry::EffectDef, registry::EffectMetadata, schema::EffectSchema};
use lumit_fx_macros::Effect;

use super::camera_track::{DENSITY_DEFAULT, DENSITY_OPTIONS};

/// The **Follow** row's option labels, in index order: what the analysis is
/// asked to follow, and therefore what shape of answer it can give.
///
/// *Surface* is the only one of the three that can produce a real Corner pin.
pub const FOLLOW_OPTIONS: &[&str] = &["Surface", "One point", "Two points"];

pub const FOLLOW_DEFAULT: u32 = 0;

/// The **Follow** index meaning one point: the only one whose answer carries no
/// turn and no growth, and so the only one that writes Position alone.
pub const FOLLOW_ONE_POINT: u32 = 1;

pub const FOLLOW_TWO_POINTS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "planar_track",
    label = "Planar track",
    version = 1,
    category = Utility,
    cost = Trivial,
    roi = Exact,
    // No picture, so no matte — the Camera track's reasoning exactly: this is a
    // handle holding a job, not an image operation.
    matte = false,
)]
pub struct PlanarTrack {
    #[action(label = "Analyse")]
    pub analyse: (),
    #[action(label = "Cancel")]
    pub cancel: (),
    /// Put a Corner pin on [`pin_layer`](Self::pin_layer), keyframed to the
    /// tracked surface. Refused until there is a track to read.
    #[action(label = "Create corner pin")]
    pub pin: (),
    /// Keyframe [`pin_layer`](Self::pin_layer)'s own Position — and, unless
    /// [`follow`](Self::follow) is one point, its Rotation and Scale — to the
    /// movement the track measured. Refused until there is a track to read.
    #[action(label = "Create transform keys")]
    pub transform_keys: (),

    /// What the analysis follows: [`FOLLOW_OPTIONS`]. *Surface* reads the four
    /// corner rows below; the two point options read
    /// [`point1_x`](Self::point1_x), [`point2_x`](Self::point2_x) and
    /// [`region`](Self::region) instead, and the corner rows are left alone
    /// rather than repurposed: the two geometries mean different things.
    #[choice(options = FOLLOW_OPTIONS, default = FOLLOW_DEFAULT, label = "Follow")]
    pub follow: u32,

    /// px@comp: the tracked quad's upper-left corner on the reference
    /// frame. The four corners are the *reference* shape — where the surface is
    /// at the start of the shot — and everything the analysis finds is measured
    /// against them.
    ///
    /// The schema defaults are a nominal 1080p rectangle; a fresh instance is
    /// put on the actual comp by
    /// [`instantiate_for_raster`](crate::fx::builtins::instantiate_for_raster), because a
    /// schema constant cannot know the raster (§1.2).
    #[slider(label = "Upper left x", min = -1920.0, max = 3840.0, default = 660.0, unit = Px)]
    pub upper_left_x: f32,
    #[slider(label = "Upper left y", min = -1080.0, max = 2160.0, default = 370.0, unit = Px)]
    pub upper_left_y: f32,
    /// px@comp: the quad's upper-right corner on the reference frame.
    #[slider(label = "Upper right x", min = -1920.0, max = 3840.0, default = 1260.0, unit = Px)]
    pub upper_right_x: f32,
    #[slider(label = "Upper right y", min = -1080.0, max = 2160.0, default = 370.0, unit = Px)]
    pub upper_right_y: f32,
    /// px@comp: the quad's lower-left corner on the reference frame.
    #[slider(label = "Lower left x", min = -1920.0, max = 3840.0, default = 660.0, unit = Px)]
    pub lower_left_x: f32,
    #[slider(label = "Lower left y", min = -1080.0, max = 2160.0, default = 710.0, unit = Px)]
    pub lower_left_y: f32,
    /// px@comp: the quad's lower-right corner on the reference frame.
    #[slider(label = "Lower right x", min = -1920.0, max = 3840.0, default = 1260.0, unit = Px)]
    pub lower_right_x: f32,
    #[slider(label = "Lower right y", min = -1080.0, max = 2160.0, default = 710.0, unit = Px)]
    pub lower_right_y: f32,

    /// px@comp: the first tracked point on the reference frame, read
    /// when [`follow`](Self::follow) is one of the point options.
    #[slider(label = "Point 1 x", min = -1920.0, max = 3840.0, default = 860.0, unit = Px)]
    pub point1_x: f32,
    #[slider(label = "Point 1 y", min = -1080.0, max = 2160.0, default = 440.0, unit = Px)]
    pub point1_y: f32,
    /// px@comp: the second tracked point, read only when
    /// [`follow`](Self::follow) is *Two points*. It is followed entirely on its
    /// own, so it need not be on the same surface — or the same object — as the
    /// first.
    #[slider(label = "Point 2 x", min = -1920.0, max = 3840.0, default = 1060.0, unit = Px)]
    pub point2_x: f32,
    #[slider(label = "Point 2 y", min = -1080.0, max = 2160.0, default = 640.0, unit = Px)]
    pub point2_y: f32,

    /// How wide each point's search box is, in px@comp: the box is this across,
    /// centred on the point.
    ///
    /// Wide enough to hold some texture, narrow enough to hold only the thing
    /// being followed — a box that reaches past the badge onto the moving
    /// shoulder behind it is asking two objects the same question.
    #[slider(label = "Region size", min = 16.0, max = 400.0, default = 80.0, unit = Px)]
    pub region: f32,

    /// Which layer **Create corner pin** puts its Corner pin on, and which
    /// layer **Create transform keys** keyframes. Unset offers nothing to
    /// press: a pin with no layer to sit on would be a button that silently did
    /// nothing.
    ///
    /// `self_default` is off, deliberately. Pinning the tracked layer to its own
    /// surface is a corner pin that does very nearly nothing, and it is never
    /// what the gesture is for — the picture that goes on the phone is a
    /// different layer.
    ///
    /// One row for both gestures rather than two: it names the layer the track
    /// is being spent on, and a second row would be a second place for the same
    /// answer to be wrong.
    #[layer(label = "Pin layer", self_default = false)]
    pub pin_layer: bool,

    /// How many features the tracker chases inside the quad: [`DENSITY`]'s grid
    /// and per-bucket counts, shared with the Camera track because it is the
    /// same detector being asked the same question.
    #[choice(options = DENSITY_OPTIONS, default = DENSITY_DEFAULT, label = "Feature density")]
    pub density: u32,
    /// Whether the layer's masks exclude regions from tracking *as well as* the
    /// quad. The quad already says where to look; a mask says what to ignore
    /// inside it — the hand over the phone, the reflection crossing the sign.
    #[toggle(default = true, label = "Use masks")]
    pub use_masks: bool,
    #[choice(options = *crate::planes::FRAMES_OPTIONS, default = 0, label = "Frames")]
    pub frames: u32,
}

pub struct PlanarTrackDef;

impl EffectDef for PlanarTrackDef {
    fn schema(&self) -> &'static EffectSchema {
        &<PlanarTrack as EffectMetadata>::SCHEMA
    }

    /// Identity, exactly as the Camera track is: it holds a job, not a value.
    fn is_image_op(&self) -> bool {
        false
    }
}
