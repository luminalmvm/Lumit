use super::*;

impl FxCategory {
    /// Sentence-case menu label.
    pub const fn label(self) -> &'static str {
        match self {
            FxCategory::BlurSharpen => "Blur & sharpen",
            FxCategory::Colour => "Colour",
            FxCategory::Distortion => "Distortion",
            FxCategory::Generate => "Generate",
            FxCategory::Textures => "Textures",
            FxCategory::Points => "Points",
            FxCategory::Stylise => "Stylise",
            FxCategory::Temporal => "Temporal",
            FxCategory::Transition => "Transition",
            FxCategory::Utility => "Utility",
            FxCategory::Audio => "Audio",
            FxCategory::Compositing => "Compositing",
            FxCategory::Controls => "Controls",
            FxCategory::Drivers => "Drivers",
            FxCategory::SiceliotDrivers => "Siceliot",
        }
    }

    /// Whether entries here are **drivers**: they make a value rather than a
    /// picture, land on the layer's graph rather than its stack, and are wired
    /// into parameters. The one question every "is this a driver?" asks.
    pub const fn is_driver(self) -> bool {
        matches!(self, FxCategory::Drivers | FxCategory::SiceliotDrivers)
    }

    /// The family this entry is **browsed** under — every category but
    /// [`FxCategory::Drivers`], which browses under [`FxCategory::Controls`].
    ///
    /// The variant stays: it is what tells a driver from an effect, and the
    /// manual's own Drivers pages are written against it. What merges is only
    /// the *grouping* the application shows — the console's and the browser's
    /// heading — because a hand looking for Wiggle looks under the family that
    /// already holds Slider control, and two headings for one idea is one
    /// heading too many. A driver still lands on the layer's graph rather than
    /// its stack; where it is filed says nothing about what it is.
    pub const fn grouping(self) -> FxCategory {
        match self {
            FxCategory::Drivers => FxCategory::Controls,
            other => other,
        }
    }

    /// Every category, in menu order.
    pub const ALL: [FxCategory; 15] = [
        FxCategory::BlurSharpen,
        FxCategory::Colour,
        FxCategory::Distortion,
        FxCategory::Generate,
        FxCategory::Textures,
        FxCategory::Points,
        FxCategory::Stylise,
        FxCategory::Temporal,
        FxCategory::Transition,
        FxCategory::Utility,
        // After the picture's own families, because a menu opened to add a
        // blur is opened to add a blur, and the sound is a different errand.
        FxCategory::Audio,
        // The node graph's own two, before the Controls family: they are added
        // from the graph's console rather than the Add-effect menu, and the
        // menu never offers them at all.
        FxCategory::Compositing,
        // Last, as it is in the Add-effect menu: the menu groups by first
        // appearance in the catalogue, and the Controls family is appended at
        // the end of it.
        FxCategory::Controls,
        // Last of all: a driver is added from the Graph panel's own search
        // rather than from the Add-effect menu, so it sits after the family it
        // is kin to.
        FxCategory::Drivers,
        FxCategory::SiceliotDrivers,
    ];
}
