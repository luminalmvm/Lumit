
import 'package:lumit_flutter/src/rust/api/composition.dart';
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
import 'retime_commands.dart' show previewRetimeCurve;
import '../src/rust/api/cut/selection.dart';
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
/// release will write. An expression on either side is left alone.
Map<GraphChannel, BridgeScalar> withLinkedPartners(
    Map<GraphChannel, BridgeScalar> edits) {
  final out = Map.of(edits);
  edits.forEach((channel, next) {
    if (channel.linkedParam case final half?) {
      BridgeScalar? was;
      for (final v in channel.effect?.values ?? const <BridgeParamValue>[]) {
        if (v.id == half.id && v.value is BridgeEffectValue_Float) {
          was = (v.value as BridgeEffectValue_Float).field0;
        }
      }
      if (was == null ||
          asKeyed(channel.scalar) is BridgeScalar_Expression ||
          asKeyed(was) is BridgeScalar_Expression ||
          next is BridgeScalar_Expression) {
        return;
      }
      if (channel.clip case final clip?) was = clipCurveClock(was, channel.entry, clip);
      out[GraphChannel(
        scope: channel.scope,
        path: channel.path,
        id: '${channel.id}@${half.id}',
        label: channel.label,
        colourIndex: channel.colourIndex,
        scalar: was,
        entry: channel.entry,
        clip: channel.clip,
        effect: channel.effect,
        param: half,
      )] = linkedPartnerScalar(asKeyed(channel.scalar), asKeyed(was), next);
      return;
    }
    final partner = channel.linkedPartner;
    if (partner == null) return;
    final was = read(channel.entry.info.transform, partner);
    if (asKeyed(channel.scalar) is BridgeScalar_Expression ||
        asKeyed(was) is BridgeScalar_Expression ||
        next is BridgeScalar_Expression) {
      return;
    }
    out[GraphChannel(
      scope: channel.scope,
      path: channel.path,
      id: '${channel.path}@${partner.name}',
      label: channel.label,
      colourIndex: channel.colourIndex,
      scalar: was,
      entry: channel.entry,
      prop: partner,
    )] = linkedPartnerScalar(asKeyed(channel.scalar), asKeyed(was), next);
  });
  return out;
}

/// The curve a linked partner takes when its lead is written [next]: the same
/// keys and eases, every value at the ratio the pair held.
///
/// The ratio is read where the lead was furthest from nought, since a key at
/// nought (a scale growing from nothing) has no ratio in it. A lead at nought
/// everywhere has none to hold, so the partner simply matches it, as the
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
  return scaledScalar(next, x == 0 ? 1 : evaluateScalar(partner, t) / x);
}

/// Commit new scalars for a set of channels in the fewest ops: one
/// `setTransforms` batch per layer for its transform channels (one undo step),
/// one staged `setEffects` per layer for its effect channels. A linked lead's
/// partner is written in the same batch ([withLinkedPartners]).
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

/// [replace] writes each edit over an expression rather than under it, and to
/// its own row alone: the expression editor's, whose keys or number take the
/// expression off.
bool commitChannelEdits(Map<GraphChannel, BridgeScalar> edits,
    {bool replace = false, PropertyChanges? changes, bool sourceKeys = false}) {
  if (edits.isEmpty) return false;
  final first = edits.keys.first;
  final scope = first.scope ?? first.artwork?.target.scope;
  if (changes == null) {
    return PropertyChanges.run(
        first.entry.layer,
        (draft) => commitChannelEdits(edits,
            replace: replace, changes: draft, sourceKeys: sourceKeys),
        scope: scope);
  }
  final ordinary = <GraphChannel, BridgeScalar>{};
  final timing = <BridgeClipCurve>[];
  final artwork = <ArtworkEditTarget, Map<GraphChannel, BridgeScalar>>{};
  for (final MapEntry(key: channel, value: scalar) in edits.entries) {
    if (channel.artwork case (target: final target, source: final source)) {
      (artwork[target] ??= {})[source] =
          sourceKeys ? scalar : target.onSourceClock(scalar, source.scalar);
    } else if (channel.retime && channel.clip != null) {
      timing.add(localCurve(
          (entry: channel.entry, clip: channel.clip!),
          replace ? scalar : keptUnderExpression(channel.scalar, scalar)));
    } else {
      ordinary[channel] = scalar;
    }
  }
  if (timing.isNotEmpty &&
      (scope == null || !scope.stageCurves(changes.draft, timing))) {
    return false;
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

void _commitChannelEdits(Map<GraphChannel, BridgeScalar> edits,
    {required bool replace,
    required PropertyChanges changes,
    LayerReference? artworkLayer,
    ArtworkEditTarget? target}) {
  UuidValue member(UuidValue id) =>
      target == null ? id : target.member(artworkLayer!, id);
  final transforms = <String,
      (LayerReference, List<BridgeTransformProp>, List<BridgeScalar>)>{};
  final effects =
      <String, (LayerReference, Map<String, Map<String, BridgeScalar>>)>{};
  final clipEffects = <(LayerReference, UuidValue), Map<String, Map<String, BridgeScalar>>>{};
  // A shape layer's contents are written whole, so every item's numbers on
  // one layer go in the one write.
  final shapes = <String,
      (LayerReference, List<(String, ShapeValue, int, BridgeScalar)>)>{};
  (replace ? edits : withLinkedPartners(edits)).forEach((channel, edited) {
    final next =
        replace ? edited : keptUnderExpression(channel.scalar, edited);
    final writer = artworkLayer ?? changes.bind(channel.entry.layer);
    final layerId = writer.internallayerId.toString();
    if (channel.prop != null) {
      final slot = transforms[layerId] ??= (writer, [], []);
      slot.$2.add(channel.prop!);
      slot.$3.add(next);
    } else if (channel.retime) {
      writer.setRetimeProperty(value: next);
    } else if (channel.property case final row?) {
      if (!writeRowScalar(writer, row, next, ids: target?.idsFor(writer) ?? const {})) {
        PropertyChanges.refuse();
      }
    } else if (channel.effect != null && channel.param != null) {
      final clip = channel.clip;
      final byEffect = clip != null
          ? (clipEffects[(writer, clip.id)] ??= {})
          : (effects[layerId] ??= (writer, {})).$2;
      final id = channel.effect!.id;
      (byEffect[member(id).toString()] ??= {})[channel.component < 0
          ? channel.param!.id
          : '${channel.param!.id}#${channel.component}'] = next;
    } else if (channel.animatorValue case final value?) {
      // One number of one animator, written through the whole document —
      // which is the op, so two curves on one animator are two writes
      // and two undo steps, exactly as two on one mask are.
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
      final current = writer.getMasks().where((candidate) =>
          candidate.id == id).firstOrNull ?? PropertyChanges.refuse();
      writer.setMask(
        mask:
            maskWithScalar(current, channel.maskValue!, next, channel.maskVertex),
        at: null,
      );
    }
  });
  for (final (layer, props, values) in transforms.values) {
    layer.setTransforms(props: props, values: values);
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
  for (final (layer, pending) in effects.values) {
    for (final stack in [
      layer.getEffects,
      layer.getStyles,
      layer.getMaterials,
      () => graphInputsOf(layer),
      layer.getGraphDrivers,
      layer.getModelRows,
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

/// Show the edits a gesture is *about* to make, without making them: the same
/// scalars [commitChannelEdits] writes on release, rendered through the
/// engine's patched clone.
///
/// **Why this exists.** A drag is one op on release, so between the
/// first move and the mouse-up the document still holds the old curve and the
/// Viewer still shows it. On a transform or an effect that is merely awkward;
/// on a **Retime** it is the whole edit — you are choosing which frame of the
/// source to land on, by eye, against a picture that will not move until you
/// let go. Every other live drag in the editor already previews (transform
/// rows, effect rows, paint, masks, clip envelopes); the graph is where curves
/// are actually shaped, and it was the one place that did not.
///
/// **One layer, one kind, per gesture.** A preview request patches a single
/// layer's single state (see `RenderCompRequestWithPreview`), so this previews
/// the grabbed channel's layer and the channels that patch the same way; a
/// selection spanning several layers or a transform *and* an effect at once
/// shows the rest on release, as it always did. That is what a gesture is in
/// practice: one property of one layer.
void previewChannelEdits({
  required CompositionReference comp,
  required Map<GraphChannel, BridgeScalar> edits,
  required int frame,
  required double scale,
}) {
  if (edits.isEmpty) return;
  if (edits.keys.first.artwork case (target: final target, source: _)) {
    if (target.shared) return;
    previewChannelEdits(
      comp: comp,
      edits: {
        for (final MapEntry(key: channel, value: scalar) in edits.entries)
          if (channel.artwork case (target: final owner, source: final native)
              when owner == target)
            native: target.onSourceClock(scalar,native.scalar),
      },
      frame: frame,
      scale: scale,
    );
    return;
  }
  final all = withLinkedPartners(edits);
  final lead = all.keys.first;
  final layer = lead.entry.layer;
  final layerId = layer.internallayerId.toString();
  bool sameLayer(GraphChannel c) =>
      c.entry.layer.internallayerId.toString() == layerId;
  final bigFrame = frame;

  if (lead.retime) {
    previewRetimeCurve(comp, layer, all[lead]!, frame: frame, scale: scale,
        placement: lead.clip == null ? null : (entry: lead.entry, clip: lead.clip!));
    return;
  }

  if (lead.prop != null) {
    var transform = layer.getTransform();
    all.forEach((channel, next) {
      if (!sameLayer(channel) || channel.prop == null) return;
      transform = writeScalar(transform, channel.prop!, next);
    });
    comp.renderFrameWithTransformPreview(
      frame: bigFrame,
      scale: scale,
      layer: layer,
      transform: transform,
    );
    return;
  }

  if (lead.effect == null || lead.param == null) return;
  final drivers = layer.getGraphDrivers();
  final driver =
      drivers.any((d) => d.id().toString() == lead.effect!.id.toString());
  final clip = lead.clip;
  final staged = clip != null ? layer.getClipEffects(clip: clip.id, onCompClock: true) : driver ? drivers : layer.getEffects();
  for (final instance in staged) {
    all.forEach((channel, next) {
      if (!sameLayer(channel) ||
          channel.effect == null ||
          channel.param == null) {
        return;
      }
      if (channel.effect!.id.toString() != instance.id().toString()) return;
      setChannelValue(
          instance,
          channel.component < 0
              ? channel.param!.id
              : '${channel.param!.id}#${channel.component}',
          next);
    });
  }
  if (driver) {
    comp.renderFrameWithDriverPreview(
      frame: bigFrame,
      scale: scale,
      layer: layer,
      drivers: staged,
    );
    return;
  }
  comp.renderFrameWithPreview(
    frame: bigFrame,
    scale: scale,
    layer: layer,
    effects: staged,
  );
}

/// One side of `keys[index]` as a bezier reaching [percent] of its span, at
/// the speed the side already reads.
///
/// The tangent handle's own commit, reached by typing instead of by dragging
/// — the graph's Key readout row writes influence with it, and so does the
/// numeric-entry popover (§3.3, §6.2). A side that was linear becomes a
/// bezier that looks exactly as it did, which is the only way to give a
/// straight side a reach at all.
BridgeSideInterp sideWithInfluence(
        List<BridgeKeyframe> keys, int index, bool isOut, double percent) =>
    BridgeSideInterp.bezier(BridgeBezierSide(
      speed: sideSpeedAtKey(keys, index, isOut: isOut),
      influence:
          (percent / 100).clamp(minTangentReach, maxInfluence).toDouble(),
    ));

void applyInterpToSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required BridgeSideInterp side,
  bool inSide = true,
  bool outSide = true,
}) {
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
  return i > 0 &&
      i + 1 < keys.length &&
      eased(keys[i].interpIn) &&
      eased(keys[i].interpOut) &&
      (sideSpeedAtKey(keys, i, isOut: false) -
                  sideSpeedAtKey(keys, i, isOut: true))
              .abs() >=
          1e-9;
}

/// The key at [i] with its split handles joined: one speed on both sides, the
/// mean of the two, each side keeping its influence.
BridgeKeyframe keyWithHandlesJoined(List<BridgeKeyframe> keys, int i) {
  final key = keys[i];
  final speed = (sideSpeedAtKey(keys, i, isOut: false) +
          sideSpeedAtKey(keys, i, isOut: true)) /
      2;
  return BridgeKeyframe(
    time: key.time,
    value: key.value,
    interpIn: BridgeSideInterp.bezier(BridgeBezierSide(
        speed: speed, influence: sideInfluence(key.interpIn))),
    interpOut: BridgeSideInterp.bezier(BridgeBezierSide(
        speed: speed, influence: sideInfluence(key.interpOut))),
  );
}

void joinHandlesOnSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
}) {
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
      next[i] = keyWithHandlesJoined(keys, i);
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
}) {
  final time = timeOfSubframe(frame, fpsNum, fpsDen);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    if (channel.isPath) continue;
    final native = channel.artwork?.source ?? channel;
    final keys = native.keys;
    if (keys.isEmpty && !(animateStatic && native.isStatic)) continue;
    if (channel.keys.any((k) => keyFrame(k, fps).round() == frame.round())) {
      continue;
    }
    final at = channel.artwork?.target.clock.sourceTime(time) ?? time;
    if (keys.any((k) => k.time == at)) continue;
    edits[channel] = BridgeScalar.keyframed(native.isStatic
        ? [keyframeAmong(keys, at, native.staticValue)]
        : keysWithKeyOnCurve(keys, at));
  }
  return commitChannelEdits(edits, sourceKeys: true);
}

/// Remove every key in [selectedKeys] from [channels] — the graph's Delete and
/// the lane key menu's *Delete key* are the same removal.
///
/// The last key of a curve leaves a static value holding what it held: a
/// property that has lost its animation still has to read something.
///
/// Returns whether anything was written.
bool deleteKeysFromChannels({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
}) {
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    final rest = <BridgeKeyframe>[];
    var removed = false;
    double? lastRemoved;
    for (var i = 0; i < keys.length; i++) {
      if (selectedKeys.contains('${channel.id}#$i')) {
        removed = true;
        lastRemoved = keys[i].value;
      } else {
        rest.add(keys[i]);
      }
    }
    if (!removed) continue;
    edits[channel] = rest.isEmpty
        ? BridgeScalar.static_(lastRemoved ?? 0)
        : BridgeScalar.keyframed(rest);
  }
  if (edits.isEmpty) return false;
  commitChannelEdits(edits);
  return true;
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
        out.add(keyFrame(keys[i], fps));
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
}) {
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
      final was = keyFrame(keys[i], fps);
      final now = frameOf(channel, was);
      if (now == was && !swapSides) {
        next.add(keys[i]);
        continue;
      }
      touched = true;
      next.add(BridgeKeyframe(
        time: timeOfSubframe(now, fpsNum, fpsDen),
        value: keys[i].value,
        interpIn: swapSides ? turnedSide(keys[i].interpOut) : keys[i].interpIn,
        interpOut: swapSides ? turnedSide(keys[i].interpIn) : keys[i].interpOut,
      ));
    }
    if (!touched) continue;
    if (!preserveOrder) {
      next.sort(
          (a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
    }
    for (var i = 1; i < next.length; i++) {
      if (rationalSeconds(next[i].time) <= rationalSeconds(next[i - 1].time)) {
        return false;
      }
    }
    edits[channel] = BridgeScalar.keyframed(next);
  }
  return commitChannelEdits(edits, changes: changes);
}

/// Reverse the selection in time: the block plays backwards where it stands
/// (the Keys mode bottom bar).
///
/// Each key's new time is its old one reflected through the middle of the
/// block, so the earliest becomes the latest and the whole run stays exactly
/// where it was on the Timeline. **The value travels with its key** — this
/// re-times keys, it does not shuffle values under fixed times — and each key's
/// two eases swap, because the side that was leaving is now the side arriving.
///
/// Wrap the call in [asOneUndoStep]: a selection spanning two layers is two
/// writes, and Reverse is one press.
void reverseSelection({
  required List<GraphChannel> channels,
  required Set<String> selectedKeys,
  required double fps,
  required int fpsNum,
  required int fpsDen,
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
  final sum = lo + hi;
  moveSelectedKeys(
    channels: channels,
    selectedKeys: selectedKeys,
    fps: fps,
    fpsNum: fpsNum,
    fpsDen: fpsDen,
    swapSides: true,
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
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    final next = [...keys];
    var touched = false;
    for (var i = 0; i + 1 < keys.length; i++) {
      if (!selectedKeys.contains('${channel.id}#$i') ||
          !selectedKeys.contains('${channel.id}#${i + 1}')) {
        continue;
      }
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
    if (touched) edits[channel] = BridgeScalar.keyframed(next);
  }
  if (edits.isNotEmpty) commitChannelEdits(edits);
}
