//! Registration: the list of effects this build has (docs/impl/
//! effect-registry.md §2.6).
//!
//! **In plain terms.** This is the whole of "adding an effect to Lumit": one
//! line, naming the thing that carries the effect's behaviour and the block that
//! declares its controls. The order here is the order the Add-effect menu, the
//! command palette and the preset browser show, so it is deliberately a
//! written list rather than something assembled at start-up in whatever order
//! the linker happened to choose.
//!
//! Effects that are not known when Lumit is compiled — OFX plugins (docs/12),
//! and in time the user's own — arrive through the same [`EffectDef`](crate::fx::
//! EffectDef) trait object at run time. That is the seam this arrangement exists
//! for; nothing here is a closed set any more.
//!
//! Both halves of the catalogue come from this one list: `BUILTIN_DEFS`, the
//! behaviours the frame walk dispatches through, and `BUILTINS`, the
//! declarations the menu and the bridge read. Each line's left side is the
//! effect's behaviour, its right side the parameter block `#[derive(Effect)]`
//! generated the declaration from.

use super::drivers::{
    audio_level::{AudioLevel, AudioLevelDef},
    beat_trigger::{BeatTrigger, BeatTriggerDef},
    clone_index::{CloneIndex, CloneIndexDef},
    colour_cycle::{ColourCycle, ColourCycleDef},
    combine::{Combine, CombineDef},
    expression::{Expression, ExpressionDef},
    layer_points::{LayerPoints, LayerPointsDef},
    math::{Math, MathDef},
    measure::{Measure, MeasureDef},
    points_sample::{PointsSample, PointsSampleDef},
    remap::{Remap, RemapDef},
    ring_wave::{RingWave, RingWaveDef},
    siceliot::{
        Oscillator, OscillatorDef, Random, RandomDef, Stagger, StaggerDef, TimeNode, TimeNodeDef,
        ValueNode, ValueNodeDef, ValueNoise, ValueNoiseDef,
    },
    smooth::{Smooth, SmoothDef},
    split::{Split, SplitDef},
    wiggle::{Wiggle, WiggleDef},
};
use super::effects::{
    accumulation_mb::{AccumulationMb, AccumulationMbDef},
    add_grain::{AddGrain, AddGrainDef},
    angle_control::{AngleControl, AngleControlDef},
    audio::{
        dynamics::{
            compressor::{AudioCompressor, AudioCompressorDef},
            gate::{AudioGate, AudioGateDef},
            limiter::{AudioLimiter, AudioLimiterDef},
        },
        filters::{
            eq::{AudioEq, AudioEqDef},
            graphic_eq::{AudioGraphicEq, AudioGraphicEqDef},
        },
        modulation::{
            chorus::{AudioChorus, AudioChorusDef},
            gain::{AudioGain, AudioGainDef},
            phaser::{AudioPhaser, AudioPhaserDef},
            stereo_width::{AudioStereoWidth, AudioStereoWidthDef},
            tremolo::{AudioTremolo, AudioTremoloDef},
            vibrato::{AudioVibrato, AudioVibratoDef},
            wah::{AudioWah, AudioWahDef},
        },
        repair::{
            declick::{AudioDeclick, AudioDeclickDef},
            deess::{AudioDeess, AudioDeessDef},
            dehum::{AudioDehum, AudioDehumDef},
            denoise::{AudioDenoise, AudioDenoiseDef},
            dereverb::{AudioDereverb, AudioDereverbDef},
        },
        space::{
            delay::{AudioDelay, AudioDelayDef},
            distortion::{AudioDistortion, AudioDistortionDef},
            reverb::{AudioReverb, AudioReverbDef},
        },
        voice::{AudioVoice, AudioVoiceDef},
    },
    audio_spectrum::{AudioSpectrum, AudioSpectrumDef},
    bake_points::{BakePoints, BakePointsDef},
    beam::{Beam, BeamDef},
    bezier_warp::{BezierWarp, BezierWarpDef},
    black_and_white::{BlackAndWhite, BlackAndWhiteDef},
    block_glitch::{BlockGlitch, BlockGlitchDef},
    blur::{Blur, BlurDef},
    brightness::{Brightness, BrightnessDef},
    broadcast_safe::{BroadcastSafe, BroadcastSafeDef},
    camera_track::{CameraTrack, CameraTrackDef},
    card_wipe::{CardWipe, CardWipeDef},
    cdl::{Cdl, CdlDef},
    channel_blur::{ChannelBlur, ChannelBlurDef},
    checkbox_control::{CheckboxControl, CheckboxControlDef},
    chromatic_aberration::{ChromaticAberration, ChromaticAberrationDef},
    clone_deformer::{CloneDeformer, CloneDeformerDef},
    clone_to_points::{CloneToPoints, CloneToPointsDef},
    colour_balance::{ColourBalance, ColourBalanceDef},
    colour_control::{ColourControl, ColourControlDef},
    colour_warper::{ColourWarper, ColourWarperDef},
    combine_channels::{CombineChannels, CombineChannelsDef},
    connect_points::{ConnectPoints, ConnectPointsDef},
    contour_points::{ContourPoints, ContourPointsDef},
    contrast::{Contrast, ContrastDef},
    corner_pin::{CornerPin, CornerPinDef},
    correction::{Correction, CorrectionDef},
    crop::{Crop, CropDef},
    curves::{Curves, CurvesDef},
    custom_controls::{CustomControls, CustomControlsDef},
    custom_shader::{CustomShader, CustomShaderDef},
    datamosh::{Datamosh, DatamoshDef},
    denoise::{Denoise, DenoiseDef},
    depth::{Depth, DepthDef},
    depth_points::{DepthPoints, DepthPointsDef},
    directional_blur::{DirectionalBlur, DirectionalBlurDef},
    displacement_map::{DisplacementMap, DisplacementMapDef},
    dof::{Dof, DofDef},
    dof_pro::{DofPro, DofProDef},
    drop_shadow::{DropShadow, DropShadowDef},
    echo::{Echo, EchoDef},
    emboss::{Emboss, EmbossDef},
    emit_from_image::{EmitFromImage, EmitFromImageDef},
    energy_line::{EnergyLine, EnergyLineDef},
    exposure::{Exposure, ExposureDef},
    extract_channels::{ExtractChannels, ExtractChannelsDef},
    fill::{Fill, FillDef},
    film::{Film, FilmDef},
    find_edges::{FindEdges, FindEdgesDef},
    flash::{Flash, FlashDef},
    flicker::{Flicker, FlickerDef},
    flow_points::{FlowPoints, FlowPointsDef},
    fractal_noise::{FractalNoise, FractalNoiseDef},
    gamma::{Gamma, GammaDef},
    glow::{Glow, GlowDef},
    grade_group::{GradeGroup, GradeGroupDef},
    gradient::{Gradient, GradientDef},
    grid::{Grid, GridDef},
    hologram::{Hologram, HologramDef},
    holographic_foil::{HolographicFoil, HolographicFoilDef},
    hue_saturation::{HueSaturation, HueSaturationDef},
    hue_shift::{HueShift, HueShiftDef},
    intersection_points::{IntersectionPoints, IntersectionPointsDef},
    invert::{Invert, InvertDef},
    iris_wipe::{IrisWipe, IrisWipeDef},
    jolt::{Jolt, JoltDef},
    label_points::{LabelPoints, LabelPointsDef},
    lens_dirt::{LensDirt, LensDirtDef},
    lens_distort::{LensDistort, LensDistortDef},
    lens_flare::{LensFlare, LensFlareDef},
    levels::{Levels, LevelsDef},
    light_leak::{LightLeak, LightLeakDef},
    light_wrap::{LightWrap, LightWrapDef},
    lightning::{Lightning, LightningDef},
    linear_wipe::{LinearWipe, LinearWipeDef},
    luma_fade::{LumaFade, LumaFadeDef},
    lut::{Lut, LutDef},
    math_points::{MathPoints, MathPointsDef},
    matte_key::{MatteKey, MatteKeyDef},
    median::{Median, MedianDef},
    merge::{Merge, MergeDef},
    merge_points::{MergePoints, MergePointsDef},
    mesh_warp::{MeshWarp, MeshWarpDef},
    mirror::{Mirror, MirrorDef},
    mood_lighting::{MoodLighting, MoodLightingDef},
    mosaic::{Mosaic, MosaicDef},
    motion_blur::{MotionBlur, MotionBlurDef},
    move_transition::{MoveTransition, MoveTransitionDef},
    node_graph::{NodeGraph, NodeGraphDef},
    noise::{Noise, NoiseDef},
    ocio::{
        OcioColourSpace, OcioColourSpaceDef, OcioDisplay, OcioDisplayDef, OcioFile, OcioFileDef,
        OcioLook, OcioLookDef,
    },
    offset::{Offset, OffsetDef},
    particulate::{Particulate, ParticulateDef},
    photo_filter::{PhotoFilter, PhotoFilterDef},
    pick_points::{PickPoints, PickPointsDef},
    pixel_sort::{PixelSort, PixelSortDef},
    planar_track::{PlanarTrack, PlanarTrackDef},
    point_control::{PointControl, PointControlDef},
    points_along_path::{PointsAlongPath, PointsAlongPathDef},
    points_field::{PointsField, PointsFieldDef},
    polar_coordinates::{PolarCoordinates, PolarCoordinatesDef},
    posterize::{Posterize, PosterizeDef},
    posterize_time::{PosterizeTime, PosterizeTimeDef},
    radial_blur::{RadialBlur, RadialBlurDef},
    radial_wipe::{RadialWipe, RadialWipeDef},
    radio_waves::{RadioWaves, RadioWavesDef},
    relax_points::{RelaxPoints, RelaxPointsDef},
    remove_background::{RemoveBackground, RemoveBackgroundDef},
    repeat::{RepeatEnd, RepeatEndDef, RepeatStart, RepeatStartDef},
    rgb_split::{RgbSplit, RgbSplitDef},
    ripple::{Ripple, RippleDef},
    roto_brush::{RotoBrush, RotoBrushDef},
    roughen_edges::{RoughenEdges, RoughenEdgesDef},
    saturation::{Saturation, SaturationDef},
    scanlines::{Scanlines, ScanlinesDef},
    scatter::{Scatter, ScatterDef},
    scene_pass::{PartMatte, PartMatteDef, ScenePass, ScenePassDef},
    scribble::{Scribble, ScribbleDef},
    set_channels::{SetChannels, SetChannelsDef},
    set_matte::{SetMatte, SetMatteDef},
    shadow_highlight::{ShadowHighlight, ShadowHighlightDef},
    shake::{Shake, ShakeDef},
    sharpen::{Sharpen, SharpenDef},
    sharpen_simple::{SharpenSimple, SharpenSimpleDef},
    shatter_burst::{ShatterBurst, ShatterBurstDef},
    slices::{Slices, SlicesDef},
    slider_control::{SliderControl, SliderControlDef},
    smoke::{Smoke, SmokeDef},
    sort_points::{SortPoints, SortPointsDef},
    spherize::{Spherize, SpherizeDef},
    split_channels::{SplitChannels, SplitChannelsDef},
    sprite_flare::{SpriteFlare, SpriteFlareDef},
    srgb_curve::{SrgbCurve, SrgbCurveDef},
    stabilise::{Stabilise, StabiliseDef},
    stroke::{Stroke, StrokeDef},
    switch::{Switch, SwitchDef},
    temperature::{Temperature, TemperatureDef},
    template::{TemplateValues, TemplateValuesDef},
    text_to_points::{TextToPoints, TextToPointsDef},
    texturize::{Texturize, TexturizeDef},
    threshold::{Threshold, ThresholdDef},
    tile::{Tile, TileDef},
    time_loop::{TimeLoop, TimeLoopDef},
    time_offset::{TimeOffset, TimeOffsetDef},
    timewarp::{Timewarp, TimewarpDef},
    tint::{Tint, TintDef},
    track_points::{TrackPoints, TrackPointsDef},
    trail::{Trail, TrailDef},
    transform::{Transform, TransformDef},
    transform_points::{TransformPoints, TransformPointsDef},
    tritone::{Tritone, TritoneDef},
    turbulent_displace::{TurbulentDisplace, TurbulentDisplaceDef},
    twirl::{Twirl, TwirlDef},
    type_fill::{TypeFill, TypeFillDef},
    vary_points::{VaryPoints, VaryPointsDef},
    vector_blur::{VectorBlur, VectorBlurDef},
    vegas::{Vegas, VegasDef},
    venetian_blinds::{VenetianBlinds, VenetianBlindsDef},
    vibrancy::{Vibrancy, VibrancyDef},
    vignette::{Vignette, VignetteDef},
    warp::{Warp, WarpDef},
    wave_warp::{WaveWarp, WaveWarpDef},
};

crate::catalogue![
    BlurDef => Blur,
    DirectionalBlurDef => DirectionalBlur,
    RadialBlurDef => RadialBlur,
    SharpenDef => Sharpen,
    SharpenSimpleDef => SharpenSimple,
    // Noise measured and taken out, over the frames either side.
    DenoiseDef => Denoise,
    SpriteFlareDef => SpriteFlare,
    LightWrapDef => LightWrap,
    RgbSplitDef => RgbSplit,
    ChromaticAberrationDef => ChromaticAberration,
    FlashDef => Flash,
    ColourBalanceDef => ColourBalance,
    SaturationDef => Saturation,
    VibrancyDef => Vibrancy,
    VignetteDef => Vignette,
    ExposureDef => Exposure,
    HueShiftDef => HueShift,
    ContrastDef => Contrast,
    GammaDef => Gamma,
    SrgbCurveDef => SrgbCurve,
    TemperatureDef => Temperature,
    LutDef => Lut,
    OcioColourSpaceDef => OcioColourSpace,
    OcioDisplayDef => OcioDisplay,
    OcioLookDef => OcioLook,
    OcioFileDef => OcioFile,
    DofDef => Dof,
    DofProDef => DofPro,
    // The utility batch's blur, at the Blur & sharpen family's end.
    ChannelBlurDef => ChannelBlur,
    VectorBlurDef => VectorBlur,
    TransformDef => Transform,
    // Crop, beside Transform: the two halves of Vegas's Pan/Crop.
    CropDef => Crop,
    GlowDef => Glow,
    LightLeakDef => LightLeak,
    FlickerDef => Flicker,
    ShakeDef => Shake,
    JoltDef => Jolt,
    BlockGlitchDef => BlockGlitch,
    ScanlinesDef => Scanlines,
    DatamoshDef => Datamosh,
    // The distort batch, appended at the Distortion family's end, in
    // docs/08 §3.38–§3.42 order.
    TurbulentDisplaceDef => TurbulentDisplace,
    TileDef => Tile,
    OffsetDef => Offset,
    MirrorDef => Mirror,
    LensDistortDef => LensDistort,
    // Wave 2's Distort I batch, appended at the Distortion family's end, in
    // docs/08 §3.48-§3.52 order.
    CornerPinDef => CornerPin,
    DisplacementMapDef => DisplacementMap,
    PolarCoordinatesDef => PolarCoordinates,
    TwirlDef => Twirl,
    SpherizeDef => Spherize,
    // Wave 2's Distort II batch, appended at the Distortion family's end, in
    // docs/08 §3.53-§3.56 order.
    RippleDef => Ripple,
    WaveWarpDef => WaveWarp,
    BezierWarpDef => BezierWarp,
    WarpDef => Warp,
    MeshWarpDef => MeshWarp,
    // Stabilise, at the Distortion family's end: it moves the picture, as
    // Corner pin does, only by a measured amount.
    StabiliseDef => Stabilise,
    // The Generate family, in docs/08 §3.34–§3.37 order.
    FillDef => Fill,
    GradientDef => Gradient,
    NoiseDef => Noise,
    FractalNoiseDef => FractalNoise,
    // Wave 2's Draw and grain batch, appended at the Generate family's end,
    // in docs/08 §3.73-§3.77 order. All five draw or lay something over the
    // frame rather than change the colour of what is there, which is what the
    // Generate family is for.
    BeamDef => Beam,
    LightningDef => Lightning,
    RadioWavesDef => RadioWaves,
    VegasDef => Vegas,
    AddGrainDef => AddGrain,
    // The mask carriage's consumers, after them and in docs/08 §3.78-§3.79
    // order: the two effects that draw a mask's own line rather than one found
    // in the picture.
    ScribbleDef => Scribble,
    StrokeDef => Stroke,
    // Draws its own light along a line, a mask, a shape or text.
    AudioSpectrumDef => AudioSpectrum,
    EnergyLineDef => EnergyLine,
    // Particulate, at the Generate family's end: it makes its own pixels
    // rather than changing the ones that arrived, which is what the Generate
    // family is for, and it is the first entry to declare a data output
    // beside its picture.
    ParticulateDef => Particulate,
    // Shatter burst beside it: glass shards flying out of a centre, its own
    // pixels drawn over the picture.
    ShatterBurstDef => ShatterBurst,
    // The generators, beside it and for the same reason:
    // they make points rather than pixels, and declare the same Points output.
    GridDef => Grid,
    ScatterDef => Scatter,
    EmitFromImageDef => EmitFromImage,
    PointsAlongPathDef => PointsAlongPath,
    // Points laid out by a formula, on the pieces of a path, and where
    // paths cross.
    MathPointsDef => MathPoints,
    ContourPointsDef => ContourPoints,
    IntersectionPointsDef => IntersectionPoints,
    TextToPointsDef => TextToPoints,
    TrackPointsDef => TrackPoints,
    // The consumers, after the producers they read: the
    // stack effects that take a points wire rather than hand one out.
    CloneToPointsDef => CloneToPoints,
    // What Clone to points drew, changed as one group.
    CloneDeformerDef => CloneDeformer,
    TrailDef => Trail,
    ConnectPointsDef => ConnectPoints,
    PointsFieldDef => PointsField,
    LabelPointsDef => LabelPoints,
    // Rows of words that fill the room a region leaves.
    TypeFillDef => TypeFill,
    // The modifiers: a points wire in and another out.
    VaryPointsDef => VaryPoints,
    PickPointsDef => PickPoints,
    TransformPointsDef => TransformPoints,
    MergePointsDef => MergePoints,
    RelaxPointsDef => RelaxPoints,
    FlowPointsDef => FlowPoints,
    BakePointsDef => BakePoints,
    SortPointsDef => SortPoints,
    EchoDef => Echo,
    // Another layer, a stretch of it played over and over.
    TimeLoopDef => TimeLoop,
    PosterizeTimeDef => PosterizeTime,
    AccumulationMbDef => AccumulationMb,
    MotionBlurDef => MotionBlur,
    TimewarpDef => Timewarp,
    MatteKeyDef => MatteKey,
    // Set matte, at the Utility family's end.
    SetMatteDef => SetMatte,
    // What a 3D precomp knows about its pixels, and a matte from it.
    ScenePassDef => ScenePass,
    PartMatteDef => PartMatte,
    // Set channels, beside it: the same question asked of all four channels
    // rather than only of the alpha.
    SetChannelsDef => SetChannels,
    // Broadcast safe (docs/08 §3.69), after it — a delivery tool rather
    // than a look, which is what Utility is for.
    BroadcastSafeDef => BroadcastSafe,
    // Camera track (docs/08 §3.85), at the Utility family's end. It is a
    // handle for a background analysis rather than an image operation, which is
    // exactly the kind of thing Utility is for.
    CameraTrackDef => CameraTrack,
    // Planar track (docs/08 §3.87), beside it: the same substrate asked
    // a different question — where one flat surface is, rather than where the
    // camera was — and a handle for a background analysis in exactly the same
    // way, which is what puts it here rather than in Distortion beside the
    // Corner pin it writes.
    PlanarTrackDef => PlanarTrack,
    // Roto brush (docs/08 §3.88), after the two tracking handles: it is
    // the third effect in Utility that holds a background job, and the first
    // whose answer is a picture applied where it stands rather than a number
    // another layer reads.
    RotoBrushDef => RotoBrush,
    // Depth (docs/08 §3.104), beside the Camera track and after the Roto
    // brush: the fourth handle for a background job, and the second whose
    // answer is a picture. It sits in Utility and not in Blur beside the
    // Depth of field that reads it, because what it holds is a reading of the
    // shot rather than a look laid over one.
    DepthDef => Depth,
    // The same analysis, drawn as points through a camera.
    DepthPointsDef => DepthPoints,
    // Gas in a box, which the comp's volumetric walk draws.
    SmokeDef => Smoke,
    // Remove background (docs/08 §3.105), beside Depth: the same tier, the
    // same shape and the other thing a model reads out of a shot. A matte
    // rather than a reading, so it draws its answer into the layer's own alpha
    // where Depth draws a grey picture.
    RemoveBackgroundDef => RemoveBackground,
    InvertDef => Invert,
    TintDef => Tint,
    CurvesDef => Curves,
    // A whole grade node, beside the colour effects it gathers up.
    CorrectionDef => Correction,
    CdlDef => Cdl,
    ColourWarperDef => ColourWarper,
    LevelsDef => Levels,
    BrightnessDef => Brightness,
    HueSaturationDef => HueSaturation,
    // Wave 2's Stylise I batch, appended at the Colour family's end, in
    // docs/08 §3.58-§3.63 order. AE files all six under Color Correction and
    // so does Lumit: every one of them is tone or colour maths.
    PosterizeDef => Posterize,
    ThresholdDef => Threshold,
    TritoneDef => Tritone,
    PhotoFilterDef => PhotoFilter,
    BlackAndWhiteDef => BlackAndWhite,
    ShadowHighlightDef => ShadowHighlight,
    // A grade group's place in a member's stack, at the Colour family's end.
    GradeGroupDef => GradeGroup,
    LensFlareDef => LensFlare,
    LensDirtDef => LensDirt,
    FilmDef => Film,
    // Drop shadow, at the Stylise family's end.
    DropShadowDef => DropShadow,
    // Roughen edges (docs/08 §3.57), at the Stylise family's end after it.
    RoughenEdgesDef => RoughenEdges,
    // Wave 2's Stylise II batch, appended at the Stylise family's end, in
    // docs/08 §3.64-§3.68 order. These five really are stylisations — what
    // each does to a frame is change how it *looks*, not what colour a pixel
    // is — which is what puts them here and Stylise I in Colour.
    MedianDef => Median,
    MosaicDef => Mosaic,
    FindEdgesDef => FindEdges,
    EmbossDef => Emboss,
    TexturizeDef => Texturize,
    // Mood lighting (docs/08 §3.98), at the Stylise family's end after
    // them: pools of light laid over the picture rather than a colour
    // moved, which is what puts it here and not in Colour.
    MoodLightingDef => MoodLighting,
    // Pixel sort (docs/08 §3.99), at the Stylise family's end after it. It
    // rearranges the pixels that are already there rather than changing the
    // colour of any of them, which is as squarely Stylise as an effect gets.
    PixelSortDef => PixelSort,
    // Holographic foil, at the Stylise family's end: a surface the picture is
    // printed on, lit, rather than a colour moved.
    HolographicFoilDef => HolographicFoil,
    // Hologram beside it: the same film, replaying a picture with depth.
    HologramDef => Hologram,
    // The Transition family, in docs/08 §3.46–§3.47 order.
    LinearWipeDef => LinearWipe,
    RadialWipeDef => RadialWipe,
    // Wave 2's Transitions batch, appended at the Transition family's
    // end, in docs/08 §3.70-§3.72 order.
    VenetianBlindsDef => VenetianBlinds,
    IrisWipeDef => IrisWipe,
    CardWipeDef => CardWipe,
    LumaFadeDef => LumaFade,
    MoveTransitionDef => MoveTransition,
    SlicesDef => Slices,
    // The one effect whose program the user writes, appended at the
    // Utility family's end: it is a picture operation like any other, and the
    // only thing unusual about it is where its arithmetic came from.
    CustomShaderDef => CustomShader,
    // Beside it, and for a related reason: its rows are a fact about the file
    // under the layer rather than about the effect, so it is the second of the
    // two whose controls are derived rather than declared.
    ExtractChannelsDef => ExtractChannels,
    // The Audio family, in docs/impl/audio-effects.md §4's order: what a
    // hand reaches for first, then the shaping, then the dynamics, then the
    // room, then the movement. Every one of them processes sound and draws
    // nothing, and each files under the same Audio heading a hosted plugin
    // does, which is what FxCategory::Audio is for: the add-effect menus on a
    // clip's header and a track's Effects heading are narrowed to this one
    // family, and offer the built-ins and the installed plugins together.
    AudioGainDef => AudioGain,
    AudioStereoWidthDef => AudioStereoWidth,
    AudioEqDef => AudioEq,
    AudioGraphicEqDef => AudioGraphicEq,
    AudioCompressorDef => AudioCompressor,
    AudioLimiterDef => AudioLimiter,
    AudioGateDef => AudioGate,
    AudioDistortionDef => AudioDistortion,
    AudioDelayDef => AudioDelay,
    AudioReverbDef => AudioReverb,
    AudioChorusDef => AudioChorus,
    AudioPhaserDef => AudioPhaser,
    AudioTremoloDef => AudioTremolo,
    AudioVibratoDef => AudioVibrato,
    AudioWahDef => AudioWah,
    // Repair, last: what takes damage out of a recording rather than adding
    // anything to it.
    AudioDenoiseDef => AudioDenoise,
    AudioDehumDef => AudioDehum,
    AudioDeclickDef => AudioDeclick,
    AudioDeessDef => AudioDeess,
    AudioDereverbDef => AudioDereverb,
    AudioVoiceDef => AudioVoice,
    // The other effect whose arithmetic came from somewhere else: a whole node
    // graph composition applied to this layer, with the graph's Inputs as its
    // rows (docs/impl/node-graph-comp.md §1.3). Beside the Custom shader,
    // because that is the shape of the thing.
    NodeGraphDef => NodeGraph,
    // The Compositing family: the entries only a node graph can hold. They
    // sit before the Controls family for the reason the drivers sit after it -
    // the Add-effect menu groups by first appearance here, and this family is
    // never in that menu at all.
    MergeDef => Merge,
    SwitchDef => Switch,
    // The per-node clock (node-graph-comp.md §5.2): what joins the two
    // pictures is a wire, and what moves one of them in time is this.
    TimeOffsetDef => TimeOffset,
    // A picture into its four channels and back, for work on one channel
    // alone.
    SplitChannelsDef => SplitChannels,
    CombineChannelsDef => CombineChannels,
    // The boxes between these two run several times.
    RepeatStartDef => RepeatStart,
    RepeatEndDef => RepeatEnd,
    // The Controls family, last in the catalogue and so last in the
    // Add-effect menu, which groups by first appearance here. The order
    // inside it is After Effects' own Expression Controls order, which is what
    // a hand arriving from AE will look for.
    SliderControlDef => SliderControl,
    AngleControlDef => AngleControl,
    CheckboxControlDef => CheckboxControl,
    ColourControlDef => ColourControl,
    PointControlDef => PointControl,
    CustomControlsDef => CustomControls,
    // What a placed copy of a graphics template keeps: its own values for
    // the template's controls. Never in the Add-effect menu.
    TemplateValuesDef => TemplateValues,
    // The Drivers family, last of all: a driver is added from the Graph
    // panel's own search rather than from the Add-effect menu, and its entries
    // declare a data signature instead of an image kernel. The order inside it
    // is the order docs/impl/node-graph.md §1.3 lists them.
    WiggleDef => Wiggle,
    AudioLevelDef => AudioLevel,
    ColourCycleDef => ColourCycle,
    MathDef => Math,
    RemapDef => Remap,
    SmoothDef => Smooth,
    // The two halves of one idea (node-graph.md §1.3): a colour taken apart
    // into four numbers, and four numbers put back together as a colour. They
    // sit beside the arithmetic drivers because that is what they are —
    // closed-form, pointwise, no window and no state.
    SplitDef => Split,
    CombineDef => Combine,
    // The first driver that reads data rather than only numbers: a Points
    // stream in, a count and a distance out. Last, because it arrived last and
    // the order here is the order the Graph panel's search shows.
    PointsSampleDef => PointsSample,
    // The family's cross-layer tap: the first driver whose *output* is
    // a stream rather than a number, and the one node that reaches outside the
    // layer its graph belongs to.
    LayerPointsDef => LayerPoints,
    // The box whose outputs are what an expression returns (node-graph.md
    // §1.3). Last, because it arrived last: it declares four static outputs
    // and fills only the ones the result's kind fits each frame, the shape
    // Split has, since a port is a fact about the entry and not the node.
    ExpressionDef => Expression,
    // Which copy a layer is being stamped as by Clone to points. It reads a
    // number the render hands it, which no other driver does.
    CloneIndexDef => CloneIndex,
    // How big another layer's content is, which no other driver reads.
    MeasureDef => Measure,
    // The music as events rather than a level: markers, beats found in the
    // sound, or a band rising past a threshold.
    BeatTriggerDef => BeatTrigger,
    // The Siceliot drivers: Cavalry's value behaviours, each
    // reading the copy Clone to points stamps, as Clone index does.
    StaggerDef => Stagger,
    RandomDef => Random,
    OscillatorDef => Oscillator,
    ValueNoiseDef => ValueNoise,
    RingWaveDef => RingWave,
    // One number to wire into many parameters, and the clock itself: the
    // two convenience drivers, the same for every copy.
    ValueNodeDef => ValueNode,
    TimeNodeDef => TimeNode,
];
