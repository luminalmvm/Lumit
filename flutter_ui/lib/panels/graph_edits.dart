import 'animation_lanes.dart';

import '../src/rust/api/composition.dart';
import 'dart:math' as math;

import 'package:lumit_flutter/src/rust/api/composition.dart'
    show CompositionReference;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import '../state/property_changes.dart';
import 'artwork_edit_target.dart';
import 'easing_curve.dart';
import 'effect_param_row_frb.dart' show graphInputsOf;
import 'graph_channels.dart';
import 'graph_maths.dart';
import 'clip_curve_clock.dart';
import 'key_block.dart';
import 'keyframe_controls_frb.dart' show asKeyed, scaledScalar;
import 'layer_fold_frb.dart';
import 'shape_entries.dart';
import 'text_animator_rows_frb.dart';
import 'transform_rows_frb.dart';

bool renameChannelLayer(GraphChannel channel, String name) {
  void rename(LayerReference layer) => layer.rename(name: name);
  if (channel.artwork case (:final target, source: _)) {
    return target.edit(rename);
  }
  final layer = channel.entry.layer;
  return PropertyChanges.run(layer, (changes) {
    rename(changes.bind(layer));
    return true;
  }, scope: channel.scope);
}

/// [edits] with each linked partner's curve written beside its lead's.
///
/// A linked pair is one curve on the graph, so a write to the lead is the
/// pair's write: the partner takes the same keys at the ratio the pair held.
/// The commit and the preview both go through here, so a drag shows what its
/// release will write. An expression goes on every axis of the row as it is.
Map<GraphChannel, BridgeScalar> withLinkedPartners(
    Map<GraphChannel, BridgeScalar> edits, {bool expressionsOnly = false}) {
  final out = Map.of(edits);
  edits.forEach((channel, next) {
    if (channel.laneId != null) return;
    if (next is BridgeScalar_Expression) {
      for (final half in rowHalvesOf(channel)) {
        if (!edits.keys.any((c) => c.id == half.id)) {
          out[half] = BridgeScalar.expression(next.field0, next.field1);
        }
      }
      return;
    }
    if (expressionsOnly) return;
    for (final half in linkedHalvesOf(channel)) {
      if (edits.keys.any((c) => c.id == half.id)) continue;
      final follows = linkedPartnerScalar(
          asKeyed(channel.scalar), halfOnRow(channel, half), next);
      if (!_neverMoves(half, follows)) out[half] = follows;
    }
  });
  return out;
}

Map<GraphChannel, BridgeScalar> linkedHalvesFollowing(GraphChannel channel,
    List<BridgeKeyframe> was, List<BridgeKeyframe> placed,
    {BridgeScalar Function(BridgeScalar)? turned}) {
  BridgeScalar as(BridgeScalar scalar) => turned?.call(scalar) ?? scalar;
  final out = <GraphChannel, BridgeScalar>{};
  for (final half in linkedHalvesOf(channel)) {
    final follows = linkedPartnerScalar(as(BridgeScalar.keyframed(was)),
        as(halfOnRow(channel, half)), BridgeScalar.keyframed(placed));
    if (!_neverMoves(half, follows)) out[half] = follows;
  }
  return out;
}

List<GraphChannel> rowHalvesOf(GraphChannel channel) => [
      if (_partnerOf(channel) case final partner?) partner,
      if (channel.linkedDepth case final prop?) axisHalf(channel, prop),
    ];

List<GraphChannel> linkedHalvesOf(GraphChannel channel) {
  final partner = linkedPartnerOf(channel);
  final depth = switch (channel.linkedDepth) {
    final prop? => axisHalf(channel, prop),
    null => null,
  };
  return [
    if (partner != null) partner,
    if (depth != null &&
        asKeyed(depth.scalar) is BridgeScalar_Keyframed &&
        asKeyed(channel.scalar) is! BridgeScalar_Expression)
      depth,
  ];
}

GraphChannel axisHalf(GraphChannel channel, BridgeTransformProp prop) {
  if (channel.artwork case (:final target, :final source)) {
    return GraphChannel.forArtwork(
        target, axisHalf(source, prop), channel.colourIndex);
  }
  return GraphChannel(
    path: channel.path,
    id: '${channel.path}@${prop.name}',
    label: channel.label,
    colourIndex: channel.colourIndex,
    scalar: read(channel.clip?.placementTransform?.transform ?? channel.entry.info.transform, prop),
    scope: channel.scope,
    clip: channel.clip,
    entry: channel.entry,
    prop: prop,
  );
}

BridgeScalar halfOnRow(GraphChannel channel, GraphChannel half) =>
    switch (asKeyed(half.scalar)) {
      final BridgeScalar_Keyframed keyed => filledScalar(keyed,
          channel.rowKeys ?? rowKeysOf([asKeyed(channel.scalar), keyed])),
      final scalar => scalar,
    };

bool _neverMoves(GraphChannel half, BridgeScalar next) =>
    half.scalar is BridgeScalar_Static &&
    next is BridgeScalar_Keyframed &&
    _levelAt((half.scalar as BridgeScalar_Static).field0, next);

GraphChannel? linkedPartnerOf(GraphChannel channel) {
  final partner = _partnerOf(channel);
  return partner == null ||
          asKeyed(channel.scalar) is BridgeScalar_Expression ||
          asKeyed(partner.scalar) is BridgeScalar_Expression
      ? null
      : partner;
}

GraphChannel? _partnerOf(GraphChannel channel) {
  if (channel.artwork case (:final target, :final source)) {
    final half = _partnerOf(source);
    return half == null
        ? null
        : GraphChannel.forArtwork(target, half, channel.colourIndex);
  }
  if (channel.linkedParam case final half?) {
    BridgeScalar? was;
    for (final v in channel.effect?.values ?? const <BridgeParamValue>[]) {
      if (v.id == half.id && v.value is BridgeEffectValue_Float) {
        was = (v.value as BridgeEffectValue_Float).field0;
      }
    }
    if (was == null) return null;
    if (channel.clip case final clip?) was = clipCurveClock(was, channel.entry, clip);
    return GraphChannel(
      scope:channel.scope,clip:channel.clip,
      path: channel.path,
      id: '${channel.id}@${half.id}',
      label: channel.label,
      colourIndex: channel.colourIndex,
      scalar: was,
      entry: channel.entry,
      effect: channel.effect,
      param: half,
    );
  } else if (channel.linkedPartner case final prop?) {
    return axisHalf(channel, prop);
  }
  return null;
}

Set<double> _pickedTimes(
        String id, List<BridgeKeyframe> keys, Set<String> selected) =>
    {
      for (var i = 0; i < keys.length; i++)
        if (selected.contains('$id#$i')) rationalSeconds(keys[i].time),
    };

BridgeScalar? partnerWithoutKeys(GraphChannel partner, Set<double> gone,
    {required bool flatten}) {
  if (gone.isEmpty) return null;
  final scalar = asKeyed(partner.scalar);
  final rest = [
    if (!flatten)
      for (final k in keysOf(scalar))
        if (!gone.contains(rationalSeconds(k.time))) k,
  ];
  return rest.isNotEmpty
      ? BridgeScalar.keyframed(rest)
      : BridgeScalar.static_(evaluateScalar(scalar, gone.reduce(math.max)));
}

/// The curve a linked partner takes when its lead is written [next]. A pair
/// that is one curve at one ratio takes [next] at that ratio, read where the
/// lead was furthest from nought. Any other pair keeps the partner's own
/// values and eases where the edit left the lead's alone, and takes the
/// lead's change at that key's ratio where it did not. A lead at nought
/// everywhere has no ratio to hold, so the partner simply matches it, as the
/// row's drag does.
BridgeScalar linkedPartnerScalar(
    BridgeScalar lead, BridgeScalar partner, BridgeScalar next) {
  var t = 0.0;
  var x = evaluateScalar(lead, 0);
  for (final key in keysOf(lead)) {
    if (key.value.abs() > x.abs()) {
      x = key.value;
      t = rationalSeconds(key.time);
    }
  }
  final ratio = x == 0 ? 1.0 : evaluateScalar(partner, t) / x;
  final was = keysOf(lead);
  final own = keysOf(partner);
  final ahead = keysOf(next);
  if (was.isEmpty && ahead.isEmpty && own.isNotEmpty) {
    return x == 0 ? partner : scaledScalar(partner, evaluateScalar(next, 0) / x);
  }
  if (ahead.isEmpty || _oneCurve(lead, partner, ratio)) {
    return _inOrder(scaledScalar(next, ratio));
  }

  double at(BridgeKeyframe k) => rationalSeconds(k.time);
  BridgeKeyframe? among(List<BridgeKeyframe> keys, double time) =>
      keys.where((k) => at(k) == time).firstOrNull;

  if (own.isNotEmpty && ahead.length == was.length + 1) {
    final planted = ahead.where((k) => among(was, at(k)) == null).toList();
    if (planted.length == 1 &&
        _near(planted.single.value, evaluateScalar(lead, at(planted.single))) &&
        ahead.every((k) =>
            k == planted.single || among(was, at(k))?.value == k.value)) {
      return among(own, at(planted.single)) != null
          ? partner
          : BridgeScalar.keyframed(
              keysWithKeyOnCurve(own, planted.single.time));
    }
  }

  final leads = [
    for (var i = 0; i < ahead.length; i++)
      ahead.length == was.length ? was[i] : among(was, at(ahead[i])),
  ];
  final partners = [
    for (final l in leads) l == null ? null : among(own, at(l)),
  ];
  final values = <double>[];
  for (var i = 0; i < ahead.length; i++) {
    final from = at(leads[i] ?? ahead[i]);
    final l = leads[i]?.value ?? evaluateScalar(lead, from);
    final held = partners[i]?.value ?? evaluateScalar(partner, from);
    values.add(ahead[i].value == l
        ? held
        : ahead[i].value * (l == 0 ? ratio : held / l));
  }

  BridgeSideInterp side(int i, {required bool out}) {
    BridgeSideInterp of(BridgeKeyframe k) => out ? k.interpOut : k.interpIn;
    final (l, held) = (leads[i], partners[i]);
    final written = of(ahead[i]);
    if (l != null && held != null && written == of(l)) return of(held);
    if (written is! BridgeSideInterp_Bezier) return written;
    final v = ahead[i].value;
    var k = v == 0 ? ratio : values[i] / v;
    final j = out ? i + 1 : i - 1;
    if (j >= 0 && j < ahead.length) {
      final span = ahead[j].value - v;
      if (span.abs() > 0.01 * math.max(v.abs(), ahead[j].value.abs())) {
        k = (values[j] - values[i]) / span;
      }
    }
    final ease = written.field0;
    return BridgeSideInterp.bezier(
        BridgeBezierSide(speed: ease.speed * k, influence: ease.influence));
  }

  bool untouched(int i) =>
      own.isNotEmpty &&
      partners[i] == null &&
      leads[i]?.value == ahead[i].value;
  final taken = {for (final k in ahead) at(k)};
  final keys = [
    for (var i = 0; i < ahead.length; i++)
      if (!untouched(i)) BridgeKeyframe(
        time: ahead[i].time,
        value: values[i],
        interpIn: side(i, out: false),
        interpOut: side(i, out: true),
      ),
    for (final k in own)
      if (among(was, at(k)) == null && !taken.contains(at(k))) k,
  ];
  return keys.isEmpty
      ? BridgeScalar.static_(evaluateScalar(partner, at(ahead.first)))
      : _inOrder(BridgeScalar.keyframed(keys));
}

bool _near(double a, double b) =>
    (a - b).abs() <= 1e-6 * math.max(1.0, math.max(a.abs(), b.abs()));

bool _oneCurve(BridgeScalar lead, BridgeScalar partner, double ratio) {
  final (a, b) = (keysOf(scaledScalar(lead, ratio)), keysOf(partner));
  bool alike(BridgeSideInterp p, BridgeSideInterp q) => switch ((p, q)) {
        (
          BridgeSideInterp_Bezier(field0: final m),
          BridgeSideInterp_Bezier(field0: final n)
        ) =>
          _near(m.speed, n.speed) && _near(m.influence, n.influence),
        (BridgeSideInterp_Auto(), BridgeSideInterp_Auto()) => true,
        _ => p == q,
      };
  if (a.length != b.length) return false;
  if (a.isEmpty) {
    return _near(evaluateScalar(lead, 0) * ratio, evaluateScalar(partner, 0));
  }
  for (var i = 0; i < a.length; i++) {
    if (rationalSeconds(a[i].time) != rationalSeconds(b[i].time) ||
        !_near(a[i].value, b[i].value) ||
        !alike(a[i].interpIn, b[i].interpIn) ||
        !alike(a[i].interpOut, b[i].interpOut)) {
      return false;
    }
  }
  return true;
}

BridgeScalar _inOrder(BridgeScalar scalar) => scalar is BridgeScalar_Keyframed
    ? BridgeScalar.keyframed([...scalar.field0]..sort(
        (a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time))))
    : scalar;

/// Writes one curve to [instance]: `param` alone is a one-number value,
/// `param#i` is channel `i` of a Colour (r, g, b, a) or a Point (x, y), the
/// other channels kept as they are.
void setChannelValue(
    BridgeEffectInstance instance, String key, BridgeScalar scalar) {
  final hash = key.indexOf('#');
  if (hash < 0) {
    instance.setValue(
        id: key,
        value: instance.getValue(id: key) is BridgeEffectValue_Seed
            ? BridgeEffectValue.seed(scalar)
            : BridgeEffectValue.float(scalar));
    return;
  }
  final id = key.substring(0, hash);
  final i = int.parse(key.substring(hash + 1));
  final held = instance.getValue(id: id);
  final BridgeEffectValue? next = switch (held) {
    BridgeEffectValue_Colour(field0: final c) => BridgeEffectValue.colour(
        BridgeColour(
          r: i == 0 ? scalar : c.r,
          g: i == 1 ? scalar : c.g,
          b: i == 2 ? scalar : c.b,
          a: i == 3 ? scalar : c.a,
        ),
      ),
    BridgeEffectValue_Point(field0: final p) => BridgeEffectValue.point(
        BridgePoint(x: i == 0 ? scalar : p.x, y: i == 1 ? scalar : p.y)),
    _ => null,
  };
  if (next != null) instance.setValue(id: id, value: next);
}

Map<GraphChannel, BridgeScalar> _withRowWrites(
    Map<GraphChannel, BridgeScalar> edits) {
  final kept = <String, Set<double>>{};
  Iterable<double> timesOf(BridgeScalar scalar) => [
        for (final k in keysOf(scalar))
          rationalSeconds(k.time),
      ];
  edits.forEach((channel, next) {
    final times = kept[channel.path] ??= {
      for (final k in channel.rowKeys ?? const <BridgeKeyframe>[])
        rationalSeconds(k.time),
    };
    if (!_staysStill(channel, next)) times.addAll(timesOf(next));
  });
  final wanted = Map.of(edits)
    ..removeWhere((channel, next) =>
        _staysStill(channel, next) &&
        kept[channel.path]!.containsAll(timesOf(next)));
  return withLinkedPartners(wanted);
}

bool _staysStill(GraphChannel channel, BridgeScalar next) {
  final still = channel.unfilled;
  if (still is! BridgeScalar_Static) return false;
  return _levelAt(still.field0, next);
}

bool _levelAt(double value, BridgeScalar next) {
  bool level(BridgeSideInterp side) =>
      side is! BridgeSideInterp_Bezier || side.field0.speed == 0;
  return switch (next) {
    BridgeScalar_Static(:final field0) => field0 == value,
    BridgeScalar_Keyframed(:final field0) => field0.every(
        (k) => k.value == value && level(k.interpIn) && level(k.interpOut)),
    BridgeScalar_Expression() || BridgeScalar_Layered() => false,
  };
}

/// What [was] holds once a key command has written [next] over it: an
/// expression keeps itself and takes [next]'s keys under it (none, when the
/// command left a still value); anything else simply becomes [next].
BridgeScalar keptUnderExpression(BridgeScalar was, BridgeScalar next) =>
    switch ((was, next)) {
      (
        BridgeScalar_Expression(:final field0, :final field1),
        BridgeScalar_Keyframed(field0: final keys)
      ) =>
        BridgeScalar.expression(field0, field1, keys),
      (
        BridgeScalar_Expression(:final field0, :final field1),
        BridgeScalar_Static()
      ) =>
        BridgeScalar.expression(field0, field1, const []),
      _ => next,
    };

/// Commit new scalars for a set of channels in the fewest ops: one
/// `setTransforms` batch per layer for its transform channels (one undo step),
/// one staged `setEffects` per layer for its effect channels. A linked lead's
/// partner is written in the same batch ([withLinkedPartners]).
/// [replace] writes each edit over an expression rather than under it: the
/// expression editor's, whose keys or number take the
/// expression off.
bool commitChannelEdits(Map<GraphChannel, BridgeScalar> edits,
    {bool replace = false, PropertyChanges? changes, bool sourceKeys = false}) {
  bool clipCurve(GraphChannel c) => (c.laneOwner ?? c).retime && c.clip != null;
  if (!edits.keys.any(clipCurve)) {
    edits = {
      for (final MapEntry(:key, :value) in edits.entries)
        if (key.groupRetime != null || !key.entry.info.switches.locked)
          key: value,
    };
  }
  if (edits.isEmpty) return false;
  final first = edits.keys.first;
  final scope = first.scope ?? first.artwork?.target.scope;
  if (first.groupRetime case (final comp, final id)) {
    final next = mergedLaneEdits(edits, replace: replace).values.first;
    comp.setGroupRetime(group: id, enabled: true, value: next);
    scope?.model.refreshIfMoved();
    return true;
  }
  if (changes == null) {
    return PropertyChanges.run(
        first.entry.layer,
        (draft) => commitChannelEdits(edits,
            replace: replace, changes: draft, sourceKeys: sourceKeys),
        scope: scope);
  }
  final ordinary = <GraphChannel, BridgeScalar>{};
  final timing = <GraphChannel,BridgeScalar>{};
  final artwork = <ArtworkEditTarget, Map<GraphChannel, BridgeScalar>>{};
  for (final MapEntry(key: channel, value: scalar) in edits.entries) {
    if (channel.artwork case (target: final target, source: final source)) {
      (artwork[target] ??= {})[source] =
          sourceKeys ? scalar : target.onSourceClock(scalar, scalar is BridgeScalar_Layered ? source.stored : source.scalar);
    } else if (clipCurve(channel)) {
      timing[channel]=scalar;
    } else {
      ordinary[channel] = scalar;
    }
  }
  if (timing.isNotEmpty) {
    final curves = [
      for(final MapEntry(key:c,value:v) in mergedLaneEdits(timing,replace:replace).entries)
        localCurve((entry:c.entry,clip:c.clip!),v)
    ];
    if(scope==null || !scope.stageCurves(changes.draft,curves))return false;
  }
  _commitChannelEdits(ordinary, replace: replace, changes: changes);
  for (final MapEntry(key: target, value: channels) in artwork.entries) {
    if (!target.edit((layer) {
      _commitChannelEdits(channels, replace: replace, changes: changes,
          artworkLayer: layer, target: target);
    }, changes: changes)) {
      return false;
    }
  }
  return true;
}

Map<GraphChannel,BridgeScalar> mergedLaneEdits(Map<GraphChannel,BridgeScalar> edits, {bool replace=false}) {
  final owners=<String,GraphChannel>{};
  final merged=<GraphChannel,BridgeScalar>{};
  edits.forEach((c,value){
    final linked = c.laneOwner?.stored.lane(c.laneId ?? '')?.linked ?? false;
    final siblings = c.laneOwners.where((other) => !edits.keys.any((e) =>
        e.laneOwner?.id == other.id && e.laneId == c.laneId && !e.laneWeight));
    for (final root in c.laneWeight ? c.laneOwners :
        [c.laneOwner ?? c, if (linked) ...siblings]) {
    final owner=owners.putIfAbsent(root.id,()=>root);
    final old=merged[owner] ?? owner.stored;
    if(c.laneId==null){
      merged[owner]=old.replaceBase(replace ? value : keptUnderExpression(old.baseCurve,value));
    }else{
      if(old.lane(c.laneId!)==null) PropertyChanges.refuse();
      BridgeScalar write(BridgeScalar was, BridgeScalar next) =>
          replace ? next : keptUnderExpression(was, next);
      merged[owner]=BridgeScalar.layered(old.baseCurve,[
        for(final lane in old.lanes)
          if(lane.id.toString()!=c.laneId)lane
          else if(c.laneWeight) lane.change(weight:write(lane.weight, value))
          else lane.change(value:write(lane.value, root == c.laneOwner ? value :
              linkedPartnerScalar(c.scalar, lane.value, value)))
      ]);
    }
    }
  });
  return merged;
}

void _commitChannelEdits(Map<GraphChannel, BridgeScalar> edits,
    {required bool replace,
    required PropertyChanges changes,
    LayerReference? artworkLayer,
    ArtworkEditTarget? target}) {
  UuidValue member(UuidValue id) =>
      target == null ? id : target.member(artworkLayer!, id);
  final transforms = <(String, UuidValue?),
      (LayerReference, List<BridgeTransformProp>, List<BridgeScalar>)>{};
  final effects = <String,
      (
    LayerReference,
    (CompositionReference, UuidValue)?,
    Map<String, Map<String, BridgeScalar>>
  )>{};
  final clipEffects = <(LayerReference, UuidValue), Map<String, Map<String, BridgeScalar>>>{};
  // A shape layer's contents are written whole, so every item's numbers on
  // one layer go in the one write.
  final shapes = <String,
      (LayerReference, List<(String, ShapeValue, int, BridgeScalar)>)>{};
  final masks = <String, (LayerReference, BridgeMask)>{};
  final rows = replace
      ? withLinkedPartners(edits, expressionsOnly: true)
      : _withRowWrites(edits);
  final merged = mergedLaneEdits(rows, replace: replace);
  merged.forEach((channel, next) {
    final writer = artworkLayer ?? changes.bind(channel.entry.layer);
    final layerId = writer.internallayerId.toString();
    if (channel.prop != null) {
      final slot = transforms[(layerId, channel.clip?.id)] ??= (writer, [], []);
      slot.$2.add(channel.prop!);
      slot.$3.add(next);
    } else if (channel.retime) {
      writer.setRetimeProperty(value: next);
    } else if (channel.property case final row?) {
      if (!writeRowScalar(writer, row, next, member: member)) {
        PropertyChanges.refuse();
      }
    } else if (channel.effect != null && channel.param != null) {
      final clip = channel.clip;
      final byEffect = clip != null
          ? (clipEffects[(writer, clip.id)] ??= {})
          : (effects['${channel.group?.$2 ?? layerId}'] ??=
                  (writer, channel.group, {}))
              .$3;
      final id = channel.effect!.id;
      (byEffect[member(id).toString()] ??= {})[channel.component < 0
          ? channel.param!.id
          : '${channel.param!.id}#${channel.component}'] = next;
    } else if (channel.animatorValue case final value?) {
      // One number of one animator, written through the whole document —
      // which is the op, so two curves on one animator are two writes
      // and two undo steps.
      writeTextAnimatorScalar(
        layer: writer,
        index: channel.animator,
        selector: channel.animatorSelector,
        value: value,
        to: next,
      );
    } else if (channel.isShapePath) {
      final id = channel.shape!.id;
      writer.setShapePathKeys(
        id: member(id),
        keys: keysOf(next),
      );
    } else if (channel.shapeValue case final value?) {
      final id = channel.shapeModifier?.id ?? channel.shape!.id;
      (shapes[layerId] ??= (writer, [])).$2.add((
        member(id).toString(),
        value,
        channel.shapeStop,
        next
      ));
    } else if (channel.isMaskPath && channel.mask != null) {
      // A shape key holds a path, not a number, so only its time and its eases
      // can be written — which is exactly what a graph edit changes.
      writer.setMaskPathKeys(
        id: member(channel.mask!.id),
        keys: keysOf(next),
      );
    } else if (channel.mask case final mask?) {
      final id = member(mask.id);
      final key = '$layerId/$id';
      final current = masks[key]?.$2 ??
          writer.getMasks().where((candidate) => candidate.id == id).firstOrNull ??
          PropertyChanges.refuse();
      masks[key] = (
        writer,
        maskWithScalar(current, channel.maskValue!, next, channel.maskVertex),
      );
    }
  });
  for (final (layer, mask) in masks.values) {
    layer.setMask(mask: mask, at: null);
  }
  for (final MapEntry(key: (_, clip), value: (layer, props, values)) in transforms.entries) {
    layer.setTransforms(props: props, values: values, clip: clip);
  }
  void writeStack(LayerReference layer, List<BridgeEffectInstance> staged,
      Map<String, Map<String, BridgeScalar>> pending) {
    var touched = false;
    for (final instance in staged) {
      final wanted = pending.remove(instance.id().toString());
      if (wanted == null) continue;
      touched = true;
      wanted.forEach((id, value) => setChannelValue(instance, id, value));
    }
    if (touched) layer.setEffects(effects: staged);
  }

  for (final slot in clipEffects.entries) {
    final (layer, clip) = slot.key;
    writeStack(layer, layer.getClipEffects(
        clip: clip, onCompClock: true), slot.value);
    if (slot.value.isNotEmpty) PropertyChanges.refuse();
  }
  for (final (layer, group, pending) in effects.values) {
    for (final stack in [
      if (group case (final comp, final id))
        () => comp.getGroupEffects(group: id)
      else ...[
        layer.getEffects,
        layer.getStyles,
        layer.getMaterials,
        () => graphInputsOf(layer),
        layer.getGraphDrivers,
        layer.getModelRows,
      ],
    ]) {
      if (pending.isEmpty) break;
      writeStack(layer, stack(), pending);
    }
    if (pending.isNotEmpty) PropertyChanges.refuse();
  }
  for (final (layer, writes) in shapes.values) {
    var entries = layer.getShapeContents();
    for (final (id, value, stop, scalar) in writes) {
      final owner = UuidValue.fromString(id);
      if (!entries.any((entry) => shapeEntryId(entry) == owner)) {
        PropertyChanges.refuse();
      }
      entries = shapeModifierOf(value) != null
          ? entries.withModifier(
              owner, (m) => modifierWith(m, value: value, to: scalar))
          : entries.withItem(
              owner, (it) => shapeWithScalar(it, value, scalar, stop: stop));
    }
    layer.setShapeContents(contents: entries, at: null);
  }
}

void previewChannelEdits({
  required PropertyPreview session,
  required CompositionReference comp,
  required Map<GraphChannel, BridgeScalar> edits,
  required int frame,
  required double scale,
}) {
  if (edits.isEmpty) return;
  final first = edits.keys.first;
  PropertyChanges.run(
      first.entry.layer, (changes) => commitChannelEdits(edits, changes: changes),
      scope: first.scope ?? first.artwork?.target.scope,
      preview: (comp: comp, frame: frame, scale: scale, session: session));
}

(UuidValue, BridgeTransform)? liveTransformOf(
    Map<GraphChannel, BridgeScalar> edits) {
  if (edits.isEmpty || edits.keys.first.prop == null || edits.keys.any((c) => c.clip != null)) return null;
  final all = mergedLaneEdits(_withRowWrites(edits));
  final entry = all.keys.first.entry;
  final id = entry.layer.internallayerId;
  var transform = entry.info.transform;
  all.forEach((channel, next) {
    final prop = channel.prop;
    if (prop == null || channel.entry.layer.internallayerId != id) return;
    transform = writeScalar(transform, prop, next);
  });
  return (id, transform);
}

BridgeSideInterp sideWithInfluence(
        List<BridgeKeyframe> keys, int index, bool isOut, double percent) =>
    BridgeSideInterp.bezier(BridgeBezierSide(
      speed: sideSpeedAtKey(keys, index, isOut: isOut),
      influence:
          (percent / 100).clamp(minTangentReach, maxInfluence).toDouble(),
    ));

Object channelRole(GraphChannel c) => (
      c.prop,
      c.effect?.name,
      c.param?.id,
      c.component,
      c.animatorValue,
      c.maskValue,
      c.shapeValue,
      c.retime,
      c.property.runtimeType,
    );

List<({GraphChannel channel, double value})> pickedValues(
    {required List<GraphChannel> channels,
    required Set<String> selectedKeys,
    required String path}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  final out = <({GraphChannel channel, double value})>[];
  for (final channel in channels) {
    if (channel.isPath || channel.isWords || channel.retime) continue;
    if (channel.path != path) continue;
    for (final (i, key) in channel.keys.indexed) {
      if (!selectedKeys.contains('${channel.id}#$i')) continue;
      out.add((channel: channel, value: key.value));
      break;
    }
  }
  return out;
}

void applyValueToSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required Object role,
  required double value,
}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    if (channelRole(channel) != role) continue;
    final picked = [
      for (var i = 0; i < channel.keys.length; i++)
        selectedKeys.contains('${channel.id}#$i'),
    ];
    if (!picked.contains(true)) continue;
    edits[channel] = BridgeScalar.keyframed([
      for (final (i, key) in channel.keys.indexed)
        picked[i]
            ? BridgeKeyframe(
                time: key.time,
                value: channel.clampToBounds(value),
                interpIn: key.interpIn,
                interpOut: key.interpOut,
              )
            : key,
    ]);
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

void applyInterpToSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required BridgeSideInterp side,
  bool inSide = true,
  bool outSide = true,
}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    var touched = false;
    final next = <BridgeKeyframe>[];
    for (var i = 0; i < keys.length; i++) {
      if (selectedKeys.contains('${channel.id}#$i')) {
        touched = true;
        next.add(BridgeKeyframe(
          time: keys[i].time,
          value: keys[i].value,
          interpIn: inSide ? side : keys[i].interpIn,
          interpOut: outSide ? side : keys[i].interpOut,
        ));
      } else {
        next.add(keys[i]);
      }
    }
    if (touched) edits[channel] = BridgeScalar.keyframed(next);
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

/// Put both sides of every selected key into [mode] — the bottom bar's
/// Tangents Auto / Clamp / Free (docs/impl/timeline-interaction.md §6.3).
///
/// The mode is stored **per side**, and this sets both, because the strip's
/// unit is the key: a side is aimed one at a time by dragging its handle,
/// which is also what takes it back to Free. The ease each side is carrying
/// travels inside the automatic side ([withTangentMode]), so a round trip out
/// to Auto and back hands the custom ease over unchanged.
void applyTangentModeToSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required TangentMode mode,
}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    var touched = false;
    final next = <BridgeKeyframe>[];
    for (var i = 0; i < keys.length; i++) {
      if (!selectedKeys.contains('${channel.id}#$i')) {
        next.add(keys[i]);
        continue;
      }
      touched = true;
      next.add(BridgeKeyframe(
        time: keys[i].time,
        value: keys[i].value,
        interpIn: withTangentMode(keys[i].interpIn, mode),
        interpOut: withTangentMode(keys[i].interpOut, mode),
      ));
    }
    if (touched) edits[channel] = BridgeScalar.keyframed(next);
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

/// The ease of the first picked key that has one and the unit its speed is in,
/// for a dialogue that opens on the selection. Null when no picked key has a
/// span on either side to ease.
({KeyEase ease, String? unit})? firstPickedEase({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  for (final channel in channels) {
    for (var i = 0; i < channel.keys.length; i++) {
      if (!selectedKeys.contains('${channel.id}#$i')) continue;
      final ease = keyEaseOf(channel.keys, i);
      if (!ease.isEmpty) return (ease: ease, unit: graphChannelUnit(channel));
    }
  }
  return null;
}

void applyKeyEaseToSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required KeyEase ease,
}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    final next = [...keys];
    var touched = false;
    for (var i = 0; i < keys.length; i++) {
      if (!selectedKeys.contains('${channel.id}#$i')) continue;
      touched = true;
      next[i] = keyWithEase(keys, i, ease);
    }
    if (touched) edits[channel] = BridgeScalar.keyframed(next);
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

/// Whether the key at [i] has two eased sides aimed apart. An end key has one
/// side to aim, so nothing to join.
bool keyHandlesSplit(List<BridgeKeyframe> keys, int i) {
  bool eased(BridgeSideInterp s) =>
      s is BridgeSideInterp_Bezier || s is BridgeSideInterp_Auto;
  return keyHasTwoSides(keys, i) &&
      eased(keys[i].interpIn) &&
      eased(keys[i].interpOut) &&
      !sameSpeed(sideSpeedAtKey(keys, i, isOut: false),
          sideSpeedAtKey(keys, i, isOut: true));
}

bool keyHasTwoSides(List<BridgeKeyframe> keys, int i) =>
    spanShapes(keys, i - 1) && spanShapes(keys, i);

void setSidesApartOnSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required bool apart,
  bool acceleration = false,
}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    var keys = channel.keys;
    for (var i = 0; i < keys.length; i++) {
      if (!selectedKeys.contains('${channel.id}#$i') ||
          !keyHasTwoSides(keys, i) ||
          apart != sidesTogether(keys, i, acceleration: acceleration)) {
        continue;
      }
      final key = apart
          ? keyWithSidesApart(keys, i, acceleration: acceleration)
          : acceleration
              ? keyWithOneAcceleration(keys, i)
              : keyWithOneSpeed(keys, i);
      if (key != null) keys = [...keys]..[i] = key;
    }
    if (!identical(keys, channel.keys)) {
      edits[channel] = BridgeScalar.keyframed(keys);
    }
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

void joinHandlesOnSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
}) {
  selectedKeys = withoutFilledKeys(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    final next = [...keys];
    var touched = false;
    for (var i = 0; i < keys.length; i++) {
      if (!selectedKeys.contains('${channel.id}#$i') ||
          !keyHandlesSplit(keys, i)) {
        continue;
      }
      touched = true;
      next[i] = keyWithOneSpeed(keys, i);
    }
    if (touched) edits[channel] = BridgeScalar.keyframed(next);
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

void flattenHandlesOnSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  bool? isOut,
}) {
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    final next = [...keys];
    var touched = false;
    BridgeSideInterp flat(BridgeSideInterp side) =>
        BridgeSideInterp.bezier(BridgeBezierSide(
            speed: 0,
            influence:
                sideInfluence(side).clamp(minTangentReach, maxInfluence)));
    for (var i = 0; i < keys.length; i++) {
      if (!selectedKeys.contains('${channel.id}#$i')) continue;
      touched = true;
      next[i] = BridgeKeyframe(
        time: keys[i].time,
        value: keys[i].value,
        interpIn: isOut == true ? keys[i].interpIn : flat(keys[i].interpIn),
        interpOut: isOut == false ? keys[i].interpOut : flat(keys[i].interpOut),
      );
    }
    if (touched) edits[channel] = BridgeScalar.keyframed(next);
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

bool anyHandlesSplit({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
}) {
  for (final channel in channels) {
    final keys = channel.keys;
    for (var i = 1; i + 1 < keys.length; i++) {
      if (selectedKeys.contains('${channel.id}#$i') &&
          keyHandlesSplit(keys, i)) {
        return true;
      }
    }
  }
  return false;
}

/// Give the stretch of curve between key [span] and the next one [side]: the
/// side leaving the first and, unless it holds, the side reaching the second.
void applyInterpToSpan(GraphChannel channel, int span, BridgeSideInterp side) {
  final keys = channel.keys;
  if (span < 0 || span + 1 >= keys.length) return;
  final hold =
      side is BridgeSideInterp_Hold || side is BridgeSideInterp_Dynamic;
  commitChannelEdits({
    channel: BridgeScalar.keyframed([
      for (var i = 0; i < keys.length; i++)
        if (i == span)
          BridgeKeyframe(
            time: keys[i].time,
            value: keys[i].value,
            interpIn: keys[i].interpIn,
            interpOut: side,
          )
        else if (i == span + 1 && !hold)
          BridgeKeyframe(
            time: keys[i].time,
            value: keys[i].value,
            interpIn: side,
            interpOut: keys[i].interpOut,
          )
        else
          keys[i],
    ]),
  });
}

/// Plant a key at [frame] on every channel here, each taking the value its own
/// curve already reads there — so the picture does not move. Adding a key is a
/// place to grab, not an edit (docs/07 §4.3, the lane gesture).
///
/// A channel with nothing keyed is left alone: the gesture is *"plant a key on
/// this keyed row"*, and turning a static property into an animated one is the
/// stopwatch's job, not a Ctrl-click's. A channel that already has a key on
/// that frame is left alone too, because two keys at one time is not a curve
/// the engine will take. A mask's **shape** channel is skipped: a path
/// key holds a whole path, which the mask's own control plants.
///
/// Returns whether anything was written. One call, so a two-axis row's key
/// lands on both axes in one op — one undo step, as a lane diamond is one key.
bool plantKeyOnChannels({
  required List<GraphChannel> channels,
  required double frame,
  required double fps,
  required int fpsNum,
  required int fpsDen,
  bool animateStatic = false,
  List<GraphChannel> row = const [],
}) {
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    if (channel.isPath) continue;
    final native = channel.artwork?.source ?? channel;
    final keys = native.storedKeys;
    if (keys.isEmpty && !(animateStatic && native.isStatic)) continue;
    if (channel.keyedAt(frame, fps)) continue;
    final time = timeOfSubframe(frame, fpsNum, fpsDen, channel.on);
    final at = channel.artwork?.target.clock.sourceTime(time) ?? time;
    if (native.storedKeys.any((k) => k.time == at)) continue;
    edits[channel] = BridgeScalar.keyframed(native.isStatic
        ? [keyframeAmong(keys, at, native.staticValue)]
        : keys.any((k) => k.time == at)
            ? keys
            : keysWithKeyOnCurve(keys, at));
    if (channel.unfilled is! BridgeScalar_Static) continue;
    for (final mate in row) {
      if (mate.id == channel.id ||
          mate.path != channel.path ||
          mate.scalar is! BridgeScalar_Keyframed) {
        continue;
      }
      edits[mate] ??= BridgeScalar.keyframed(
          keysFilledAt((mate.artwork?.source ?? mate).storedKeys, [at]));
    }
  }
  return commitChannelEdits(edits, sourceKeys: true);
}

Set<String> withoutFilledKeys(
    List<GraphChannel> channels, Set<String> selectedKeys) {
  final held = <String, Set<double>>{};
  final filled = <String, (String, double)>{};
  for (final channel in channels) {
    if (channel.rowKeys == null) continue;
    final keys = channel.keys;
    final stored = channel.unfilled == null
        ? null
        : {for (final k in channel.storedKeys) rationalSeconds(k.time)};
    for (var i = 0; i < keys.length; i++) {
      final id = '${channel.id}#$i';
      if (!selectedKeys.contains(id)) continue;
      final time = rationalSeconds(keys[i].time);
      if (stored == null || stored.contains(time)) {
        (held[channel.path] ??= {}).add(time);
      } else {
        filled[id] = (channel.path, time);
      }
    }
  }
  if (filled.isEmpty) return selectedKeys;
  return {
    for (final id in selectedKeys)
      if (filled[id] case final at?)
        if (held[at.$1]?.contains(at.$2) ?? false) ...const <String>{} else id
      else
        id,
  };
}

Set<String> rowMatesOf(List<GraphChannel> channels, Set<String> selectedKeys) {
  if (selectedKeys.isEmpty) return const {};
  final times = <String, Set<double>>{};
  for (final channel in channels) {
    if (channel.rowKeys == null) continue;
    final keys = channel.keys;
    for (var i = 0; i < keys.length; i++) {
      if (selectedKeys.contains('${channel.id}#$i')) {
        (times[channel.path] ??= {}).add(rationalSeconds(keys[i].time));
      }
    }
  }
  if (times.isEmpty) return const {};
  final out = <String>{};
  for (final channel in channels) {
    final at = times[channel.path];
    if (at == null || channel.rowKeys == null) continue;
    final keys = channel.keys;
    for (var i = 0; i < keys.length; i++) {
      final id = '${channel.id}#$i';
      if (!selectedKeys.contains(id) &&
          at.contains(rationalSeconds(keys[i].time))) {
        out.add(id);
      }
    }
  }
  return out;
}

({List<BridgeKeyframe> keys, Set<int> picked, Set<int> moving}) keysToMove(
    GraphChannel channel, Set<String> picked, Set<String> mates) {
  final keys = channel.keys;
  final own = <int>{}, along = <int>{};
  for (var i = 0; i < keys.length; i++) {
    final id = '${channel.id}#$i';
    if (picked.contains(id)) {
      own.add(i);
    } else if (mates.contains(id)) {
      along.add(i);
    }
  }
  if (own.isNotEmpty || channel.unfilled == null) {
    return (keys: keys, picked: own, moving: {...own, ...along});
  }
  final times = {for (final i in along) rationalSeconds(keys[i].time)};
  final stored = channel.storedKeys;
  return (
    keys: stored,
    picked: const {},
    moving: {
      for (var i = 0; i < stored.length; i++)
        if (times.contains(rationalSeconds(stored[i].time))) i,
    },
  );
}

Map<GraphChannel, BridgeScalar>? rowMatesRetimed(List<GraphChannel> channels,
    GraphChannel lead, BridgeRational from, BridgeRational to) {
  final out = <GraphChannel, BridgeScalar>{};
  if (lead.rowKeys == null) return out;
  final was = rationalSeconds(from);
  final now = rationalSeconds(to);
  if (was == now) return out;
  for (final channel in channels) {
    if (channel.id == lead.id ||
        channel.path != lead.path ||
        channel.rowKeys == null) {
      continue;
    }
    final keys = channel.storedKeys;
    final at = keys.indexWhere((k) => rationalSeconds(k.time) == was);
    if (at < 0) continue;
    if (keys.any((k) => rationalSeconds(k.time) == now)) return null;
    out[channel] = BridgeScalar.keyframed([
      for (var i = 0; i < keys.length; i++)
        if (i == at)
          BridgeKeyframe(
            time: to,
            value: keys[i].value,
            interpIn: keys[i].interpIn,
            interpOut: keys[i].interpOut,
          )
        else
          keys[i],
    ]..sort(
        (a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time))));
  }
  return out;
}

BridgeScalar? scalarWithoutKeys(GraphChannel channel, Set<double> times) {
  bool going(BridgeKeyframe k) => times.contains(rationalSeconds(k.time));
  final keys = channel.storedKeys;
  if (!keys.any(going) &&
      (channel.linkedPartner == null || !channel.keys.any(going))) {
    return null;
  }
  final rest = [
    for (final k in keys)
      if (!going(k)) k,
  ];
  return rest.isEmpty
      ? BridgeScalar.static_(keys.last.value)
      : BridgeScalar.keyframed(rest);
}

/// Remove every key in [selectedKeys] from [channels], from every axis of its
/// row ([rowMatesOf]): the graph's Delete and the lane's *Delete key* agree.
///
/// The last key of a curve leaves a static value holding what it held: a
/// property that has lost its animation still has to read something.
///
/// Returns whether anything was written.
bool deleteKeysFromChannels({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  bool Function(GraphChannel channel)? isEnvelope,
}) {
  final picked = {...selectedKeys, ...rowMatesOf(channels, selectedKeys)};
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    final times = _pickedTimes(channel.id, keys, picked);
    var next = scalarWithoutKeys(channel, times);
    if (next != null &&
        (isEnvelope?.call(channel) ?? false) &&
        !times.contains(rationalSeconds(keys.first.time)) &&
        !times.contains(rationalSeconds(keys.last.time))) {
      var kept = keys;
      for (var i = keys.length - 2; i > 0; i--) {
        if (times.contains(rationalSeconds(kept[i].time))) {
          kept = envelopeWithout(kept, i);
        }
      }
      next = BridgeScalar.keyframed(kept);
    }
    if (next != null) edits[channel] = next;
    final halves = linkedHalvesOf(channel);
    final kept = {for (final k in keys) rationalSeconds(k.time)}
      ..removeAll(times);
    final gone = {
      ...times,
      for (final half in halves)
        ..._pickedTimes(half.id, keysOf(asKeyed(half.scalar)), picked),
    };
    for (final half in halves) {
      final without = partnerWithoutKeys(
        half,
        {
          ...gone,
          if (next != null && channel.rowKeys == null)
            for (final k in keysOf(asKeyed(half.scalar)))
              if (!kept.contains(rationalSeconds(k.time)))
                rationalSeconds(k.time),
        },
        flatten: channel.rowKeys == null && next is BridgeScalar_Static,
      );
      if (without != null) edits[half] = without;
    }
  }
  return commitChannelEdits(edits);
}

/// Every selected key's frame, across every channel — what the block tools
/// measure before they move anything.
///
/// The span a Reverse mirrors within is the *selection's*, not each channel's:
/// three rows selected together are one block, and mirroring each row inside
/// its own extent would slide the rows apart rather than turn the block round.
List<double> selectedKeyFrames({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required double fps,
}) {
  final out = <double>[];
  for (final channel in channels) {
    final keys = channel.keys;
    for (var i = 0; i < keys.length; i++) {
      if (selectedKeys.contains('${channel.id}#$i')) {
        out.add(laneKeyFrame(keys[i], fps, channel.on));
      }
    }
  }
  return out;
}

/// Give every selected key a new time, [frameOf] deciding where each one goes
/// from where it is and which channel it is on.
///
/// The shared body of Reverse and of the Ease popover's Stagger. Each channel's
/// list is rebuilt whole and **re-sorted**, because a move can change the order
/// keys come in — that is the point of a reverse — and the engine refuses a
/// curve whose times do not strictly ascend. A channel whose result would put
/// two keys on the same time is left alone rather than written wrong, and a
/// channel is written only if something on it actually moved.
///
/// [swapSides] mirrors each moved key's in and out interpolation as well as its
/// time. Reverse wants it: a key that eased slowly *out* of itself is, played
/// backwards, a key that eases slowly *into* itself, and a reverse that left the
/// sides alone would turn the times round while leaving the motion's shape
/// pointing the way it was. Stagger does not: a stagger is a shift, and a shift
/// changes nothing about how the movement runs.
bool moveSelectedKeys({
  PropertyChanges? changes,
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required double fps,
  required int fpsNum,
  required int fpsDen,
  required double Function(GraphChannel channel, double frame) frameOf,
  bool swapSides = false,
  bool preserveOrder = false,
  bool overwrite = false,
}) {
  final mates = rowMatesOf(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  final refused = <String>{};
  for (final channel in channels) {
    var (:keys, picked: _, :moving) =
        keysToMove(channel, selectedKeys, mates);
    BridgeRational landing(double frame) =>
        timeOfSubframe(frame, fpsNum, fpsDen, channel.on);
    if (overwrite) {
      final taken = {
        for (final i in moving)
          rationalSeconds(landing(
              frameOf(channel, laneKeyFrame(keys[i], fps, channel.on)))),
      };
      final kept = [
        for (final (i, key) in keys.indexed)
          if (moving.contains(i) || !taken.contains(rationalSeconds(key.time)))
            i,
      ];
      moving = {
        for (final (at, i) in kept.indexed)
          if (moving.contains(i)) at,
      };
      keys = [for (final i in kept) keys[i]];
    }
    var touched = false;
    final moved = <double>{};
    final next = <BridgeKeyframe>[];
    for (var i = 0; i < keys.length; i++) {
      if (!moving.contains(i)) {
        next.add(keys[i]);
        continue;
      }
      final was = laneKeyFrame(keys[i], fps, channel.on);
      final now = frameOf(channel, was);
      if (now == was && !swapSides) {
        next.add(keys[i]);
        continue;
      }
      touched = true;
      moved.add(rationalSeconds(keys[i].time));
      final (into, out) = swapSides
          ? turnedSides(keys[i], moving.contains(i - 1) ? keys[i - 1] : null,
              moving.contains(i + 1) ? keys[i + 1] : null,
              retime: channel.retime || channel.groupRetime != null)
          : (keys[i].interpIn, keys[i].interpOut);
      next.add(BridgeKeyframe(
        time: landing(now),
        value: keys[i].value,
        interpIn: into,
        interpOut: out,
      ));
    }
    if (!touched) continue;
    final placed = [...next];
    if (!preserveOrder) {
      next.sort((a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
    }
    // Two keys landing on one time is a curve the engine must refuse, so the
    // channel keeps what it had rather than being written into a state that
    // cannot be saved.
    var clash = false;
    for (var i = 1; i < next.length; i++) {
      if (rationalSeconds(next[i].time) <= rationalSeconds(next[i - 1].time)) {
        if (preserveOrder) return false;
        clash = true;
        break;
      }
    }
    if (clash) {
      if (channel.rowKeys != null) refused.add(channel.path);
      continue;
    }
    edits[channel] = BridgeScalar.keyframed(next);
    BridgeKeyframe? movedKey(List<BridgeKeyframe> all, int i) =>
        i >= 0 && i < all.length && moved.contains(rationalSeconds(all[i].time))
            ? all[i]
            : null;
    BridgeScalar turned(BridgeScalar scalar) => !swapSides
        ? scalar
        : switch (scalar) {
            BridgeScalar_Keyframed(field0: final all) =>
              BridgeScalar.keyframed([
                for (final (i, k) in all.indexed)
                  if (movedKey(all, i) == null)
                    k
                  else if (turnedSides(
                          k, movedKey(all, i - 1), movedKey(all, i + 1))
                      case (final into, final out))
                    BridgeKeyframe(
                        time: k.time,
                        value: k.value,
                        interpIn: into,
                        interpOut: out),
              ]),
            _ => scalar,
          };
    edits.addAll(linkedHalvesFollowing(channel, keys, placed, turned: turned));
  }
  edits.removeWhere((channel, _) => refused.contains(channel.path));
  return edits.isNotEmpty && commitChannelEdits(edits,changes:changes);
}

/// Reverse the selection in time: the block plays backwards where it stands
/// (the Keys mode bottom bar).
///
/// Each key's new time is its old one reflected through the middle of the
/// block, so the earliest becomes the latest and the whole run stays exactly
/// where it was, or turns about [about] and lands no earlier than the first
/// frame. **The value travels with its key**, and each key's two eases swap,
/// because the side that was leaving is now the side arriving.
///
/// Wrap the call in [asOneUndoStep]: a selection spanning two layers is two
/// writes, and Reverse is one press.
void reverseSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required double fps,
  required int fpsNum,
  required int fpsDen,
  double? about,
  bool overwrite = false,
}) {
  final frames = selectedKeyFrames(
      channels: channels, selectedKeys: selectedKeys, fps: fps);
  if (frames.length < 2) return;
  var lo = frames.first;
  var hi = frames.first;
  for (final f in frames) {
    if (f < lo) lo = f;
    if (f > hi) hi = f;
  }
  final sum = about == null ? lo + hi : math.max(2 * about, hi);
  moveSelectedKeys(
    channels: channels,
    selectedKeys: selectedKeys,
    fps: fps,
    fpsNum: fpsNum,
    fpsDen: fpsDen,
    swapSides: true,
    overwrite: overwrite,
    frameOf: (_, frame) => sum - frame,
  );
}

/// Fan the selection out in time: each row's keys pushed [step] frames further
/// than the row before it, so a run of properties arrives one after another
/// rather than together (the Ease popover's Stagger).
///
/// [order] is the list of property paths, top to bottom as the outline lists
/// them — a channel's rank is where its own path sits in it, so the two axes of
/// one Position stagger *together*, which is what makes them still one row.
void staggerSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required List<String> order,
  required double step,
  required StaggerOrder direction,
  required double fps,
  required int fpsNum,
  required int fpsDen,
}) {
  if (step == 0 || order.length < 2) return;
  moveSelectedKeys(
    channels: channels,
    selectedKeys: selectedKeys,
    fps: fps,
    fpsNum: fpsNum,
    fpsDen: fpsDen,
    frameOf: (channel, frame) {
      final rank = order.indexOf(channel.path);
      if (rank < 0) return frame;
      return staggeredFrame(frame,
          rank: rank, rows: order.length, step: step, order: direction);
    },
  );
}

/// Stamp one normalised [curve] onto every **span** the selection covers — the
/// easing editor's Apply.
///
/// A shape describes the travel *between* two keys, so the unit of work here is
/// a span rather than a key: a span takes the curve when both of its ends are
/// selected. Selecting a run of keys therefore eases the whole run, and
/// selecting a lone key does nothing, having named no travel.
///
/// Each span converts the shape separately, against its own chord slope
/// ([EasingCurve.sidesFor]) — the same drawn ease over a 400-pixel move and a
/// 40-pixel one stores different speeds, and must, or only one of them would
/// look like the shape that was drawn. A key in the middle of a run takes its
/// in-side from the span behind it and its out-side from the span ahead.
void applyEasingToSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required EasingCurve curve,
  EaseSides sides = EaseSides.both,
}) {
  final held = withoutFilledKeys(channels, selectedKeys);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final halves = linkedHalvesOf(channel);
    final all = _pickedTimes(channel.id, channel.keys, selectedKeys);
    final own = _pickedTimes(channel.id, channel.keys, held);
    final stored = {
      for (final k in channel.storedKeys) rationalSeconds(k.time)
    };
    final keys = halves.isEmpty && stored.containsAll(own)
        ? channel.storedKeys
        : channel.keys;
    final skipped = [
      for (final k in channel.keys)
        if (!all.contains(rationalSeconds(k.time))) rationalSeconds(k.time),
    ];
    bool chosen(int i) {
      final from = rationalSeconds(keys[i].time);
      final to = rationalSeconds(keys[i + 1].time);
      return own.contains(from) &&
          own.contains(to) &&
          !skipped.any((t) => t > from && t < to);
    }

    final next = _easedSpans(keys, chosen, curve, sides);
    if (next != null) edits[channel] = BridgeScalar.keyframed(next);
    final picked = {
      ...own,
      for (final half in halves)
        ..._pickedTimes(half.id, keysOf(asKeyed(half.scalar)), selectedKeys),
    };
    for (final half in halves) {
      final keys = keysOf(halfOnRow(channel, half));
      bool halfChosen(int i) =>
          picked.contains(rationalSeconds(keys[i].time)) &&
          picked.contains(rationalSeconds(keys[i + 1].time));
      final eased = _easedSpans(keys, halfChosen, curve, sides);
      if (eased != null) edits[half] = BridgeScalar.keyframed(eased);
    }
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}

List<BridgeKeyframe>? _easedSpans(List<BridgeKeyframe> keys,
    bool Function(int i) chosen, EasingCurve curve, EaseSides sides) {
  final next = [...keys];
  var touched = false;
  for (var i = 0; i + 1 < keys.length; i++) {
    if (!chosen(i)) continue;
    final t1 = rationalSeconds(keys[i].time);
    final t2 = rationalSeconds(keys[i + 1].time);
    final dt = t2 - t1;
    // Two keys on the same frame have no travel to shape, and dividing by
    // that gap is how a curve becomes infinities. Leave the pair alone.
    if (dt <= 0) continue;
    final eased = curve.sidesFor((keys[i + 1].value - keys[i].value) / dt);
    next[i] = BridgeKeyframe(
      time: next[i].time,
      value: next[i].value,
      interpIn: next[i].interpIn,
      interpOut: sides == EaseSides.into ? next[i].interpOut : eased.out,
    );
    next[i + 1] = BridgeKeyframe(
      time: next[i + 1].time,
      value: next[i + 1].value,
      interpIn: sides == EaseSides.outOf ||
              eased.out is BridgeSideInterp_Dynamic
          ? next[i + 1].interpIn
          : eased.inTo,
      interpOut: next[i + 1].interpOut,
    );
    touched = true;
  }
  return touched ? next : null;
}

void carryPicks(Set<String> picks, Map<String, List<BridgeKeyframe>> was,
    Map<String, List<BridgeKeyframe>> now) {
  final kept = <String>{};
  for (final id in picks) {
    final hash = id.lastIndexOf('#');
    final before = was[id.substring(0, hash)];
    final after = now[id.substring(0, hash)];
    final i = int.parse(id.substring(hash + 1));
    if (before == null || after == null || before.length == after.length) {
      kept.add(id);
    } else if (i < before.length) {
      final at = after.indexWhere((k) => k.time == before[i].time);
      if (at >= 0) kept.add('${id.substring(0, hash)}#$at');
    }
  }
  picks
    ..clear()
    ..addAll(kept);
}
