import '../widgets/controls.dart' show fixedText;
import 'audio_master_track.dart' show masterLaneId;
import 'animation_lanes.dart';

import '../state/text_documents.dart';
import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeSelectorKind;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/copies.dart' show shownClipName;
import 'effect_param_row_frb.dart';
import 'graph_maths.dart';
import '../state/property_changes.dart';
import '../state/ui_state.dart' show LumitUiState;
import 'clip_curve_clock.dart';
import 'artwork_edit_target.dart';
import '../state/effect_target.dart' show StackGraphReference;
import 'layer_fold_frb.dart';
import 'model_fold_rows.dart';
import 'shape_entries.dart';
import 'text_animator_rows_frb.dart';
import 'transform_rows_frb.dart';
import 'keyframe_controls_frb.dart' show asKeyed, keysOfScalar;
import 'package:lumit_flutter/state/group_clock.dart';

/// A value drag in flight **in the layer area**, published for the graph pane to
/// draw.
///
/// The row stages its value in Dart and commits once on release, so the
/// read model — and therefore the curve — still holds the old one until the
/// pointer comes up. The pane cannot ask for it, because it is not in the
/// document; the row publishes it here instead, exactly as a bar drag publishes
/// its travel for the waveform lane (`BarDragPreview`). Null between
/// gestures.
///
/// The layer plus one channel selector — a transform axis, an effect
/// parameter, or the Retime — is what the two sides have in common, so
/// dragging Position x leaves y where it is. An **unkeyed** property is drawn
/// at its new value and gains no diamond: the drag is not planting a key, and
/// a glyph would say it was.
final ValueNotifier<RowValueDrag?> rowValueDrag = ValueNotifier(null);

class RowValueDrag {
  final String layer;

  final String? prop;

  final String? effectId;
  final String? paramId;

  final bool retime;
  final String? clip;

  final int frame;
  final double value;

  /// The keys as the release will write them, when the property is keyed.
  final List<BridgeKeyframe>? keys;

  const RowValueDrag({
    required this.layer,
    this.prop,
    this.effectId,
    this.paramId,
    this.retime = false,
    this.clip,
    required this.frame,
    required this.value,
    this.keys,
  });

  bool matches(GraphChannel channel) {
    if (channel.entry.layer.internallayerId.toString() != layer) return false;
    if (prop != null) return channel.clip == null && channel.prop?.name == prop;
    if (channel.clip case final placement? when channel.prop != null) {
      return (placement.transformEffect ?? placement.id).toString() == effectId &&
          placement.parameterOf(channel.prop!) == paramId;
    }
    if (effectId != null) {
      return channel.effect?.id.toString() == effectId &&
          channel.param?.id == paramId;
    }
    return retime && channel.retime && clip == channel.clip?.id.toString();
  }
}

/// The curves put away in the graph's list, by channel id. Lasts as long as
/// Lumit is open, and the document never hears about it. Held here so it outlives
/// the pane when the Timeline goes back to its layers.
final ValueNotifier<Set<String>> hiddenCurves = ValueNotifier(const {});

enum GraphLens { value, speed, acceleration }

enum GraphScope { selected, layer, comp }

class GraphChannel {
  /// The fold-row path of the property row this channel belongs to — the
  /// outline's selection speaks in these.
  final String path;

  /// Unique per curve: a two-axis property has one channel per axis.
  final String id;
  final String label;

  /// Its stroke: an index into the theme's `curve` palette, assigned in
  /// selection order so the outline can tint the row's text to match.
  final int colourIndex;
  final BridgeScalar stored;
  final BridgeScalar? unfilled;
  final BridgeScalar scalar;
  List<BridgeKeyframe> get storedKeys => keysOfScalar(unfilled ?? scalar) ?? const [];
  final GraphChannel? laneOwner;
  final String? laneId;
  final bool laneWeight;
  final List<GraphChannel> laneOwners;
  final BridgeLayerEntry entry;
  final BridgeClip? clip;
  final ({ArtworkEditTarget target, GraphChannel source})? artwork;

  final BridgeTransformProp? prop;

  /// The axis that follows this one while the row is linked, or null. Not a
  /// channel of its own: a linked pair is one curve, so the graph draws the
  /// lead and every write to it is the pair's write ([withLinkedPartners]).
  final BridgeTransformProp? linkedPartner;

  final BridgeTransformProp? linkedDepth;

  /// The keys the lane of this channel's row draws, where the row has axes
  /// that may be keyed apart ([rowKeysOf]). Null where lane and channel are one.
  final List<BridgeKeyframe>? rowKeys;

  final List<BridgeKeyframe>? halfKeys;

  int? ownKeyIndex(int index) => switch (rowKeys ?? halfKeys) {
        final row? => axisKeyIndex(row, index, keys),
        null => index,
      };

  final BridgeEffectInstanceInfo? effect;
  final BridgeParamInfo? param;

  /// The other half of an effect's chained pair, or null: [linkedPartner] for
  /// an effect, whose rows are named by parameter and not by transform axis.
  final BridgeParamInfo? linkedParam;

  /// True for the layer's Retime channel, which is neither a transform
  /// property nor an effect parameter but reads and writes like both.
  final bool retime;
  final PropertyScope? scope;
  final (CompositionReference, UuidValue)? groupRetime;
  final (CompositionReference, UuidValue)? group;

  bool get volume => property is FoldVolumeRow || property is FoldSendRow;
  final LayerFoldRow? property;

  bool get isWords => switch (property) {
    FoldTextRow(:final source) => !source.counts,
    _ => false,
  };

  final BridgeMask? mask;
  final MaskValue? maskValue;

  /// Which point a per-point feather channel belongs to; `-1` on every
  /// other channel.
  final int maskVertex;

  final int animator;
  final TextAnimatorValue? animatorValue;

  /// Which of the animator's selectors a selector's number is on.
  final int animatorSelector;

  /// For a Stagger's Amount: how many seconds after the first each unit of
  /// the words starts, so the graph editor draws every unit's copy of the
  /// curve, faint, and the cascade's spread can be seen. Empty for any other
  /// channel.
  final List<double> staggerCopies;

  /// Set for one of a shape item's numbers: the item, which number, and
  /// which gradient stop when it is a stop's. A modifier entry's number
  /// names the modifier instead.
  final BridgeShapeItem? shape;
  final BridgeShapeModifier? shapeModifier;
  final ShapeValue? shapeValue;
  final int shapeStop;

  /// Which channel of a Colour (r, g, b, a) or a Point (x, y) effect value
  /// this is; `-1` for a value that is one number.
  final int component;

  /// True for a mask's **shape**. A path has no value to plot, so what
  /// this channel carries is the interpolation parameter — counted up, one per
  /// key — and both lenses draw its *slope*: the rate the shape is changing
  /// at. That is the one honest curve a path has, and it is what After Effects
  /// draws for a mask path.
  bool get isMaskPath => maskValue == MaskValue.path;

  bool get isShapePath => shapeValue == ShapeValue.path;

  bool get isPath => isMaskPath || isShapePath;

  bool get isSeed => param?.kind is BridgeParamKind_Seed;

  /// The row an expression on this channel sits on, so it reads its own
  /// number of a point. Null for a channel that is neither a transform
  /// property nor an effect parameter.
  BridgeExpressionRow? get expressionRow => switch ((prop, effect, param)) {
        (final prop?, _, _) when clip != null => BridgeExpressionRow.effect(
            effect: clip!.transformEffect ?? clip!.id,
            param: clip!.parameterOf(prop)!),
        (final prop?, _, _) => BridgeExpressionRow.transform(prop),
        (null, final effect?, final param?) =>
          BridgeExpressionRow.effect(effect: effect.id, param: param.id),
        _ => null,
      };

  CompositionReference get on => switch ((group, groupRetime)) {
        ((final comp, _), _) => flatComp(comp),
        (_, (final comp, final id)) => onGroupClock(comp, id),
        _ when path == masterLaneId => compOfLayer(entry.layer),
        _ when artwork != null => onClock(
            artwork!.target.host, artwork!.target.owner.layer),
        _ => onClock(compOfLayer(entry.layer), entry.layer),
      };

  int heldFrameOf(BridgeKeyframe key, double fps) => switch (on) {
        final ClockedComp on => on.frameAtTime(time: key.time),
        _ => keyHeldFrame(key, fps),
      };

  double secondsAt(double frame, double fps) => switch (on) {
        final ClockedComp on => rationalSeconds(on.timeOfSubframe(frame)),
        _ => frame / (fps <= 0 ? 1 : fps),
      };

  bool keyedAt(double frame, double fps) {
    final at = (frame + 1e-6).floor();
    final clock = clockIn(on);
    return keys.any((k) => clock == null
        ? keyHeldFrame(k, fps) == at
        : clock.showings(rationalSeconds(k.time) * fps).any(
            (s) => s.from.floorNear <= at && at <= s.to.floorNear));
  }

  List<KeyPlace> placesOf(BridgeKeyframe key, double fps) => switch (clockIn(on)) {
        final clock? =>
          keyPlacesOf(0, clock, rationalSeconds(key.time) * fps),
        null => [KeyPlace.at(0, keyFrame(key, fps))],
      };

  GraphChannel({
    required this.path,
    required this.id,
    required this.label,
    required this.colourIndex,
    required BridgeScalar scalar,
    BridgeScalar? raw,
    this.laneOwner,
    this.laneId,
    this.laneWeight=false,
    this.laneOwners=const [],
    required this.entry,
    this.clip,
    this.artwork,
    this.prop,
    this.linkedPartner,
    this.linkedDepth,
    this.rowKeys,
    this.halfKeys,
    this.effect,
    this.param,
    this.linkedParam,
    this.retime = false,
    this.scope,
    this.property,
    this.groupRetime,
    this.group,
    this.mask,
    this.maskValue,
    this.maskVertex = -1,
    this.animator = -1,
    this.animatorValue,
    this.animatorSelector = 0,
    this.staggerCopies = const [],
    this.shape,
    this.shapeModifier,
    this.shapeValue,
    this.shapeStop = 0,
    this.component = -1,
  }) : stored=raw ?? scalar, unfilled=raw?.baseCurve, scalar=scalar.baseCurve;

  factory GraphChannel.forArtwork(
      ArtworkEditTarget target, GraphChannel source, int index) {
    final path = target.propertyPath(source.path);
    final row = source.rowKeys;
    return GraphChannel(
      path: path,
      id: path + source.id.substring(source.path.length),
      label: source.label,
      colourIndex: index,
      scalar: target.onProgrammeClock(source.stored),
      entry: source.entry,
      artwork: (target: target, source: source),
      prop: source.prop,
      linkedPartner: source.linkedPartner,
      linkedDepth: source.linkedDepth,
      rowKeys: row == null
          ? null
          : keysOfScalar(target.onProgrammeClock(BridgeScalar.keyframed(row))),
      effect: source.effect,
      param: source.param,
      linkedParam: source.linkedParam,
      retime: source.retime,
      scope: source.scope,
      property: source.property,
      mask: source.mask,
      maskValue: source.maskValue,
      maskVertex: source.maskVertex,
      animator: source.animator,
      animatorValue: source.animatorValue,
      animatorSelector: source.animatorSelector,
      staggerCopies: source.staggerCopies,
      shape: source.shape,
      shapeModifier: source.shapeModifier,
      shapeValue: source.shapeValue,
      shapeStop: source.shapeStop,
      component: source.component,
    );
  }

  /// The hard bounds the engine will clamp a written value to, where this
  /// channel has any (docs/08 §1.2) — either side open on its own.
  ///
  /// Read so the curve drawn *during* a drag can agree with where the key will
  /// actually come to rest: the commit and the preview pixels have always
  /// clamped, and a line that overshot on the way was the drawing disagreeing
  /// with both. A transform, a mask value and the Retime are unbounded here,
  /// which is the honest answer — their limits are not a parameter's range.
  (double?, double?) get hardBounds => laneWeight ? (0.0,100.0) : switch (param?.kind) {
        BridgeParamKind_Float(:final hardMin, :final hardMax) => (
            hardMin,
            hardMax
          ),
        BridgeParamKind_Int(:final hardMin, :final hardMax) => (
            hardMin?.toDouble(),
            hardMax?.toDouble()
          ),
        BridgeParamKind_Slider(:final min, :final max) => (min, max),
        _ => (null, null),
      };

  double clampToBounds(double value) {
    final (low, high) = hardBounds;
    if (low != null && value < low) return low;
    if (high != null && value > high) return high;
    return value;
  }

  bool get followsRetime => artwork?.target.clip.retimed == true;

  bool get needsSamples =>
      scalar is BridgeScalar_Expression ||
      (!isStatic && artwork?.target.clip.retime is BridgeScalar_Expression);

  double Function(double) curve(List<BridgeKeyframe> shown, GraphLens lens) {
    if (isStatic) return (_) => lens == GraphLens.value ? staticValue : 0;
    final clock = artwork?.target.clock;
    final display = clock?.display;
    if (clock != null && display != null && followsRetime) {
      final before = artwork!.source.keys;
      final original = listEquals(shown, keys)
          ? before
          : clock.restoredKeys(shown, before, preview: display);
      return (t) {
        final along = (t - clock.first).clamp(0.0, clock.duration);
        final source = display.time(along);
        if (lens == GraphLens.value) {
          return clampToBounds(evaluateKeys(original, source));
        }
        if (along == 0 || along == clock.duration) return 0.0;
        final (rate, change) = display.derivatives(along);
        final speed = evaluateKeysSpeed(original, source);
        if (lens == GraphLens.speed) return speed * rate;
        return evaluateKeysAcceleration(original, source) * rate * rate +
            speed * change;
      };
    }
    return switch (lens) {
      GraphLens.value => (t) => clampToBounds(evaluateKeys(shown, t)),
      GraphLens.speed => (t) => evaluateKeysSpeed(shown, t),
      GraphLens.acceleration => (t) => evaluateKeysAcceleration(shown, t),
    };
  }

  /// The curve's value at `t` seconds as the pane should **draw** it: the
  /// engine's own evaluation, held inside the hard range.
  ///
  /// A cubic span between two in-range keys bulges past both of them, and
  /// docs/08 §1.2 is plain that a hard range MUST NOT be exceeded.
  double drawnValueAt(List<BridgeKeyframe> keys, double t) =>
      curve(keys, GraphLens.value)(t);

  List<BridgeKeyframe> get keys => keysOfScalar(scalar) ?? const [];
  bool get isStatic => scalar is BridgeScalar_Static;
  double get staticValue => switch (scalar) {
        BridgeScalar_Static(:final field0) => field0,
        BridgeScalar_Keyframed() => 0,
        BridgeScalar_Expression() || BridgeScalar_Layered() => 0,
      };
}

const _colourProps = {
  BridgeTransformProp.lightColourR: 0,
  BridgeTransformProp.lightColourG: 1,
  BridgeTransformProp.lightColourB: 2,
  BridgeTransformProp.hazeColourR: 0,
  BridgeTransformProp.hazeColourG: 1,
  BridgeTransformProp.hazeColourB: 2,
  BridgeTransformProp.grazingColourR: 0,
  BridgeTransformProp.grazingColourG: 1,
  BridgeTransformProp.grazingColourB: 2,
  BridgeTransformProp.ownColourR: 0,
  BridgeTransformProp.ownColourG: 1,
  BridgeTransformProp.ownColourB: 2,
};

int? colourPartOf(GraphChannel channel) {
  if (channel.laneWeight) return null;
  final native = channel.artwork?.source ?? channel;
  final owner = native.laneOwner ?? native;
  if (owner.prop case final prop?) return _colourProps[prop];
  final shape = owner.shapeValue;
  if (shape != null) {
    return isColourValue(shape) ? owner.shapeStop % 4 : null;
  }
  final colour = owner.effect?.values.any((v) =>
          v.id == owner.param?.id && v.value is BridgeEffectValue_Colour) ??
      false;
  return colour && owner.component < 3 ? owner.component : null;
}

List<GraphChannel> currentGraphChannels(
  LumitUiState ui,
  List<String> paths, {
  bool laneAxes = false,
  bool stillPaths = false,
  ArtworkEditTarget? Function(String clipId)? artworkOf,
}) {
  return graphChannels(
    layers: ui.model.layers,
    comp: ui.selectedComp,
    groups: ui.model.heldGroups,
    scope: ui.propertyScope,
    stillPaths: stillPaths,
    selected: paths,
    laneAxes: laneAxes,
    artworkOf: artworkOf ?? (id) => ui.artworkTargets.heldClip(ui.selectedComp,ui.model,id),
  );
}

/// The channels the selected property paths resolve to, in selection order —
/// entirely from the read model, so building them costs no bridge calls.
///
/// A transform row yields one channel per axis (Position → x and y, the AE
/// red/green pair); a float effect parameter yields one, and so does the
/// Volume row, off the same `volumeDb` the rubber band draws.
List<GraphChannel> graphChannels({
  bool laneAxes = false,
  required List<BridgeLayerEntry> layers,
  required List<String> selected,
  bool stillPaths = false,
  CompositionReference? comp,
  List<BridgeLayerGroup> groups=const [],
  ArtworkEditTarget? Function(String clipId)? artworkOf,
  PropertyScope? scope,
}) {
  if(!selected.any((path)=>path.contains('/lane/'))) {
    return _graphChannels(laneAxes:laneAxes,comp:comp,groups:groups,stillPaths:stillPaths,layers:layers,selected:selected,artworkOf:artworkOf,scope:scope);
  }
  final out=<GraphChannel>[];
  for(final path in selected) {
    final split=path.lastIndexOf('/lane/');
    final base=split<0?path:path.substring(0,split);
    final parents=_graphChannels(laneAxes:split>=0,comp:comp,groups:groups,stillPaths:stillPaths,layers:layers,selected:[base],artworkOf:artworkOf,scope:scope);
    if(split<0){out.addAll(parents);continue;}
    final parts=path.substring(split+6).split('/');
    if(parts.length!=2)continue;
    final id=parts.first;
    final weight=parts.last=='weight';
    parents.removeWhere((c)=>c.stored.lane(id)==null);
    final rows=rowKeysOf([
      for(final p in parents)
        if(p.stored.lane(id) case final l?) weight ? l.weight : l.value
    ]);
    for(final parent in parents) {
      final child=laneChannel(parent,id,weight,out.length,rows,parents);
      if(child==null)continue;
      out.add(child);
      if(weight) break;
    }
  }
  return out;
}

GraphChannel? laneChannel(GraphChannel parent,String id,bool weight,int index,List<BridgeKeyframe>? rowKeys,List<GraphChannel> owners) {
  final lane=parent.stored.lane(id);
  if(lane==null)return null;
  final art=parent.artwork;
  final source=art==null ? null : laneChannel(art.source,id,weight,index,null,[for(final p in owners)if(p.artwork case final a?)a.source]);
  final path=lanePath(parent.path,lane,weight);
  return GraphChannel(
    path:path,id:'$path@${parent.id}',label:'${parent.label} · ${lane.title}${weight ? " · ${l10n.animationWeight}" : ""}',
    colourIndex:index,scalar:weight ? lane.weight : lane.value,
    entry:parent.entry,scope:parent.scope,clip:parent.clip,
    artwork:art==null || source==null ? null : (target:art.target,source:source),
    laneOwner:parent,laneId:id,laneWeight:weight,rowKeys:rowKeys,laneOwners:owners);
}

List<GraphChannel> _graphChannels({
  bool laneAxes = false,
  required List<BridgeLayerEntry> layers,
  required List<String> selected,
  bool stillPaths = false,
  CompositionReference? comp,
  List<BridgeLayerGroup> groups=const [],
  ArtworkEditTarget? Function(String clipId)? artworkOf,
  PropertyScope? scope,
}) {
  final out = <GraphChannel>[];
  for (final path in selected) {
    if (artworkClipIdOf(path) case final id?) {
      final target = artworkOf?.call(id);
      if (target == null ||
          target.owner.info.switches.locked || target.info.switches.locked) {
        continue;
      }
      final native = graphChannels(laneAxes:laneAxes,stillPaths:stillPaths,scope: scope, layers: [target.entry], selected: [target.layerPath(path)]);
      for (final channel in native) {
        out.add(GraphChannel.forArtwork(target, channel, out.length));
      }
      continue;
    }
    final cut = path.indexOf('/');
    if (cut <= 0) continue;
    final layerId = path.substring(0, cut);
    final clipId = layerId.startsWith('c:') ? layerId.substring(2) : null;
    BridgeClip? placement;
    BridgeLayerEntry? entry;
    for (final e in layers) {
      if (clipId != null) {
        placement = (e.cutInfo?.clips ?? e.info.clips).where((clip) => clip.id.toString() == clipId).firstOrNull;
        if (placement == null) continue;
        entry = e;
        break;
      }
      if (e.layer.internallayerId.toString() == layerId) {
        entry = e;
        break;
      }
    }
    final group = comp == null
        ? null
        : groups.where((g) => groupFoldPrefix(g.id) == layerId).firstOrNull;
    if (group != null) {
      entry = layers
          .where((e) =>
              !e.info.switches.locked &&
              (group.members.isEmpty ||
                  group.members.contains(e.layer.internallayerId)))
          .firstOrNull;
    }
    if (entry == null) continue;
    final tools = placement?.placementTransform;
    if (placement != null && (path.startsWith('${masksPath(layerId)}/') ||
        path.startsWith('${paintPath(layerId)}/') || path.startsWith('${puppetPath(layerId)}/'))) {
      if (tools == null) continue;
      entry = BridgeLayerEntry(layer: entry.layer.forGraph(placement.id), info: entry.info, cutInfo: entry.cutInfo);
    }

    String busName(String id) =>
        layers.where((e) => e.layer.internallayerId.toString() == id)
            .firstOrNull?.info.name ?? l10n.audioSends;
    final info = entry.info;
    final properties = [
      if (placement != null && path.startsWith('${audioPath(layerId)}/'))
        (FoldVolumeRow(scalar: placement.gain, clip: placement.id, depth: 3), l10n.audioGain)
      else if (path.startsWith('${audioPath(layerId)}/')) ...[
        (FoldVolumeRow(scalar: info.volumeDb, depth: 2), l10n.volume),
        (FoldPanRow(info.pan, depth: 2), l10n.audioPan),
      ],
      if (path.startsWith('${sendsPath(layerId)}/'))
        for (final send in info.sends)
          (FoldSendRow(send, bus: busName(send.bus.toString()), depth: 3),
            busName(send.bus.toString())),
      if (path.startsWith('${flowPath(layerId)}/') &&
          info.flow != null)
        (FoldFlowRow(FlowRowKind.inputRate, rate: info.flowInputRate,
            params: info.flow!, depth: 2), l10n.flowInputRate),
      if (path.startsWith('${textSourcePath(layerId)}/') && info.textSource != null && !info.captionRow)
        (FoldTextRow(info.textSource!, depth: 2),
          info.textSource!.counts ? l10n.sourceTextValue : l10n.sourceText),
      if (path.startsWith('${paintPath(layerId)}/'))
        for (final stroke in tools?.paint ?? entry.info.paint)
          for (final value in StrokeValue.values)
            (FoldStrokeValueRow(stroke, value, depth: 3), strokeValueLabel(value)),
      if (path.startsWith('${puppetPath(layerId)}/'))
        for (final pin in (tools == null ? entry.info.puppet : tools.puppet)?.pins ?? const <BridgePuppetPin>[])
          for (final value in puppetValuesFor(pin.kind))
            (FoldPuppetValueRow(pin, value, depth: 3), puppetValueLabel(value)),
    ];
    if (properties.where((item) => foldRowPath(layerId, item.$1) == path).firstOrNull
        case (final row, final label)?) {
      out.add(GraphChannel(
        scope: scope,
        path: path,
        id: path,
        label: '${entry.info.name} · $label',
        colourIndex: out.length,
        scalar: foldRowScalar(row)!,
        entry: entry,
        property: row,
      ));
      continue;
    }

    // Retime: one channel, source time in seconds. An ordinary curve
    // here — the lens, the handles and the interp buttons all treat it as one.
    if (path == retimePath(layerId)) {
      final scalar = placement == null ? entry.info.retime : clipCurveClock(placement.displayedRetime, entry, placement);
      if (scalar != null) {
        out.add(GraphChannel(
          scope: scope,
          path: path,
          id: path,
          label: '${placement?.sourceName ?? entry.info.name} · ${l10n.retime}',
          colourIndex: out.length,
          scalar: scalar,
          entry: entry,
          retime: true,
          clip: placement,
        ));
      }
      continue;
    }

    final content = placement?.placementTransform;
    final transformPrefix = placement == null
        ? transformPath(layerId)
        : effectPath(layerId, (placement.transformEffect ?? placement.id).toString());
    if ((placement == null || content != null) && path.startsWith('$transformPrefix/')) {
      final transform = content?.transform ?? entry.info.transform;
      final owner = placement == null
          ? entry.info.name
          : l10n.effectsClipOwner(shownClipName(placement));
      final lead = path.substring(path.lastIndexOf('/') + 1);
      final groups = placement == null
          ? transformGroups(
              threeD: entry.info.switches.threeD,
              modes: entry.info.axisModes,
              kind: entry.info.kind,
              twoNode: entry.info.camera?.twoNode ?? false,
              light: entry.info.light,
              material: entry.info.material,
              ownColour: entry.info.transform.ownColour != null,
            )
          : transformGroups(threeD: false, modes: content!.modes, kind: placement.pictureKind);
      for (final group in groups) {
        final first = group.axes.first.prop;
        if ((placement == null ? first.name : placement.parameterOf(first)) != lead) continue;
        // A linked pair is one curve, as it is one box on the row. The lead
        // is drawn and edited; the partner follows every write at the ratio
        // the pair holds ([withLinkedPartners]).
        final rowKeys = rowKeysOf([
          for (final axis in group.axes)
            asKeyed(read(transform, axis.prop).baseCurve)
        ]);
        final linked = !laneAxes && group.isLinked &&
            (rowKeys.isEmpty ||
                read(transform, group.axes.first.prop).baseCurve
                    is! BridgeScalar_Static);
        final axes = linked ? group.axes.sublist(0, 1) : group.axes;
        for (final axis in axes) {
          final own = read(transform, axis.prop);
          final shown = filledScalar(own.baseCurve, rowKeys);
          out.add(GraphChannel(
            scope: scope,
            path: path,
            id: placement?.transformPath(axis.prop) ?? '$path@${axis.prop.name}',
            label: axes.length == 1
                ? '$owner · ${group.label}'
                : '$owner · ${group.label} ${axisLetter(group.axes.indexOf(axis))}',
            colourIndex: out.length,
            scalar: shown,
            raw: identical(shown, own) ? null : own,
            entry: entry,
            clip: placement,
            prop: axis.prop,
            linkedPartner: linked ? group.axes[1].prop : null,
            linkedDepth:
                linked && group.axes.length > 2 ? group.axes[2].prop : null,
            rowKeys: rowKeys,
          ));
        }
        break;
      }
      continue;
    }

    // An effect's parameters, and a **layer style's** on the same road:
    // a style is an effect instance in a second list, so its curve is drawn,
    // edited and coloured by this branch rather than by a copy of it.
    // A Node graph driver too: an instance in the layer's graph, read off
    // the graph since the entry does not carry it, and written back through
    // the same staged list ([commitChannelEdits]).
    // A placed graph's Inputs too, whose one instance has no id in the path,
    // a Model layer's materials, and its Animation and parts, the Animation's
    // one instance having no id in the path either.
    final styles = path.startsWith('${stylesPath(layerId)}/');
    final animation = path.startsWith('${modelAnimationPath(layerId)}/');
    final parts = path.startsWith('${modelPartsPath(layerId)}/');
    final inputs = path.startsWith('${inputsPath(layerId)}/');
    final materials = path.startsWith('${materialsPath(layerId)}/');
    final driver = path.startsWith('${driversPath(layerId)}/');
    if (inputs ||
        animation ||
        parts ||
        styles ||
        materials ||
        driver ||
        path.startsWith('${effectsPath(layerId)}/')) {
      final head = inputs
          ? inputsPath(layerId)
          : animation
              ? modelAnimationPath(layerId)
              : parts
                  ? modelPartsPath(layerId)
                  : materials
                      ? materialsPath(layerId)
                      : driver
                          ? driversPath(layerId)
                          : styles
                              ? stylesPath(layerId)
                              : effectsPath(layerId);
      final single = inputs || animation;
      final rest = path.substring(head.length + 1);
      final slash = single ? -1 : rest.indexOf('/');
      if (!single && slash <= 0) continue;
      final model = entry.info.modelRows;
      final graphInputs = animation ? model?.playback : entry.info.graphInputs;
      final effectId =
          single ? '${graphInputs?.id}' : rest.substring(0, slash);
      final paramId = rest.substring(slash + 1);
      final part = parts && model != null ? modelRowsById(model, effectId) : null;
      for (final fx in single
          ? [if (graphInputs != null) graphInputs]
          : parts
              ? [if (part != null) part]
              : materials
                  ? entry.info.materials ?? const <BridgeEffectInstanceInfo>[]
              : group != null
                  ? group.effects
              : driver
                  ? entry.info.drivers
              : styles
                  ? entry.info.styles
                  : placement?.effects ?? entry.info.effects) {
        if (fx.id.toString() != effectId) continue;
        final owner = group != null
            ? group.name
            : placement != null
            ? l10n.effectsClipOwner(shownClipName(placement))
            : entry.cutInfo != null || entry.info.clips.isNotEmpty
                ? l10n.effectsLayerOwner(entry.info.name)
                : entry.info.name;
        final effectName = fx.customName ?? effectLabelOf(fx.name);
        // The rows an instance derives are rows like any other: a Custom
        // controls slider is keyed and eased as a declared one is.
        final rows = instanceParameters(fx);
        // A chained pair is one curve, as a layer's linked Scale is. Either
        // half's row resolves to the x half, which is drawn and edited, and
        // the y half follows every write ([withLinkedPartners]).
        var leadId = paramId;
        BridgeParamInfo? linkedParam;
        for (final pair in cachedListPairs(fx.name)) {
          if (pair.x != paramId && pair.y != paramId) continue;
          if (!fx.linkedPairs.contains(pair.stem)) continue;
          leadId = pair.x;
          for (final row in rows) {
            if (row.id == pair.y) linkedParam = row;
          }
        }
        final channelId = leadId == paramId
            ? path
            : single
                ? '$head/$leadId'
                : '$head/$effectId/$leadId';
        if (out.any((c) => c.id == channelId)) continue;
        for (final param in rows) {
          if (param.id != leadId && !(laneAxes && param.id == linkedParam?.id)) continue;
          // The kind is the control, not the storage: a Slider, an Int and an
          // Angle all cross the bridge as one Float scalar, and any of them
          // keyed is a curve (docs/08 §1.2). So the test is on the value, not
          // the kind. Naming kinds here dropped Slider once and Angle after it.
          BridgeScalar? scalar;
          List<BridgeScalar>? parts;
          for (final v in fx.values) {
            if (v.id != param.id) continue;
            switch (v.value) {
              case BridgeEffectValue_Float(:final field0) ||
                    BridgeEffectValue_Seed(:final field0):
                scalar = field0;
              case BridgeEffectValue_Colour(:final field0):
                parts = [field0.r, field0.g, field0.b, field0.a];
              case BridgeEffectValue_Point(:final field0):
                parts = [field0.x, field0.y];
              default:
                break;
            }
          }
          if (parts != null) {
            final displayed = placement == null ? parts : [
              for (final part in parts) clipCurveClock(part, entry, placement),
            ];
            final rowKeys = rowKeysOf(displayed.map((s)=>asKeyed(s.baseCurve)));
            final names = parts.length == 4
                ? const ['R', 'G', 'B', 'A']
                : const ['X', 'Y'];
            for (var i = 0; i < parts.length; i++) {
              final shown = filledScalar(displayed[i].baseCurve, rowKeys);
              out.add(GraphChannel(
                scope: scope,
                path: path,
                id: '$channelId#$i',
                label: '$owner · $effectName · '
                    '${param.label} ${names[i]}',
                colourIndex: out.length,
                scalar: shown,
                raw: identical(shown, displayed[i]) ? null : displayed[i],
                clip: placement,
                entry: entry,
                group: group == null ? null : (comp!, group.id),
                rowKeys: rowKeys,
                effect: fx,
                param: param,
                component: i,
              ));
            }
            continue;
          }
          if (scalar == null) continue;
          out.add(GraphChannel(
            scope: scope,
            path: path,
            id: laneAxes && param.id != leadId ? '$channelId@${param.id}' : channelId,
            label: '$owner · '
                '${inputs ? (entry.info.copy == null ? l10n.foldInputs : l10n.foldControls) : effectName} · '
                '${param.label}',
            colourIndex: out.length,
            scalar: placement == null ? scalar : clipCurveClock(scalar, entry, placement),
            clip: placement,
            entry: entry,
            group: group == null ? null : (comp!, group.id),
            effect: fx,
            param: param,
            linkedParam: laneAxes ? null : linkedParam,
            halfKeys: leadId == paramId
                ? null
                : [
                    for (final v in fx.values)
                      if (v.id == paramId)
                        if (v.value case BridgeEffectValue_Float(:final field0))
                          ...?keysOfScalar(field0),
                  ],
          ));
        }
      }
      continue;
    }

    // A Text layer's animator numbers. They come off the read model
    // like a mask's do, so a curve here costs no bridge call to draw.
    if (path.startsWith('${animatorsPath(layerId)}/')) {
      final rest = path.substring(animatorsPath(layerId).length + 1);
      final slash = rest.indexOf('/');
      if (slash <= 0) continue;
      final index = int.tryParse(rest.substring(0, slash));
      var valueName = rest.substring(slash + 1);
      if (index == null || index >= entry.info.textAnimators.length) continue;
      // A later selector's numbers sit under `s<k>/`.
      var selector = 0;
      if (RegExp(r'^s(\d+)/').firstMatch(valueName) case final m?) {
        selector = int.parse(m.group(1)!);
        valueName = valueName.substring(m.end);
      }
      final value = TextAnimatorValue.values
          .where((v) => v.name == valueName)
          .firstOrNull;
      final animator = entry.info.textAnimators[index];
      if (selector >= selectorCount(animator)) continue;
      final s = selectorAt(animator, selector);
      if (value == null) continue;
      var copies = const <double>[];
      if (value == TextAnimatorValue.staggerAmount &&
          s.kind == BridgeSelectorKind.stagger) {
        try {
          final text = entry.layer.getText()?.text ?? '';
          copies = staggerOffsets(s, unitCount(text, s.basis), 0)
              .where((o) => o > 0)
              .take(60)
              .toList();
        } catch (_) {
          // The layer went away; no copies to draw.
        }
      }
      out.add(GraphChannel(
        scope: scope,
        path: path,
        id: path,
        label: '${entry.info.name} · ${animator.name} · '
            '${textAnimatorValueLabel(value, animator)}',
        colourIndex: out.length,
        scalar: textAnimatorScalarOf(animator, value, selector: selector),
        entry: entry,
        animator: index,
        animatorValue: value,
        animatorSelector: selector,
        staggerCopies: copies,
      ));
      continue;
    }

    // A shape item's numbers, off the read model as a mask's are, its outline
    // included the way a mask's shape is. A stop's rows carry the stop after
    // the name: `.../gradientStopPosition2`.
    if (path.startsWith('${contentsPath(layerId)}/')) {
      final rest = path.substring(contentsPath(layerId).length + 1);
      final slash = rest.indexOf('/');
      if (slash <= 0) continue;
      final raw = rest.substring(slash + 1);
      final name = raw.replaceFirst(RegExp(r'\d+$'), '');
      final stop = int.tryParse(raw.substring(name.length)) ?? 0;
      final value = ShapeValue.values.where((v) => v.name == name).firstOrNull;
      if (value == null) continue;
      final owner = rest.substring(0, slash);
      for (final modifier in entry.info.shapeContents.modifiers) {
        if (modifier.id.toString() != owner) continue;
        out.add(GraphChannel(
          scope: scope,
          path: path,
          id: path,
          label: '${entry.info.name} · ${modifier.name} · '
              '${shapeValueLabel(value)}',
          colourIndex: out.length,
          scalar: modifierScalarOf(modifier, value),
          entry: entry,
          shapeModifier: modifier,
          shapeValue: value,
        ));
      }
      for (final item in entry.info.shapeContents.items) {
        if (item.id.toString() != owner) continue;
        if (value == ShapeValue.path &&
            (item.primitive != null ||
                (item.pathKeys.isEmpty && !stillPaths))) {
          break;
        }
        if (isColourValue(value)) {
          for (final (channel, letter) in const ['R', 'G', 'B'].indexed) {
            out.add(GraphChannel(
              scope: scope,
              path: path,
              id: '$path#$channel',
              label: '${entry.info.name} · ${item.name} · '
                  '${shapeValueLabel(value, stop: stop)} $letter',
              colourIndex: out.length,
              scalar: shapeScalarOf(item, value,
                  stop: shapeSlot(value, stop, channel)),
              entry: entry,
              shape: item,
              shapeValue: value,
              shapeStop: shapeSlot(value, stop, channel),
            ));
          }
          break;
        }
        out.add(GraphChannel(
          scope: scope,
          path: path,
          id: path,
          label: '${entry.info.name} · ${item.name} · '
              '${shapeValueLabel(value, stop: stop)}',
          colourIndex: out.length,
          scalar: value == ShapeValue.path
              ? BridgeScalar.keyframed(item.pathKeys)
              : shapeScalarOf(item, value, stop: stop),
          entry: entry,
          shape: item,
          shapeValue: value,
          shapeStop: stop,
        ));
      }
      continue;
    }

    if (path.startsWith('${masksPath(layerId)}/')) {
      final rest = path.substring(masksPath(layerId).length + 1);
      final slash = rest.indexOf('/');
      if (slash <= 0) continue;
      final maskId = rest.substring(0, slash);
      // A per-point feather row's path carries the point after its name:
      // `.../vertexFeather/3`.
      final rawValue = rest.substring(slash + 1);
      final tail = rawValue.indexOf('/');
      final valueName = tail < 0 ? rawValue : rawValue.substring(0, tail);
      final vertex =
          tail < 0 ? -1 : int.tryParse(rawValue.substring(tail + 1)) ?? -1;
      for (final mask in tools?.masks ?? entry.info.masks) {
        if (mask.id.toString() != maskId) continue;
        final value =
            MaskValue.values.where((v) => v.name == valueName).firstOrNull;
        if (value == null) break;
        // The shape's channel carries its keys as the counted-up interpolation
        // parameter; a still shape has none and draws nothing.
        if (value == MaskValue.path && mask.pathKeys.isEmpty && !stillPaths) {
          break;
        }
        out.add(GraphChannel(
          scope: scope,
          path: path,
          id: path,
          label: '${entry.info.name} · ${mask.name} · '
              '${maskValueLabel(value, vertex)}',
          colourIndex: out.length,
          scalar: value == MaskValue.path
              ? BridgeScalar.keyframed(mask.pathKeys)
              : maskScalarOf(mask, value, vertex),
          entry: entry,
          mask: mask,
          maskValue: value,
          maskVertex: vertex,
        ));
        break;
      }
    }
  }
  return out;
}

String axisLetter(int i) => switch (i) { 0 => 'x', 1 => 'y', _ => 'z' };

/// [keys] with a key of [value] at [frame] — replacing the one already there,
/// because two keys at one time is not a curve the engine will take.
List<BridgeKeyframe> withKeyAt(
  List<BridgeKeyframe> keys,
  double frame,
  double value,
  double fps,
  int fpsNum,
  int fpsDen, [
  CompositionReference? on,
]) {
  final time = timeOfSubframe(frame, fpsNum, fpsDen, on);
  frame = onKeyGrid(clockIn(on)?.ownAt(frame) ?? frame);
  final merged = <double, BridgeKeyframe>{
    for (final k in keys) keyFrame(k, fps): k,
  };
  final old = merged[frame];
  final made = keyframeAmong(keys, time, value);
  merged[frame] = old != null && newKeySide() != null
      ? BridgeKeyframe(
          time: made.time,
          value: value,
          interpIn: old.interpIn,
          interpOut: old.interpOut,
        )
      : made;
  final frames = merged.keys.toList()..sort();
  return [for (final f in frames) merged[f]!];
}

/// A key's position on the frame axis, fractional (a key may sit between
/// frames with the magnet off).
double keyFrame(BridgeKeyframe key, double fps) =>
    laneKeyFrame(key, fps);

int keyHeldFrame(BridgeKeyframe key, double fps) =>
    (keyFrame(key, fps) + 1e-6).floor();

/// A number as this pane's readouts write it: whole numbers plain, everything
/// else to two places — the same hand the dope sheet's own numbers are set in.
String graphNumberText(double v) =>
    v == v.roundToDouble() ? v.round().toString() : fixedText(v, 2);

/// What rides beside a graph channel's value, or null for a number with no
/// unit - the readout row's answer to §12A.3's rule.
///
/// An effect parameter's unit is its **declaration's**, never its id.
/// A transform axis has no declaration to ask, so it is read off the property
/// itself: distances are pixels at composition size, angles are degrees,
/// a colour has none and everything else is per cent.
String? graphChannelUnit(GraphChannel channel) {
  if (channel.param case final param?) return unitRiderText(param.unit);
  if (channel.retime) return l10n.unitSymbolSeconds;
  if (channel.volume) return l10n.unitSymbolDb;
  if (channel.maskValue case final value?) {
    return switch (value) {
      MaskValue.opacity => l10n.unitSymbolPercent,
      MaskValue.feather ||
      MaskValue.vertexFeather ||
      MaskValue.expansion =>
        l10n.unitSymbolPx,
      MaskValue.path => null,
    };
  }
  return switch (channel.prop) {
    null => null,
    BridgeTransformProp.anchorX ||
    BridgeTransformProp.anchorY ||
    BridgeTransformProp.anchorZ ||
    BridgeTransformProp.positionX ||
    BridgeTransformProp.positionY ||
    BridgeTransformProp.positionZ ||
    BridgeTransformProp.poiX ||
    BridgeTransformProp.poiY ||
    BridgeTransformProp.poiZ ||
    BridgeTransformProp.zoom ||
    BridgeTransformProp.focusDistance ||
    BridgeTransformProp.aperture ||
    BridgeTransformProp.lightRadius ||
    BridgeTransformProp.falloffDistance ||
    BridgeTransformProp.lightWidth ||
    BridgeTransformProp.lightHeight ||
    BridgeTransformProp.shadowDiffusion ||
    BridgeTransformProp.hazeNoiseSize =>
      l10n.unitSymbolPx,
    BridgeTransformProp.hazeNoiseSpeed => l10n.unitPerSecond(l10n.unitSymbolPx),
    BridgeTransformProp.lightColourR ||
    BridgeTransformProp.lightColourG ||
    BridgeTransformProp.lightColourB ||
    BridgeTransformProp.hazeColourR ||
    BridgeTransformProp.hazeColourG ||
    BridgeTransformProp.hazeColourB ||
    BridgeTransformProp.grazingColourR ||
    BridgeTransformProp.grazingColourG ||
    BridgeTransformProp.grazingColourB ||
    BridgeTransformProp.ownColourR ||
    BridgeTransformProp.ownColourG ||
    BridgeTransformProp.ownColourB =>
      null,
    BridgeTransformProp.rotation ||
    BridgeTransformProp.rotationX ||
    BridgeTransformProp.rotationY ||
    BridgeTransformProp.orientationX ||
    BridgeTransformProp.orientationY ||
    BridgeTransformProp.orientationZ ||
    BridgeTransformProp.coneAngle =>
      l10n.unitSymbolDegrees,
    _ => l10n.unitSymbolPercent,
  };
}
