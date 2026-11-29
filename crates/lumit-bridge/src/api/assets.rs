//! Editing what a layer is *made of*, as opposed to where it sits.
//!
//! # In plain terms
//!
//! A solid, a text layer and a camera each have content of their own: a colour
//! and a size, some words, a zoom. Moving or fading such a layer is a transform
//! edit and lives elsewhere; changing what it *says* or what colour it *is*
//! lives here.
//!
//! One asymmetry is worth knowing because it surprises people. Editing a solid
//! changes an **asset** in the Project panel, so every layer using that solid
//! changes with it — that is the point of solids being assets rather than
//! per-layer settings. Editing a text layer changes only that layer.

use flutter_rust_bridge::frb;
use uuid::Uuid;

use crate::api::{effect::BridgeScalar, layer::LayerReference, solid::SolidReference, BridgeError};

pub(crate) mod animators;
pub(crate) mod style;
use style::{paragraph_of, read_paragraph, read_style, style_of};

/// A colour as the document stores it: scene-linear RGBA, which may exceed 1
/// (an HDR tint) or dip below 0 (a lift), so it is not a byte triple.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeColourRgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

/// A text layer's document (v1: one styled run — docs/03 §9.1).
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextDocument {
    pub text: String,
    /// When set, the layer's words come from this expression at each frame
    /// rather than from `text`, which is kept so switching the expression off
    /// restores what was typed.
    pub expression: Option<String>,
    pub keys: Option<crate::api::text_keys::BridgeTextKeys>,
    /// A number shown in place of the words. `text` and `keys` are kept.
    pub number: Option<crate::api::text_keys::BridgeTextNumber>,
    /// Pixel size at natural scale.
    pub size: f64,
    pub fill: BridgeColourRgba,
    /// The mask **on this layer** whose curve the glyphs run along.
    /// Unset lays the line straight, and so does a mask id that names nothing.
    pub path: Option<Uuid>,
    /// How far along that curve the line starts, px@comp, on the composition's
    /// clock like every other animatable channel that crosses here.
    pub path_offset: BridgeScalar,
    /// The animator groups moving the letters separately. Empty is the
    /// ordinary text layer.
    pub animators: Vec<BridgeTextAnimator>,
    /// The font, spacing, scale and outline of the letters.
    pub style: BridgeTextStyle,
    /// Alignment, indents and the room between lines.
    pub paragraph: BridgeParagraphStyle,
}

/// Whether pairs of letters are pulled together by the font's own kerning.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeKerning {
    Off,
    Metrics,
}

/// Capitals: as typed, all capitals, or small capitals for the lower case.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeCaps {
    Normal,
    All,
    Small,
}

/// Where the letters sit against the baseline.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeScript {
    Normal,
    Superscript,
    Subscript,
}

/// Which side the lines of a block line up on.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeTextAlign {
    Left,
    Centre,
    Right,
}

/// How a text layer's letters are set. One style for the whole layer.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextStyle {
    /// The font family as the system lists it. Empty is the built-in Inter.
    pub family: String,
    /// The face inside the family, such as "Bold Italic". Empty is the
    /// family's regular face.
    pub face: String,
    /// A variable font's axes, set for the whole layer on top of the face.
    pub axes: Vec<BridgeFontAxisValue>,
    pub axis_spacing: BridgeAxisSpacing,
    /// Baseline to baseline in px. Unset is auto, 120 % of the size.
    pub leading: Option<f64>,
    pub kerning: BridgeKerning,
    /// Extra space after every letter, in thousandths of an em.
    pub tracking: f64,
    /// Per cent.
    pub scale_x: f64,
    /// Per cent.
    pub scale_y: f64,
    /// Px the letters are lifted off the baseline, positive is up.
    pub baseline_shift: f64,
    pub caps: BridgeCaps,
    pub script: BridgeScript,
    pub faux_bold: bool,
    pub faux_italic: bool,
    pub ligatures: bool,
    /// Off draws the outline alone.
    pub fill_on: bool,
    pub stroke_on: bool,
    pub stroke: BridgeColourRgba,
    /// Px, centred on the letter's edge.
    pub stroke_width: f64,
    /// The outline is drawn over the fill. Off puts the fill on top.
    pub stroke_over: bool,
    /// Every fill, then every outline (or the other way round), not letter by letter.
    pub strokes_together: bool,
    /// A plate behind the words, in its colour with alpha.
    pub plate_on: bool,
    pub plate: BridgeColourRgba,
    /// Px of plate round the words.
    pub plate_padding: f64,
    /// Px, the plate's corners.
    pub plate_radius: f64,
    /// One plate per line rather than one round the block.
    pub plate_lines: bool,
}

/// How the lines of a text layer are laid out against each other. All px.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParagraphStyle {
    pub align: BridgeTextAlign,
    /// Px the words wrap to. Unset is point text.
    pub box_width: Option<f64>,
    /// Stretch every line but a paragraph's last to the box.
    pub justify: bool,
    /// Shrink to fit: no line wraps, and the words are set smaller until the
    /// longest line fits the box. Does nothing without a box.
    pub shrink: bool,
    pub indent_left: f64,
    pub indent_right: f64,
    pub indent_first: f64,
    pub space_before: f64,
    pub space_after: f64,
    /// Px the block is tall. Unset grows it with its lines.
    pub box_height: Option<f64>,
    pub vertical: BridgeVerticalAlign,
}

/// Where the lines sit in a box of fixed height.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeVerticalAlign {
    Top,
    Middle,
    Bottom,
}

/// The style a text layer has before anything is styled.
#[frb(sync)]
#[must_use]
pub fn default_text_style() -> BridgeTextStyle {
    read_style(&lumit_core::text::TextStyle::default())
}

/// The paragraph a text layer has before anything is set.
#[frb(sync)]
#[must_use]
pub fn default_paragraph_style() -> BridgeParagraphStyle {
    read_paragraph(&lumit_core::text::ParagraphStyle::default())
}

/// The font families installed on this machine, sorted for a menu. Not sync,
/// since the first call asks the system for its fonts.
#[must_use]
pub fn text_font_families() -> Vec<String> {
    lumit_text::fonts::families()
}

/// The faces of one family, such as Regular, Bold and Bold Italic. Empty when
/// the family isn't installed here.
#[must_use]
#[allow(clippy::needless_pass_by_value)]
pub fn text_font_faces(family: String) -> Vec<String> {
    lumit_text::fonts::faces(&family)
}

/// What a range selector counts.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSelectorBasis {
    Characters,
    Words,
    CharactersExcludingSpaces,
    Lines,
}

/// How a selector after the first is put together with the ones above it;
/// Subtract is the selector's `invert`.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSelectorCombine {
    Add,
    Intersect,
    Min,
    Max,
    Difference,
}

/// What a Range selector's Start, End and Offset count in.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSelectorUnits {
    Percentage,
    Indexed,
}

/// What a Stagger selector does after Amount's last key.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeStaggerRepeat {
    Once,
    Loop,
    PingPong,
}

/// How a range selector's weight falls off across its range.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSelectorShape {
    Square,
    Ramp,
    Smooth,
    Bounce,
}

/// What a range selector follows: its own range, or the spoken words.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSelectorMode {
    Range,
    Current,
    Said,
    Unsaid,
    Emphasis,
}

/// How a selector picks its letters: by place in the words, or by how near
/// they are to a target layer.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSelectorKind {
    Range,
    Proximity,
    Wiggly,
    Stagger,
}

/// The order a Stagger selector starts its units in.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeStaggerOrder {
    Forward,
    Backward,
    FromCentre,
    FromEdges,
    Random,
}

/// Which stretch of the words an animator reaches, in per cent of the run, or
/// for a Proximity selector which letters are near its target.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeRangeSelector {
    pub start: BridgeScalar,
    pub end: BridgeScalar,
    pub offset: BridgeScalar,
    pub basis: BridgeSelectorBasis,
    pub shape: BridgeSelectorShape,
    pub mode: BridgeSelectorMode,
    /// Seconds a spoken word takes to change.
    pub ease: f64,
    pub kind: BridgeSelectorKind,
    /// The layer a Proximity selector measures from, in the same comp.
    pub target: Option<Uuid>,
    /// Px in the text layer's own pixels.
    pub radius: BridgeScalar,
    pub invert: bool,
    /// Per cent, −100 to 100: After Effects' Ease High and Ease Low on a
    /// Range selector's ramp.
    pub ease_high: BridgeScalar,
    pub ease_low: BridgeScalar,
    /// A Stagger selector: the animation every unit plays (per cent), the
    /// seconds between starts, how the delays are shared out (per cent) and
    /// the order. Its Random order uses `seed`.
    pub amount: BridgeScalar,
    pub delay: BridgeScalar,
    pub delay_ease: BridgeScalar,
    pub order: BridgeStaggerOrder,
    /// A Stagger selector's bounce: amplitude (0 is none), swings a second
    /// and how fast it dies away.
    pub bounce_amplitude: BridgeScalar,
    pub bounce_frequency: BridgeScalar,
    pub bounce_decay: BridgeScalar,
    /// A Wiggly selector: the range of weights, per cent, how often they
    /// change course a second, how much the letters wander together, per
    /// cent, and which wander.
    pub min_amount: BridgeScalar,
    pub max_amount: BridgeScalar,
    pub wiggles: BridgeScalar,
    pub correlation: BridgeScalar,
    pub seed: u32,
    /// How the selector is put together with the ones above it.
    pub combine: BridgeSelectorCombine,
    /// Per cent or units, for a Range's Start, End and Offset.
    pub units: BridgeSelectorUnits,
    /// A Range's Randomize order, by `seed`.
    pub randomize: bool,
    /// A Stagger's Delay shown in frames; it is seconds either way.
    pub delay_frames: bool,
    /// A Stagger's Delay is the whole spread.
    pub total: bool,
    pub repeat: BridgeStaggerRepeat,
    /// Bounce after Amount's last key only.
    pub bounce_last: bool,
}

/// One font axis an animator moves its letters along: a tag such as `wght`
/// and the place on it, in the font's own numbers.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeAnimatorAxis {
    pub tag: String,
    pub value: BridgeScalar,
}

/// A place the whole layer is set at on one of its font's axes.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeFontAxisValue {
    pub tag: String,
    pub value: f64,
}

/// How letters make room for each other while animators move them on the
/// font's axes: Variable font spacing.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAxisSpacing {
    Adaptive,
    PerCharacter,
    Default,
}

/// One axis of a variable font, as the Text panel shows it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeFontAxis {
    /// The four-letter tag, such as `wght`.
    pub tag: String,
    /// What the font calls it, such as "Weight".
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// The font's own default place on it.
    pub default_value: f64,
    /// Where the chosen face sits on it, which an unset axis reads as.
    pub face: f64,
    /// An axis the font asks not to be shown.
    pub hidden: bool,
}

/// The axes of a family's face: empty for a font that doesn't vary, or one
/// not installed here. Not sync, since it may read the font's file.
#[must_use]
#[allow(clippy::needless_pass_by_value)]
pub fn text_font_axes(family: String, face: String) -> Vec<BridgeFontAxis> {
    lumit_text::fonts::axes(&family, &face)
        .into_iter()
        .map(|a| BridgeFontAxis {
            tag: a.tag,
            name: a.name,
            min: a.min,
            max: a.max,
            default_value: a.default,
            face: a.face,
            hidden: a.hidden,
        })
        .collect()
}

/// The installed families with axes of their own, for the Text panel's
/// Variable fonts only filter.
#[must_use]
pub fn text_variable_font_families() -> Vec<String> {
    lumit_text::fonts::variable_families()
}

/// One animator group: what a reached letter is asked to do, and the range
/// saying which letters those are.
///
/// Every animator carries all five property groups — the decision entry argues
/// why there is no menu of properties to add them from — defaulted to values
/// that change nothing: no push, no turn, 100 % size, 100 % opacity, no tint.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextAnimator {
    pub name: String,
    pub selector: BridgeRangeSelector,
    /// More selectors after the first, top to bottom.
    pub selectors: Vec<BridgeRangeSelector>,
    /// The eye, and solo.
    pub enabled: bool,
    pub solo: bool,
    /// Per cent: the whole animator's strength.
    pub amount: BridgeScalar,
    /// Another animator whose selection this one follows, by name, and the
    /// seconds it is read later.
    pub follow: Option<String>,
    pub follow_offset: f64,
    /// Degrees of slant and of its axis, thousandths of an em of tracking,
    /// px of blur, and places a character is moved on.
    pub skew: BridgeScalar,
    pub skew_axis: BridgeScalar,
    pub tracking: BridgeScalar,
    pub blur: BridgeScalar,
    pub character_offset: BridgeScalar,
    pub position_x: BridgeScalar,
    pub position_y: BridgeScalar,
    pub rotation: BridgeScalar,
    pub position_z: BridgeScalar,
    pub rotation_x: BridgeScalar,
    pub rotation_y: BridgeScalar,
    pub scale_x: BridgeScalar,
    pub scale_y: BridgeScalar,
    pub opacity: BridgeScalar,
    pub fill_r: BridgeScalar,
    pub fill_g: BridgeScalar,
    pub fill_b: BridgeScalar,
    /// Per cent, the box behind the reached letters, and its colour.
    pub box_opacity: BridgeScalar,
    pub box_r: BridgeScalar,
    pub box_g: BridgeScalar,
    pub box_b: BridgeScalar,
    /// The font axes the reached letters are set along, at most eight on a
    /// layer.
    pub axes: Vec<BridgeAnimatorAxis>,
    /// The property groups the animator lists, in the order added; `None`
    /// lists them all.
    pub properties: Option<Vec<String>>,
}

/// Animators as a user preset's text, their keys moved back by `from` so the
/// first one lands where the preset is later put.
///
/// # Errors
/// A time or key the document cannot hold.
#[allow(clippy::needless_pass_by_value)]
pub fn text_animators_to_json(
    animators: Vec<BridgeTextAnimator>,
    from: crate::api::effect::BridgeRational,
) -> Result<String, BridgeError> {
    let offset = lumit_core::time::Rational::new(from.num, from.den)
        .map_err(|_| BridgeError::InvalidTime)?;
    let core = animators
        .into_iter()
        .map(|a| animators::animator_from(a, offset))
        .collect::<Result<Vec<_>, _>>()?;
    serde_json::to_string_pretty(&core).map_err(|_| BridgeError::InvalidPreset)
}

/// A user preset's animators, their keys moved on by `at`.
///
/// # Errors
/// Text that is not a list of animators.
#[allow(clippy::needless_pass_by_value)]
pub fn text_animators_from_json(
    json: String,
    at: crate::api::effect::BridgeRational,
) -> Result<Vec<BridgeTextAnimator>, BridgeError> {
    let offset =
        lumit_core::time::Rational::new(at.num, at.den).map_err(|_| BridgeError::InvalidTime)?;
    let core: Vec<lumit_core::text::TextAnimator> =
        serde_json::from_str(&json).map_err(|_| BridgeError::InvalidPreset)?;
    Ok(core
        .iter()
        .map(|a| animators::read_animator(a, offset))
        .collect())
}

/// A solid asset's definition.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeSolidDef {
    pub name: String,
    pub colour: BridgeColourRgba,
    pub width: u32,
    pub height: u32,
}

/// One line of a laid out block.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextBlockLine {
    /// The index of the line's first character in the whole text, counted in
    /// characters.
    pub start: u32,
    /// The baseline, measured down from the layer's top edge.
    pub baseline: f64,
    /// The x of every gap between the line's letters, one more than it has
    /// characters. The break that ends a line isn't one of them.
    pub carets: Vec<f64>,
}

/// Where a block of text sits inside its layer, in layer pixels. Styled or
/// not, one line or several, it's the engine's own layout.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextBlock {
    /// The layer's size: the raster the engine draws the block into.
    pub width: f64,
    pub height: f64,
    /// How far a caret reaches above and below a baseline.
    pub ascent: f64,
    pub descent: f64,
    /// The left and right edges of the words' own box.
    pub left: f64,
    pub right: f64,
    /// One per line, top to bottom. There is always at least one.
    pub lines: Vec<BridgeTextBlockLine>,
}

/// Lay out `text` the way the engine draws it in this style, with or without
/// the room animators get round it, and `boxed` when an animator draws boxes.
/// The first call with a font loads it.
#[frb(sync)]
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::needless_pass_by_value)]
pub fn measure_text(
    text: String,
    size: f64,
    style: BridgeTextStyle,
    paragraph: BridgeParagraphStyle,
    animated: bool,
    boxed: bool,
) -> BridgeTextBlock {
    let (style, paragraph) = (style_of(style), paragraph_of(paragraph));
    let l = lumit_text::layout(
        &lumit_text::TextBlock {
            text: &text,
            size: size as f32,
            // The colour doesn't move a letter.
            fill: lumit_core::model::LinearColour::BLACK,
            style: &style,
            paragraph: &paragraph,
            boxed,
        },
        animated,
    );
    BridgeTextBlock {
        width: f64::from(l.width),
        height: f64::from(l.height),
        ascent: f64::from(l.ascent),
        descent: f64::from(l.descent),
        left: f64::from(l.left),
        right: f64::from(l.right),
        lines: l
            .lines
            .into_iter()
            .map(|line| BridgeTextBlockLine {
                start: u32::try_from(line.start).unwrap_or(u32::MAX),
                baseline: f64::from(line.baseline),
                carets: line.carets.into_iter().map(f64::from).collect(),
            })
            .collect(),
    }
}

impl LayerReference {
    /// This layer's text document, or `None` when it is not a text layer.
    #[frb(sync)]
    pub fn get_text(&self) -> Result<Option<BridgeTextDocument>, BridgeError> {
        let layer = self.item()?;
        let offset = layer.start_offset.0;
        let lumit_core::model::LayerKind::Text { document } = layer.kind else {
            return Ok(None);
        };
        Ok(Some(BridgeTextDocument {
            text: document.text,
            expression: document.expression,
            keys: crate::api::text_keys::read(document.keys.as_deref(), offset),
            number: crate::api::text_keys::read_number(document.number.as_deref(), offset),
            size: document.size,
            fill: colour_of(document.fill),
            path: document.path,
            path_offset: BridgeScalar::read_at(&document.path_offset, offset),
            animators: document
                .animators
                .iter()
                .map(|a| animators::read_animator(a, offset))
                .collect(),
            style: read_style(&document.style),
            paragraph: read_paragraph(&document.paragraph),
        }))
    }

    /// Replace a text layer's document — one op, exactly invertible.
    ///
    /// The whole document rather than a field at a time, for the same reason
    /// every other edit here takes a whole value: retyping a word and changing
    /// its size is one action to the user and should be one undo step.
    ///
    /// **Adding the first animator moves the anchor with it**. An
    /// animated line is drawn into a box one text size larger a side, with the
    /// words that far in, so a letter has somewhere to drop in from — and the
    /// anchor is a fixed coordinate in the layer's own pixels, so without this
    /// the words would jump by that margin the moment the first animator
    /// arrived. Removing the last one puts it back. One `Op::Batch`, so it is
    /// one undo step: the same rule as typing, where committing the document
    /// and the pivot separately made `Ctrl+Z` undo a pivot nobody had moved.
    ///
    /// A change of size, style or paragraph moves the anchor the same way, so
    /// the first baseline stays where it is on screen, at the side the lines
    /// line up on. An outline then grows round the letters, and centred text
    /// that is tracked out grows both ways.
    #[frb(sync)]
    pub fn set_text(&self, document: BridgeTextDocument) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Text { document: before } = &layer.kind else {
            return Err(BridgeError::NotText);
        };
        let offset = layer.start_offset.0;
        let after = text_document_of(document, offset)?;
        let shift = lumit_text::restyle::shift(before, &after);

        let set = lumit_core::ops::Op::SetTextDocument {
            comp: self.comp_id,
            layer: self.layer_id,
            document: after,
            graph: None,
        };
        if shift == (0.0, 0.0) {
            return self.commit(set);
        }
        let mut ops = vec![set];
        for (prop, mut property, shift) in [
            (
                lumit_core::model::TransformProp::AnchorX,
                layer.transform.anchor_x.clone(),
                shift.0,
            ),
            (
                lumit_core::model::TransformProp::AnchorY,
                layer.transform.anchor_y.clone(),
                shift.1,
            ),
        ] {
            shift_property(&mut property, shift);
            ops.push(lumit_core::ops::Op::SetTransformProperty {
                comp: self.comp_id,
                layer: self.layer_id,
                prop,
                animation: property.animation,
            });
        }
        self.commit(lumit_core::ops::Op::Batch { ops })
    }

    /// Replace a text layer's document **and its anchor and position
    /// together**, as one op.
    ///
    /// For the end of a typing session, which is one action to the user and has
    /// to be one undo step. It is two edits underneath — what the line says, and
    /// the pivot moving to the middle of the line it turned out to be, with
    /// Position compensating so the line does not shift — and committing them
    /// separately made `Ctrl+Z` undo a pivot nobody had moved before it undid
    /// the typing.
    #[frb(sync)]
    pub fn set_text_placed(
        &self,
        document: BridgeTextDocument,
        anchor_x: f64,
        anchor_y: f64,
        position_x: f64,
        position_y: f64,
    ) -> Result<(), BridgeError> {
        use lumit_core::model::TransformProp;
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Text { .. } = layer.kind else {
            return Err(BridgeError::NotText);
        };
        let offset = layer.start_offset.0;
        let mut ops = vec![lumit_core::ops::Op::SetTextDocument {
            comp: self.comp_id,
            layer: self.layer_id,
            document: text_document_of(document, offset)?,
            graph: None,
        }];
        for (prop, value) in [
            (TransformProp::AnchorX, anchor_x),
            (TransformProp::AnchorY, anchor_y),
            (TransformProp::PositionX, position_x),
            (TransformProp::PositionY, position_y),
        ] {
            ops.push(lumit_core::ops::Op::SetTransformProperty {
                comp: self.comp_id,
                layer: self.layer_id,
                prop,
                animation: BridgeScalar::Static(value).animation_at(offset)?,
            });
        }
        self.commit(lumit_core::ops::Op::Batch { ops })
    }

    /// **Text to points**: a copy of this Type layer beside it, fitted
    /// with **Emit from image**, so the words become a points stream in the
    /// shape of themselves.
    ///
    /// Fill-sampled rather than walked round the outlines, because that is what
    /// the points family consumes — see the decision entry. The original is
    /// kept, as with Text to shapes, and the copy is one `Op`.
    #[frb(sync)]
    pub fn create_points_from_text(&self) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Text { .. } = layer.kind else {
            return Err(BridgeError::NotText);
        };
        let index = comp
            .layers
            .iter()
            .position(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;

        let mut instance = lumit_core::fx::builtins::instantiate_for_raster(
            "emit_from_image",
            f64::from(comp.width),
            f64::from(comp.height),
        )
        .ok_or(BridgeError::UnknownEffectName)?;

        let mut copy = layer.clone();
        copy.id = Uuid::now_v7();
        copy.name = format!("{} points", layer.name);
        for effect in &mut copy.effects {
            effect.id = Uuid::now_v7();
        }
        lumit_core::grade::versions::respawn(&mut copy.grade_versions);
        // The Source row stays **unset**, which reads this effect's own input —
        // the words underneath it. Pointing it at the copy by name would say
        // the same thing in a way that breaks the moment the layer is renamed
        // or duplicated.
        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, copy.id);
        copy.effects.push(instance);
        crate::edits::solo_on_arrival(&mut copy, comp.layers.iter());

        let new_id = copy.id;
        self.commit(lumit_core::ops::Op::AddLayer {
            comp: self.comp_id,
            index,
            layer: Box::new(copy),
        })?;
        Ok(LayerReference::new(self.project_id, self.comp_id, new_id))
    }

    /// A camera layer's zoom — focal distance in comp pixels, the After Effects
    /// model where the z=0 plane maps 1:1. `None` on any other kind.
    #[frb(sync)]
    pub fn get_camera_zoom(&self) -> Result<Option<BridgeScalar>, BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Camera { zoom, .. } = layer.kind else {
            return Ok(None);
        };
        // Keys on the composition's clock, like every other channel.
        Ok(Some(BridgeScalar::read_at(&zoom, layer.start_offset.0)))
    }

    /// Set a camera's zoom. Animatable, so it takes a whole `BridgeScalar` like
    /// every other curve-capable value.
    #[frb(sync)]
    pub fn set_camera_zoom(&self, zoom: BridgeScalar) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Camera { .. } = layer.kind else {
            return Err(BridgeError::NotCamera);
        };
        let animation = zoom.animation_at(layer.start_offset.0)?;
        self.commit(lumit_core::ops::Op::SetCameraZoom {
            comp: self.comp_id,
            layer: self.layer_id,
            animation,
        })
    }

    /// A camera's non-animatable settings (docs/impl/camera.md §9); `None`
    /// on any other kind.
    #[frb(sync)]
    pub fn get_camera_settings(
        &self,
    ) -> Result<Option<crate::api::layer::BridgeCameraSettings>, BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Camera { options, .. } = &layer.kind else {
            return Ok(None);
        };
        Ok(Some(crate::api::layer::BridgeCameraSettings::of(
            options.settings(),
        )))
    }

    /// Replace a camera's settings as one undo step.
    #[frb(sync)]
    pub fn set_camera_settings(
        &self,
        settings: crate::api::layer::BridgeCameraSettings,
    ) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Camera { .. } = layer.kind else {
            return Err(BridgeError::NotCamera);
        };
        self.commit(lumit_core::ops::Op::SetCameraSettings {
            comp: self.comp_id,
            layer: self.layer_id,
            settings: settings.core(),
        })
    }

    /// Replace whether a layer casts and accepts shadows, as one undo step.
    #[frb(sync)]
    pub fn set_material_settings(
        &self,
        settings: crate::api::layer::BridgeMaterialSettings,
    ) -> Result<(), BridgeError> {
        self.commit(lumit_core::ops::Op::SetMaterialSettings {
            comp: self.comp_id,
            layer: self.layer_id,
            settings: settings.core(),
        })
    }

    /// Replace a light's kind, falloff, aim and shadows as one undo step.
    /// Refused on any other kind of layer.
    #[frb(sync)]
    pub fn set_light_settings(
        &self,
        settings: crate::api::layer::BridgeLightSettings,
    ) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let was = match &layer.kind {
            lumit_core::model::LayerKind::Light { light } => light.settings(),
            _ => return Err(BridgeError::InvalidLayer),
        };
        let mut settings = settings.core(was.legacy_shape);
        // A new falloff on an old light takes After Effects' curves with it.
        if settings.falloff != was.falloff {
            settings.legacy_shape = false;
        }
        self.commit(lumit_core::ops::Op::SetLightSettings {
            comp: self.comp_id,
            layer: self.layer_id,
            settings,
        })
    }

    /// This camera's evaluated placement in the comp at `frame`: the eye, the
    /// effective rotation with a two-node camera's aim already in it, and the
    /// zoom, with a solve link and its parents followed (docs/impl/camera.md
    /// §2). The point of interest comes out of the parent's space the same way.
    /// What the camera tools start a drag from. `None` on any other kind.
    #[frb(sync)]
    pub fn camera_aim_at(
        &self,
        frame: u64,
    ) -> Result<Option<crate::api::layer::BridgeCameraAim>, BridgeError> {
        self.with_camera_at(frame, |doc, comp, layer, t| {
            let pose = lumit_core::track::camera_pose_of(
                doc,
                comp,
                layer,
                t,
                &lumit_render::track::Store,
            )?;
            let context = lumit_core::model::comp_context(doc, comp, t);
            let read = lumit_core::model::context_reader(&context, t);
            let solves = lumit_render::track::solves_for(doc);
            let poi = lumit_core::model::point_of_interest(comp, layer, t, &read, solves)?;
            Some(crate::api::layer::BridgeCameraAim {
                pose: crate::api::layer::BridgeCameraPose::of(pose.pose),
                poi_x: poi.0,
                poi_y: poi.1,
                poi_z: poi.2,
            })
        })
    }

    /// This camera's own placement at `frame`, inside its parents: its eye, and
    /// its turn with a two-node camera's aim and a solve link in it. What a
    /// layer parented to it is placed by. `None` on any other kind.
    #[frb(sync)]
    pub fn camera_own_pose_at(
        &self,
        frame: u64,
    ) -> Result<Option<crate::api::layer::BridgeCameraPose>, BridgeError> {
        self.with_camera_at(frame, |doc, comp, layer, t| {
            let own = lumit_core::track::own_camera_pose_of(
                doc,
                comp,
                layer,
                t,
                &lumit_render::track::Store,
            )?;
            Some(crate::api::layer::BridgeCameraPose::of(own.pose))
        })
    }

    /// The camera's own values that put it at `aim` in the comp at `frame`:
    /// the eye, the rotation rows and the point of interest carried back into
    /// its parent's space, and the camera's Orientation taken off the rows.
    /// What a camera drag writes, so a parented camera lands where the drag
    /// put it. `aim` comes back as it is with no parent and no Orientation.
    #[frb(sync)]
    pub fn camera_own_aim(
        &self,
        frame: u64,
        aim: crate::api::layer::BridgeCameraAim,
    ) -> Result<crate::api::layer::BridgeCameraAim, BridgeError> {
        let own = self.with_camera_at(frame, |doc, comp, layer, t| {
            let context = lumit_core::model::comp_context(doc, comp, t);
            let read = lumit_core::model::context_reader(&context, t);
            let solves = lumit_render::track::solves_for(doc);
            let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
            let orientation = layer.transform.orientation_at(lt, &|p| read(layer, p));
            let back = match lumit_core::model::parent_space(comp, layer, t, &read, solves) {
                Some(space) => Some(space.invert()?),
                None if orientation == (0.0, 0.0, 0.0) && !layer.transform.after_effects_order => {
                    return None
                }
                None => None,
            };
            let p = aim.pose;
            let mut eye = lumit_core::camera::Eye {
                position: (p.x, p.y, p.z),
                rotation_deg: (p.rotation_x, p.rotation_y, p.rotation_z),
                point_of_interest: None,
            };
            let mut poi = (aim.poi_x, aim.poi_y, aim.poi_z);
            if let Some(back) = back {
                eye = back.carry(eye);
                poi = back.point(poi);
            }
            let tr = &layer.transform;
            let rows = (
                read(layer, &tr.rotation_x),
                read(layer, &tr.rotation_y),
                read(layer, &tr.rotation),
            );
            eye.rotation_deg = lumit_core::camera::unoriented(
                orientation,
                eye.rotation_deg,
                tr.after_effects_order,
                rows,
            );
            Some(crate::api::layer::BridgeCameraAim {
                pose: crate::api::layer::BridgeCameraPose {
                    x: eye.position.0,
                    y: eye.position.1,
                    z: eye.position.2,
                    rotation_x: eye.rotation_deg.0,
                    rotation_y: eye.rotation_deg.1,
                    rotation_z: eye.rotation_deg.2,
                    ..p
                },
                poi_x: poi.0,
                poi_y: poi.1,
                poi_z: poi.2,
            })
        })?;
        Ok(own.unwrap_or(aim))
    }

    /// `read` on the document, this layer and comp time `frame`. `None` for a
    /// frame the comp's rate cannot place.
    #[frb(ignore)]
    fn with_camera_at<T>(
        &self,
        frame: u64,
        read: impl FnOnce(
            &std::sync::Arc<lumit_core::model::Document>,
            &lumit_core::model::Composition,
            &lumit_core::model::Layer,
            f64,
        ) -> Option<T>,
    ) -> Result<Option<T>, BridgeError> {
        let doc = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            proj.store.snapshot()
        };
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidComp)?;
        let Some(layer) = comp.layers.iter().find(|l| l.id == self.layer_id) else {
            return Err(BridgeError::InvalidLayer);
        };
        let Ok(t) = comp
            .frame_rate
            .time_of_frame(i64::try_from(frame).unwrap_or(i64::MAX))
        else {
            return Ok(None);
        };
        Ok(read(&doc, comp, layer, t.0.to_f64()))
    }
}

impl SolidReference {
    /// This solid asset's definition.
    #[frb(sync)]
    pub fn get_definition(&self) -> Result<BridgeSolidDef, BridgeError> {
        let solid = self.definition()?;
        Ok(BridgeSolidDef {
            name: solid.name,
            colour: colour_of(solid.colour),
            width: solid.width,
            height: solid.height,
        })
    }

    /// Edit the solid. **Every layer using it changes**, because a solid is an
    /// asset in the Project panel rather than a per-layer setting — which is
    /// what makes "recolour every background at once" one edit.
    #[frb(sync)]
    pub fn set_definition(&self, definition: BridgeSolidDef) -> Result<(), BridgeError> {
        if definition.name.trim().is_empty() {
            return Err(BridgeError::EmptyName);
        }
        self.definition()?;
        self.commit(lumit_core::ops::Op::SetSolidDef {
            def: self.id(),
            name: definition.name,
            colour: linear_of(definition.colour),
            // A solid with no area is not a picture; the op would take it, but
            // nothing would ever draw.
            width: definition.width.max(1),
            height: definition.height.max(1),
        })
    }
}

#[frb(ignore)]
pub(crate) fn colour_of(c: lumit_core::model::LinearColour) -> BridgeColourRgba {
    BridgeColourRgba {
        r: f64::from(c.0[0]),
        g: f64::from(c.0[1]),
        b: f64::from(c.0[2]),
        a: f64::from(c.0[3]),
    }
}

#[frb(ignore)]
/// The document as the model holds it, for every path that writes text.
pub(crate) fn text_document_of(
    document: BridgeTextDocument,
    offset: lumit_core::time::Rational,
) -> Result<lumit_core::model::TextDocument, BridgeError> {
    Ok(lumit_core::model::TextDocument {
        text: document.text,
        // An empty box means no expression, not an expression that says
        // nothing — otherwise clearing the field would leave the layer
        // permanently blank with no way back to its words. Applied here, in
        // the one conversion, so every writer of a text document gets it.
        expression: document.expression.filter(|e| !e.trim().is_empty()),
        keys: crate::api::text_keys::write(document.keys, offset)?,
        number: crate::api::text_keys::write_number(document.number, offset)?,
        size: document.size,
        fill: linear_of(document.fill),
        path: document.path,
        path_offset: lumit_core::anim::Property {
            animation: document.path_offset.animation_at(offset)?,
            extra: serde_json::Map::new(),
        },
        animators: document
            .animators
            .into_iter()
            .map(|a| animators::animator_from(a, offset))
            .collect::<Result<Vec<_>, _>>()?,
        style: Box::new(style_of(document.style)),
        paragraph: paragraph_of(document.paragraph),
        captions: None,
        extra: serde_json::Map::new(),
    })
}

/// Slide an animatable number by `delta` without changing its shape — every
/// keyframe moves by the same amount, so a keyed anchor keeps the animation it
/// had and simply sits somewhere else.
///
/// An expression is left alone: what it evaluates to is the expression's
/// business, and quietly wrapping somebody's sum in an addition would be a
/// worse surprise than a converted layer a few pixels out.
#[frb(ignore)]
pub(crate) fn shift_property(property: &mut lumit_core::anim::Property, delta: f64) {
    use lumit_core::anim::Animation;
    match &mut property.animation {
        Animation::Static(v) => *v += delta,
        Animation::Keyframed(keys) => {
            for k in keys.iter_mut() {
                k.value += delta;
            }
        }
        Animation::Expression(_) => {}
    }
}

pub(crate) fn linear_of(c: BridgeColourRgba) -> lumit_core::model::LinearColour {
    lumit_core::model::LinearColour([c.r as f32, c.g as f32, c.b as f32, c.a as f32])
}
