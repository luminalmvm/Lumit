import '../state/camera_rows.dart' show CameraValues;
import '../state/group_clock.dart';
import 'animation_lanes.dart';
// What a layer shows when it is twirled open in the Timeline: the section
// headings, and the property rows under whichever of them are open.
//
// **One list, two halves.** The Timeline is a table: names on the left, lanes on
// the right, and a row of one has to be the same height as the row of the other
// or every bar drifts away from its own layer. So the fold-out is worked out
// *once*, as a list of rows, and each half walks the same list — the outline
// drawing each row's controls, the lane side leaving each row's height. Nothing
// has to be kept in step by hand because there is only one description of it.
//
// **The groups.** Transform always (every layer has one), Effects when the layer
// has any, Audio only when the layer's source actually carries sound
// (docs/07 §4.3), and Retime above them all when the layer has one. Masks are
// not built yet. A group is a heading with
// its own twirl, so opening a layer shows a tidy list of headings and you open
// only the one you want — which is what the spec asks for and what keeps a busy
// comp from becoming a wall of numbers.

import '../state/text_documents.dart';
import 'package:lumit_flutter/state/workspace.dart' show showColourMixingRows;
import 'dart:collection';
import 'dart:typed_data';

import 'package:flutter/services.dart';

import 'package:lumit_flutter/l10n/engine_labels.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/state/copies.dart' show clipHasAuthoredLayer, clipNeedsCoverage, copyRowsWithoutLane, shownClipName;
import '../state/effect_target.dart'
    show EffectTarget, ReactionParts, StackGraphReference;
import 'package:lumit_flutter/state/layer_bounds.dart' show isGeometryOptions, meshKindOf;
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/panels/timeline_capabilities.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/retime.dart';
import 'package:lumit_flutter/src/rust/api/routes.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:uuid/uuid.dart';

import 'audio_routes_frb.dart' show writeSend;
import 'clip_curve_clock.dart';
import 'effect_param_row_frb.dart';
import 'graph_maths.dart';
import 'graph_panel.dart' show DrivenParam;
import 'light_rows_frb.dart';
import 'model_fold_rows.dart';
import 'retime_commands.dart' show canRetimeClip, writeRetimeCurve;
import 'particulate_systems.dart' show effectShownName;
import 'shape_entries.dart';
import 'text_animator_rows_frb.dart';
import 'timeline_metrics_frb.dart' show keyShapeOfSide;
import 'transform_rows_frb.dart';
import 'keyframe_controls_frb.dart' show asKeyed, keysOfScalar, withKeys;
import 'package:lumit_flutter/src/rust/api/layer/tracking.dart';

final class FoldAnimationRow extends LayerFoldRow {
  final LayerFoldRow parent;
  final BridgeAnimationLane lane;
  final List<BridgeScalar> scalars;
  final bool weight;

  final bool expanded;

  FoldAnimationRow withWeightOpen(bool open) =>
      open == expanded ? this : FoldAnimationRow(parent, lane, scalars, false, expanded: open);

  FoldAnimationRow get weightRow => FoldAnimationRow(parent, lane, [lane.weight], true);

  FoldAnimationRow(this.parent, this.lane, this.scalars, this.weight, {this.expanded = false})
      : super(parent.depth + (weight ? 2 : 1), toolClip: parent.toolClip);
}

List<BridgeScalar> animationAxes(LayerFoldRow row) => switch(row) {
  FoldTransformRow(:final group,:final transform)=>[
    for(final a in group.axes)read(transform,a.prop)
  ],
  FoldEffectParamRow(held: _?)=> const [],
  FoldEffectParamRow(:final info,:final param,value:BridgeEffectValue_Float(:final field0))=>[
    field0,
    for (final pair in cachedListPairs(info.name))
      if (pair.x == param.id && info.linkedPairs.contains(pair.stem))
        for (final value in info.values)
          if (value.id == pair.y) if (value.value case BridgeEffectValue_Float(:final field0)) field0
  ],
  FoldEffectParamRow(value:BridgeEffectValue_Colour(:final field0))=>[field0.r,field0.g,field0.b,field0.a],
  FoldEffectParamRow(value:BridgeEffectValue_Point(:final field0))=>[field0.x,field0.y],
  FoldShapeValueRow(:final item?,:final value,:final stop) when isColourValue(value)=>[
    for(final channel in const [0,1,2])
      shapeScalarOf(item,value,stop:shapeSlot(value,stop,channel))
  ],
  FoldEffectParamRow(value:BridgeEffectValue_Seed(:final field0))=>[field0],
  FoldAnimationRow() => const [],
  FoldRetimeRow(:final scalar) when scalar.baseCurve is BridgeScalar_Expression => const [],
  FoldTextRow(:final source) when !source.counts => const [],
  _=>[if(foldRowScalar(row) case final s?)s],
};

bool foldRowIsColour(LayerFoldRow row) => switch (row) {
  FoldTransformRow(:final group) => group.colour,
  FoldEffectParamRow(value: BridgeEffectValue_Colour()) => true,
  FoldShapeValueRow(:final value) => isColourValue(value),
  _ => false,
};

Iterable<FoldAnimationRow> animationChildren(
    LayerFoldRow row, String id, Set<String> open) sync* {
  final axes = animationAxes(row);
  if (axes.isEmpty) return;
  for (final lane in axes.first.lanes) {
    final parts = [
      for (final axis in axes)
        if (axis.lane(lane.id.toString()) case final l?) l.value
    ];
    final expanded = open.contains(lanePath(foldRowPath(id, row), lane, false));
    final child = FoldAnimationRow(row, lane, parts, false, expanded: expanded);
    yield child;
    if (expanded) yield child.weightRow;
  }
}

FoldEffectParamRow? effectRowOf(LayerFoldRow row) => switch (row) {
      FoldAnimationRow(:final parent) ||
      FoldExpressionRow(:final parent) =>
        effectRowOf(parent),
      FoldEffectParamRow() => row,
      _ => null,
    };

FoldEffectParamRow? switchedOffRow(LayerFoldRow row, CameraValues camera) =>
    switch (effectRowOf(row)) {
      final own? when switchedOffRows(own.info, camera).off.contains(own.param.id) =>
        own,
      _ => null,
    };

String? switchedOffWhy(FoldEffectParamRow row, CameraValues camera) {
  final (:values, off: _, :why) = switchedOffRows(row.info, camera);
  return waitsForSimulate(row.info.name, row.param.id, values)
      ? l10n.fxNeedsSimulate
      : why[row.param.id];
}

List<LayerFoldRow> withAnimationRows(
        List<LayerFoldRow> rows, String id, Set<String> open) => [
      for (final row in rows) ...[row, ...animationChildren(row, id, open)]
    ];

sealed class LayerFoldRow {
  /// How far this row is indented — 1 for a section heading, 2 for a property
  /// under one, 3 for a parameter under an effect.
  final int depth;
  final UuidValue? toolClip;
  const LayerFoldRow(this.depth, {this.toolClip});

  LayerReference toolOwner(LayerReference layer) =>
      toolClip == null ? layer : layer.forGraph(toolClip);

}

final class FoldGroupRow extends LayerFoldRow {
  final bool? shown;

  /// Identifies this group in the open set. Built from ids, not labels, so two
  /// effects of the same kind on one layer open independently.
  final String path;
  final String label;
  final bool open;

  /// Whether the one effect this heading names is enabled - the bypass tick the
  /// heading wears beside its twirl. Null on a heading that is a grouping
  /// rather than an effect (Transform, Effects, a clip's name), which wears
  /// none, and null on every heading whose panel does not offer the tick.
  final bool? enabled;

  /// True when [label] is a name somebody typed (a clip's source, a renamed
  /// effect), which is drawn as typed whatever the label case.
  final bool named;

  final bool? waveform;
  final EffectTarget? effectTarget;

  /// The rows a shut heading holds, so its lane can draw their keys as a
  /// shut layer's bar does ([keysOfRows]). Empty on an open heading, and
  /// on a heading that holds no keyed rows.
  final List<LayerFoldRow> inside;
  const FoldGroupRow({
    required this.path,
    required this.label,
    required this.open,
    required int depth,
    this.enabled,
    this.named = false,
    this.shown,
    this.waveform,
    super.toolClip,
    this.effectTarget,
    this.inside = const [],
  }) : super(depth);
}

/// One transform property group — Position, Scale, and so on — with the
/// layer's transform read once for the whole fold.
final class FoldTransformRow extends LayerFoldRow {
  final TransformGroup group;
  final BridgeTransform transform;
  final BridgeClip? placement;
  const FoldTransformRow(this.group, this.transform, {required int depth, this.placement})
      : super(depth);
}

extension PlacementTransform on BridgeClip {
  BridgeLayerKind get pictureKind => solid != null
      ? BridgeLayerKind.solid
      : sourceIsComp ? BridgeLayerKind.precomp : BridgeLayerKind.footage;

  String? parameterOf(BridgeTransformProp property) =>
      placementTransform?.bindings.where((binding) => binding.$1 == property).firstOrNull?.$2;

  String transformPath(BridgeTransformProp property) =>
      '${effectPath(clipFoldPrefix(id), '${transformEffect ?? id}')}/${parameterOf(property)}';
}

enum ClipSourceField { colour, size, coverage }

final class FoldClipSourceRow extends LayerFoldRow {
  final BridgeClip clip;
  final ClipSourceField field;

  const FoldClipSourceRow(this.clip, this.field, {required int depth}) : super(depth);
}

enum GroupSetting { mode, retime }

final class FoldGroupSettingRow extends LayerFoldRow {
  final BridgeLayerGroup group;
  final GroupSetting setting;
  const FoldGroupSettingRow(this.group, this.setting, {required int depth})
      : super(depth);
}

final class FoldSettingRow extends LayerFoldRow {
  final LayerSetting setting;
  final BridgeLayerInfo info;
  const FoldSettingRow(this.setting, this.info, {required int depth})
      : super(depth);
}

/// One parameter of one effect — everything the row draws, from the read
/// model. Plain data; a write reads fresh instance handles at commit.
final class FoldEffectParamRow extends LayerFoldRow {
  final BridgeEffectInstanceInfo info;
  final BridgeParamInfo param;

  /// This parameter's current value, or null when the instance does not carry
  /// it (a schema newer than the saved document).
  final BridgeEffectValue? value;

  /// The driver wired to this parameter, or null for the ordinary case.
  /// Read once per document revision by the panel and carried here, like every
  /// other answer on a fold row.
  final DrivenParam? driven;

  DrivenParam? get held => driven?.adds ?? false ? null : driven;

  /// This row's instance is a **layer style** rather than a stack entry
  /// (docs/impl/layer-styles.md §5).
  ///
  /// One bit, and it buys the whole group: a style is an `EffectInstance` like
  /// any other, so the row draws, keys, drags and reads exactly as an effect
  /// parameter's does — the only two things that differ are which path it sits
  /// under ([foldRowPath]) and which of the layer's two lists a write reads.
  final bool style;

  /// The **layer group** whose header stack this row belongs to
  /// (docs/impl/group-effects.md §6), or null for a layer's own row — the
  /// styles bit's pattern, grown its third arm. A group row draws, keys and
  /// drags as any effect parameter does; what differs is the path prefix
  /// ([groupFoldPrefix]) and that a write reads the header's list
  /// (`CompositionReference.getGroupEffects`) — the commit itself routes by
  /// the engine's shared instance lookup either way.
  final UuidValue? group;

  /// The **clip** whose own stack this row belongs to
  /// (docs/impl/audio-timeline.md §4), or null for a layer's or a group's row -
  /// the group bit's pattern again, grown its fourth arm. A clip row draws,
  /// keys and drags as any effect parameter does; what differs is the path
  /// prefix ([clipFoldPrefix]), that a write reads the clip's own list
  /// (`LayerReference.getClipEffects`), and that its keys are in clip time, so
  /// the lane draws them a clip's start along.
  final UuidValue? clip;
  final bool onCompClock;

  /// This row is one of a placed graph's **Inputs**
  /// (docs/impl/node-graph-comp.md §5.3), the styles bit again: its own path
  /// ([inputsPath]) and the layer's Inputs as the list a write reads.
  final bool inputs;

  /// A Model layer's material row: the style bit's pattern again, read from
  /// and written to the layer's material rows.
  final bool material;

  /// A Model layer's Animation or part's row: the style bit's pattern again,
  /// read from and written to the layer's model rows.
  final bool model;

  /// Whether this row is one of the layer's **drivers** (the Node graph's
  /// boxes) rather than an effect: the styles bit's pattern again. What
  /// differs is the path prefix ([driversPath]) and that a write reads the
  /// layer's graph nodes; the commit routes to the graph by the engine's
  /// shared instance lookup.
  final bool driver;
  const FoldEffectParamRow(this.info, this.param, this.value,
      {required int depth,
      this.driven,
      this.style = false,
      this.group,
      this.clip, this.onCompClock = false,
      this.inputs = false,
      this.material = false,
      this.model = false,
      this.driver = false})
      : super(depth);
}

final class FoldVolumeRow extends LayerFoldRow {
  /// The Volume scalar, read once per document revision by the panel and
  /// carried here so the row draws without a bridge call. Null only
  /// for a caller that supplied none, which the panel never is.
  final BridgeScalar? scalar;
  final UuidValue? clip;
  const FoldVolumeRow({this.scalar, this.clip, required int depth}) : super(depth);
}

/// The layer's Pan, keyed like Volume, from full left at -100 to full right
/// at 100.
final class FoldPanRow extends LayerFoldRow {
  final BridgeScalar scalar;
  const FoldPanRow(this.scalar, {required int depth}) : super(depth);
}

/// The layer's Gain, in dB, ahead of its effects and Volume. One value, never
/// keyed.
final class FoldGainRow extends LayerFoldRow {
  final double db;
  const FoldGainRow(this.db, {required int depth}) : super(depth);
}

/// One send of the layer's sound to a bus: its level, keyed like Volume, and
/// whether it is taken before the layer's Volume and Pan.
final class FoldSendRow extends LayerFoldRow {
  final BridgeSend send;

  final String bus;
  const FoldSendRow(this.send, {required this.bus, required int depth})
      : super(depth);
}

/// The layer's Retime: source time in seconds, keyframable like any
/// other property. It sits above Transform rather than inside it, and only
/// appears on a layer that has been given one (Ctrl+Alt+T) — which is why the
/// scalar rides on the row: `null` retime means no row at all, so a row that
/// exists always has a curve to draw.
final class FoldRetimeRow extends LayerFoldRow {
  final BridgeScalar scalar;
  final CurvePlacement? placement;
  const FoldRetimeRow(this.scalar, {required int depth, this.placement}) : super(depth);
}

final class FoldMaskRow extends LayerFoldRow {
  final BridgeMask mask;
  const FoldMaskRow(this.mask, {required int depth, super.toolClip}) : super(depth);
}

/// Which of a mask's animatable values a [FoldMaskValueRow] carries.
///
/// [path] is the shape itself: a value with no number, so its row carries a
/// stopwatch and diamonds but no field.
enum MaskValue { path, opacity, feather, expansion, vertexFeather }

/// One of a mask's values — its shape, opacity, feather or expansion — on a
/// row of its own under the mask.
///
/// A row rather than another control squeezed onto the mask's own row: the
/// value column holds one field, every other number in the fold-out has a row
/// with its name on it, and a property without a row of its own has nowhere to
/// put the stopwatch that animates it.
final class FoldMaskValueRow extends LayerFoldRow {
  final BridgeMask mask;
  final MaskValue value;

  /// Which vertex's own feather this row carries, for
  /// [MaskValue.vertexFeather]. `-1` on every other row, which have
  /// one value each and no point to belong to.
  final int vertex;
  const FoldMaskValueRow(this.mask, this.value,
      {required int depth, super.toolClip, this.vertex = -1})
      : super(depth);
}

final class FoldShapeRow extends LayerFoldRow {
  final BridgeShapeItem item;

  final bool open;
  const FoldShapeRow(this.item, {required this.open, required int depth})
      : super(depth);
}

final class FoldShapeModifierRow extends LayerFoldRow {
  final BridgeShapeModifier modifier;

  final bool open;
  const FoldShapeModifierRow(this.modifier,
      {required this.open, required int depth})
      : super(depth);
}

final class FoldShapeGroupRow extends LayerFoldRow {
  final BridgeShapeGroup group;
  final bool open;
  const FoldShapeGroupRow(this.group, {required this.open, required int depth})
      : super(depth);
}

/// Which animatable number a [FoldShapeValueRow] carries: one of an item's
/// own, or one of a modifier entry's.
/// [dash] and [gap] are the first pair of the item's dash list, which
/// is where a dashed outline is set from: writing either into an item that has
/// no list makes one. The repeater's ten are the count, which copy the
/// original is, and the step every copy is one more of.
enum ShapeValue {
  /// How opaque each end of the ramp is. First, so the two rows sit straight
  /// under the colours they fade.
  gradientStartOpacity,
  gradientEndOpacity,
  gradientStartPosition,
  gradientEndPosition,

  /// One of the stops between the ends: where it sits, its colour, and how
  /// opaque it is. Which stop comes from the row, as a gradient can hold
  /// several.
  gradientStopPosition,
  gradientStopColour,
  gradientStopOpacity,

  /// The **shape itself**. It has no number, so its row carries the
  /// stopwatch and its diamonds and nothing else; its keys are whole paths.
  path,

  shapeWidth,
  shapeHeight,
  shapePositionX,
  shapePositionY,
  roundness,
  points,
  shapeRotation,
  outerRadius,
  innerRadius,
  outerRoundness,
  innerRoundness,
  gradientStartX,
  gradientStartY,
  gradientEndX,
  gradientEndY,

  /// A radial ramp's highlight: how far its centre sits off the start point,
  /// and at what angle.
  gradientHighlight,
  gradientHighlightAngle,

  /// The outline's ramp, one for each of the fill's above ([fillTwin]).
  strokeGradientStartOpacity,
  strokeGradientEndOpacity,
  strokeGradientStartPosition,
  strokeGradientEndPosition,
  strokeGradientStopPosition,
  strokeGradientStopColour,
  strokeGradientStopOpacity,
  strokeGradientStartX,
  strokeGradientStartY,
  strokeGradientEndX,
  strokeGradientEndY,
  strokeGradientHighlight,
  strokeGradientHighlightAngle,
  smoothAmount,
  morphMix,
  morphOffset,
  twistAngle,
  twistRotation,
  twistAxis,
  twistCentreX,
  twistCentreY,
  deformAmount,
  deformScale,
  deformEvolution,
  deformSeed,
  deformDetail,
  offsetPath,
  trimStart,
  trimEnd,
  trimOffset,
  dash,
  gap,
  dashOffset,
  taperStart,
  taperEnd,
  taperStartLength,
  taperEndLength,
  taperEase,
  repeatCopies,
  repeatOffset,
  repeatAnchorX,
  repeatAnchorY,
  repeatPositionX,
  repeatPositionY,
  repeatRotation,
  repeatScale,
  repeatStartOpacity,
  repeatEndOpacity,

  /// The paint, keyed like the rest. A colour row keys its three channels
  /// together, and the row's `stop` names one channel where a single number
  /// is meant: the graph's curves and a lane drag's writes.
  fillColour,
  gradientColour,
  strokeColour,
  strokeGradientColour,
  strokeWidth,
  capRoundness,
  mitreLimit,
  opacity,
}

/// The fill's value an outline gradient's [value] mirrors, or null for one
/// that is not the outline's ramp. The outline's ramp is read and written as
/// the fill's is, through [shapeOutlineAsFill].
ShapeValue? fillTwin(ShapeValue value) => switch (value) {
      ShapeValue.strokeGradientColour => ShapeValue.gradientColour,
      ShapeValue.strokeGradientStartOpacity => ShapeValue.gradientStartOpacity,
      ShapeValue.strokeGradientEndOpacity => ShapeValue.gradientEndOpacity,
      ShapeValue.strokeGradientStartPosition =>
        ShapeValue.gradientStartPosition,
      ShapeValue.strokeGradientEndPosition => ShapeValue.gradientEndPosition,
      ShapeValue.strokeGradientStopPosition => ShapeValue.gradientStopPosition,
      ShapeValue.strokeGradientStopColour => ShapeValue.gradientStopColour,
      ShapeValue.strokeGradientStopOpacity => ShapeValue.gradientStopOpacity,
      ShapeValue.strokeGradientStartX => ShapeValue.gradientStartX,
      ShapeValue.strokeGradientStartY => ShapeValue.gradientStartY,
      ShapeValue.strokeGradientEndX => ShapeValue.gradientEndX,
      ShapeValue.strokeGradientEndY => ShapeValue.gradientEndY,
      ShapeValue.strokeGradientHighlight => ShapeValue.gradientHighlight,
      ShapeValue.strokeGradientHighlightAngle =>
        ShapeValue.gradientHighlightAngle,
      _ => null,
    };

bool isColourValue(ShapeValue value) => switch (value) {
      ShapeValue.fillColour ||
      ShapeValue.gradientColour ||
      ShapeValue.gradientStopColour ||
      ShapeValue.strokeColour ||
      ShapeValue.strokeGradientColour ||
      ShapeValue.strokeGradientStopColour =>
        true,
      _ => false,
    };

/// Where one channel of a colour sits in the `stop` its numbers are read and
/// written by. A gradient stop's colour packs the stop and the channel, four
/// to a stop; every other colour is its channel alone, and a number is its
/// stop.
int shapeSlot(ShapeValue value, int stop, int channel) =>
    isColourValue(value) ? stop * 4 + channel : stop;

bool isPaintValue(ShapeValue value) => switch (value) {
      ShapeValue.fillColour ||
      ShapeValue.gradientColour ||
      ShapeValue.strokeColour ||
      ShapeValue.strokeGradientColour ||
      ShapeValue.strokeWidth ||
      ShapeValue.capRoundness ||
      ShapeValue.mitreLimit ||
      ShapeValue.opacity =>
        true,
      _ => false,
    };

/// One channel of [colour], 0 to 3 for red, green, blue and alpha.
BridgeScalar colourChannel(BridgeColour colour, int channel) =>
    switch (channel) {
      1 => colour.g,
      2 => colour.b,
      3 => colour.a,
      _ => colour.r,
    };

BridgeColour colourWithChannel(
        BridgeColour colour, int channel, BridgeScalar to) =>
    BridgeColour(
      r: channel == 0 ? to : colour.r,
      g: channel == 1 ? to : colour.g,
      b: channel == 2 ? to : colour.b,
      a: channel == 3 ? to : colour.a,
    );

BridgeColour stillColour(BridgeColourRgba c) => BridgeColour(
      r: BridgeScalar.static_(c.r),
      g: BridgeScalar.static_(c.g),
      b: BridgeScalar.static_(c.b),
      a: BridgeScalar.static_(c.a),
    );

enum ShapeAdd {
  repeater,
  trim,
  offset,
  twist,
  deform,
  smooth,
  morph,
  fill,
  stroke,
  taper,
  group
}

bool isItemAdd(ShapeAdd add) =>
    add == ShapeAdd.fill || add == ShapeAdd.stroke || add == ShapeAdd.taper;

/// The numbers a parametric shape of [kind] shows, in order: 0 a rectangle,
/// 1 an ellipse, 2 a polygon, 3 a star.
List<ShapeValue> primitiveValues(int kind) => switch (kind) {
      0 || 1 => [
          ShapeValue.shapeWidth,
          ShapeValue.shapeHeight,
          ShapeValue.shapePositionX,
          ShapeValue.shapePositionY,
          if (kind == 0) ShapeValue.roundness,
        ],
      _ => [
          ShapeValue.points,
          ShapeValue.shapePositionX,
          ShapeValue.shapePositionY,
          ShapeValue.shapeRotation,
          if (kind == 3) ShapeValue.innerRadius,
          ShapeValue.outerRadius,
          if (kind == 3) ShapeValue.innerRoundness,
          ShapeValue.outerRoundness,
        ],
    };

bool isPrimitiveValue(ShapeValue value) =>
    primitiveValues(0).contains(value) || primitiveValues(3).contains(value);

String shapeAddLabel(ShapeAdd add) => switch (add) {
      ShapeAdd.repeater => l10n.shapeRepeater,
      ShapeAdd.trim => l10n.shapeTrimPaths,
      ShapeAdd.offset => l10n.shapeOffsetPaths,
      ShapeAdd.twist => l10n.shapeTwist,
      ShapeAdd.deform => l10n.shapeDeform,
      ShapeAdd.smooth => l10n.shapeSmooth,
      ShapeAdd.morph => l10n.shapeMorph,
      ShapeAdd.fill => l10n.shapeFill,
      ShapeAdd.stroke => l10n.shapeStroke,
      ShapeAdd.taper => l10n.shapeTaper,
      ShapeAdd.group => l10n.shapeGroup,
    };

ShapeAdd? shapeModifierOf(ShapeValue value) => switch (value) {
      ShapeValue.smoothAmount => ShapeAdd.smooth,
      ShapeValue.morphMix || ShapeValue.morphOffset => ShapeAdd.morph,
      ShapeValue.twistAngle ||
      ShapeValue.twistRotation ||
      ShapeValue.twistAxis ||
      ShapeValue.twistCentreX ||
      ShapeValue.twistCentreY =>
        ShapeAdd.twist,
      ShapeValue.deformAmount ||
      ShapeValue.deformScale ||
      ShapeValue.deformEvolution ||
      ShapeValue.deformSeed ||
      ShapeValue.deformDetail =>
        ShapeAdd.deform,
      ShapeValue.offsetPath => ShapeAdd.offset,
      ShapeValue.trimStart ||
      ShapeValue.trimEnd ||
      ShapeValue.trimOffset =>
        ShapeAdd.trim,
      ShapeValue.repeatCopies ||
      ShapeValue.repeatOffset ||
      ShapeValue.repeatAnchorX ||
      ShapeValue.repeatAnchorY ||
      ShapeValue.repeatPositionX ||
      ShapeValue.repeatPositionY ||
      ShapeValue.repeatRotation ||
      ShapeValue.repeatScale ||
      ShapeValue.repeatStartOpacity ||
      ShapeValue.repeatEndOpacity =>
        ShapeAdd.repeater,
      _ => null,
    };

bool isTaperValue(ShapeValue value) => switch (value) {
      ShapeValue.taperStart ||
      ShapeValue.taperEnd ||
      ShapeValue.taperStartLength ||
      ShapeValue.taperEndLength ||
      ShapeValue.taperEase =>
        true,
      _ => false,
    };

/// Which of a shape item's numbers are the dashes' — shown only under an item
/// that actually has an outline to dash.
bool isDashValue(ShapeValue value) => switch (value) {
      ShapeValue.dash || ShapeValue.gap || ShapeValue.dashOffset => true,
      _ => false,
    };

/// The most copies the engine draws of one repeated item — `MAX_COPIES` in
/// `lumit-core`'s `shape.rs`. The row stops where the engine does, so
/// a slider dragged to its end asks for a frame that arrives.
const double maxShapeCopies = 100;

bool isGradientStopValue(ShapeValue value) => switch (fillTwin(value) ?? value) {
      ShapeValue.gradientStopPosition ||
      ShapeValue.gradientStopColour ||
      ShapeValue.gradientStopOpacity =>
        true,
      _ => false,
    };

/// Which of a shape item's numbers aim or fade its **gradient** — shown only
/// where there is a ramp to aim.
bool isGradientValue(ShapeValue value) => switch (value) {
      ShapeValue.gradientStartOpacity ||
      ShapeValue.gradientEndOpacity ||
      ShapeValue.gradientStartPosition ||
      ShapeValue.gradientEndPosition ||
      ShapeValue.gradientStopPosition ||
      ShapeValue.gradientStopColour ||
      ShapeValue.gradientStopOpacity ||
      ShapeValue.gradientStartX ||
      ShapeValue.gradientStartY ||
      ShapeValue.gradientEndX ||
      ShapeValue.gradientEndY ||
      ShapeValue.gradientHighlight ||
      ShapeValue.gradientHighlightAngle =>
        true,
      _ => false,
    };

/// Which of a gradient's numbers only a radial ramp has.
bool isHighlightValue(ShapeValue value) =>
    value == ShapeValue.gradientHighlight ||
    value == ShapeValue.gradientHighlightAngle;

/// Which of a gradient's numbers are its two points.
bool isGradientPointValue(ShapeValue value) => switch (value) {
      ShapeValue.gradientStartX ||
      ShapeValue.gradientStartY ||
      ShapeValue.gradientEndX ||
      ShapeValue.gradientEndY =>
        true,
      _ => false,
    };

/// An outline with no ramp yet: flat, both ends opaque, nothing aimed.
final BridgeStrokeGradient _flatOutline = BridgeStrokeGradient(
  kind: 0,
  startX: const BridgeScalar.static_(0),
  startY: const BridgeScalar.static_(0),
  endX: const BridgeScalar.static_(0),
  endY: const BridgeScalar.static_(0),
  startOpacity: const BridgeScalar.static_(100),
  endOpacity: const BridgeScalar.static_(100),
  startPosition: const BridgeScalar.static_(0),
  endPosition: const BridgeScalar.static_(100),
  midpoints: Float64List(0),
  highlight: const BridgeScalar.static_(0),
  highlightAngle: const BridgeScalar.static_(0),
  stops: const [],
  mixing: 0,
);

/// [item] with its outline's paint where its fill's is: the stroke colour as
/// the fill, and the outline's ramp as the fill's gradient. The fill's rows
/// and the gradient editor then work on the outline as they are, and
/// [shapeOutlineFrom] puts the result back.
BridgeShapeItem shapeOutlineAsFill(BridgeShapeItem item) {
  final g = item.strokeGradient ?? _flatOutline;
  return shapeItemWith(
    item,
    fill: item.stroke,
    gradient: g.kind,
    gradientColour: g.colour ?? _black,
    gradientStartX: g.startX,
    gradientStartY: g.startY,
    gradientEndX: g.endX,
    gradientEndY: g.endY,
    gradientStartOpacity: g.startOpacity,
    gradientEndOpacity: g.endOpacity,
    gradientStartPosition: g.startPosition,
    gradientEndPosition: g.endPosition,
    gradientMidpoints: g.midpoints,
    gradientHighlight: g.highlight,
    gradientHighlightAngle: g.highlightAngle,
    gradientStops: g.stops,
    gradientMixing: g.mixing,
  );
}

/// [item] with its outline's paint taken from the fill of [view], an item
/// [shapeOutlineAsFill] made.
BridgeShapeItem shapeOutlineFrom(BridgeShapeItem item, BridgeShapeItem view) =>
    shapeItemWith(item, stroke: view.fill, strokeGradient: _outlineOf(view));

BridgeStrokeGradient _outlineOf(BridgeShapeItem view) => BridgeStrokeGradient(
      kind: view.gradient,
      colour: view.gradientColour,
      startX: view.gradientStartX,
      startY: view.gradientStartY,
      endX: view.gradientEndX,
      endY: view.gradientEndY,
      startOpacity: view.gradientStartOpacity,
      endOpacity: view.gradientEndOpacity,
      startPosition: view.gradientStartPosition,
      endPosition: view.gradientEndPosition,
      midpoints: view.gradientMidpoints,
      highlight: view.gradientHighlight,
      highlightAngle: view.gradientHighlightAngle,
      stops: view.gradientStops,
      mixing: view.gradientMixing,
    );

/// Which of a repeater's numbers describe the **step** it takes: everything
/// but the count itself, which is the row that is always there to find.
bool isRepeatStepValue(ShapeValue value) =>
    shapeModifierOf(value) == ShapeAdd.repeater &&
    value != ShapeValue.repeatCopies;

/// True once a repeater draws more than one copy. A still count of one draws
/// the art once, and its step rows would be nine rows of nothing.
bool isRepeated(BridgeShapeRepeater repeater) => switch (repeater.copies) {
      BridgeScalar_Static(:final field0) => field0 > 1,
      // Keyed, or driven by an expression: the count is more than one
      // somewhere in the animation, so the rows that shape it belong on
      // screen.
      _ => true,
    };

List<ShapeValue> modifierValues(BridgeShapeModifier modifier) =>
    switch (modifier.kind) {
      BridgeShapeModifierKind_Repeat(:final field0) => [
          ShapeValue.repeatCopies,
          if (isRepeated(field0)) ...[
            ShapeValue.repeatOffset,
            ShapeValue.repeatAnchorX,
            ShapeValue.repeatAnchorY,
            ShapeValue.repeatPositionX,
            ShapeValue.repeatPositionY,
            ShapeValue.repeatRotation,
            ShapeValue.repeatScale,
            ShapeValue.repeatStartOpacity,
            ShapeValue.repeatEndOpacity,
          ],
        ],
      BridgeShapeModifierKind_Trim() => const [
          ShapeValue.trimStart,
          ShapeValue.trimEnd,
          ShapeValue.trimOffset,
        ],
      BridgeShapeModifierKind_Offset() => const [ShapeValue.offsetPath],
      BridgeShapeModifierKind_Twist() => const [
          ShapeValue.twistAngle,
          ShapeValue.twistRotation,
          ShapeValue.twistAxis,
          ShapeValue.twistCentreX,
          ShapeValue.twistCentreY,
        ],
      BridgeShapeModifierKind_Deform() => const [
          ShapeValue.deformAmount,
          ShapeValue.deformScale,
          ShapeValue.deformEvolution,
          ShapeValue.deformSeed,
          ShapeValue.deformDetail,
        ],
      BridgeShapeModifierKind_Smooth() => const [ShapeValue.smoothAmount],
      BridgeShapeModifierKind_Morph() => const [
          ShapeValue.morphMix,
          ShapeValue.morphOffset,
        ],
    };

/// Which of a shape item's **choices** a [FoldShapePaintRow] carries. None
/// of them is a number, so none of them keys, which is why they are a row
/// kind of their own rather than more [ShapeValue]s.
enum ShapePaint {
  /// How this item joins the one before it: apart, union, subtract, intersect
  /// or exclude. First, because it decides what the rest of the rows
  /// are painting.
  combine,

  gradient,

  /// The outline's: flat, linear, radial, angle or along the path.
  strokeGradient,

  /// The outline's ramp, which opens the editor for its stops.
  strokeGradientStops,

  gradientStops,

  gradientMixing,

  strokeGradientMixing,

  deformMode,

  taperScope,

  lineCap,

  lineJoin,

  keepWidth,
}

final class FoldShapePaintRow extends LayerFoldRow {
  final BridgeShapeItem? item;
  final BridgeShapeModifier? modifier;
  final ShapePaint which;
  const FoldShapePaintRow(this.item, this.which,
      {this.modifier, required int depth})
      : super(depth);
}

String shapePaintLabel(ShapePaint which) => switch (which) {
      ShapePaint.combine => l10n.shapeCombine,
      ShapePaint.gradient => l10n.shapeGradient,
      ShapePaint.gradientStops => l10n.shapeGradientStops,
      ShapePaint.strokeGradient => l10n.shapeStrokeGradient,
      ShapePaint.strokeGradientStops => l10n.shapeStrokeGradientStops,
      ShapePaint.gradientMixing ||
      ShapePaint.strokeGradientMixing =>
        l10n.fxColourMixing,
      ShapePaint.deformMode => l10n.shapeDeform,
      ShapePaint.taperScope => l10n.shapeTaperScope,
      ShapePaint.lineCap => l10n.shapeLineCap,
      ShapePaint.lineJoin => l10n.shapeLineJoin,
      ShapePaint.keepWidth => l10n.shapeKeepWidth,
    };

/// One of a shape item's numbers, or one of a modifier entry's, on a row of
/// its own under it. A row rather than another control on the entry's own
/// row, for the reason [FoldMaskValueRow] gives: a property without a row has
/// nowhere to put the stopwatch that animates it.
final class FoldShapeValueRow extends LayerFoldRow {
  final BridgeShapeItem? item;
  final BridgeShapeModifier? modifier;
  final ShapeValue value;

  final int stop;
  const FoldShapeValueRow(this.item, this.value,
      {this.modifier, required int depth, this.stop = 0})
      : super(depth);

  UuidValue get ownerId => modifier?.id ?? item!.id;

  BridgeScalar get scalar => switch (modifier) {
        final m? => modifierScalarOf(m, value),
        null => shapeScalarOf(item!, value, stop: shapeSlot(value, stop, 0)),
      };
}

final class FoldStrokeRow extends LayerFoldRow {
  final BridgeStroke stroke;
  const FoldStrokeRow(this.stroke, {required int depth, super.toolClip}) : super(depth);
}

final class FoldPuppetPinRow extends LayerFoldRow {
  final BridgePuppetPin pin;
  const FoldPuppetPinRow(this.pin, {required int depth, super.toolClip}) : super(depth);
}

/// Which of a pin's numbers a [FoldPuppetValueRow] carries.
///
/// Not every kind shows every one: a position pin has only a place, a starch or
/// overlap pin adds how much it stiffens or how far in front it draws, and a
/// bend pin adds the turn and the size it makes. [puppetValuesFor] is the list.
enum PuppetValue { positionX, positionY, rotation, scale, amount }

/// One of a pin's numbers on a row of its own under it — a place, a
/// turn, an amount. A row rather than a second number squeezed onto the pin's
/// own row, for the reason [FoldMaskValueRow] gives: a property without a row
/// has nowhere to put the stopwatch that animates it.
final class FoldPuppetValueRow extends LayerFoldRow {
  final BridgePuppetPin pin;
  final PuppetValue value;
  const FoldPuppetValueRow(this.pin, this.value, {required int depth, super.toolClip})
      : super(depth);
}

/// Which of a pin's numbers a pin of that kind shows.
///
/// The extent is not on the list because it is not animatable — which vertices
/// a pin reaches is a fact about the mesh at rest, and that is what lets the
/// solver factor its matrices once (docs/impl/puppet.md §2.2). It sits in the
/// pin row's own value column instead.
List<PuppetValue> puppetValuesFor(BridgePuppetPinKind kind) => switch (kind) {
      BridgePuppetPinKind.position => const [
          PuppetValue.positionX,
          PuppetValue.positionY,
        ],
      BridgePuppetPinKind.starch || BridgePuppetPinKind.overlap => const [
          PuppetValue.positionX,
          PuppetValue.positionY,
          PuppetValue.amount,
        ],
      BridgePuppetPinKind.bend => const [
          PuppetValue.positionX,
          PuppetValue.positionY,
          PuppetValue.rotation,
          PuppetValue.scale,
        ],
    };

String puppetValueLabel(PuppetValue value) => switch (value) {
      PuppetValue.positionX => l10n.transformPositionX,
      PuppetValue.positionY => l10n.transformPositionY,
      PuppetValue.rotation => l10n.transformRotation,
      PuppetValue.scale => l10n.transformScale,
      PuppetValue.amount => l10n.puppetAmount,
    };

BridgeScalar puppetScalarOf(BridgePuppetPin pin, PuppetValue value) =>
    switch (value) {
      PuppetValue.positionX => pin.x,
      PuppetValue.positionY => pin.y,
      PuppetValue.rotation => pin.rotation,
      PuppetValue.scale => pin.scale,
      PuppetValue.amount => pin.amount,
    };

/// [pin] with some of its fields replaced. Everything not named is carried, so
/// an edit can never silently drop a field: the engine takes the whole pin, and
/// every write here is "the pin, with this changed".
BridgePuppetPin puppetPinCopy(
  BridgePuppetPin pin, {
  UuidValue? id,
  String? name,
  double? extent,
  BridgeScalar? x,
  BridgeScalar? y,
  BridgeScalar? rotation,
  BridgeScalar? scale,
  BridgeScalar? amount,
}) =>
    BridgePuppetPin(
      id: id ?? pin.id,
      name: name ?? pin.name,
      kind: pin.kind,
      x: x ?? pin.x,
      y: y ?? pin.y,
      rotation: rotation ?? pin.rotation,
      scale: scale ?? pin.scale,
      amount: amount ?? pin.amount,
      extent: extent ?? pin.extent,
    );

BridgePuppetPin puppetPinWithScalar(
        BridgePuppetPin pin, PuppetValue value, BridgeScalar to) =>
    switch (value) {
      PuppetValue.positionX => puppetPinCopy(pin, x: to),
      PuppetValue.positionY => puppetPinCopy(pin, y: to),
      PuppetValue.rotation => puppetPinCopy(pin, rotation: to),
      PuppetValue.scale => puppetPinCopy(pin, scale: to),
      PuppetValue.amount => puppetPinCopy(pin, amount: to),
    };

/// Which of a stroke's animatable values a [FoldStrokeValueRow] carries.
/// Both are a per cent of the stroke's own length.
enum StrokeValue { start, end }

/// A stroke's Start or End on a row of its own under it — the pair
/// that makes a stroke draw itself on. A row rather than another number on the
/// stroke's own row, for the reason [FoldMaskValueRow] gives: a property
/// without a row has nowhere to put the stopwatch that animates it.
final class FoldStrokeValueRow extends LayerFoldRow {
  final BridgeStroke stroke;
  final StrokeValue value;
  const FoldStrokeValueRow(this.stroke, this.value, {required int depth, super.toolClip})
      : super(depth);
}

/// One of an animator's numbers on a row of its own under it — the
/// three that say which letters are reached, then the five property groups. A
/// row rather than another number squeezed onto the animator's own row, for
/// the reason [FoldMaskValueRow] gives: a property without a row has nowhere to
/// put the stopwatch that animates it.
final class FoldAnimatorValueRow extends LayerFoldRow {
  final int index;
  final BridgeTextAnimator animator;
  final TextAnimatorValue value;

  /// Which of the animator's selectors a selector's number is on.
  final int selector;
  const FoldAnimatorValueRow(this.index, this.animator, this.value,
      {required int depth, this.selector = 0})
      : super(depth);
}

final class FoldAnimatorSettingRow extends LayerFoldRow {
  final int index;
  final BridgeTextAnimator animator;
  final AnimatorSetting setting;
  final int selector;
  const FoldAnimatorSettingRow(this.index, this.animator, this.setting,
      {required int depth, this.selector = 0})
      : super(depth);
}

/// Animator [index]'s Link to, or its Link offset ([offset]), on a row of
/// its own as in the Effect controls panel.
final class FoldAnimatorLinkRow extends LayerFoldRow {
  final int index;
  final BridgeTextAnimator animator;
  final List<String> others;
  final bool offset;
  const FoldAnimatorLinkRow(this.index, this.animator, this.others,
      {required int depth, this.offset = false})
      : super(depth);
}

/// The path segment of selector [k]'s rows under its animator: none for the
/// first, so a file's rows keep the paths they had.
String animatorSelectorSegment(int k) => k == 0 ? '' : 's$k/';

/// One control of a footage layer's Flow group. Which control
/// is the [kind]; all of them read and write the whole group in one op, so a
/// row needs nothing but its own identity.
///
/// The Input rate is the one animatable member, so it is the one that carries a
/// scalar and draws diamonds on its lane.
final class FoldFlowRow extends LayerFoldRow {
  final FlowRowKind kind;

  final BridgeScalar? rate;

  /// The whole group's parameters, read once per document revision by the
  /// panel and carried here so the row draws without a bridge call.
  final BridgeFlowParams params;
  const FoldFlowRow(this.kind, {this.rate, required this.params, required int depth})
      : super(depth);
}

/// The controls of the Flow group, in the order they are shown.
///
/// Engine first because it decides which of them mean anything, then resolution
/// because it is the one that costs money, then the rate (what frames flow works
/// between), then how hard it looks, then what it does where it cannot see.
enum FlowRowKind {
  engine,
  resolution,
  inputRate,
  detail,
  smoothness,
  occlusion,
  fallback,
  hudGuard,
  always;

  /// The row's shown name — a getter rather than a stored constant so each
  /// read speaks the current language.
  String get label => switch (this) {
        engine => l10n.flowEngine,
        resolution => l10n.flowResolution,
        inputRate => l10n.flowInputRate,
        detail => l10n.flowVectorDetail,
        smoothness => l10n.flowSmoothness,
        occlusion => l10n.flowOcclusion,
        fallback => l10n.flowFallback,
        hudGuard => l10n.flowHudGuard,
        always => l10n.flowAlwaysOn,
      };
}

/// Whether a layer has a Flow switch: footage, on its own or in clips, and a
/// Precomp, which is built at the frames either side and flowed between.
bool hasFlow(BridgeLayerInfo info) => switch (info.kind) {
      BridgeLayerKind.footage || BridgeLayerKind.precomp => true,
      BridgeLayerKind.sequence => info.interpolation != null,
      _ => false,
    };

bool picksFrames(BridgeLayerInfo info) =>
    info.kind != BridgeLayerKind.precomp && hasFlow(info);

final class FoldTrackPointRow extends LayerFoldRow {
  final BridgeTrackedPoint point;
  const FoldTrackPointRow(this.point, {required int depth}) : super(depth);
}

final class FoldWaveformRow extends LayerFoldRow {
  const FoldWaveformRow({required int depth}) : super(depth);
}

final class FoldTextRow extends LayerFoldRow {
  final BridgeTextDocument source;
  const FoldTextRow(this.source, {required int depth}) : super(depth);
}

/// The expression on [parent], on a line of its own under a row whose keys it
/// is written over: the lane shows the text, and pressing it opens it.
final class FoldExpressionRow extends LayerFoldRow {
  const FoldExpressionRow(this.parent, {required int depth}) : super(depth);

  /// The row the expression is on.
  final LayerFoldRow parent;
}

/// The channel a multi-channel effect value is read by: the first keyed one,
/// else the first with an expression, else the first.
BridgeScalar leadScalar(List<BridgeScalar> channels) =>
    channels.firstWhere((c) => c is BridgeScalar_Keyframed,
        orElse: () => channels.firstWhere(
            (c) => c is BridgeScalar_Expression,
            orElse: () => channels.first));

/// The keyframes a fold row shows as diamonds on its lane (docs/07 §4.3), or
/// empty for rows with nothing keyed. A multi-axis transform row has one key
/// for each time any of its axes does ([rowKeysOf]).
List<BridgeKeyframe> laneKeysOf(LayerFoldRow row) => switch (row) {
      FoldAnimationRow(:final scalars) => rowKeysOf(scalars),
      _ when foldRowScalar(row) is BridgeScalar_Layered => rowKeysOf(animationAxes(row).map(asKeyed)),
      // Keys kept under an expression are drawn as any others.
      FoldTransformRow(:final group, :final transform) => rowKeysOf(
          [for (final axis in group.axes) asKeyed(read(transform, axis.prop))]),
      FoldRetimeRow(:final scalar) => keysOfScalar(scalar) ?? const [],
      FoldTextRow(:final source) => keysOfScalar(source.scalar) ?? const [],
      // The Volume's keys are lane diamonds like any other property's:
      // the rubber band draws them on the wave, and the
      // Volume row's own lane drags them.
      FoldVolumeRow(:final scalar) => switch (scalar) {
          BridgeScalar_Keyframed(:final field0) => field0,
          _ => const [],
        },
      FoldSendRow(:final send) => switch (send.level) {
          BridgeScalar_Keyframed(:final field0) => field0,
          _ => const [],
        },
      FoldPanRow(:final scalar) => switch (scalar) {
          BridgeScalar_Keyframed(:final field0) => field0,
          _ => const [],
        },
      FoldFlowRow(:final rate) => switch (rate) {
          BridgeScalar_Keyframed(:final field0) => field0,
          _ => const [],
        },
      FoldEffectParamRow(:final value) => effectValueKeys(value),
      // A mask's numbers key like any other scalar; its **shape** keys as whole
      // paths, and those keys carry their own eases and a counted-up value,
      // so the lane draws their diamonds and the graph can draw the
      // rate the shape is changing at.
      FoldMaskValueRow(:final mask, :final value, :final vertex) =>
        value == MaskValue.path
            ? mask.pathKeys
            : switch (maskScalarOf(mask, value, vertex)) {
                BridgeScalar_Keyframed(:final field0) => field0,
                _ => const [],
              },
      FoldStrokeValueRow(:final stroke, :final value) => switch (
            strokeScalarOf(stroke, value)) {
          BridgeScalar_Keyframed(:final field0) => field0,
          _ => const [],
        },
      FoldPuppetValueRow(:final pin, :final value) => switch (
            puppetScalarOf(pin, value)) {
          BridgeScalar_Keyframed(:final field0) => field0,
          _ => const [],
        },
      FoldAnimatorValueRow(:final animator, :final value, :final selector) =>
        switch (textAnimatorScalarOf(animator, value, selector: selector)) {
          BridgeScalar_Keyframed(:final field0) => field0,
          _ => const [],
        },
      // A shape item's numbers key like any other scalar; its **shape** keys as
      // whole paths, and those keys carry their own eases and a counted-up
      // value, so the lane draws their diamonds and the graph
      // can draw the rate the shape is changing at.
      FoldShapeValueRow(:final item, :final value) =>
        value == ShapeValue.path && item != null
            ? item.pathKeys
            : switch (row.scalar) {
                BridgeScalar_Keyframed(:final field0) => field0,
                _ => const [],
              },
      _ => const [],
    };

/// The rows of [rows] the **Animated filter** admits (6.43): every row
/// that actually carries keyframes, and the headings that lead down to one.
///
/// In plain terms: with the filter on, a layer shows its keyed properties and
/// nothing else — Transform's heading only when a transform property is keyed,
/// an effect's name only when one of its parameters is, and a mask's row only
/// when one of its values is. A heading with nothing keyed beneath it goes with
/// its contents, which is the whole point: the filter answers "what is
/// animated in this composition", not "what could be".
///
/// Read **backwards** because that is where the answer is: a heading's fate is
/// decided by the rows *after* it, so one pass from the end carries "the
/// shallowest row still kept" along with it and every heading shallower than
/// that is a heading something kept sits under. Any row with no keys of its own
/// is treated as a possible container, so the mask row above a keyed feather
/// survives on the same rule the Effects heading does — one rule, not one per
/// kind of heading.
List<LayerFoldRow> animatedFoldRows(List<LayerFoldRow> rows) =>
    revealFoldRows(rows, RevealFilter.keyframed);

/// Which rows a reveal keeps — the three Animation ▸ Reveal commands,
/// widening one at a time.
///
/// In plain terms: **keyframes** is what `U` shows, the rows with diamonds on
/// them. **Animation** adds the rows that move without diamonds — an
/// expression, or a wire from the node graph driving the parameter. **Modified**
/// adds everything a fresh layer would not have: a value someone typed, an
/// effect they applied, a mask they drew. Each is a superset of the one before,
/// so a row shown by the narrow answer is shown by the wide one.
enum RevealFilter {
  keyframed,

  /// Keyed, expression-driven, or driven by a wire.
  animated,

  modified,

  picked,

  expressions,

  waveform,
}

/// The rows of [rows] that [filter] admits, and the headings that lead down to
/// one.
///
/// [compWidth] and [compHeight] are the composition's size, which
/// [RevealFilter.modified] needs and the other two do not: a layer's Position
/// starts at the middle of the comp, so "unmoved" is a fact about the comp
/// rather than about the number. Left at zero, Position is exempt rather than
/// reported as moved — the same answer the engine gives the Anchor, whose own
/// seeded value depends on a source size nothing here knows.
///
/// Read **backwards** because that is where the answer is: a heading's fate is
/// decided by the rows *after* it, so one pass from the end carries "the
/// shallowest row still kept" along with it and every heading shallower than
/// that is a heading something kept sits under. Any row that does not qualify
/// on its own is treated as a possible container, so the mask row above a keyed
/// feather survives on the same rule the Effects heading does — one rule, not
/// one per kind of heading.
/// [picked] and [layerId] say which rows [RevealFilter.picked] keeps.
List<LayerFoldRow> revealFoldRows(
  List<LayerFoldRow> rows,
  RevealFilter filter, {
  double compWidth = 0,
  double compHeight = 0,
  String layerId = '',
  Set<String> picked = const {},
  Set<String> linked = const {},
}) {
  final keep = List<bool>.filled(rows.length, false);
  // The depth of the shallowest row kept since here, or null while nothing has
  // been kept at all — in which case no row to the left of this one can be a
  // container, because there is nothing left for it to contain. Set to the
  // row's own depth on every keep rather than to the smaller of the two: a
  // heading that is kept **covers** everything after it, so the next heading
  // leftward is measured against that heading, not against the deepest row of
  // some group two before it.
  int? need;
  for (var i = rows.length - 1; i >= 0; i--) {
    final row = rows[i];
    final container = need != null && row.depth < need;
    final path = filter == RevealFilter.picked ? foldRowPath(layerId, row) : null;
    if (!container &&
        !linked.contains(colourSpotOf(row, layerId)) &&
        !(filter == RevealFilter.picked
            ? picked.any((root) => root == path || isUnderPath(root, path!))
            : foldRowRevealed(row, filter,
                compWidth: compWidth, compHeight: compHeight))) {
      continue;
    }
    keep[i] = true;
    need = row.depth;
  }
  final visible = <LayerFoldRow>[];
  LayerFoldRow? property;
  for (final (i, row) in rows.indexed) {
    if (row is! FoldAnimationRow) {
      property = keep[i] ? row : null;
      if (keep[i]) visible.add(row);
    } else if (!row.weight && identical(row.parent, property)) {
      final weight = i + 1 < rows.length && keep[i + 1] &&
          rows[i + 1] is FoldAnimationRow && rows[i + 1].depth > row.depth;
      visible.add(row.withWeightOpen(weight));
      if (weight) visible.add(rows[i + 1]);
    }
  }
  return visible;
}

String? colourSpotOf(LayerFoldRow row, String layerId) => switch (row) {
      FoldEffectParamRow(:final info, :final param) => '${info.id}/${param.id}',
      FoldShapeValueRow(:final item?, :final value) => switch (value) {
          ShapeValue.fillColour => '${item.id}/fill',
          ShapeValue.strokeColour => '${item.id}/stroke',
          ShapeValue.gradientColour => '${item.id}/gradient',
          _ => null,
        },
      FoldTransformRow(:final group) => switch (group.axes.first.prop) {
          BridgeTransformProp.lightColourR => '$layerId/light',
          BridgeTransformProp.hazeColourR => '$layerId/haze',
          BridgeTransformProp.ownColourR => '$layerId/fill',
          _ => null,
        },
      _ => null,
    };

List<LayerFoldRow> withRevealFolds(
    List<LayerFoldRow> rows, Map<String, bool> folds, String layerId) {
  if (folds.isEmpty) return rows;
  final shut = {for (final e in folds.entries) if (!e.value) e.key};
  final out = <LayerFoldRow>[];
  int? under;
  for (final (index, row) in rows.indexed) {
    if (under != null && row.depth > under) continue;
    under = null;
    if (row is FoldAnimationRow && !row.weight) {
      final open = folds[foldRowPath(layerId, row)] ?? row.expanded;
      out.add(row.withWeightOpen(open));
      if (!open) {
        under = row.depth;
      } else if (!row.expanded) {
        out.add(row.weightRow);
      }
    } else if (row is FoldGroupRow && shut.contains(row.path)) {
      under = row.depth;
      out.add(FoldGroupRow(
        path: row.path,
        label: row.label,
        open: false,
        depth: row.depth,
        enabled: row.enabled,
        named: row.named,
        shown: row.shown,
        toolClip: row.toolClip,
        effectTarget: row.effectTarget,
        inside: [
          ...rows.skip(index + 1).takeWhile((r) => r.depth > row.depth),
        ],
      ));
    } else if (row is FoldGroupRow &&
        row.waveform == true &&
        shut.contains('${row.path}/waveform')) {
      out.add(FoldGroupRow(
          path: row.path,
          label: row.label,
          open: true,
          depth: row.depth,
          waveform: false));
    } else if (row is FoldShapeRow &&
        shut.any((p) => p.endsWith('/contents/${row.item.id}'))) {
      under = row.depth;
      out.add(FoldShapeRow(row.item, open: false, depth: row.depth));
    } else if (row is FoldShapeModifierRow &&
        shut.any((p) => p.endsWith('/contents/${row.modifier.id}'))) {
      under = row.depth;
      out.add(
          FoldShapeModifierRow(row.modifier, open: false, depth: row.depth));
    } else if (row is FoldShapeGroupRow &&
        shut.any((p) => p.endsWith('/contents/${row.group.id}'))) {
      under = row.depth;
      out.add(FoldShapeGroupRow(row.group, open: false, depth: row.depth));
    } else {
      out.add(row);
    }
  }
  return out;
}

/// Whether one row answers [filter] on its own account — headings aside, which
/// [revealFoldRows] decides from what is under them.
bool foldRowRevealed(
  LayerFoldRow row,
  RevealFilter filter, {
  double compWidth = 0,
  double compHeight = 0,
}) {
  if (filter == RevealFilter.waveform) return row is FoldWaveformRow;
  if (filter == RevealFilter.expressions) {
    return row is FoldExpressionRow ||
        switch (row) {
          FoldTransformRow(:final group, :final transform) => group.axes.any(
              (axis) => read(transform, axis.prop).baseCurve
                  is BridgeScalar_Expression),
          _ => foldRowScalar(row)?.baseCurve is BridgeScalar_Expression,
        };
  }
  if (laneKeysOf(row).isNotEmpty) return true;
  if (filter == RevealFilter.keyframed) return false;
  // Moving without diamonds: an expression writes the value at every frame,
  // and a wire from the node graph hands it over. Both are animation
  // in the only sense that matters here — the number is not the user's to
  // drag, and it is not the same at every frame.
  if (foldRowScalar(row)?.baseCurve is BridgeScalar_Expression) return true;
  if (row is FoldEffectParamRow && row.driven != null) return true;
  return filter == RevealFilter.modified &&
      _foldRowChanged(row, compWidth, compHeight);
}

/// The one animatable number a fold row carries, or null for a row that has
/// none: a heading, a waveform, a colour or choice, and the **path** rows —
/// a mask's or a shape's outline keys as whole paths rather than as a scalar,
/// which is why [laneKeysOf] reads those two out of the path key list
/// instead.
BridgeScalar? foldRowScalar(LayerFoldRow row) => switch (row) {
      FoldAnimationRow(:final scalars)=>scalars.first,
      // The lead axis: the axes of one row are driven together.
      FoldTransformRow(:final group, :final transform) =>
        read(transform, group.axes.first.prop),
      FoldRetimeRow(:final scalar) => scalar,
      FoldTextRow(:final source) => source.scalar,
      FoldVolumeRow(:final scalar) => scalar,
      FoldSendRow(:final send) => send.level,
      FoldPanRow(:final scalar) => scalar,
      FoldFlowRow(:final rate) => rate,
      FoldEffectParamRow(value: BridgeEffectValue_Float(:final field0)) =>
        field0,
      FoldEffectParamRow(value: BridgeEffectValue_Colour(:final field0)) =>
        leadScalar([field0.r, field0.g, field0.b, field0.a]),
      FoldEffectParamRow(value: BridgeEffectValue_Point(:final field0)) =>
        leadScalar([field0.x, field0.y]),
      FoldMaskValueRow(:final mask, :final value, :final vertex) =>
        value == MaskValue.path ? null : maskScalarOf(mask, value, vertex),
      FoldStrokeValueRow(:final stroke, :final value) =>
        strokeScalarOf(stroke, value),
      FoldPuppetValueRow(:final pin, :final value) => puppetScalarOf(pin, value),
      FoldAnimatorValueRow(:final animator, :final value, :final selector) =>
        textAnimatorScalarOf(animator, value, selector: selector),
      FoldShapeValueRow(:final value) =>
        value == ShapeValue.path ? null : row.scalar,
      _ => null,
    };

/// Whether a row differs from what a freshly made layer would carry.
///
/// Two kinds of answer, and the second is the one that is easy to miss. Some
/// rows hold a **number with a default** — a transform axis, an effect
/// parameter, the Volume — and those are compared with it. The rest exist only
/// because somebody made them: an effect applied, a mask drawn, a stroke
/// painted, a Retime switched on, a shape drawn, a text animator added. A row
/// like that *is* the modification, which is the same call the engine makes
/// for the groups (`reveal_groups`). The numbers under it are compared with
/// what it was made with.
bool _foldRowChanged(LayerFoldRow row, double compWidth, double compHeight) =>
    switch (row) {
      FoldAnimationRow(:final weight, :final lane) =>
        !weight || _differs(lane.weight, 100),
      FoldTransformRow(:final group, :final transform) => group.axes.any((a) {
          final scalar = read(transform, a.prop).baseCurve;
          final fresh = transformDefault(a.prop, compWidth, compHeight);
          // No default to compare against — the Anchor, whose seeded value is
          // the source's own half-size, and Position with no comp size to
          // hand. Only its animation can say anything, and that has been asked
          // already.
          if (fresh == null) return false;
          return switch (scalar) {
            BridgeScalar_Static(:final field0) => field0 != fresh,
            _ => true,
          };
        }),
      FoldVolumeRow(:final scalar) => switch (scalar?.baseCurve) {
          null => false,
          BridgeScalar_Static(:final field0) => field0 != 0,
          _ => true,
        },
      FoldSendRow() => true,
      FoldPanRow(:final scalar) => _differs(scalar, 0),
      FoldGainRow(:final db) => db != 0,
      FoldEffectParamRow(:final param, :final value) =>
        value != null && value != defaultEffectValue(param.kind),
      // A heading is a container, save for an effect's or a style's own: one
      // of either on a layer is a modification even with every parameter left
      // alone, so its name shows and the untouched parameters under it do not.
      FoldGroupRow(:final path) =>
        effectIdOfPath(path) != null || styleIdOfPath(path) != null,
      // The shape is the mask itself, and a point's own width is there only
      // because somebody switched it on. The rest have a fresh value.
      FoldMaskValueRow(:final mask, :final value, :final vertex) =>
        switch (value) {
          MaskValue.path || MaskValue.vertexFeather => true,
          MaskValue.opacity => _differs(mask.opacity, 100),
          _ => _differs(maskScalarOf(mask, value, vertex), 0),
        },
      FoldStrokeValueRow(:final stroke, :final value) => _differs(
          strokeScalarOf(stroke, value), value == StrokeValue.end ? 100 : 0),
      FoldPuppetValueRow(:final pin, :final value) => _differs(
          puppetScalarOf(pin, value),
          switch (value) {
            PuppetValue.rotation => 0,
            PuppetValue.scale => 100,
            _ => null,
          }),
      FoldAnimatorLinkRow(:final animator, :final offset) =>
        offset ? animator.followOffset != 0 : animator.follow != null,
      FoldAnimatorSettingRow(:final animator, :final setting, :final selector) =>
        selector > 0 ||
            animatorSettingChanged(selectorAt(animator, selector), setting),
      FoldAnimatorValueRow(:final animator, :final value, :final selector) =>
        _differs(textAnimatorScalarOf(animator, value, selector: selector),
            textAnimatorDefault(value)),
      FoldShapeValueRow(:final value) => value == ShapeValue.path ||
          _differs(row.scalar, shapeValueDefault(value)),
      FoldRetimeRow() ||
      FoldFlowRow() ||
      FoldMaskRow() ||
      FoldStrokeRow() ||
      FoldPuppetPinRow() ||
      FoldTrackPointRow() ||
      FoldShapeRow() ||
      FoldShapeModifierRow() ||
      FoldShapeGroupRow() ||
      FoldShapePaintRow() =>
        true,
      FoldClipSourceRow() ||
      FoldWaveformRow() ||
      FoldSettingRow() ||
      FoldGroupSettingRow() ||
      FoldExpressionRow() ||
      FoldTextRow() =>
        false,
    };

/// Whether [scalar] reads other than [fresh], the value it is made with. A
/// value with no fresh one to compare, a pin's place or a shape's size, says
/// nothing, as the Anchor does.
bool _differs(BridgeScalar scalar, double? fresh) => switch (scalar.baseCurve) {
      _ when fresh == null => false,
      BridgeScalar_Static(:final field0) => (field0 - fresh).abs() > 1e-6,
      _ => true,
    };

/// What a shape's number is made with: an item's own, and a modifier's as the
/// Add menu puts one down. Null where that depends on the art, a size or a
/// centre, or where nothing is put down until somebody picks one.
double? shapeValueDefault(ShapeValue value) => switch (fillTwin(value) ?? value) {
      ShapeValue.opacity ||
      ShapeValue.gradientStartOpacity ||
      ShapeValue.gradientEndOpacity ||
      ShapeValue.gradientEndPosition ||
      ShapeValue.gradientStopOpacity ||
      ShapeValue.trimEnd ||
      ShapeValue.repeatScale ||
      ShapeValue.repeatStartOpacity ||
      ShapeValue.repeatEndOpacity ||
      ShapeValue.deformScale ||
      ShapeValue.taperStart ||
      ShapeValue.taperEnd =>
        100,
      ShapeValue.gradientStartPosition ||
      ShapeValue.gradientHighlight ||
      ShapeValue.gradientHighlightAngle ||
      ShapeValue.roundness ||
      ShapeValue.shapeRotation ||
      ShapeValue.outerRoundness ||
      ShapeValue.innerRoundness ||
      ShapeValue.trimStart ||
      ShapeValue.trimOffset ||
      ShapeValue.dashOffset ||
      ShapeValue.repeatOffset ||
      ShapeValue.repeatAnchorX ||
      ShapeValue.repeatAnchorY ||
      ShapeValue.repeatPositionY ||
      ShapeValue.repeatRotation ||
      ShapeValue.twistRotation ||
      ShapeValue.twistAxis ||
      ShapeValue.deformEvolution ||
      ShapeValue.deformSeed ||
      ShapeValue.morphMix ||
      ShapeValue.morphOffset ||
      ShapeValue.taperEase ||
      ShapeValue.capRoundness =>
        0,
      ShapeValue.taperStartLength || ShapeValue.taperEndLength => 50,
      ShapeValue.repeatCopies => 3,
      ShapeValue.deformDetail || ShapeValue.mitreLimit => 4,
      ShapeValue.offsetPath ||
      ShapeValue.twistAngle ||
      ShapeValue.deformAmount ||
      ShapeValue.smoothAmount =>
        10,
      _ => null,
    };

/// What a transform axis reads on a layer nobody has touched, or null for an
/// axis with no knowable default.
///
/// Position is the comp's middle, which is where every add path seeds it
/// (`centred_transform`). The Anchor is the source's own middle, and the source
/// is not this file's to know — so it is exempt, exactly as the engine exempts
/// it when it answers the same question for the groups.
double? transformDefault(BridgeTransformProp prop, double w, double h) =>
    switch (prop) {
      BridgeTransformProp.anchorX || BridgeTransformProp.anchorY => null,
      BridgeTransformProp.ownColourR ||
      BridgeTransformProp.ownColourG ||
      BridgeTransformProp.ownColourB =>
        null,
      BridgeTransformProp.positionX => w > 0 ? w / 2 : null,
      BridgeTransformProp.positionY => h > 0 ? h / 2 : null,
      BridgeTransformProp.positionZ ||
      BridgeTransformProp.anchorZ ||
      BridgeTransformProp.rotation ||
      BridgeTransformProp.rotationX ||
      BridgeTransformProp.rotationY ||
      BridgeTransformProp.orientationX ||
      BridgeTransformProp.orientationY ||
      BridgeTransformProp.orientationZ =>
        0,
      BridgeTransformProp.scaleX ||
      BridgeTransformProp.scaleY ||
      BridgeTransformProp.scaleZ ||
      BridgeTransformProp.opacity =>
        100,
      BridgeTransformProp.blurLevel => 100,
      BridgeTransformProp.lightIntensity => 100,
      BridgeTransformProp.lightColourR ||
      BridgeTransformProp.lightColourG ||
      BridgeTransformProp.lightColourB ||
      BridgeTransformProp.grazingColourR ||
      BridgeTransformProp.grazingColourG ||
      BridgeTransformProp.grazingColourB =>
        1,
      BridgeTransformProp.coneAngle => 90,
      BridgeTransformProp.coneFeather => 50,
      BridgeTransformProp.lightRadius ||
      BridgeTransformProp.falloffDistance =>
        500,
      // Seeded from the comp, as a camera's are.
      BridgeTransformProp.lightWidth || BridgeTransformProp.lightHeight => null,
      BridgeTransformProp.shadowDarkness => 100,
      BridgeTransformProp.hazeAmount => 0,
      BridgeTransformProp.hazeDensity || BridgeTransformProp.hazeScatter => 30,
      BridgeTransformProp.hazeNoise => 40,
      BridgeTransformProp.hazeNoiseSize => 300,
      BridgeTransformProp.hazeColourR ||
      BridgeTransformProp.hazeColourG ||
      BridgeTransformProp.hazeColourB =>
        1,
      BridgeTransformProp.hazeFalloff ||
      BridgeTransformProp.hazeNoiseSpeed ||
      BridgeTransformProp.backgroundBlur =>
        0,
      BridgeTransformProp.shadowDiffusion ||
      BridgeTransformProp.lightTransmission ||
      BridgeTransformProp.reflection ||
      BridgeTransformProp.grazing =>
        0,
      // After Effects' Material options defaults.
      BridgeTransformProp.ambient || BridgeTransformProp.metal => 100,
      BridgeTransformProp.diffuse || BridgeTransformProp.specular => 50,
      BridgeTransformProp.shininess => 5,
      // The rest of a camera's channels are seeded from the comp and from
      // each other (docs/impl/camera.md §1), so there is no number here that
      // means "untouched". Exempt, exactly as the Anchor is.
      BridgeTransformProp.poiX ||
      BridgeTransformProp.poiY ||
      BridgeTransformProp.poiZ ||
      BridgeTransformProp.zoom ||
      BridgeTransformProp.focusDistance ||
      BridgeTransformProp.aperture =>
        null,
    };

/// What a keyed row is called when it is read **out of its fold-out** — the
/// dope sheet's flat list, where "Position" on its own would not say which of
/// a comp's Positions it is (15-DESIGN §12A.1).
///
/// [group] is the container the row sits in — Transform, the effect's own
/// name, the mask's name — or null for a row that hangs straight off the
/// layer, and [label] is the property. Null for a row that is not a property
/// at all: a heading, a mask's own row, a waveform.
({String? group, String label})? foldRowName(LayerFoldRow row) => switch (row) {
      FoldTransformRow(:final group) => (
          group: l10n.transformSection,
          label: group.label
        ),
      FoldRetimeRow() => (group: null, label: l10n.retime),
      FoldTextRow(:final source) => (
          group: l10n.sourceSection,
          label: source.counts ? l10n.sourceTextValue : l10n.sourceText
        ),
      FoldFlowRow(:final kind) => (group: l10n.flowSection, label: kind.label),
      // The user's own name for the effect where one is set, exactly as the
      // fold-out's own heading reads it.
      FoldEffectParamRow(:final info, :final param) => (
          group: info.customName ?? effectLabelOf(info.name),
          label: engineLabel(param.label),
        ),
      FoldMaskValueRow(:final mask, :final value, :final vertex) => (
          group: mask.name,
          label: maskValueLabel(value, vertex)
        ),
      FoldShapeValueRow(:final item, :final modifier, :final value, :final stop) => (
          group: modifier?.name ?? item?.name, label: shapeValueLabel(value, stop: stop)),
      FoldStrokeValueRow(:final stroke, :final value) => (
          group: stroke.name, label: strokeValueLabel(value)),
      FoldPuppetValueRow(:final pin, :final value) => (
          group: pin.name, label: puppetValueLabel(value)),
      FoldVolumeRow(:final clip) => (group: null, label: clip == null ? l10n.volume : l10n.audioGain),
      FoldPanRow() => (group: null, label: l10n.audioPan),
      FoldGainRow() => (group: null, label: l10n.audioGain),
      FoldSendRow(:final bus) => (group: l10n.audioSends, label: bus),
      FoldAnimatorValueRow(:final animator, :final value) => (
          group: animator.name,
          label: textAnimatorValueLabel(value, animator)
        ),
      _ => null,
    };

/// A set that answers yes to every path: [layerFoldRows] handed this builds a
/// layer's rows as though every twirl in it were down.
const Set<String> everyFoldPath = _EveryPath();

/// The **Animated filter**'s answer for every layer there is: keyed rows only,
/// whichever layer is asked about, so the filter is on for the whole comp
/// rather than for the handful of layers a reveal opened. The
/// same trick [everyFoldPath] plays, one map along: a reveal names the layers
/// it filters, and the strip filters them all.
const Map<String, RevealFilter> everyLayerKeyframed = _EveryLayer();

class _EveryLayer extends MapBase<String, RevealFilter> {
  const _EveryLayer();
  @override
  RevealFilter? operator [](Object? key) => RevealFilter.keyframed;
  @override
  void operator []=(String key, RevealFilter value) {}
  @override
  void clear() {}
  @override
  Iterable<String> get keys => const [];
  @override
  RevealFilter? remove(Object? key) => null;
}

String maskValueLabel(MaskValue value, [int vertex = -1]) => switch (value) {
      MaskValue.path => l10n.maskPath,
      MaskValue.opacity => l10n.maskOpacity,
      MaskValue.feather => l10n.maskFeather,
      MaskValue.expansion => l10n.maskExpansion,
      // Counted from one, as the person drawing counts points.
      MaskValue.vertexFeather => l10n.maskVertexFeather(vertex + 1),
    };

/// Which of a mask's animatable numbers [value] names. The shape is not one of
/// them — it has no number — and asks for the still zero nobody reads, as does
/// a per-point feather naming a point the mask no longer has.
BridgeScalar maskScalarOf(BridgeMask mask, MaskValue value,
        [int vertex = -1]) =>
    switch (value) {
      MaskValue.opacity => mask.opacity,
      MaskValue.feather => mask.feather,
      MaskValue.expansion => mask.expansion,
      MaskValue.vertexFeather =>
        vertex >= 0 && vertex < mask.vertexFeather.length
            ? mask.vertexFeather[vertex]
            : const BridgeScalar.static_(0),
      MaskValue.path => const BridgeScalar.static_(0),
    };

BridgeMask maskWithScalar(BridgeMask mask, MaskValue value, BridgeScalar to,
        [int vertex = -1]) =>
    BridgeMask(
      id: mask.id,
      name: mask.name,
      vertices: mask.vertices,
      closed: mask.closed,
      inverted: mask.inverted,
      opacity: value == MaskValue.opacity ? to : mask.opacity,
      mode: mask.mode,
      feather: value == MaskValue.feather ? to : mask.feather,
      vertexFeather: value == MaskValue.vertexFeather
          ? [
              for (var i = 0; i < mask.vertexFeather.length; i++)
                i == vertex ? to : mask.vertexFeather[i]
            ]
          : mask.vertexFeather,
      expansion: value == MaskValue.expansion ? to : mask.expansion,
      colour: mask.colour,
      pathKeys: mask.pathKeys,
    );

/// A set that holds every path there is.
///
/// [layerFoldRows] asks `open.contains(path)` to decide which twirls are down;
/// handed this, it answers yes to all of them and builds the layer's rows as
/// if the whole fold-out were open. That is what [layerKeys] wants — every
/// keyed property, whatever the user has actually twirled — and it gets it
/// without anyone having to enumerate a layer's paths first, so there stays
/// one description of what a layer's rows are.
class _EveryPath extends SetBase<String> {
  const _EveryPath();
  @override
  bool contains(Object? element) => true;
  @override
  bool add(String value) => false;
  @override
  String? lookup(Object? element) => element is String ? element : null;
  @override
  bool remove(Object? value) => false;
  @override
  Iterator<String> get iterator => const <String>[].iterator;
  @override
  int get length => 0;
  @override
  Set<String> toSet() => <String>{};
}

/// Every keyframe anywhere on a layer, in time order — the diamonds a layer's
/// **own** row shows while it is shut (15-DESIGN §12A.1).
///
/// A twirled-open layer draws its keys per property lane; a shut one has to
/// say the same thing on one row, so this walks the fold-out as though every
/// twirl were down and gathers what each lane would have drawn.
///
/// **One key per time.** Two properties keyed on the same frame drew one
/// diamond exactly on top of another, so the second was never seen; a baked
/// import, where all seven of a camera's curves are keyed on every frame, paid
/// for seventeen thousand of them to show two thousand. The first key on a
/// time is kept and the rest dropped, which leaves the row looking as it
/// always did.
List<BridgeKeyframe> layerKeys({
  required BridgeLayerEntry entry,
  bool hasAudio = false,
}) =>
    keysOfRows(layerFoldRows(
      entry: entry,
      open: everyFoldPath,
      hasAudio: hasAudio,
    ));

List<BridgeKeyframe> effectValueKeys(BridgeEffectValue? value) => switch (value) {
      BridgeEffectValue_Float(:final field0) ||
      BridgeEffectValue_Seed(:final field0) => keysOfScalar(field0) ?? const [],
      BridgeEffectValue_Colour(:final field0) =>
        rowKeysOf([field0.r, field0.g, field0.b, field0.a].map(asKeyed)),
      BridgeEffectValue_Point(:final field0) =>
        rowKeysOf([field0.x, field0.y].map(asKeyed)),
      _ => const [],
    };

/// Every key on [rows], one for each instant, for a summary of them.
List<BridgeKeyframe> keysOfRows(Iterable<LayerFoldRow> rows) {
  final seen = <double, BridgeKeyframe>{};
  for (final row in rows) {
    for (final key in laneKeysOf(row)) {
      // By seconds rather than by the rational itself: one instant can arrive
      // as 1/25 from one property and 2/50 from another, and both land on the
      // same diamond when the row is drawn.
      seen.update(rationalSeconds(key.time), (was) => _shared(was, key),
          ifAbsent: () => key);
    }
  }
  return seen.values.toList();
}

BridgeKeyframe _shared(BridgeKeyframe a, BridgeKeyframe b) {
  final into = keyShapeOfSide(a.interpIn) == keyShapeOfSide(b.interpIn);
  final out = keyShapeOfSide(a.interpOut) == keyShapeOfSide(b.interpOut);
  if (into && out) return a;
  return BridgeKeyframe(
      time: a.time,
      value: a.value,
      interpIn: into ? a.interpIn : const BridgeSideInterp.linear(),
      interpOut: out ? a.interpOut : const BridgeSideInterp.linear());
}

String strokeValueLabel(StrokeValue value) => switch (value) {
      StrokeValue.start => l10n.strokeStart,
      StrokeValue.end => l10n.strokeEnd,
    };

BridgeScalar strokeScalarOf(BridgeStroke stroke, StrokeValue value) =>
    switch (value) {
      StrokeValue.start => stroke.start,
      StrokeValue.end => stroke.end,
    };

BridgeStroke strokeWithScalar(
        BridgeStroke stroke, StrokeValue value, BridgeScalar to, {UuidValue? id}) =>
    BridgeStroke(
      id: id ?? stroke.id,
      name: stroke.name,
      points: stroke.points,
      colour: stroke.colour,
      width: stroke.width,
      hardness: stroke.hardness,
      shape: stroke.shape,
      opacity: stroke.opacity,
      start: value == StrokeValue.start ? to : stroke.start,
      end: value == StrokeValue.end ? to : stroke.end,
      mode: stroke.mode,
      blend: stroke.blend,
      cloneOffsetX: stroke.cloneOffsetX,
      cloneOffsetY: stroke.cloneOffsetY,
    );

String shapeValueLabel(ShapeValue value, {int stop = 0}) => switch (value) {
      ShapeValue.path => l10n.shapePath,
      ShapeValue.shapeWidth => l10n.fxWidth,
      ShapeValue.shapeHeight => l10n.fxHeight,
      ShapeValue.shapePositionX => l10n.fxPositionX,
      ShapeValue.shapePositionY => l10n.fxPositionY,
      ShapeValue.roundness => l10n.fxRoundness,
      ShapeValue.points => l10n.shapePoints,
      ShapeValue.shapeRotation => l10n.fxRotation,
      ShapeValue.outerRadius => l10n.fxOuterRadius,
      ShapeValue.innerRadius => l10n.fxInnerRadius,
      ShapeValue.outerRoundness => l10n.shapeOuterRoundness,
      ShapeValue.innerRoundness => l10n.shapeInnerRoundness,
      ShapeValue.fillColour => l10n.shapeFill,
      ShapeValue.gradientColour => l10n.shapeGradientColour,
      ShapeValue.strokeColour => l10n.shapeStroke,
      ShapeValue.strokeWidth => l10n.shapeStrokeWidth,
      ShapeValue.opacity => l10n.shapeOpacity,
      ShapeValue.gradientStopPosition =>
        l10n.shapeGradientStopPositionRow(stop + 1),
      ShapeValue.gradientStopColour =>
        l10n.shapeGradientStopColourRow(stop + 1),
      ShapeValue.gradientStopOpacity =>
        l10n.shapeGradientStopOpacityRow(stop + 1),
      ShapeValue.gradientStartOpacity => l10n.shapeGradientStartOpacity,
      ShapeValue.gradientEndOpacity => l10n.shapeGradientEndOpacity,
      ShapeValue.gradientStartPosition => l10n.shapeGradientStartPosition,
      ShapeValue.gradientEndPosition => l10n.shapeGradientEndPosition,
      ShapeValue.gradientStartX => l10n.shapeGradientStartX,
      ShapeValue.gradientStartY => l10n.shapeGradientStartY,
      ShapeValue.gradientEndX => l10n.shapeGradientEndX,
      ShapeValue.gradientEndY => l10n.shapeGradientEndY,
      ShapeValue.gradientHighlight => l10n.fxHighlightLength,
      ShapeValue.gradientHighlightAngle => l10n.fxHighlightAngle,
      ShapeValue.strokeGradientColour => l10n.shapeStrokeGradientColour,
      ShapeValue.strokeGradientStartOpacity =>
        l10n.shapeStrokeGradientStartOpacity,
      ShapeValue.strokeGradientEndOpacity => l10n.shapeStrokeGradientEndOpacity,
      ShapeValue.strokeGradientStartPosition =>
        l10n.shapeStrokeGradientStartPosition,
      ShapeValue.strokeGradientEndPosition =>
        l10n.shapeStrokeGradientEndPosition,
      ShapeValue.strokeGradientStopPosition =>
        l10n.shapeStrokeGradientStopPositionRow(stop + 1),
      ShapeValue.strokeGradientStopColour =>
        l10n.shapeStrokeGradientStopColourRow(stop + 1),
      ShapeValue.strokeGradientStopOpacity =>
        l10n.shapeStrokeGradientStopOpacityRow(stop + 1),
      ShapeValue.strokeGradientStartX => l10n.shapeStrokeGradientStartX,
      ShapeValue.strokeGradientStartY => l10n.shapeStrokeGradientStartY,
      ShapeValue.strokeGradientEndX => l10n.shapeStrokeGradientEndX,
      ShapeValue.strokeGradientEndY => l10n.shapeStrokeGradientEndY,
      ShapeValue.strokeGradientHighlight => l10n.shapeStrokeHighlightLength,
      ShapeValue.strokeGradientHighlightAngle => l10n.shapeStrokeHighlightAngle,
      ShapeValue.smoothAmount => l10n.shapeModifierAmount,
      ShapeValue.morphMix => l10n.shapeMorphMix,
      ShapeValue.morphOffset => l10n.shapeMorphOffset,
      ShapeValue.twistAngle => l10n.shapeTwistAngle,
      ShapeValue.twistRotation => l10n.shapeTwistRotation,
      ShapeValue.twistAxis => l10n.shapeTwistAxis,
      ShapeValue.twistCentreX => l10n.shapeTwistCentreX,
      ShapeValue.twistCentreY => l10n.shapeTwistCentreY,
      ShapeValue.deformAmount => l10n.shapeDeformAmount,
      ShapeValue.deformScale => l10n.shapeDeformScale,
      ShapeValue.deformEvolution => l10n.shapeDeformEvolution,
      ShapeValue.deformSeed => l10n.shapeDeformSeed,
      ShapeValue.deformDetail => l10n.shapeDeformDetail,
      ShapeValue.offsetPath => l10n.shapeModifierAmount,
      ShapeValue.trimStart => l10n.shapeTrimStart,
      ShapeValue.trimEnd => l10n.shapeTrimEnd,
      ShapeValue.trimOffset => l10n.shapeTrimOffset,
      ShapeValue.dash => l10n.shapeDash,
      ShapeValue.gap => l10n.shapeGap,
      ShapeValue.dashOffset => l10n.shapeDashOffset,
      ShapeValue.taperStart => l10n.shapeTaperStart,
      ShapeValue.taperEnd => l10n.shapeTaperEnd,
      ShapeValue.taperStartLength => l10n.shapeTaperStartLength,
      ShapeValue.taperEndLength => l10n.shapeTaperEndLength,
      ShapeValue.taperEase => l10n.shapeTaperEase,
      ShapeValue.capRoundness => l10n.shapeCapRoundness,
      ShapeValue.mitreLimit => l10n.shapeMitreLimit,
      ShapeValue.repeatCopies => l10n.shapeRepeatCopies,
      ShapeValue.repeatOffset => l10n.shapeRepeatOffset,
      ShapeValue.repeatAnchorX => l10n.shapeRepeatAnchorX,
      ShapeValue.repeatAnchorY => l10n.shapeRepeatAnchorY,
      ShapeValue.repeatPositionX => l10n.shapeRepeatPositionX,
      ShapeValue.repeatPositionY => l10n.shapeRepeatPositionY,
      ShapeValue.repeatRotation => l10n.shapeRepeatRotation,
      ShapeValue.repeatScale => l10n.shapeRepeatScale,
      ShapeValue.repeatStartOpacity => l10n.shapeRepeatStartOpacity,
      ShapeValue.repeatEndOpacity => l10n.shapeRepeatEndOpacity,
    };

const BridgeScalar _none = BridgeScalar.static_(0);
const BridgeScalar _mitreLimit = BridgeScalar.static_(4);

/// The far end of a ramp nobody has given a colour: black, which is what the
/// engine draws.
const _black = BridgeColour(
    r: _none, g: _none, b: _none, a: BridgeScalar.static_(1));

/// Which of [item]'s colours [value] names, every channel as it is stored,
/// for a gradient stop's colour the stop's. Null where there is none: no fill,
/// no outline, a gradient with no end colour yet, or a stop that has gone.
BridgeColour? shapeColourOf(BridgeShapeItem item, ShapeValue value,
        {int stop = 0}) =>
    switch (value) {
      ShapeValue.fillColour => item.fill,
      ShapeValue.strokeColour => item.stroke,
      ShapeValue.gradientColour => item.gradientColour,
      ShapeValue.gradientStopColour => stop < item.gradientStops.length
          ? item.gradientStops[stop].colour
          : null,
      _ => switch (fillTwin(value)) {
          final twin? =>
            shapeColourOf(shapeOutlineAsFill(item), twin, stop: stop),
          null => null,
        },
    };

/// [item] with the colour [value] names replaced by [to]. A gradient's end
/// colour is made by the first write; a stop that has gone takes nothing.
BridgeShapeItem shapeWithColour(
        BridgeShapeItem item, ShapeValue value, BridgeColour to,
        {int stop = 0}) =>
    switch (value) {
      ShapeValue.fillColour => shapeItemWith(item, fill: to),
      ShapeValue.strokeColour => shapeItemWith(item, stroke: to),
      ShapeValue.gradientColour => shapeItemWith(item, gradientColour: to),
      ShapeValue.gradientStopColour => shapeItemWith(item, gradientStops: [
          for (final (index, s) in item.gradientStops.indexed)
            index != stop
                ? s
                : BridgeGradientStop(
                    position: s.position,
                    colour: to,
                    opacity: s.opacity,
                    midpoint: s.midpoint),
        ]),
      _ => switch (fillTwin(value)) {
          final twin? => shapeOutlineFrom(item,
              shapeWithColour(shapeOutlineAsFill(item), twin, to, stop: stop)),
          null => item,
        },
    };

/// The first pair of an item's dash list, or a still zero where it has none —
/// which is what a solid outline reads as.
BridgeScalar _dashAt(BridgeShapeItem item, int index) =>
    item.dashes.isEmpty
        ? const BridgeScalar.static_(0)
        : item.dashes[index % item.dashes.length];

BridgeScalar shapeScalarOf(BridgeShapeItem item, ShapeValue value,
        {int stop = 0}) =>
    switch (value) {
      // A stop that has gone reads as the still number nobody draws.
      ShapeValue.gradientStopPosition => stop < item.gradientStops.length
          ? item.gradientStops[stop].position
          : const BridgeScalar.static_(0),
      ShapeValue.gradientStopOpacity => stop < item.gradientStops.length
          ? item.gradientStops[stop].opacity
          : const BridgeScalar.static_(100),
      // A gradient's colours read as one channel each, named by the slot.
      ShapeValue.gradientColour ||
      ShapeValue.gradientStopColour =>
        colourChannel(
            shapeColourOf(item, value, stop: stop ~/ 4) ?? _black, stop % 4),
      // The shape is not a number and asks for the still zero nobody reads,
      // exactly as a mask's path row does.
      ShapeValue.path => const BridgeScalar.static_(0),
      // A drawn path has none of these and reads the still zero.
      ShapeValue.shapeWidth => item.primitive?.width ?? _none,
      ShapeValue.shapeHeight => item.primitive?.height ?? _none,
      ShapeValue.shapePositionX => item.primitive?.positionX ?? _none,
      ShapeValue.shapePositionY => item.primitive?.positionY ?? _none,
      ShapeValue.roundness => item.primitive?.roundness ?? _none,
      ShapeValue.points => item.primitive?.points ?? _none,
      ShapeValue.shapeRotation => item.primitive?.rotation ?? _none,
      ShapeValue.outerRadius => item.primitive?.outerRadius ?? _none,
      ShapeValue.innerRadius => item.primitive?.innerRadius ?? _none,
      ShapeValue.outerRoundness => item.primitive?.outerRoundness ?? _none,
      ShapeValue.innerRoundness => item.primitive?.innerRoundness ?? _none,
      ShapeValue.gradientStartOpacity => item.gradientStartOpacity,
      ShapeValue.gradientEndOpacity => item.gradientEndOpacity,
      ShapeValue.gradientStartPosition => item.gradientStartPosition,
      ShapeValue.gradientEndPosition => item.gradientEndPosition,
      ShapeValue.gradientStartX => item.gradientStartX,
      ShapeValue.gradientStartY => item.gradientStartY,
      ShapeValue.gradientEndX => item.gradientEndX,
      ShapeValue.gradientEndY => item.gradientEndY,
      ShapeValue.gradientHighlight => item.gradientHighlight,
      ShapeValue.gradientHighlightAngle => item.gradientHighlightAngle,
      // The outline's ramp reads as the fill's does.
      ShapeValue.strokeGradientColour ||
      ShapeValue.strokeGradientStartOpacity ||
      ShapeValue.strokeGradientEndOpacity ||
      ShapeValue.strokeGradientStartPosition ||
      ShapeValue.strokeGradientEndPosition ||
      ShapeValue.strokeGradientStopPosition ||
      ShapeValue.strokeGradientStopColour ||
      ShapeValue.strokeGradientStopOpacity ||
      ShapeValue.strokeGradientStartX ||
      ShapeValue.strokeGradientStartY ||
      ShapeValue.strokeGradientEndX ||
      ShapeValue.strokeGradientEndY ||
      ShapeValue.strokeGradientHighlight ||
      ShapeValue.strokeGradientHighlightAngle =>
        shapeScalarOf(shapeOutlineAsFill(item), fillTwin(value)!, stop: stop),
      // A modifier's number is on the modifier's own row; asked of the item
      // it reads as the still zero nobody draws, as a gone stop does.
      ShapeValue.smoothAmount ||
      ShapeValue.morphMix ||
      ShapeValue.morphOffset ||
      ShapeValue.twistAngle ||
      ShapeValue.twistRotation ||
      ShapeValue.twistAxis ||
      ShapeValue.twistCentreX ||
      ShapeValue.twistCentreY ||
      ShapeValue.deformAmount ||
      ShapeValue.deformScale ||
      ShapeValue.deformEvolution ||
      ShapeValue.deformSeed ||
      ShapeValue.deformDetail ||
      ShapeValue.offsetPath ||
      ShapeValue.trimStart ||
      ShapeValue.trimEnd ||
      ShapeValue.trimOffset ||
      ShapeValue.repeatCopies ||
      ShapeValue.repeatOffset ||
      ShapeValue.repeatAnchorX ||
      ShapeValue.repeatAnchorY ||
      ShapeValue.repeatPositionX ||
      ShapeValue.repeatPositionY ||
      ShapeValue.repeatRotation ||
      ShapeValue.repeatScale ||
      ShapeValue.repeatStartOpacity ||
      ShapeValue.repeatEndOpacity =>
        _none,
      ShapeValue.dash => _dashAt(item, 0),
      ShapeValue.gap => _dashAt(item, 1),
      ShapeValue.dashOffset => item.dashOffset,
      ShapeValue.taperStart => item.taper?.start ?? _none,
      ShapeValue.taperEnd => item.taper?.end ?? _none,
      ShapeValue.taperStartLength => item.taper?.startLength ?? _none,
      ShapeValue.taperEndLength => item.taper?.endLength ?? _none,
      ShapeValue.taperEase => item.taper?.ease ?? _none,
      ShapeValue.capRoundness => item.strokeEnds?.capRoundness ?? _none,
      ShapeValue.mitreLimit => item.strokeEnds?.mitreLimit ?? _mitreLimit,
      // A colour's row reads as its red, the channel a lane shows the keys
      // of; `stop` names the others.
      ShapeValue.fillColour => switch (item.fill) {
          final c? => colourChannel(c, stop),
          null => _none,
        },
      ShapeValue.strokeColour => switch (item.stroke) {
          final c? => colourChannel(c, stop),
          null => _none,
        },
      ShapeValue.strokeWidth => item.strokeWidth,
      ShapeValue.opacity => item.opacity,
    };

/// [item] with whatever is named replaced and everything else carried over.
///
/// The **one** place that lists a shape item's fields. Four gestures copy an
/// item — a value row, a rename, an opacity drag and a point drag — and a
/// modifier added to three of them and forgotten in the fourth would be a
/// setting that quietly reset itself when you dragged something else.
BridgeShapeItem shapeItemWith(
  BridgeShapeItem item, {
  UuidValue? id,
  String? name,
  List<BridgeVertex>? vertices,
  bool? closed,
  ShapeValue? value,
  BridgeScalar? to,
  BridgeColour? fill,
  BridgeColour? stroke,
  BridgeStrokeGradient? strokeGradient,
  int? gradient,
  BridgeColour? gradientColour,
  BridgeScalar? gradientStartX,
  BridgeScalar? gradientStartY,
  BridgeScalar? gradientEndX,
  BridgeScalar? gradientEndY,
  BridgeScalar? gradientStartOpacity,
  BridgeScalar? gradientEndOpacity,
  BridgeScalar? gradientStartPosition,
  BridgeScalar? gradientEndPosition,
  Float64List? gradientMidpoints,
  BridgeScalar? gradientHighlight,
  BridgeScalar? gradientHighlightAngle,
  List<BridgeGradientStop>? gradientStops,
  int? gradientMixing,
  int? combine,
  int stop = 0,
  BridgeShapeTaper? taper,
  int? taperScope,
  int? lineCap,
  int? lineJoin,
  bool? keepWidth,
  bool removeTaper = false,
  bool removeFill = false,
  bool removeStroke = false,
  bool? hidden,
  bool? fillHidden,
  bool? strokeHidden,
}) {
  BridgeScalar at(ShapeValue which, BridgeScalar was) =>
      value == which ? to! : was;
  final tapered = item.taper;
  final made = item.primitive;
  final ends = item.strokeEnds;
  return BridgeShapeItem(
    id: id ?? item.id,
    name: name ?? item.name,
    vertices: vertices ?? item.vertices,
    closed: closed ?? item.closed,
    fill: removeFill
        ? null
        : fill ??
            switch (item.fill) {
              final c? when value == ShapeValue.fillColour =>
                colourWithChannel(c, stop, to!),
              final c => c,
            },
    stroke: removeStroke
        ? null
        : stroke ??
            switch (item.stroke) {
              final c? when value == ShapeValue.strokeColour =>
                colourWithChannel(c, stop, to!),
              final c => c,
            },
    strokeWidth: at(ShapeValue.strokeWidth, item.strokeWidth),
    strokeGradient: strokeGradient ??
        switch (value == null ? null : fillTwin(value)) {
          // One of the outline's numbers, written as the fill's would be.
          final twin? => _outlineOf(shapeItemWith(shapeOutlineAsFill(item),
              value: twin, to: to, stop: stop)),
          null => item.strokeGradient,
        },
    opacity: at(ShapeValue.opacity, item.opacity),
    gradient: gradient ?? item.gradient,
    gradientColour: gradientColour ??
        switch (value) {
          ShapeValue.gradientColour => colourWithChannel(
              item.gradientColour ?? _black, stop % 4, to!),
          _ => item.gradientColour,
        },
    gradientStartX:
        gradientStartX ?? at(ShapeValue.gradientStartX, item.gradientStartX),
    gradientStartY:
        gradientStartY ?? at(ShapeValue.gradientStartY, item.gradientStartY),
    gradientEndX:
        gradientEndX ?? at(ShapeValue.gradientEndX, item.gradientEndX),
    gradientEndY:
        gradientEndY ?? at(ShapeValue.gradientEndY, item.gradientEndY),
    gradientStartOpacity: gradientStartOpacity ??
        at(ShapeValue.gradientStartOpacity, item.gradientStartOpacity),
    gradientEndOpacity: gradientEndOpacity ??
        at(ShapeValue.gradientEndOpacity, item.gradientEndOpacity),
    gradientStartPosition: gradientStartPosition ??
        at(ShapeValue.gradientStartPosition, item.gradientStartPosition),
    gradientEndPosition: gradientEndPosition ??
        at(ShapeValue.gradientEndPosition, item.gradientEndPosition),
    gradientMidpoints: gradientMidpoints ?? item.gradientMidpoints,
    gradientHighlight: gradientHighlight ??
        at(ShapeValue.gradientHighlight, item.gradientHighlight),
    gradientHighlightAngle: gradientHighlightAngle ??
        at(ShapeValue.gradientHighlightAngle, item.gradientHighlightAngle),
    gradientStops: gradientStops ??
        switch (value) {
          // A stop's colour names the stop and the channel together.
          ShapeValue.gradientStopColour => [
              for (final (index, s) in item.gradientStops.indexed)
                if (index != stop ~/ 4)
                  s
                else
                  BridgeGradientStop(
                    position: s.position,
                    colour: colourWithChannel(s.colour, stop % 4, to!),
                    opacity: s.opacity,
                    midpoint: s.midpoint,
                  ),
            ],
          ShapeValue.gradientStopPosition || ShapeValue.gradientStopOpacity => [
              for (final (index, s) in item.gradientStops.indexed)
                if (index != stop)
                  s
                else
                  BridgeGradientStop(
                    position: value == ShapeValue.gradientStopPosition
                        ? to!
                        : s.position,
                    colour: s.colour,
                    opacity: value == ShapeValue.gradientStopOpacity
                        ? to!
                        : s.opacity,
                    midpoint: s.midpoint,
                  ),
            ],
          _ => item.gradientStops,
        },
    gradientMixing: gradientMixing ?? item.gradientMixing,
    combine: combine ?? item.combine,
    hidden: hidden ?? item.hidden,
    fillHidden: fillHidden ?? item.fillHidden,
    strokeHidden: strokeHidden ?? item.strokeHidden,
    pathKeys: item.pathKeys,
    pathExpression: item.pathExpression,
    // Writing a dash or a gap into an item that has neither makes the pair:
    // there is no separate "add dashes" gesture, and a list of one would only
    // be read as a pair anyway.
    dashes: switch (value) {
      ShapeValue.dash => [to!, _dashAt(item, 1), ...item.dashes.skip(2)],
      ShapeValue.gap => [_dashAt(item, 0), to!, ...item.dashes.skip(2)],
      _ => item.dashes,
    },
    dashOffset: at(ShapeValue.dashOffset, item.dashOffset),
    taper: removeTaper
        ? null
        : taper ??
            (tapered == null
                ? null
                : BridgeShapeTaper(
                    start: at(ShapeValue.taperStart, tapered.start),
                    end: at(ShapeValue.taperEnd, tapered.end),
                    startLength:
                        at(ShapeValue.taperStartLength, tapered.startLength),
                    endLength: at(ShapeValue.taperEndLength, tapered.endLength),
                    ease: at(ShapeValue.taperEase, tapered.ease),
                    scope: taperScope ?? tapered.scope,
                  )),
    keepWidth: keepWidth ?? item.keepWidth,
    strokeEnds: lineCap == null &&
            lineJoin == null &&
            value != ShapeValue.capRoundness &&
            value != ShapeValue.mitreLimit
        ? ends
        : BridgeStrokeEnds(
            cap: lineCap ?? ends?.cap ?? 0,
            join: lineJoin ?? ends?.join ?? 0,
            capRoundness:
                at(ShapeValue.capRoundness, ends?.capRoundness ?? _none),
            mitreLimit:
                at(ShapeValue.mitreLimit, ends?.mitreLimit ?? _mitreLimit),
          ),
    primitive: made == null
        ? null
        : BridgeShapePrimitive(
            kind: made.kind,
            positionX: at(ShapeValue.shapePositionX, made.positionX),
            positionY: at(ShapeValue.shapePositionY, made.positionY),
            width: at(ShapeValue.shapeWidth, made.width),
            height: at(ShapeValue.shapeHeight, made.height),
            roundness: at(ShapeValue.roundness, made.roundness),
            points: at(ShapeValue.points, made.points),
            rotation: at(ShapeValue.shapeRotation, made.rotation),
            outerRadius: at(ShapeValue.outerRadius, made.outerRadius),
            innerRadius: at(ShapeValue.innerRadius, made.innerRadius),
            outerRoundness: at(ShapeValue.outerRoundness, made.outerRoundness),
            innerRoundness: at(ShapeValue.innerRoundness, made.innerRoundness),
          ),
  );
}

BridgeShapeItem shapeWithScalar(
        BridgeShapeItem item, ShapeValue value, BridgeScalar to,
        {int stop = 0}) =>
    shapeItemWith(item, value: value, to: to, stop: stop);

BridgeScalar modifierScalarOf(BridgeShapeModifier modifier, ShapeValue value) =>
    switch ((modifier.kind, value)) {
      (BridgeShapeModifierKind_Smooth(:final field0), ShapeValue.smoothAmount) =>
        field0,
      (BridgeShapeModifierKind_Morph(:final field0), ShapeValue.morphMix) =>
        field0.mix,
      (BridgeShapeModifierKind_Morph(:final field0), ShapeValue.morphOffset) =>
        field0.offset,
      (BridgeShapeModifierKind_Offset(:final field0), ShapeValue.offsetPath) =>
        field0,
      (BridgeShapeModifierKind_Trim(:final field0), ShapeValue.trimStart) =>
        field0.start,
      (BridgeShapeModifierKind_Trim(:final field0), ShapeValue.trimEnd) =>
        field0.end,
      (BridgeShapeModifierKind_Trim(:final field0), ShapeValue.trimOffset) =>
        field0.offset,
      (BridgeShapeModifierKind_Twist(:final field0), ShapeValue.twistAngle) =>
        field0.angle,
      (
        BridgeShapeModifierKind_Twist(:final field0),
        ShapeValue.twistRotation
      ) =>
        field0.rotation,
      (BridgeShapeModifierKind_Twist(:final field0), ShapeValue.twistAxis) =>
        field0.axis,
      (BridgeShapeModifierKind_Twist(:final field0), ShapeValue.twistCentreX) =>
        field0.centreX,
      (BridgeShapeModifierKind_Twist(:final field0), ShapeValue.twistCentreY) =>
        field0.centreY,
      (BridgeShapeModifierKind_Deform(:final field0), ShapeValue.deformAmount) =>
        field0.amount,
      (BridgeShapeModifierKind_Deform(:final field0), ShapeValue.deformScale) =>
        field0.scale,
      (
        BridgeShapeModifierKind_Deform(:final field0),
        ShapeValue.deformEvolution
      ) =>
        field0.evolution,
      (BridgeShapeModifierKind_Deform(:final field0), ShapeValue.deformSeed) =>
        field0.seed,
      (BridgeShapeModifierKind_Deform(:final field0), ShapeValue.deformDetail) =>
        field0.detail,
      (BridgeShapeModifierKind_Repeat(:final field0), ShapeValue.repeatCopies) =>
        field0.copies,
      (BridgeShapeModifierKind_Repeat(:final field0), ShapeValue.repeatOffset) =>
        field0.offset,
      (
        BridgeShapeModifierKind_Repeat(:final field0),
        ShapeValue.repeatAnchorX
      ) =>
        field0.anchorX,
      (
        BridgeShapeModifierKind_Repeat(:final field0),
        ShapeValue.repeatAnchorY
      ) =>
        field0.anchorY,
      (
        BridgeShapeModifierKind_Repeat(:final field0),
        ShapeValue.repeatPositionX
      ) =>
        field0.positionX,
      (
        BridgeShapeModifierKind_Repeat(:final field0),
        ShapeValue.repeatPositionY
      ) =>
        field0.positionY,
      (
        BridgeShapeModifierKind_Repeat(:final field0),
        ShapeValue.repeatRotation
      ) =>
        field0.rotation,
      (BridgeShapeModifierKind_Repeat(:final field0), ShapeValue.repeatScale) =>
        field0.scale,
      (
        BridgeShapeModifierKind_Repeat(:final field0),
        ShapeValue.repeatStartOpacity
      ) =>
        field0.startOpacity,
      (
        BridgeShapeModifierKind_Repeat(:final field0),
        ShapeValue.repeatEndOpacity
      ) =>
        field0.endOpacity,
      _ => _none,
    };

BridgeShapeModifier modifierWith(BridgeShapeModifier modifier,
    {ShapeValue? value, BridgeScalar? to, int? deformMode, bool? hidden}) {
  BridgeScalar at(ShapeValue which, BridgeScalar was) =>
      value == which ? to! : was;
  final kind = switch (modifier.kind) {
    BridgeShapeModifierKind_Smooth(:final field0) =>
      BridgeShapeModifierKind.smooth(at(ShapeValue.smoothAmount, field0)),
    BridgeShapeModifierKind_Morph(:final field0) =>
      BridgeShapeModifierKind.morph(BridgeShapeMorph(
        mix: at(ShapeValue.morphMix, field0.mix),
        offset: at(ShapeValue.morphOffset, field0.offset),
      )),
    BridgeShapeModifierKind_Offset(:final field0) =>
      BridgeShapeModifierKind.offset(at(ShapeValue.offsetPath, field0)),
    BridgeShapeModifierKind_Trim(:final field0) =>
      BridgeShapeModifierKind.trim(BridgeShapeTrim(
        start: at(ShapeValue.trimStart, field0.start),
        end: at(ShapeValue.trimEnd, field0.end),
        offset: at(ShapeValue.trimOffset, field0.offset),
      )),
    BridgeShapeModifierKind_Twist(:final field0) =>
      BridgeShapeModifierKind.twist(BridgeShapeTwist(
        angle: at(ShapeValue.twistAngle, field0.angle),
        rotation: at(ShapeValue.twistRotation, field0.rotation),
        axis: at(ShapeValue.twistAxis, field0.axis),
        centreX: at(ShapeValue.twistCentreX, field0.centreX),
        centreY: at(ShapeValue.twistCentreY, field0.centreY),
      )),
    BridgeShapeModifierKind_Deform(:final field0) =>
      BridgeShapeModifierKind.deform(BridgeShapeDeform(
        mode: deformMode ?? field0.mode,
        amount: at(ShapeValue.deformAmount, field0.amount),
        scale: at(ShapeValue.deformScale, field0.scale),
        evolution: at(ShapeValue.deformEvolution, field0.evolution),
        seed: at(ShapeValue.deformSeed, field0.seed),
        detail: at(ShapeValue.deformDetail, field0.detail),
      )),
    BridgeShapeModifierKind_Repeat(:final field0) =>
      BridgeShapeModifierKind.repeat(BridgeShapeRepeater(
        copies: at(ShapeValue.repeatCopies, field0.copies),
        offset: at(ShapeValue.repeatOffset, field0.offset),
        anchorX: at(ShapeValue.repeatAnchorX, field0.anchorX),
        anchorY: at(ShapeValue.repeatAnchorY, field0.anchorY),
        positionX: at(ShapeValue.repeatPositionX, field0.positionX),
        positionY: at(ShapeValue.repeatPositionY, field0.positionY),
        rotation: at(ShapeValue.repeatRotation, field0.rotation),
        scale: at(ShapeValue.repeatScale, field0.scale),
        startOpacity: at(ShapeValue.repeatStartOpacity, field0.startOpacity),
        endOpacity: at(ShapeValue.repeatEndOpacity, field0.endOpacity),
      )),
  };
  return BridgeShapeModifier(
      id: modifier.id,
      name: modifier.name,
      kind: kind,
      hidden: hidden ?? modifier.hidden,
      own: modifier.own);
}

List<BridgeShapeEntry> shapeEntriesWithScalar(
        List<BridgeShapeEntry> entries, FoldShapeValueRow row, BridgeScalar to) =>
    switch (row.modifier) {
      final m? => entries.withModifier(
          m.id, (was) => modifierWith(was, value: row.value, to: to)),
      null => entries.withItem(
          row.item!.id,
          (was) =>
              shapeWithScalar(was, row.value, to,
                  stop: shapeSlot(row.value, row.stop, 0))),
    };

/// A key's position on the comp's frame axis, computed Dart-side from its
/// exact time and the comp's rate so a paint never crosses the bridge for it.
///
/// Fractional on purpose: with the magnet off a key may sit *between* frames
/// (docs/07 §4.5), and it has to draw where it actually is.
double laneKeyFrame(BridgeKeyframe key, double fps,
        [CompositionReference? on, double? near]) =>
    onKeyGrid(clockIn(on)?.compAt(rationalSeconds(key.time) * fps, near: near) ??
        rationalSeconds(key.time) * fps);

Iterable<double> laneKeyFrames(Iterable<BridgeKeyframe> keys, double fps,
    [CompositionReference? on]) {
  final clock = clockIn(on);
  return clock == null
      ? keys.map((k) => laneKeyFrame(k, fps))
      : keys
          .expand((k) => clock.showings(rationalSeconds(k.time) * fps))
          .map((s) => onKeyGrid(s.from));
}

double onKeyGrid(double frame) => (frame * 1000).round() / 1000;

/// The exact time of a (possibly fractional) frame position — what a lane key
/// drag commits.
///
/// Quantised to a thousandth of a frame and built from the comp's exact rate,
/// so the time stays rational (docs/14 §2): at 29.97 a whole frame is exactly
/// 1001/30000 s and half of one is exactly 1001/60000, never a rounded double.
BridgeRational timeOfSubframe(double frame, int fpsNum, int fpsDen,
    [CompositionReference? on]) {
  if (on is ClockedComp) return on.timeOfSubframe(frame);
  final milliframes = (frame * 1000).round();
  return BridgeRational(
    num: milliframes * fpsDen,
    den: 1000 * (fpsNum == 0 ? 1 : fpsNum),
  );
}

/// Run [body] as **one undo step**, however many ops it commits.
///
/// A gesture the model cannot say in a single op — stretching a block of
/// keyframes that spans two layers, reversing it, pasting a clipboard that came
/// off three properties — writes one op per layer per kind, because that is how
/// coarse the ops are. The user made one drag and expects one Ctrl-Z, so the
/// engine folds everything committed between the two calls into one journal
/// entry (`ProjectReference.beginUndoGroup`).
///
/// Closed in a `finally`: a group left open records nothing on the undo stack,
/// so an exception part-way through a gesture must not cost the session its
/// history as well. A null [project] — a widget test with no project open —
/// simply runs [body], which is what leaves this safe to call unconditionally.
void asOneUndoStep(ProjectReference? project, void Function() body,
    {String? name}) {
  if (project == null) {
    body();
    return;
  }
  project.beginUndoGroup();
  if (name != null) project.nameUndoGroup(name: name);
  try {
    body();
  } finally {
    project.endUndoGroup();
  }
}

bool writeRowScalar(LayerReference layer, LayerFoldRow row, BridgeScalar next,
    {UuidValue Function(UuidValue)? member}) {
  layer = row.toolOwner(layer);
  switch (row) {
    case FoldVolumeRow(:final clip):
      if (clip == null) {
        layer.setVolumeDb(value: next);
      } else {
        layer.setClipGainKeys(clip: clip, value: next);
      }
    case FoldPanRow():
      layer.setPan(value: next);
    case FoldSendRow(:final send):
      writeSend(layer, send.bus, level: next);
    case FoldTextRow(:final source):
      return writeTextSourceScalar(layer, source.counts, next);
    case FoldFlowRow(kind: FlowRowKind.inputRate):
      layer.setFlowInputRate(value: next);
    case FoldStrokeValueRow(:final stroke, :final value):
      final id = member?.call(stroke.id) ?? stroke.id;
      final current = layer.getPaint().where((item) => item.id == id).firstOrNull;
      if (current == null) return false;
      layer.setStroke(stroke: strokeWithScalar(current, value, next));
    case FoldPuppetValueRow(:final pin, :final value):
      final id = member?.call(pin.id) ?? pin.id;
      final current = layer.getPuppet()?.pins.where((item) => item.id == id).firstOrNull;
      if (current == null) return false;
      layer.setPuppetPin(pin: puppetPinWithScalar(current, value, next));
    default:
      return false;
  }
  return true;
}

/// Move **several** of a lane row's keyframes at once, as one op per row — the
/// block stretch, Reverse and the Ease popover's Stagger all land here.
///
/// The same rule a single key's drag follows, applied to the whole set at once:
/// every key keeps its value and its eases, only its time moves, and the write
/// is refused outright — returning false, changing nothing — when two keys
/// would share a time. A key may pass another. All or nothing per row, because
/// a half-applied stretch is a block that has come apart.
///
/// A gesture that touches several rows is several calls, one op each. The
/// caller wraps them in an undo group ([asOneUndoStep]) so the whole of it is
/// one step; that is the reason the group exists.
bool moveLaneKeys({
  required ClipCurveWriter writeClips,
  required BridgeLayerEntry entry,
  required LayerFoldRow row,
  required Map<int, BridgeRational?> times,
  // Only a **group header's** row reads it: its list lives on the
  // comp, not the layer. Optional so the layer arms stay callable from tests
  // that hold no composition.
  CompositionReference? comp,
  Set<String> alsoMoving = const {},
}) {
  if (row.toolClip != null) {
    entry = BridgeLayerEntry(layer: row.toolOwner(entry.layer), info: entry.info, cutInfo: entry.cutInfo);
  }
  if (times.isEmpty) return false;

  List<BridgeKeyframe>? movedBy(
    Map<int, BridgeRational?> times,
    List<BridgeKeyframe> keys,
  ) {
    if (times.keys.any((i) => i < 0 || i >= keys.length)) return null;
    return keysApartInOrder([
      for (var i = 0; i < keys.length; i++)
        if (times[i] case final time?)
          BridgeKeyframe(
            time: time,
            value: keys[i].value,
            interpIn: keys[i].interpIn,
            interpOut: keys[i].interpOut,
          )
        else if (!times.containsKey(i))
          keys[i],
    ]);
  }

  List<BridgeKeyframe>? moved(List<BridgeKeyframe> keys) => movedBy(times, keys);

  switch (row) {
    case FoldTransformRow(:final group, :final transform, :final placement):
      final rowKeys = laneKeysOf(row);
      if (times.keys.any((i) => i < 0 || i >= rowKeys.length)) return false;
      final props = <BridgeTransformProp>[];
      final values = <BridgeScalar>[];
      for (final axis in group.axes) {
        final scalar = read(transform, axis.prop);
        // Keys under an expression move, and the expression stays.
        final keys = keysOfScalar(scalar);
        if (keys == null) continue;
        final own = {
          for (final MapEntry(key: i, value: time) in times.entries)
            if (axisKeyIndex(rowKeys, i, keys) case final j?) j: time,
        };
        if (own.isEmpty) continue;
        final next = movedBy(own, keys);
        // Every axis or none: a half-applied move would pull apart keys that
        // sat together.
        if (next == null) return false;
        props.add(axis.prop);
        values.add(withKeys(scalar, next, 0));
      }
      if (props.isEmpty) return false;
      entry.layer.setTransforms(props: props, values: values, clip: placement?.id);
      return true;

    case FoldEffectParamRow(
        :final info,
        :final param,
        :final style,
        :final group,
        clip: final clipId,
        :final inputs,
        :final material,
        :final model,
        :final driver,
      ):
      // Whichever list holds it — a style's keys move exactly as an effect's
      // do, and a group header's and a clip's the same way. The row
      // already says which, so the list is taken rather than searched for;
      // the commit routes by the engine's shared instance lookup either way.
      final List<BridgeEffectInstance> stack;
      if (clipId != null) {
        stack = entry.layer.getClipEffects(clip: clipId, onCompClock: row.onCompClock);
      } else if (group != null) {
        if (comp == null) return false;
        stack = comp.getGroupEffects(group: group);
      } else if (inputs) {
        stack = graphInputsOf(entry.layer);
      } else if (material) {
        stack = entry.layer.getMaterials();
      } else if (model) {
        stack = entry.layer.getModelRows();
      } else if (driver) {
        stack = entry.layer.getGraphDrivers();
      } else {
        stack = style ? entry.layer.getStyles() : entry.layer.getEffects();
      }
      // Every keyed channel of a Colour or a Point moves, or none, each finding
      // its own key by time: the Graph can key one channel alone.
      final rowKeys = laneKeysOf(row);
      BridgeScalar? movedChannel(BridgeScalar s) {
        final keys = keysOfScalar(s);
        if (keys == null) return s;
        final own = {
          for (final MapEntry(key: i, value: time) in times.entries)
            if (axisKeyIndex(rowKeys, i, keys) case final j?) j: time,
        };
        if (own.isEmpty) return s;
        final next = movedBy(own, keys);
        return next == null ? null : withKeys(s, next, keys.last.value);
      }

      for (final instance in stack) {
        if (instance.id() != info.id) continue;
        final value = instance.getValue(id: param.id);
        if (value case BridgeEffectValue_Colour(field0: final c)) {
          final ch = [c.r, c.g, c.b, c.a].map(movedChannel).toList();
          if (ch.any((s) => s == null)) return false;
          instance.setValue(
            id: param.id,
            value: BridgeEffectValue.colour(
                BridgeColour(r: ch[0]!, g: ch[1]!, b: ch[2]!, a: ch[3]!)),
          );
          entry.layer.setEffects(effects: stack);
          return true;
        }
        if (value case BridgeEffectValue_Point(field0: final p)) {
          final ch = [p.x, p.y].map(movedChannel).toList();
          if (ch.any((s) => s == null)) return false;
          instance.setValue(
            id: param.id,
            value: BridgeEffectValue.point(BridgePoint(x: ch[0]!, y: ch[1]!)),
          );
          entry.layer.setEffects(effects: stack);
          return true;
        }
        final (scalar, wrap) = switch (value) {
          BridgeEffectValue_Float(:final field0) =>
            (field0, BridgeEffectValue.float),
          BridgeEffectValue_Seed(:final field0) =>
            (field0, BridgeEffectValue.seed),
          _ => (null, null),
        };
        if (scalar == null || wrap == null) return false;
        final keys = keysOfScalar(scalar);
        if (keys == null) return false;
        final next = moved(keys);
        if (next == null) return false;
        for (final pair in cachedListPairs(info.name)) {
          if (pair.x != param.id && pair.y != param.id) continue;
          if (!info.linkedPairs.contains(pair.stem)) continue;
          final other = pair.x == param.id ? pair.y : pair.x;
          final path = foldRowPath('${entry.layer.internallayerId}', row);
          if (alsoMoving.contains(
              '${path.substring(0, path.length - param.id.length)}$other')) {
            continue;
          }
          if (instance.getValue(id: other)
              case BridgeEffectValue_Float(:final field0)) {
            final half = movedChannel(field0);
            if (half == null) return false;
            instance.setValue(id: other, value: BridgeEffectValue.float(half));
          }
        }
        instance.setValue(
          id: param.id,
          value: wrap(withKeys(scalar, next, keys.last.value)),
        );
        entry.layer.setEffects(effects: stack);
        return true;
      }
      return false;

    case FoldRetimeRow(:final scalar, :final placement):
      final keys = keysOfScalar(scalar);
      if (keys == null) return false;
      final next = moved(keys);
      if (next == null) return false;
      return writeRetimeCurve(entry.layer, withKeys(scalar, next, 0),
          placement: placement, writeClips: writeClips);

    case FoldVolumeRow() ||
          FoldPanRow() ||
          FoldSendRow() ||
          FoldTextRow() ||
          FoldFlowRow() ||
          FoldStrokeValueRow() ||
          FoldPuppetValueRow():
      final scalar = foldRowScalar(row);
      if (scalar == null) return false;
      final keys = keysOfScalar(scalar);
      if (keys == null) return false;
      final next = moved(keys);
      if (next == null) return false;
      return writeRowScalar(entry.layer, row, withKeys(scalar, next, 0));

    case FoldMaskValueRow(:final mask, :final value, :final vertex):
      if (value == MaskValue.path) {
        // A path key is a whole shape, so a *single* move goes to the engine
        // rather than the frontend rebuilding a list of them. Several
        // at once cannot: each `moveMaskPathKey` is its own write, and a run
        // of them would each be checked against the list as it stood, so the
        // set has to be re-timed in one go instead.
        if (times.length == 1) {
          final index = times.keys.first;
          if (index >= mask.pathKeys.length) return false;
          return entry.layer.moveMaskPathKey(
            id: mask.id,
            from: mask.pathKeys[index].time,
            to: times.values.first!,
          );
        }
        final next = moved(mask.pathKeys);
        if (next == null) return false;
        return entry.layer.setMaskPathKeys(id: mask.id, keys: next);
      }
      final scalar = maskScalarOf(mask, value, vertex);
      if (scalar is! BridgeScalar_Keyframed) return false;
      final next = moved(scalar.field0);
      if (next == null) return false;
      final current = entry.layer.getMasks().where((m) =>
          m.id == mask.id).firstOrNull;
      if (current == null) return false;
      entry.layer.setMask(
        mask: maskWithScalar(current, value, BridgeScalar.keyframed(next), vertex),
        at: null,
      );
      return true;

    case FoldShapeValueRow(:final item, :final modifier, :final value, :final stop):
      if (value == ShapeValue.path && item != null) {
        // A path key is a whole shape, so a *single* move goes to the engine
        // rather than the frontend rebuilding a list of them.
        // Several at once cannot: each move is its own write, checked against
        // the list as it stood, so the set has to be re-timed in one go.
        if (times.length == 1) {
          final index = times.keys.first;
          if (index >= item.pathKeys.length) return false;
          return entry.layer.moveShapePathKey(
            id: item.id,
            from: item.pathKeys[index].time,
            to: times.values.first!,
          );
        }
        final next = moved(item.pathKeys);
        if (next == null) return false;
        return entry.layer.setShapePathKeys(id: item.id, keys: next);
      }
      if (modifier != null) {
        final shapeScalar = modifierScalarOf(modifier, value);
        if (shapeScalar is! BridgeScalar_Keyframed) return false;
        final shapeNext = moved(shapeScalar.field0);
        if (shapeNext == null) return false;
        entry.layer.setShapeContents(
          contents: entry.layer.getShapeContents().withModifier(
              modifier.id,
              (was) => modifierWith(was,
                  value: value, to: BridgeScalar.keyframed(shapeNext))),
          at: null,
        );
        return true;
      }
      if (item == null) return false;
      final contents = entry.layer.getShapeContents();
      final current = contents.where((entry) =>
          shapeEntryId(entry) == item.id).firstOrNull?.kind;
      if (current is! BridgeShapeEntryKind_Item) return false;
      var written = current.field0;
      final slots = isColourValue(value)
          ? [for (final channel in const [0, 1, 2]) shapeSlot(value, stop, channel)]
          : [stop];
      for (final channel in slots) {
        final shapeScalar = shapeScalarOf(item, value, stop: channel);
        if (shapeScalar is! BridgeScalar_Keyframed) return false;
        final shapeNext = moved(shapeScalar.field0);
        if (shapeNext == null) return false;
        written = shapeWithScalar(
            written, value, BridgeScalar.keyframed(shapeNext),
            stop: channel);
      }
      entry.layer.setShapeContents(
        contents:
            contents.withItem(item.id, (_) => written),
        at: null,
      );
      return true;

    case FoldAnimatorValueRow(
        :final index,
        :final animator,
        :final value,
        :final selector
      ):
      final scalar = textAnimatorScalarOf(animator, value, selector: selector);
      if (scalar is! BridgeScalar_Keyframed) return false;
      final next = moved(scalar.field0);
      if (next == null) return false;
      writeTextAnimatorScalar(
        layer: entry.layer,
        index: index,
        value: value,
        to: BridgeScalar.keyframed(next),
        selector: selector,
      );
      return true;

    case _:
      return false;
  }
}

/// A fold row's stable path — its id for selection, for the lane's keyframes,
/// and for working out what contains it.
///
/// Hierarchical on purpose, sharing its prefixes with [FoldGroupRow.path]:
/// selecting `<layer>/effects/<effect>/<param>` is what tells the outline to
/// highlight that effect's heading and that layer's row (docs/07 §4.3), and
/// `startsWith` is the whole of the "is this my ancestor" test.
String foldRowPath(String layerId, LayerFoldRow row) => _foldPath(
    row.toolClip == null ? layerId : clipFoldPrefix(row.toolClip!), row);

String _foldPath(String layerId, LayerFoldRow row) => switch (row) {
      FoldAnimationRow(:final parent,:final lane,:final weight) => lanePath(foldRowPath(layerId,parent),lane,weight),
      FoldGroupRow(:final path) => path,
      FoldTransformRow(:final group, :final placement) => placement == null
          ? transformGroupPath(layerId, group)
          : placement.transformPath(group.axes.first.prop),
      FoldEffectParamRow(:final info, :final param, clip: final c?) =>
        '${effectPath(clipFoldPrefix(c), info.id.toString())}/${param.id}',
      FoldEffectParamRow(:final info, :final param, group: final g?) =>
        '${effectPath(groupFoldPrefix(g), info.id.toString())}/${param.id}',
      FoldEffectParamRow(:final param, inputs: true) =>
        '${inputsPath(layerId)}/${param.id}',
      FoldEffectParamRow(:final info, :final param, material: true) =>
        '${modelMaterialPath(layerId, info.id.toString())}/${param.id}',
      FoldEffectParamRow(:final info, :final param, model: true) =>
        '${info.name == 'model_part' ? modelPartPath(layerId, info.id.toString()) : modelAnimationPath(layerId)}/${param.id}',
      FoldEffectParamRow(:final info, :final param, driver: true) =>
        '${driverPath(layerId, info.id.toString())}/${param.id}',
      FoldEffectParamRow(:final info, :final param, :final style) =>
        '${style ? stylePath(layerId, info.id.toString()) : effectPath(layerId, info.id.toString())}'
            '/${param.id}',
      FoldVolumeRow(:final clip) => clip == null
          ? '${audioPath(layerId)}/volume' : '${audioPath(clipFoldPrefix(clip))}/gain',
      FoldPanRow() => '${audioPath(layerId)}/pan',
      FoldGainRow() => '${audioPath(layerId)}/gain',
      FoldSendRow(:final send) => '${sendsPath(layerId)}/${send.bus}',
      FoldRetimeRow(:final placement) =>
        retimePath(placement == null ? layerId : clipFoldPrefix(placement.clip.id)),
      FoldFlowRow(:final kind) => '${flowPath(layerId)}/${kind.name}',
      FoldClipSourceRow(:final clip, :final field) =>
        '${clipFoldPrefix(clip.id)}/source/${field.name}',
      FoldWaveformRow() => waveformPath(layerId),
      FoldTrackPointRow(:final point) => trackPointPath(layerId, point.id),
      FoldTextRow() => '${textSourcePath(layerId)}/words',
      FoldExpressionRow(:final parent) =>
        '${foldRowPath(layerId, parent)}/expression',
      FoldSettingRow(:final setting) =>
        '${transformPath(layerId)}/${setting.name}',
      FoldGroupSettingRow(:final group, :final setting) =>
        '${groupParamsPath(group.id)}/${setting.name}',
      FoldAnimatorLinkRow(:final index, :final offset) =>
        '${animatorPath(layerId, index)}/${offset ? 'linkOffset' : 'link'}',
      FoldAnimatorSettingRow(:final index, :final setting, :final selector) =>
        '${animatorPath(layerId, index)}/'
            '${animatorSelectorSegment(selector)}${setting.name}',
      FoldAnimatorValueRow(:final index, :final value, :final selector) =>
        '${animatorPath(layerId, index)}/'
            '${animatorSelectorSegment(selector)}${value.name}',
      FoldMaskRow(:final mask) => '${masksPath(layerId)}/${mask.id}',
      FoldMaskValueRow(:final mask, :final value, :final vertex) =>
        '${masksPath(layerId)}/${mask.id}/${value.name}'
            '${vertex < 0 ? '' : '/$vertex'}',
      FoldStrokeRow(:final stroke) => '${paintPath(layerId)}/${stroke.id}',
      FoldStrokeValueRow(:final stroke, :final value) =>
        '${paintPath(layerId)}/${stroke.id}/${value.name}',
      FoldPuppetPinRow(:final pin) => '${puppetPath(layerId)}/${pin.id}',
      FoldPuppetValueRow(:final pin, :final value) =>
        '${puppetPath(layerId)}/${pin.id}/${value.name}',
      FoldShapeRow(:final item) => '${contentsPath(layerId)}/${item.id}',
      FoldShapeModifierRow(:final modifier) =>
        '${contentsPath(layerId)}/${modifier.id}',
      FoldShapeGroupRow(:final group) => '${contentsPath(layerId)}/${group.id}',
      FoldShapeValueRow(:final value, :final stop) =>
        '${contentsPath(layerId)}/${row.ownerId}/${value.name}'
            '${isGradientStopValue(value) ? stop : ''}',
      FoldShapePaintRow(:final item, :final modifier, :final which) =>
        '${contentsPath(layerId)}/${modifier?.id ?? item!.id}/${which.name}',
    };

bool isUnderPath(String ancestor, String path) =>
    ancestor.isNotEmpty && path.startsWith('$ancestor/');

/// The layer id a fold path belongs to — everything before the first `/` —
/// or null for a bare layer id, which sits under no layer but itself.
String? layerIdOfPath(String path) {
  final cut = path.indexOf('/');
  return cut > 0 ? path.substring(0, cut) : null;
}

String retimePath(String layerId) => '$layerId/retime';

String trackingPath(String layerId) => '$layerId/tracking';

String trackPointPath(String layerId, UuidValue point) =>
    '${trackingPath(layerId)}/$point';

List<UuidValue> trackPointsIn(Iterable<String> paths, String layerId) {
  final under = '${trackingPath(layerId)}/';
  return [
    for (final path in paths)
      if (path.startsWith(under))
        UuidValue.fromString(path.substring(under.length)),
  ];
}

String flowPath(String layerId) => '$layerId/flow';

String transformPath(String layerId) => '$layerId/transform';

/// The path of the Camera options heading inside it - the second twirl a
/// camera's Transform group carries (docs/impl/camera.md §1).
///
/// Its rows keep [transformGroupPath], as every other transform row does: the
/// heading is a place to fold them away, not a place they live.
String cameraOptionsPath(String layerId) =>
    '${transformPath(layerId)}/camera-options';

String lightOptionsPath(String layerId) =>
    '${transformPath(layerId)}/light-options';

String materialPath(String layerId) => '$layerId/material';

/// The path of one Transform row — Position, Scale, Rotation and the rest.
///
/// Named after the group's first axis rather than its label, because the label
/// is what the row *says* and the axis is what it *is*: renaming "Anchor point"
/// would otherwise quietly unbind the `A` key from the row it reveals.
String transformGroupPath(String layerId, TransformGroup group) =>
    '${transformPath(layerId)}/${group.axes.first.prop.name}';

String effectsPath(String layerId) => '$layerId/effects';

String effectPath(String layerId, String effectId) =>
    '$layerId/effects/$effectId';

/// The root a **group header's** fold paths sit under: a prefixed
/// form of the group's id, so nothing that expects a layer id can mistake one
/// for it — `layerIdOfPath` on a group path answers a string no layer has.
String groupFoldPrefix(UuidValue group) => 'g:$group';

String groupParamsPath(UuidValue group) => '${groupFoldPrefix(group)}/params';

List<LayerFoldRow> groupHeaderFoldRows({
  required BridgeLayerGroup group,
  required Set<String> open,
}) {
  final gid = groupFoldPrefix(group.id);
  final params = groupParamsPath(group.id);
  final paramsOpen = open.contains(params);
  final rows = <LayerFoldRow>[
    FoldGroupRow(
        path: params, label: l10n.groupParameters, open: paramsOpen, depth: 1),
  ];
  if (!paramsOpen) return rows;
  rows
    ..add(FoldGroupSettingRow(group, GroupSetting.mode, depth: 2))
    ..add(FoldGroupSettingRow(group, GroupSetting.retime, depth: 2));
  final styleNames = {for (final style in offeredStyles()) style.name};
  final isStyle = [for (final fx in group.effects) styleNames.contains(fx.name)];
  void arm(String heading, String label, bool styles) {
    if (!isStyle.contains(styles)) return;
    final headingOpen = open.contains(heading);
    rows.add(FoldGroupRow(path: heading, label: label, open: headingOpen, depth: 2));
    if (!headingOpen) return;
    for (var i = 0; i < group.effects.length; i++) {
      if (isStyle[i] != styles) continue;
      final fx = group.effects[i];
      final path = effectPath(gid, fx.id.toString());
      final fxOpen = open.contains(path);
      rows.add(FoldGroupRow(
          path: path,
          label: fx.customName ?? effectLabelOf(fx.name),
          open: fxOpen,
          depth: 3,
          named: fx.customName != null));
      if (fxOpen) {
        final values = {for (final v in fx.values) v.id: v.value};
        rows.addAll(effectFoldRows(fx, values,
            path: path,
            depth: 4,
            open: open,
            row: (param, depth) => FoldEffectParamRow(
                fx, param, values[param.id],
                depth: depth, group: group.id)));
      }
    }
  }

  arm(effectsPath(gid), l10n.workspaceEffects, false);
  arm(stylesPath(gid), l10n.foldStyles, true);
  return rows;
}

/// The root a **clip's** fold paths sit under: a prefixed form of the clip's
/// id, on [groupFoldPrefix]'s own terms, so nothing that expects a layer id can
/// mistake one for it.
String clipFoldPrefix(UuidValue clip) => 'c:$clip';

/// A Mesh warp's grid rows, which the Timeline leaves out as Effect controls
/// does: thousands of them on a big grid, and the grid is edited in the
/// Viewer.
bool meshRowHidden(BridgeEffectInstanceInfo fx, BridgeParamInfo param) =>
    fx.name == 'mesh_warp' && param.id.startsWith('mesh_');

/// The rows an effect's fold lists, as Effect controls lists them: none a
/// plugin is hiding, and none of a group whose `visible_when` is unmet (the
/// Gradient's Colour 3 and 4 while Colours is Two or Three).
List<BridgeParamInfo> foldEffectParams(
  BridgeEffectInstanceInfo fx,
  Map<String, BridgeEffectValue> values,
) {
  final hidden = {
    ...fx.hiddenRows,
    for (final g in cachedListParameterGroups(fx.name))
      if (!paramGroupVisible(g, values)) ...g.params,
  };
  return [
    for (final p in instanceParameters(fx))
      if (!meshRowHidden(fx, p) && !hidden.contains(p.id)) p,
  ];
}

/// The path of one of an effect's **groups** in the Timeline, under the
/// effect's own [effect] path: a schema group by its place among the effect's
/// groups, and `compositing` for the fold its Mix and Matte rows sit in.
String effectGroupPath(String effect, String group) => '$effect/group:$group';

/// An effect's rows as the Effect controls panel lays them out: each labelled
/// group of the schema a heading with its rows under it, and the Mix and Matte
/// rows nearly every effect ends with in a **Compositing** fold at the foot.
///
/// A group the schema folds shut starts shut and comes after the effect's
/// loose rows, and Compositing starts shut after those, as in the panel; any
/// other group starts open, where the schema has it. An open set only ever names what
/// somebody opened, so a group that starts open is named by the path that
/// shuts it instead ([effectGroupPath] with `:shut` after it), and
/// [everyFoldPath], which answers yes to everything, still reads as open.
///
/// Blend, Invert and Channel are rows of their own in the fold, after the Mix
/// and the Matte they go with, as in the panel ([compositingRowsOf]).
List<LayerFoldRow> effectFoldRows(
  BridgeEffectInstanceInfo fx,
  Map<String, BridgeEffectValue> values, {
  required String path,
  required int depth,
  required Set<String> open,
  required FoldEffectParamRow Function(BridgeParamInfo param, int depth) row,
}) {
  final params = foldEffectParams(fx, values)
      .where((p) => !fx.transformCrop || transformCropParams.contains(p.id)).toList();
  final groups = cachedListParameterGroups(fx.name);
  final groupOf = <String, int>{
    for (var i = 0; i < groups.length; i++)
      if (groups[i].label.isNotEmpty)
        for (final id in groups[i].params) id: i,
  };
  final grouped = {
    for (final g in groups) ...g.params,
  };
  // The Compositing fold's rows, by the panel's own rule.
  final inFold = {
    for (final p in compositingRowsOf(params, grouped)) p.id,
  };
  final every = identical(open, everyFoldPath);
  final rows = <LayerFoldRow>[];
  // The groups that start shut go after the loose rows, as in the panel, so
  // what follows one never reads as what is inside it.
  final tucked = <LayerFoldRow>[];
  final headed = <int, bool>{};
  for (final p in params) {
    if (inFold.contains(p.id)) continue;
    final g = groupOf[p.id];
    if (g == null) {
      rows.add(row(p, depth));
      continue;
    }
    final startsShut = groups[g].collapsed;
    final into = startsShut ? tucked : rows;
    final groupOpen = headed.putIfAbsent(g, () {
      final at = effectGroupPath(path, startsShut ? '$g' : '$g:shut');
      final isOpen =
          every || (startsShut ? open.contains(at) : !open.contains(at));
      into.add(FoldGroupRow(
          path: at,
          label: groups[g].label,
          open: isOpen,
          depth: depth,
          inside: isOpen
              ? const []
              : [
                  for (final q in params)
                    if (groupOf[q.id] == g && !inFold.contains(q.id))
                      row(q, depth + 1),
                ]));
      return isOpen;
    });
    if (groupOpen) into.add(row(p, depth + 1));
  }
  rows.addAll(tucked);
  if (inFold.isNotEmpty) {
    final at = effectGroupPath(path, 'compositing');
    final isOpen = open.contains(at);
    final inside = [
      for (final p in params)
        if (inFold.contains(p.id)) row(p, depth + 1),
    ];
    rows.add(FoldGroupRow(
        path: at,
        label: l10n.fxFoldCompositing,
        open: isOpen,
        depth: depth,
        inside: isOpen ? const [] : inside));
    if (isOpen) rows.addAll(inside);
  }
  return rows;
}

List<LayerFoldRow> pictureToolRows(String id, Set<String> open,
    List<BridgeMask> masks, List<BridgeStroke> paint, BridgePuppet? block,
    {UuidValue? clip, int depth = 1}) {
  final rows = <LayerFoldRow>[];
  if (masks.isNotEmpty) {
    final masksOpen = open.contains(masksPath(id));
    rows.add(FoldGroupRow(
      path: masksPath(id),
      label: l10n.foldMasks,
      open: masksOpen,
      depth: depth,
      toolClip: clip,
    ));
    if (masksOpen) {
      for (final mask in masks) {
        rows.add(FoldMaskRow(mask, depth: depth + 1, toolClip: clip));
        for (final value in MaskValue.values) {
          if (value == MaskValue.vertexFeather) continue;
          rows.add(FoldMaskValueRow(mask, value, depth: depth + 2, toolClip: clip));
        }
        for (var i = 0; i < mask.vertexFeather.length; i++) {
          rows.add(FoldMaskValueRow(mask, MaskValue.vertexFeather,
              depth: depth + 2, toolClip: clip, vertex: i));
        }
      }
    }
  }

  if (paint.isNotEmpty) {
    final paintOpen = open.contains(paintPath(id));
    rows.add(FoldGroupRow(
      path: paintPath(id),
      label: l10n.foldPaint,
      open: paintOpen,
      depth: depth,
      toolClip: clip,
    ));
    if (paintOpen) {
      for (final stroke in paint) {
        rows.add(FoldStrokeRow(stroke, depth: depth + 1, toolClip: clip));
        for (final value in StrokeValue.values) {
          rows.add(FoldStrokeValueRow(stroke, value, depth: depth + 2, toolClip: clip));
        }
      }
    }
  }

  if (block case final puppet? when puppet.pins.isNotEmpty) {
    final puppetOpen = open.contains(puppetPath(id));
    rows.add(FoldGroupRow(
      path: puppetPath(id),
      label: l10n.foldPuppet,
      open: puppetOpen,
      depth: depth,
      toolClip: clip,
    ));
    if (puppetOpen) {
      for (final pin in puppet.pins) {
        rows.add(FoldPuppetPinRow(pin, depth: depth + 1, toolClip: clip));
        for (final value in puppetValuesFor(pin.kind)) {
          rows.add(FoldPuppetValueRow(pin, value, depth: depth + 2, toolClip: clip));
        }
      }
    }
  }

  return rows;
}

/// The rows a clip's twirl shows (docs/impl/audio-timeline.md §5): a heading
/// with the clip's name, then one heading per effect on the clip and the
/// ordinary [FoldEffectParamRow]s under whichever of those are open.
///
/// [groupHeaderFoldRows]'s own shape, rooted under [clipFoldPrefix] and drawn
/// inside the row's block. Nothing while the clip is shut, which is what
/// makes the clip's own twirl the switch: several clips may stand open at once,
/// so each answers for itself.
List<LayerFoldRow> clipFoldRows({
  required BridgeClip clip,
  required Set<String> open,
  BridgeLayerEntry? programmeLayer,
  Map<String, DrivenParam> driven = const {},
}) {
  final cid = clipFoldPrefix(clip.id);
  final nativeArtwork = clipHasAuthoredLayer(clip);
  final expanded = open.contains(cid);
  if (!expanded && programmeLayer == null) return const [];
  final rows = <LayerFoldRow>[
    FoldGroupRow(
        path: cid,
        label: programmeLayer == null
            ? shownClipName(clip)
            : l10n.effectsClipOwner(shownClipName(clip)),
        effectTarget: programmeLayer == null ? null : (layer: programmeLayer.layer, clip: clip.id),
        open: expanded,
        depth: 1,
        named: true),
  ];
  if (!expanded) return rows;
  final placement = programmeLayer == null ? null : (entry: programmeLayer, clip: clip);
  if (placement != null && clip.solid != null) {
    final path = '$cid/source';
    final visible = open.contains(path);
    rows.add(FoldGroupRow(path: path, label: l10n.sourceSection, open: visible, depth: 2));
    if (visible) {
      rows.add(FoldClipSourceRow(clip, ClipSourceField.colour, depth: 3));
      rows.add(FoldClipSourceRow(clip, ClipSourceField.size, depth: 3));
    }
  } else if (placement != null && clipNeedsCoverage(clip)) {
    rows.add(FoldClipSourceRow(clip, ClipSourceField.coverage, depth: 2));
  }
  if (placement != null && programmeLayer!.info.clips.isNotEmpty &&
      clip.retimed && canRetimeClip(clip)) {
    rows.add(FoldRetimeRow(clipCurveClock(clip.displayedRetime, placement.entry, clip),
        depth: 2, placement: placement));
  }
  void appendEffect(BridgeEffectInstanceInfo effect, int depth, {String? label}) {
    final fx = placement == null ? effect : clipEffectOnProgrammeClock(effect, placement);
    final path = effectPath(cid, fx.id.toString());
    final fxOpen = open.contains(path);
    rows.add(FoldGroupRow(
      path: path,
      label: fx.customName ?? label ?? effectLabelOf(fx.name),
      open: fxOpen,
      depth: depth,
      enabled: fx.enabled,
      named: fx.customName != null,
    ));
    if (fxOpen) {
      final values = {for (final v in fx.values) v.id: v.value};
      rows.addAll(effectFoldRows(fx, values,
          path: path,
          depth: depth + 1,
          open: open,
          row: (param, depth) => FoldEffectParamRow(
              fx, param, values[param.id],
              depth: depth, clip: clip.id, onCompClock: placement != null,
              driven: driven['${fx.id}/${param.id}'])));
    }
  }

  if (placement != null && (placement.entry.cutInfo ?? placement.entry.info).kind == BridgeLayerKind.audio) {
    final path = audioPath(cid);
    rows.add(FoldGroupRow(path: path, label: l10n.attrAudio, open: open.contains(path), depth: 2));
    if (open.contains(path)) rows.add(FoldVolumeRow(scalar: clip.gain, clip: clip.id, depth: 3));
  }
  if (placement != null && !clip.sourceIsAdjustment
      && (!nativeArtwork || clip.transformEffect != null)
      && (placement.entry.cutInfo ?? placement.entry.info).kind != BridgeLayerKind.audio) {
    final transformPath = effectPath(cid, (clip.transformEffect ?? clip.id).toString());
    final openTransform = open.contains(transformPath);
    if (clip.placementTransform case final content? when !nativeArtwork) {
      rows.add(FoldGroupRow(path: transformPath, label: l10n.transformSection,
        open: openTransform, depth: 2));
      if (openTransform) {
        for (final group in transformGroups(threeD: false,
            modes: content.modes, kind: clip.pictureKind)) {
          rows.add(FoldTransformRow(group, content.transform, depth: 3, placement: clip));
        }
        for (final effect in clip.effects.where((fx) => fx.transformCrop)) {
          appendEffect(effect, 3);
        }
      }
    } else if (clip.effects.where((effect) => effect.id == clip.transformEffect).firstOrNull
        case final transform?) {
      appendEffect(transform, 2);
    } else {
      rows.add(FoldGroupRow(path: transformPath, label: l10n.transformSection, open: openTransform, depth: 2));
    }
  }
  if (clip.placementTransform case final content? when !nativeArtwork) {
    rows.addAll(pictureToolRows(cid, open, content.masks, content.paint, content.puppet,
        clip: clip.id, depth: 2));
  }
  final parts = clip.reactions.parts;
  for (final effect in clip.effects) {
    if (effect.id != clip.transformEffect && !parts.contains(effect.id) && (!effect.transformCrop || nativeArtwork)) appendEffect(effect, 2);
  }
  return withAnimationRows(rows, cid, open);
}

typedef ClipRevealRows = ({
  RevealFilter filter,
  String? action,
  Set<String> picked,
  List<LayerFoldRow>? artwork,
});

List<LayerFoldRow> revealedClipRows(
    BridgeLayerEntry entry, BridgeClip clip, RevealFilter filter,
    {required Map<String, bool> folds, required double width, required double height,
    Set<String> picked = const {},
    Map<String, DrivenParam> driven = const {},
    bool keepHeader = false}) {
  final rows = clipFoldRows(
      clip: clip, open: everyFoldPath, programmeLayer: entry, driven: driven);
  final revealed = revealFoldRows(
      rows,
      filter,
      layerId: entry.layer.internallayerId.toString(),
      compWidth: width,
      compHeight: height,
    picked: picked,
  );
  return withRevealFolds(
      keepHeader && revealed.isEmpty ? [rows.first] : revealed, folds, clipFoldPrefix(clip.id));
}

String? revealTransformAxis(String action) => switch (action) {
      'reveal.position' => 'position',
      'reveal.scale' => 'scale',
      'reveal.rotation' => 'rotation',
      'reveal.opacity' => 'opacity',
      'reveal.anchor' => 'anchor',
      _ => null,
    };

/// The path of a placed graph's **Inputs** group, and with a parameter's id
/// after it, of each of its rows: there is only ever one instance.
String inputsPath(String layerId) => '$layerId/inputs';

String materialsPath(String layerId) => '$layerId/materials';
String modelMaterialPath(String layerId, String materialId) =>
    '${materialsPath(layerId)}/$materialId';

String stylesPath(String layerId) => '$layerId/styles';

/// The path of one style within it. Its own prefix rather than the Effects
/// one, because a group's path has to contain its rows' — that is what tells
/// the outline which heading to light and what `startsWith` tests everywhere
/// else.
String stylePath(String layerId, String styleId) =>
    '${stylesPath(layerId)}/$styleId';

String driversPath(String layerId) => '$layerId/drivers';

String driverPath(String layerId, String driverId) =>
    '${driversPath(layerId)}/$driverId';

/// The effect instance a fold path names, or null when the path is not one
/// effect's heading (it is the Effects group itself, one parameter under an
/// effect, or something else entirely). Used by the render-time indicator to
/// put an effect's measured cost on its own row (docs/13 §7.1), and by the
/// Timeline's heading menu to know which rows can be copied from.
/// Whether a click is carrying one of the selection modifiers — Ctrl (Cmd) or
/// Shift. A heading twirls on a plain click and only *picks* on a modified one:
/// a Shift-click running over a stack of effects must not open every
/// heading it passes.
bool get isModifiedClick =>
    HardwareKeyboard.instance.isControlPressed ||
    HardwareKeyboard.instance.isMetaPressed ||
    HardwareKeyboard.instance.isShiftPressed;

String? effectIdOfPath(String path) {
  final parts = path.split('/');
  if (parts.length != 3 || parts[1] != 'effects' || parts[0] == 'c:${parts[2]}') return null;
  return parts[2];
}

/// The **style** a fold path names, on exactly [effectIdOfPath]'s terms, or
/// null for anything else.
///
/// Kept apart from the effect answer rather than folded into it: the callers of
/// that one offer copy, paste and a stack reorder, and none of the three is a
/// thing nine fixed slots can do.
String? styleIdOfPath(String path) {
  final parts = path.split('/');
  if (parts.length != 3 || parts[1] != 'styles') return null;
  return parts[2];
}

String textSourcePath(String layerId) => '$layerId/text';

String animatorsPath(String layerId) => '$layerId/animators';

/// The path of one animator within it. Its **index**, because an animator has
/// no id of its own and the list has no reordering — so a selection survives
/// every edit except deleting an animator above it, which is an explicit act
/// after which a stale selection is what every other list here does too.
String animatorPath(String layerId, int index) =>
    '${animatorsPath(layerId)}/$index';

String masksPath(String layerId) => '$layerId/masks';

String contentsPath(String layerId) => '$layerId/contents';

String globalModifiersPath(String layerId) => '${contentsPath(layerId)}/global';

String paintPath(String layerId) => '$layerId/paint';

String puppetPath(String layerId) => '$layerId/puppet';

String audioPath(String layerId) => '$layerId/audio';

String sendsPath(String layerId) => '$layerId/sends';

String waveformPath(String layerId) => '$layerId/audio/waveform';

bool hasLayerWaveform(BridgeLayerInfo info) =>
    info.source is ItemReference_Footage && info.clips.isEmpty;

/// The rows to draw under an open layer, in order.
///
/// `hasAudio` is passed in rather than asked for here because answering it means
/// probing the file with FFmpeg, which is not work for a build — the Timeline
/// caches it per layer, exactly as the Project panel caches missing media.
List<LayerFoldRow> layerFoldRows({
  required BridgeLayerEntry entry,
  bool inlineEffects = false,
  bool artworkContents = false,
  required Set<String> open,
  required bool hasAudio,
  Map<String, DrivenParam> driven = const {},
  Map<String, String> busNames = const {},
}) {
  final id = entry.layer.internallayerId.toString();
  final info = entry.info;
  final audioOnly = info.kind == BridgeLayerKind.audio || info.kind == BridgeLayerKind.bus;
  final rows = <LayerFoldRow>[];

  // A reveal key (`P`, `S`, `R`, `T`, `A`) leaves exactly one Transform row
  // open and the group itself shut — "show me Position" means Position, not
  // Position among five others. That is a *solo*, and it is read here rather
  // than passed in because the lanes build their rows from this same list and
  // must leave room for the same ones (docs/07 §4.3).
  final transformOpen = open.contains(transformPath(id));
  final groups = audioOnly ? const <TransformGroup>[] : transformGroups(
    threeD: info.switches.threeD,
    modes: info.axisModes,
    kind: meshKindOf(info),
    twoNode: info.camera?.twoNode ?? false,
    light: info.light,
    material: info.material,
    ownColour: info.transform.ownColour != null,
  );
  // A pair split after it was revealed keeps the reveal: its other axis has no
  // path of its own in [open], but its sibling's is.
  bool picked(TransformGroup g) =>
      open.contains(transformGroupPath(id, g)) ||
      (g.mode == BridgeAxisMode.separated &&
          groups.any((o) =>
              o.pair == g.pair && open.contains(transformGroupPath(id, o))));
  final soloed = !transformOpen && groups.any(picked);

  // Retime first, above everything (docs/07 §4.3): it decides *which* frame of
  // the source the rest of the fold-out then transforms. A layer that has not
  // been given one shows no row rather than a dead control — and it stands
  // down while a solo is in force, for the same reason the other four rows do.
  if (info.retime case final retime? when !soloed && !artworkContents) {
    rows.add(FoldRetimeRow(retime, depth: 1));
  }

  // Flow above Transform and below Retime, which is the order the picture is
  // built in: the retime picks a moment, flow decides what is *shown* at a
  // moment between two frames, and the transform then places the result. Only
  // on a layer whose flow switch is on — an empty heading is a promise the row
  // cannot keep.
  if (info.flow case final params? when !audioOnly && !soloed && !artworkContents) {
    final flowOpen = open.contains(flowPath(id));
    rows.add(FoldGroupRow(
      path: flowPath(id),
      label: l10n.flowSection,
      open: flowOpen,
      depth: 1,
      inside: flowOpen
          ? const []
          : [
              FoldFlowRow(FlowRowKind.inputRate,
                  rate: info.flowInputRate, params: params, depth: 2),
            ],
    ));
    if (flowOpen) {
      for (final kind in FlowRowKind.values) {
        rows.add(FoldFlowRow(
          kind,
          rate: kind == FlowRowKind.inputRate ? info.flowInputRate : null,
          params: params,
          depth: 2,
        ));
      }
    }
  }

  if (info.textSource case final source? when !soloed && !info.captionRow) {
    final textOpen = open.contains(textSourcePath(id));
    rows.add(FoldGroupRow(
      path: textSourcePath(id),
      label: l10n.sourceSection,
      open: textOpen,
      depth: 1,
      inside: textOpen ? const [] : [FoldTextRow(source, depth: 2)],
    ));
    if (textOpen) rows.add(FoldTextRow(source, depth: 2));
  }

  List<LayerFoldRow> cropRows(BridgeEffectInstanceInfo fx, Set<String> opened) {
    final values = {for (final p in fx.values) p.id: p.value};
    return effectFoldRows(fx, values,
        path: effectPath(id, fx.id.toString()),
        depth: 3,
        open: opened,
        row: (param, depth) => FoldEffectParamRow(fx, param, values[param.id],
            depth: depth, driven: driven['${fx.id}/${param.id}']));
  }

  if (!audioOnly) {
    rows.add(FoldGroupRow(
      path: transformPath(id),
      label: l10n.transformSection,
      open: transformOpen,
      depth: 1,
      inside: transformOpen
          ? const []
          : [
              for (final g in groups)
                if (g.section != TransformSection.material)
                  FoldTransformRow(g, info.transform, depth: 2),
              for (final fx in info.effects.where((fx) => fx.transformCrop))
                ...cropRows(fx, everyFoldPath),
            ],
    ));
  }
  if (!audioOnly && transformOpen &&
      layerSettings(
              kind: meshKindOf(info),
              light: info.light,
              threeD: info.switches.threeD,
              twoNode: info.camera?.twoNode ?? false)
          .contains(LayerSetting.orient)) {
    rows.add(FoldSettingRow(LayerSetting.orient, info, depth: 2));
  }
  for (final group in groups) {
    if (group.section != TransformSection.transform) continue;
    if (transformOpen || picked(group)) {
      rows.add(FoldTransformRow(group, info.transform, depth: 2));
    }
  }

  if (!audioOnly && transformOpen) {
    for (final fx in info.effects.where((fx) => fx.transformCrop)) {
      final path = effectPath(id, fx.id.toString());
      final cropOpen = open.contains(path);
      rows.add(FoldGroupRow(
          path: path,
          label: effectLabelOf(fx.name),
          open: cropOpen,
          depth: 2,
          inside: cropOpen ? const [] : cropRows(fx, everyFoldPath)));
      if (cropOpen) rows.addAll(cropRows(fx, open));
    }
  }

  // Camera options and Light options: a second heading under Transform, after
  // the placement rows (docs/impl/camera.md §1). The numbers under it are
  // about the lens or the light rather than about where the layer stands. A
  // light's choice rows head its list.
  final settings = layerSettings(
      kind: meshKindOf(info), light: info.light, threeD: info.switches.threeD);
  for (final (section, path, label) in [
    (TransformSection.camera, cameraOptionsPath(id), l10n.cameraOptions),
    (TransformSection.light, lightOptionsPath(id), l10n.lightOptions),
  ]) {
    final options = [for (final g in groups) if (g.section == section) g];
    if (options.isEmpty) continue;
    final optionsOpen = open.contains(path);
    if (transformOpen) {
      rows.add(FoldGroupRow(
        path: path,
        label: label,
        open: optionsOpen,
        depth: 2,
      ));
    }
    if (optionsOpen) {
      for (final setting in settings) {
        if (setting.section == section) {
          rows.add(FoldSettingRow(setting, info, depth: 3));
        }
      }
    }
    for (final group in options) {
      if (optionsOpen || picked(group)) {
        rows.add(FoldTransformRow(group, info.transform, depth: 3));
      }
    }
  }

  // Material options, beside Transform rather than inside it. A Model layer
  // has the switches and none of the numbers.
  final material = [
    for (final g in groups)
      if (g.section == TransformSection.material) g
  ];
  final materialSwitches =
      settings.any((s) => s.section == TransformSection.material);
  if ((material.isNotEmpty || materialSwitches) && !soloed) {
    final materialOpen = open.contains(materialPath(id));
    rows.add(FoldGroupRow(
      path: materialPath(id),
      label: l10n.materialOptions,
      open: materialOpen,
      depth: 1,
      inside: materialOpen
          ? const []
          : [
              for (final g in material)
                FoldTransformRow(g, info.transform, depth: 2),
            ],
    ));
    if (materialOpen) {
      for (final setting in settings) {
        if (setting.section == TransformSection.material) {
          rows.add(FoldSettingRow(setting, info, depth: 2));
        }
      }
    }
    for (final group in material) {
      if (materialOpen || picked(group)) {
        rows.add(FoldTransformRow(group, info.transform, depth: 2));
      }
    }
  }

  addModelFoldRows(rows: rows, info: info, id: id, open: open, driven: driven);

  // A placed node graph's Inputs, where Contents would be: they make the
  // layer's picture, which the masks then gate and the effects process. The
  // rows are the ordinary effect rows, so they key, drag and ease as any do.
  //
  // A copy of a graphics template calls them its controls, and leaves out
  // the words, the fonts and the footage, which have nothing to show in a
  // lane.
  final copy = info.copy;
  final laneless = copy == null ? const <String>{} : copyRowsWithoutLane(copy);
  if (info.graphInputs case final inputs?
      when inputs.derivedParams.any((p) => !laneless.contains(p.id))) {
    final inputsOpen = open.contains(inputsPath(id));
    rows.add(FoldGroupRow(
      path: inputsPath(id),
      label: copy == null ? l10n.foldInputs : l10n.foldControls,
      open: inputsOpen,
      depth: 1,
    ));
    if (inputsOpen) {
      // The graph's own rows only: the declared Mix and Matte do nothing on a
      // layer that places it.
      final values = {for (final v in inputs.values) v.id: v.value};
      for (final param in inputs.derivedParams) {
        if (laneless.contains(param.id)) continue;
        rows.add(FoldEffectParamRow(inputs, param, values[param.id],
            depth: 2,
            inputs: true,
            driven: driven['${inputs.id}/${param.id}']));
      }
    }
  }

  // Contents first of the three: a shape layer's art *is* its picture, so it
  // comes before the masks that gate that picture and the effects that process
  // it (docs/06 render order).
  if (info.kind == BridgeLayerKind.shape || info.shapeContents.isNotEmpty) {
    final contentsOpen = open.contains(contentsPath(id));
    rows.add(FoldGroupRow(
      path: contentsPath(id),
      label: l10n.foldContents,
      open: contentsOpen,
      depth: 1,
    ));
    if (contentsOpen) {
      final entries = info.shapeContents;
      final globalFrom = entries.globalStart;
      void modifierRows(BridgeShapeModifier modifier, int depth, bool open) {
        rows.add(FoldShapeModifierRow(modifier, open: open, depth: depth));
        if (!open) return;
        for (final value in modifierValues(modifier)) {
          // Displace or Scale heads the deform's numbers, which it
          // decides the meaning of.
          if (value == ShapeValue.deformAmount) {
            rows.add(FoldShapePaintRow(null, ShapePaint.deformMode,
                modifier: modifier, depth: depth + 1));
          }
          rows.add(FoldShapeValueRow(null, value,
              modifier: modifier, depth: depth + 1));
        }
      }
      int? shutUnder;
      for (final (index, entry) in entries.indexed.take(globalFrom)) {
        if (shutUnder != null && entry.depth > shutUnder) continue;
        shutUnder = null;
        // Each entry has its own twirl, shut until opened, like an animator:
        // an entry carries a page of rows, and several open at once is a
        // scroll. One row deeper for each group it sits in.
        final depth = 2 + entry.depth;
        final entryOpen =
            open.contains('${contentsPath(id)}/${shapeEntryId(entry)}');
        switch (entry.kind) {
          case BridgeShapeEntryKind_Group(:final field0):
            rows.add(FoldShapeGroupRow(field0, open: entryOpen, depth: depth));
            if (!entryOpen) shutUnder = entry.depth;
          case BridgeShapeEntryKind_Modifier(:final field0):
            modifierRows(field0, field0.own ? depth + 1 : depth, entryOpen);
          case BridgeShapeEntryKind_Item(field0: final item):
            rows.add(FoldShapeRow(item, open: entryOpen, depth: depth));
            if (!entryOpen) continue;
            final above = index > 0 ? entries[index - 1] : null;
            if (above != null &&
                above.depth == entry.depth &&
                above.kind is BridgeShapeEntryKind_Item) {
              rows.add(FoldShapePaintRow(item, ShapePaint.combine,
                  depth: depth + 1));
            }
            // An item combined into the run in front of it lends its **path**,
            // or the size of its drawn shape, and nothing else: the run is
            // drawn once, with the paint of the item that starts it. Showing
            // the rest of its rows would be a page of settings that change
            // nothing, the same refusal a dash on a fill-only shape gets.
            if (item.combine != 0) {
              for (final value in item.primitive == null
                  ? const [ShapeValue.path]
                  : primitiveValues(item.primitive!.kind)) {
                rows.add(FoldShapeValueRow(item, value, depth: depth + 1));
              }
              continue;
            }
            // What the inside of the path is painted with comes first,
            // because it is what the rest of the rows modify. A shape with no
            // fill has no colour to show and nothing to ramp.
            if (item.fill != null) {
              rows.add(FoldShapeValueRow(item, ShapeValue.fillColour,
                  depth: depth + 1));
              rows.add(FoldShapePaintRow(item, ShapePaint.gradient,
                  depth: depth + 1));
              if (item.gradient != 0) {
                rows.add(FoldShapeValueRow(item, ShapeValue.gradientColour,
                    depth: depth + 1));
                rows.add(FoldShapePaintRow(item, ShapePaint.gradientStops,
                    depth: depth + 1));
                if (showColourMixingRows || item.gradientMixing != 0) {
                  rows.add(FoldShapePaintRow(item, ShapePaint.gradientMixing,
                      depth: depth + 1));
                }
              }
            }
            if (item.stroke != null) {
              rows.add(FoldShapeValueRow(item, ShapeValue.strokeColour,
                  depth: depth + 1));
              rows.add(FoldShapePaintRow(item, ShapePaint.strokeGradient,
                  depth: depth + 1));
              if ((item.strokeGradient?.kind ?? 0) != 0) {
                rows.add(FoldShapeValueRow(
                    item, ShapeValue.strokeGradientColour,
                    depth: depth + 1));
                rows.add(FoldShapePaintRow(
                    item, ShapePaint.strokeGradientStops,
                    depth: depth + 1));
                if (showColourMixingRows || item.strokeGradient!.mixing != 0) {
                  rows.add(FoldShapePaintRow(
                      item, ShapePaint.strokeGradientMixing,
                      depth: depth + 1));
                }
              }
              rows.add(FoldShapeValueRow(item, ShapeValue.strokeWidth,
                  depth: depth + 1));
              rows.add(FoldShapePaintRow(item, ShapePaint.keepWidth,
                  depth: depth + 1));
              rows.add(FoldShapePaintRow(item, ShapePaint.lineCap,
                  depth: depth + 1));
              if ((item.strokeEnds?.cap ?? 0) != 0) {
                rows.add(FoldShapeValueRow(item, ShapeValue.capRoundness,
                    depth: depth + 1));
              }
              rows.add(FoldShapePaintRow(item, ShapePaint.lineJoin,
                  depth: depth + 1));
              if (item.strokeEnds?.join == 1) {
                rows.add(FoldShapeValueRow(item, ShapeValue.mitreLimit,
                    depth: depth + 1));
              }
            }
            rows.add(
                FoldShapeValueRow(item, ShapeValue.opacity, depth: depth + 1));
            for (final value in ShapeValue.values) {
              if (isPaintValue(value) || shapeModifierOf(value) != null) {
                continue;
              }
              final made = item.primitive;
              if (isPrimitiveValue(value)) continue;
              if (value == ShapeValue.path && made != null) {
                for (final each in primitiveValues(made.kind)) {
                  rows.add(FoldShapeValueRow(item, each, depth: depth + 1));
                }
                continue;
              }
              // The dashes' rows belong to the outline, so they appear only
              // where there is one to dash: three dead rows on a fill-only
              // shape would be three promises the item cannot keep.
              if (isDashValue(value) && item.stroke == null) continue;
              // The outline's ramp shows under an outline that has one, as
              // the fill's does, and along the path has no points to aim.
              if (fillTwin(value) case final twin?) {
                final kind = item.stroke == null
                    ? 0
                    : item.strokeGradient?.kind ?? 0;
                if (kind == 0 ||
                    (isHighlightValue(twin) && kind != 2) ||
                    (isGradientPointValue(twin) && kind == 3)) {
                  continue;
                }
              }
              if (isGradientValue(value) && item.gradient == 0) continue;
              // The highlight moves a radial ramp's centre, so only a radial
              // ramp shows it.
              if (isHighlightValue(value) && item.gradient != 2) continue;
              if (isTaperValue(value) &&
                  (item.taper == null || item.stroke == null)) {
                continue;
              }
              if (value == ShapeValue.taperStart) {
                rows.add(FoldShapePaintRow(item, ShapePaint.taperScope,
                    depth: depth + 1));
              }
              // A stop between the ends has three rows of its own, so these
              // are made once for each stop rather than once for the item.
              if (isGradientStopValue(value)) {
                final outline = fillTwin(value) != null;
                if ((fillTwin(value) ?? value) !=
                    ShapeValue.gradientStopPosition) {
                  continue;
                }
                final stops = outline
                    ? item.strokeGradient?.stops ?? const []
                    : item.gradientStops;
                for (var stop = 0; stop < stops.length; stop++) {
                  for (final each in outline
                      ? const [
                          ShapeValue.strokeGradientStopPosition,
                          ShapeValue.strokeGradientStopColour,
                          ShapeValue.strokeGradientStopOpacity,
                        ]
                      : const [
                          ShapeValue.gradientStopPosition,
                          ShapeValue.gradientStopColour,
                          ShapeValue.gradientStopOpacity,
                        ]) {
                    rows.add(FoldShapeValueRow(item, each,
                        depth: depth + 1, stop: stop));
                  }
                }
                continue;
              }
              rows.add(FoldShapeValueRow(item, value, depth: depth + 1));
            }
        }
      }
      if (globalFrom < entries.length) {
        final path = globalModifiersPath(id);
        final globalOpen = open.contains(path);
        rows.add(FoldGroupRow(
          path: path,
          label: l10n.shapeGlobalModifiers,
          open: globalOpen,
          depth: 2,
        ));
        if (globalOpen) {
          for (final entry in entries.sublist(globalFrom)) {
            if (entry.kind case BridgeShapeEntryKind_Modifier(:final field0)) {
              modifierRows(field0, 3,
                  open.contains('${contentsPath(id)}/${field0.id}'));
            }
          }
        }
      }
    }
  }

  // Animators, above Masks because they are part of the layer's own picture:
  // the letters are moved as the words are drawn, and the masks then gate what
  // was drawn (docs/06 render order). Like every other group here the
  // heading appears only once there is something under it.
  // A Text layer always has the heading, since its Add animator is how the
  // first animator is made.
  if (info.textSource != null || info.textAnimators.isNotEmpty) {
    final animatorsOpen = open.contains(animatorsPath(id));
    rows.add(FoldGroupRow(
      path: animatorsPath(id),
      label: l10n.textAnimatorsSection,
      open: animatorsOpen,
      depth: 1,
    ));
    if (animatorsOpen) {
      for (var i = 0; i < info.textAnimators.length; i++) {
        final animator = info.textAnimators[i];
        // Each animator is a heading with its own twirl rather than a plain
        // row, because it carries twelve numbers: a mask's four can all stand
        // open, and twelve times however many animators cannot.
        final path = animatorPath(id, i);
        final animatorOpen = open.contains(path);
        rows.add(FoldGroupRow(
          path: path,
          label: animator.name,
          open: animatorOpen,
          depth: 2,
          named: true,
        ));
        if (!animatorOpen) continue;
        final solid = meshKindOf(info) == BridgeLayerKind.model;
        // Each selector's rows, under a heading of its own once there are
        // more than one, its Advanced rows under a twirl of their own.
        // Animator amount first, over the selectors, as in the Effect
        // controls panel.
        rows.add(FoldAnimatorValueRow(
            i, animator, TextAnimatorValue.animatorAmount,
            depth: 3));
        // Link to, and its offset once linked, under it as in the Effect
        // controls panel.
        final others = [
          for (var j = 0; j < info.textAnimators.length; j++)
            if (j != i) info.textAnimators[j].name,
        ];
        if (others.isNotEmpty || animator.follow != null) {
          rows.add(FoldAnimatorLinkRow(i, animator, others, depth: 3));
        }
        if (animator.follow != null) {
          rows.add(FoldAnimatorLinkRow(i, animator, others,
              depth: 3, offset: true));
        }
        final many = selectorCount(animator) > 1;
        for (var k = 0; k < selectorCount(animator); k++) {
          final depth = many ? 4 : 3;
          final selectorHead = '$path/${animatorSelectorSegment(k)}selector';
          if (many) {
            rows.add(FoldGroupRow(
              path: selectorHead,
              label: l10n.textAnimatorSelectorNumber(k + 1),
              open: open.contains(selectorHead),
              depth: 3,
            ));
            if (!open.contains(selectorHead)) continue;
          }
          final items = selectorItemsOf(selectorAt(animator, k), k);
          void add(SelectorItem item, int depth) => rows.add(switch (item) {
                SelectorSettingItem(:final setting) => FoldAnimatorSettingRow(
                    i, animator, setting,
                    depth: depth, selector: k),
                SelectorValueItem(:final value) => FoldAnimatorValueRow(
                    i, animator, value,
                    depth: depth, selector: k),
              });
          for (final item in items) {
            if (!item.advanced) add(item, depth);
          }
          if (items.any((item) => item.advanced)) {
            final advanced = '$path/${animatorSelectorSegment(k)}advanced';
            rows.add(FoldGroupRow(
              path: advanced,
              label: l10n.textAnimatorAdvanced,
              open: open.contains(advanced),
              depth: depth,
            ));
            if (open.contains(advanced)) {
              for (final item in items) {
                if (item.advanced) add(item, depth + 1);
              }
            }
          }
        }
        for (final value in textAnimatorValuesOf(animator, solid: solid)) {
          if (value == TextAnimatorValue.animatorAmount) continue;
          rows.add(FoldAnimatorValueRow(i, animator, value, depth: 3));
        }
      }
    }
  }

  rows.addAll(pictureToolRows(id, open, info.masks, info.paint, info.puppet));
  if (info.trackedPoints.isNotEmpty) {
    final path = trackingPath(id);
    rows.add(FoldGroupRow(
      path: path,
      label: l10n.trackingSection,
      open: open.contains(path),
      depth: 1,
    ));
    if (open.contains(path)) {
      rows.addAll([
        for (final point in info.trackedPoints)
          FoldTrackPointRow(point, depth: 2),
      ]);
    }
  }

  // A Model layer's materials, a group of rows for each in its file, before
  // the effects that run on the picture they make. A Text or Shape layer's
  // Geometry options read the same, with their own rows first.
  if (info.materials case final materials? when materials.isNotEmpty) {
    final geometry = isGeometryOptions(materials.first);
    final materialsOpen = open.contains(materialsPath(id));
    rows.add(FoldGroupRow(
      path: materialsPath(id),
      label: geometry ? l10n.fxGeometryOptions : l10n.foldMaterials,
      open: materialsOpen,
      depth: 1,
    ));
    if (materialsOpen) {
      for (final (i, material) in materials.indexed) {
        if (geometry && i == 0) {
          final values = {for (final v in material.values) v.id: v.value};
          for (final param in cachedListParameters(material.name)) {
            rows.add(FoldEffectParamRow(material, param, values[param.id],
                depth: 2,
                material: true,
                driven: driven['${material.id}/${param.id}']));
          }
          continue;
        }
        final path = modelMaterialPath(id, material.id.toString());
        final materialOpen = open.contains(path);
        rows.add(FoldGroupRow(
          path: path,
          label: geometry
              ? engineLabel(material.customName ?? '')
              : material.customName ?? l10n.modelMaterialNumbered(i + 1),
          open: materialOpen,
          depth: 2,
        ));
        if (materialOpen) {
          final values = {for (final v in material.values) v.id: v.value};
          for (final param in cachedListParameters(material.name)) {
            rows.add(FoldEffectParamRow(material, param, values[param.id],
                depth: 3,
                material: true,
                driven: driven['${material.id}/${param.id}']));
          }
        }
      }
    }
  }

  if (artworkContents) return withAnimationRows(rows, id, open);

  final holdsClips = entry.cutInfo != null || info.ownsClipLane;
  final parts = info.reactions.parts;
  final applied = info.effects
      .where((fx) => !fx.transformCrop && !parts.contains(fx.id));
  if (applied.isNotEmpty || !inlineEffects && !audioOnly && holdsClips) {
    final effectDepth = inlineEffects ? 1 : 2;
    List<LayerFoldRow> paramRows(
        BridgeEffectInstanceInfo fx, Set<String> opened) {
      final path = effectPath(id, fx.id.toString());
      final values = {for (final v in fx.values) v.id: v.value};
      return effectFoldRows(fx, values,
          path: path,
          depth: effectDepth + 1,
          open: opened,
          row: (param, depth) => FoldEffectParamRow(
              fx, param, values[param.id],
              depth: depth, driven: driven['${fx.id}/${param.id}']));
    }

    final effectsOpen = inlineEffects || open.contains(effectsPath(id));
    if (!inlineEffects) {
      rows.add(FoldGroupRow(
        path: effectsPath(id),
        label: holdsClips ? l10n.effectsLayerStack : l10n.workspaceEffects,
        effectTarget: holdsClips ? (layer: entry.layer, clip: null) : null,
        open: effectsOpen,
        depth: 1,
        inside: effectsOpen
            ? const []
            : [
                for (final fx in applied) ...paramRows(fx, everyFoldPath),
              ],
      ));
    }
    if (effectsOpen) {
      for (final fx in applied) {
        final path = effectPath(id, fx.id.toString());
        final effectOpen = open.contains(path);
        rows.add(FoldGroupRow(
          path: path,
          // The user's own name where one is set, so the fold-out
          // and the Effect controls read the same.
          label: effectShownName(fx, info.effects),
          open: effectOpen,
          depth: effectDepth,
          named: fx.customName != null,
          inside: effectOpen ? const [] : paramRows(fx, everyFoldPath),
        ));
        if (effectOpen) rows.addAll(paramRows(fx, open));
      }
    }
  }

  // Styles, directly after Effects — where After Effects lists them, and where
  // they render (docs/impl/layer-styles.md §3: the style ops are appended to
  // the layer's own chain after the effect stack). Only once the layer wears
  // one, on the Effects heading's own rule.
  //
  // One subgroup per style in §2's pinned painting order, which is the order
  // the engine hands them over in — the fold does not sort, because there is
  // nothing here for a user to reorder. The rows underneath are the ordinary
  // [FoldEffectParamRow]s: a style is an effect instance, so its stopwatches,
  // lane diamonds, value wells, drivers and expressions all arrive with it and
  // no new row type was needed.
  if (info.styles.isNotEmpty) {
    final stylesOpen = open.contains(stylesPath(id));
    rows.add(FoldGroupRow(
      path: stylesPath(id),
      label: l10n.foldStyles,
      open: stylesOpen,
      depth: 1,
    ));
    if (stylesOpen) {
      for (final style in info.styles) {
        final path = stylePath(id, style.id.toString());
        final styleOpen = open.contains(path);
        rows.add(FoldGroupRow(
          path: path,
          // A style has no custom name of its own to set, but one carried in
          // from an import is still the name the user was looking at.
          label: style.customName ?? effectLabelOf(style.name),
          open: styleOpen,
          depth: 2,
          named: style.customName != null,
        ));
        if (styleOpen) {
          final values = {for (final v in style.values) v.id: v.value};
          for (final param in cachedListParameters(style.name)) {
            rows.add(FoldEffectParamRow(style, param, values[param.id],
                depth: 3,
                style: true,
                driven: driven['${style.id}/${param.id}']));
          }
        }
      }
    }
  }

  // The drivers on the layer's Node graph, after Styles and only once there
  // are some, so a Stagger's keyed Maximum has diamonds to see and drag.
  // Off the entry, read with the rest of the layer: a redraw that changes
  // nothing (a column seam dragged) asks the engine nothing.
  final drivers = info.drivers.where((d) => !parts.contains(d.id));
  if (drivers.isNotEmpty) {
    final driversOpen = open.contains(driversPath(id));
    rows.add(FoldGroupRow(
      path: driversPath(id),
      label: l10n.fxDrivers,
      open: driversOpen,
      depth: 1,
    ));
    if (driversOpen) {
      for (final d in drivers) {
        final path = driverPath(id, d.id.toString());
        final driverOpen = open.contains(path);
        rows.add(FoldGroupRow(
          path: path,
          label: d.customName ?? effectLabelOf(d.name),
          open: driverOpen,
          depth: 2,
          named: d.customName != null,
        ));
        if (driverOpen) {
          final values = {for (final v in d.values) v.id: v.value};
          for (final param in cachedListParameters(d.name)) {
            rows.add(FoldEffectParamRow(d, param, values[param.id],
                depth: 3,
                driver: true,
                driven: driven['${d.id}/${param.id}']));
          }
        }
      }
    }
  }

  if (hasAudio || groups.isEmpty) {
    final audioOpen = open.contains(audioPath(id));
    rows.add(FoldGroupRow(
      path: audioPath(id),
      label: l10n.workspaceAudio,
      open: audioOpen,
      depth: 1,
      waveform: audioOpen && hasLayerWaveform(info) && open.contains(waveformPath(id)),
    ));
    if (audioOpen) {
      final bus = info.kind == BridgeLayerKind.bus;
      rows.add(FoldVolumeRow(scalar: info.volumeDb, depth: 2));
      rows.add(FoldPanRow(info.pan, depth: 2));
      if (!bus) rows.add(FoldGainRow(info.audioGainDb, depth: 2));
      if (info.sends.isNotEmpty) {
        final sendsOpen = open.contains(sendsPath(id));
        rows.add(FoldGroupRow(
          path: sendsPath(id),
          label: l10n.audioSends,
          open: sendsOpen,
          depth: 2,
        ));
        if (sendsOpen) {
          for (final send in info.sends) {
            rows.add(FoldSendRow(send,
                bus: busNames[send.bus.toString()] ?? '', depth: 3));
          }
        }
      }
      if (hasLayerWaveform(info)) {
        // The waveform behind its own twirl, so a busy comp only pays
        // for the lanes actually being looked at.
        final waveOpen = open.contains(waveformPath(id));
        rows.add(FoldGroupRow(
          path: waveformPath(id),
          label: l10n.foldWaveform,
          open: waveOpen,
          depth: 2,
        ));
        if (waveOpen) rows.add(const FoldWaveformRow(depth: 3));
      }
    }
  }

  // A row with keys under its expression shows the expression on a line of
  // its own beneath it, as After Effects does: the lane above draws the
  // keys, and this one the text, pressed to open it.
  return [
    for (final row in rows) ...[
      row,
      ...animationChildren(row, id, open),
      if (foldRowScalar(row) is BridgeScalar_Expression &&
          laneKeysOf(row).isNotEmpty)
        FoldExpressionRow(row, depth: row.depth + 1),
    ],
  ];
}
