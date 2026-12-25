use crate::fx::params::CurvePoints;
use crate::fx::points;
use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct ClassicParticle {
    #[slider(min = 0.1, max = 10.0, default = 2.0, hard_min = 0.0, unit = Seconds)]
    pub life: f32,

    #[slider(
        label = "Life jitter",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub life_jitter: f32,

    /// Diameter at birth, px@comp.
    #[slider(min = 0.0, max = 200.0, default = 4.0, hard_min = 0.0, unit = Px)]
    pub size: f32,

    #[slider(
        label = "Size jitter",
        min = 0.0,
        max = 100.0,
        default = 40.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub size_jitter: f32,

    /// Multiplies Size by normalised age. Flat by default: a particle
    /// is the size it was born, all its life.
    #[curve(label = "Size over life", default = [[0.0, 1.0], [1.0, 1.0]])]
    pub size_over_life: CurvePoints,

    /// Multiplies opacity by normalised age. Born solid, dies faded —
    /// which is most of why the default look reads as motes rather than dots.
    #[curve(label = "Opacity over life", default = [[0.0, 1.0], [1.0, 0.0]])]
    pub opacity_over_life: CurvePoints,

    #[curve(label = "Opacity over life", default = [[0.0, 1.0], [1.0, 1.0]])]
    pub life_opacity: CurvePoints,

    /// The colour at birth. Scene-linear, and values above 1 are legal and
    /// useful over a glow (§2.1).
    #[colour(default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub colour: [f32; 4],

    /// The colour at death, blended to over normalised age in working space.
    #[colour(label = "End colour", default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub end_colour: [f32; 4],

    /// Colours between Colour and End colour. None by default, which is the
    /// plain blend from one to the other.
    #[gradient(label = "Colour over life", from = "colour", to = "end_colour")]
    pub colour_over_life: crate::fx::colour_stops::ColourStops,

    #[choice(label = "Colour mixing", options = ["Project", "OKLab", "OKLCh", "RGB"], default = 0)]
    pub colour_mixing: u32,

    /// How far round a particle is drawn. Invisible on a disc; it is Sprite and
    /// Streak that read it.
    #[dial(label = "Rotation", default = 0.0)]
    pub rotation: f32,

    /// How much particles differ from one another in Rotation, degrees: each
    /// takes a draw of ±half of this about it, from the seed.
    ///
    /// A whole turn by default, because that is what a field of sprites wants —
    /// a hundred identical stamps all facing the same way reads as a mistake.
    /// Dial it to zero and Rotation means exactly what it says.
    #[slider(
        min = 0.0,
        max = 360.0,
        default = 360.0,
        hard_min = 0.0,
        hard_max = 360.0,
        unit = Degrees
    )]
    pub rotation_jitter: f32,

    /// How fast that rotation turns, degrees per second.
    #[slider(min = -720.0, max = 720.0, default = 0.0, unit = Degrees)]
    pub spin: f32,

    /// Rotation follows the direction of travel; Spin adds on top.
    #[toggle(label = "Align to motion", default = false)]
    pub align_to_motion: bool,

    /// What runs Size over life: the particle's age, its speed, or a number
    /// of its own. Age is how every project made before this reads.
    #[choice(label = "Size by", options = *points::Drive::OPTIONS, default = 0)]
    pub size_by: u32,

    #[choice(label = "Opacity by", options = *points::Drive::OPTIONS, default = 0)]
    pub opacity_by: u32,

    #[choice(label = "Colour by", options = *points::Drive::OPTIONS, default = 0)]
    pub colour_by: u32,

    /// The speed a Speed drive reads as the left end of its curve, px@comp
    /// per second.
    #[slider(
        label = "Speed min",
        min = 0.0,
        max = 2000.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub speed_min: f32,

    /// The speed a Speed drive reads as the right end, px@comp per second.
    #[slider(
        label = "Speed max",
        min = 0.0,
        max = 2000.0,
        default = 200.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub speed_max: f32,
}
