use crate::anim::Property;
use serde::{Deserialize, Serialize};

/// What a Camera layer is beyond its zoom and placement
/// (docs/impl/camera.md §1). Boxed on the variant for the reason
/// [`crate::model::LightDef`] is: six animatable channels would make Camera the widest
/// variant, and every layer would carry the width.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraOptions {
    #[serde(skip)]
    pub placed: Option<bool>,
    /// One-node aims by its rotation; two-node aims at `point_of_interest`.
    #[serde(default)]
    pub two_node: bool,
    /// Where a two-node camera looks, comp pixels. Kept on a one-node camera
    /// too, so switching node types loses nothing.
    #[serde(default = "CameraOptions::zero3")]
    pub point_of_interest: [Property; 3],
    #[serde(default)]
    pub depth_of_field: bool,
    /// Distance from the eye to the sharp plane, comp pixels.
    #[serde(default = "Property::zero")]
    pub focus_distance: Property,
    /// Circle-of-confusion scale, comp pixels (docs/impl/camera.md §5).
    #[serde(default = "Property::zero")]
    pub aperture: Property,
    /// Percent; 100 is the full circle of confusion.
    #[serde(default = "CameraOptions::hundred")]
    pub blur_level: Property,
    /// Focus distance follows zoom while set; the dialog writes both.
    #[serde(default)]
    pub lock_to_zoom: bool,
    /// The sensor's width in millimetres, the presentation unit the settings
    /// dialog converts zoom through. Never read by the renderer.
    #[serde(default = "CameraOptions::film")]
    pub film_size_mm: f64,
    /// How many comp pixels make a metre, so the comp's 3D layers have a
    /// distance a lens effect can read (Scene depth).
    #[serde(default = "CameraOptions::ppm")]
    pub px_per_metre: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<Box<crate::camera_lens::CameraLens>>,
}

impl CameraOptions {
    /// Puts the default camera's focus about 2.7 m away, a usual shooting
    /// distance.
    pub const DEFAULT_PX_PER_METRE: f64 = 1000.0;

    fn ppm() -> f64 {
        Self::DEFAULT_PX_PER_METRE
    }
    fn zero3() -> [Property; 3] {
        [Property::zero(), Property::zero(), Property::zero()]
    }
    fn hundred() -> Property {
        Property::fixed(100.0)
    }
    fn film() -> f64 {
        crate::camera::FILM_MM
    }

    /// A fresh camera's options: looking at `at` from `zoom` away, focused on
    /// that plane, with the aperture that reads f/5.6.
    #[must_use]
    pub fn fresh(zoom: f64, at: (f64, f64, f64)) -> Self {
        Self {
            two_node: false,
            point_of_interest: [
                Property::fixed(at.0),
                Property::fixed(at.1),
                Property::fixed(at.2),
            ],
            depth_of_field: false,
            focus_distance: Property::fixed(zoom),
            aperture: Property::fixed(crate::camera::default_aperture(zoom)),
            blur_level: Self::hundred(),
            lock_to_zoom: false,
            film_size_mm: Self::film(),
            px_per_metre: Self::ppm(),
            placed: None,
            lens: None,
        }
    }

    #[must_use]
    pub fn settings(&self) -> CameraSettings {
        CameraSettings {
            two_node: self.two_node,
            depth_of_field: self.depth_of_field,
            lock_to_zoom: self.lock_to_zoom,
            film_size_mm: self.film_size_mm,
            px_per_metre: self.px_per_metre,
            lens: self.lens.clone(),
        }
    }

    pub fn set_settings(&mut self, s: CameraSettings) {
        self.two_node = s.two_node;
        self.depth_of_field = s.depth_of_field;
        self.lock_to_zoom = s.lock_to_zoom;
        self.film_size_mm = s.film_size_mm;
        self.px_per_metre = s.px_per_metre;
        self.lens = s.lens;
    }
}

impl Default for CameraOptions {
    fn default() -> Self {
        Self {
            two_node: false,
            point_of_interest: Self::zero3(),
            depth_of_field: false,
            focus_distance: Property::zero(),
            aperture: Property::zero(),
            blur_level: Self::hundred(),
            lock_to_zoom: false,
            film_size_mm: Self::film(),
            px_per_metre: Self::ppm(),
            placed: None,
            lens: None,
        }
    }
}

/// The non-animatable part of a camera, what `Op::SetCameraSettings` carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraSettings {
    pub two_node: bool,
    pub depth_of_field: bool,
    pub lock_to_zoom: bool,
    pub film_size_mm: f64,
    #[serde(default = "CameraOptions::ppm")]
    pub px_per_metre: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<Box<crate::camera_lens::CameraLens>>,
}
