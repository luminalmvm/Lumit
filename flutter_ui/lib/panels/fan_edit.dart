import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeTransformProp;
import 'package:lumit_flutter/src/rust/api/project.dart';

import '../state/comp_time.dart';
import '../state/effect_target.dart' show ReactionParts;
import '../state/staged_edit.dart';
import '../state/ui_state.dart' show LumitUiState;
import '../widgets/controls/value_field.dart' show ValueScrub, shareKeysHeld;
import 'animation_lanes.dart';
import 'effect_param_row_frb.dart' show EffectStackEditor;
import 'graph_channels.dart';
import 'graph_edits.dart';
import 'graph_maths.dart' show keysWithKeyOnCurve;
import 'graph_panel.dart' show drivenParamsOf;
import 'keyframe_controls_frb.dart';
import 'layer_fold_frb.dart';
import 'transform_rows_frb.dart';

class FanScope extends InheritedWidget {
  final Set<String> Function(String path) layersWithKeysOn;

  const FanScope(
      {super.key, required this.layersWithKeysOn, required super.child});

  @override
  bool updateShouldNotify(FanScope old) => false;
}

typedef PicksOn = Set<int> Function(String path);

List<TransformGroup> _groupsOf(BridgeLayerEntry entry) => transformGroups(
      threeD: entry.info.switches.threeD,
      modes: entry.info.axisModes,
      kind: entry.info.kind,
      twoNode: entry.info.camera?.twoNode ?? false,
      light: entry.info.light,
      material: entry.info.material,
      ownColour: entry.info.transform.ownColour != null,
    );

String _idOf(BridgeLayerEntry entry) => '${entry.layer.internallayerId}';
List<String> samePropertyOn(
    BridgeLayerEntry from, String path, BridgeLayerEntry to) {
  final here = _idOf(from), there = _idOf(to);
  if (!isUnderPath(here, path)) return const [];
  final rest = path.substring(here.length + 1);
  final parts = rest.split('/');
  switch (parts) {
    case ['transform', _]:
      final group = _groupsOf(from)
          .where((g) => transformGroupPath(here, g) == path)
          .firstOrNull;
      if (group == null) return const [];
      final props = {for (final axis in group.axes) axis.prop};
      return [
        for (final g in _groupsOf(to))
          if (g.axes.any((axis) => props.contains(axis.prop)))
            transformGroupPath(there, g),
      ];
    case [final list && ('effects' || 'styles'), final id, final param]:
      final styles = list == 'styles';
      List<BridgeEffectInstanceInfo> shown(BridgeLayerEntry entry) {
        if (styles) return entry.info.styles;
        final parts = entry.info.reactions.parts;
        return [
          for (final fx in entry.info.effects)
            if (!parts.contains(fx.id)) fx,
        ];
      }

      final mine = shown(from);
      final at = mine.indexWhere((fx) => '${fx.id}' == id);
      if (at < 0) return const [];
      final name = mine[at].name;
      final nth = mine.take(at).where((fx) => fx.name == name).length;
      final match = shown(to)
          .where((fx) => fx.name == name)
          .elementAtOrNull(nth);
      if (match == null) return const [];
      return [
        '${styles ? stylePath(there, '${match.id}') : effectPath(there, '${match.id}')}/$param'
      ];
    case ['audio', 'volume' || 'pan'] || ['animators', _, ...]:
      return ['$there/$rest'];
    default:
      return const [];
  }
}

Set<String> _changedRows(BridgeLayerEntry was, BridgeLayerEntry now) {
  final id = _idOf(now);
  final out = <String>{};
  if (was.info.transform != now.info.transform) {
    for (final group in _groupsOf(now)) {
      if (group.axes.any((axis) =>
          read(was.info.transform, axis.prop) !=
          read(now.info.transform, axis.prop))) {
        out.add(transformGroupPath(id, group));
      }
    }
  }
  void effects(List<BridgeEffectInstanceInfo> before,
      List<BridgeEffectInstanceInfo> after, String Function(String) head) {
    for (final fx in after) {
      final old = before.where((e) => e.id == fx.id).firstOrNull;
      if (old == null || old.values == fx.values) continue;
      final held = {for (final v in old.values) v.id: v.value};
      for (final v in fx.values) {
        if (held[v.id] != v.value) out.add('${head('${fx.id}')}/${v.id}');
      }
    }
  }

  effects(was.info.effects, now.info.effects, (fx) => effectPath(id, fx));
  effects(was.info.styles, now.info.styles, (fx) => stylePath(id, fx));
  if (was.info.volumeDb != now.info.volumeDb) out.add('${audioPath(id)}/volume');
  if (was.info.pan != now.info.pan) out.add('${audioPath(id)}/pan');
  return out;
}

bool _sameRole(GraphChannel a, GraphChannel b) =>
    a.prop == b.prop &&
    a.param?.id == b.param?.id &&
    a.component == b.component &&
    a.animatorValue == b.animatorValue &&
    a.property.runtimeType == b.property.runtimeType;

double _held(GraphChannel channel, double value) {
  if (channel.prop case final prop?) {
    for (final group in _groupsOf(channel.entry)) {
      for (final axis in group.axes) {
        if (axis.prop == prop) return value.clamp(axis.min, axis.max);
      }
    }
  }
  return channel.clampToBounds(value);
}

BridgeScalar _curveOf(GraphChannel channel) =>
    (channel.unfilled ?? channel.scalar).baseCurve;
BridgeScalar? followedScalar({
  required GraphChannel was,
  required GraphChannel now,
  required GraphChannel other,
  required int frame,
  required bool typed,
  bool typedSame = false,
  double share = 1,
  Set<int> pickedHere = const {},
  Set<int> pickedThere = const {},
}) {
  final before = _curveOf(was), after = _curveOf(now), theirs = _curveOf(other);
  if ([before, after, theirs].any((s) => s is BridgeScalar_Expression)) {
    return null;
  }
  double at(GraphChannel channel, BridgeScalar scalar) =>
      sampledScalar(scalar, timeOfFrame(channel.on, frame));
  final keysBefore = keysOfScalar(before) ?? const [];
  final keysAfter = keysOfScalar(after) ?? const [];
  final keysThere = keysOfScalar(theirs) ?? const [];
  final value = at(now, after);
  final by = value - at(was, before);
  final held = at(other, theirs);
  final moved = by != 0 || typedSame;
  double next(double from) =>
      _held(other, typed ? value : from + by * share);

  if (keysBefore.isNotEmpty && keysAfter.isEmpty) {
    if (typed) return BridgeScalar.static_(_held(other, value));
    return keysThere.isEmpty ? null : BridgeScalar.static_(held);
  }
  if (keysBefore.isEmpty && keysAfter.isNotEmpty && keysThere.isEmpty) {
    return withKeys(
        theirs,
        [
          BridgeKeyframe(
            time: other.on.timeOfFrame(frame: frame),
            value: moved ? next(held) : held,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          )
        ],
        held);
  }
  final onBefore = keysOnFrame(was.on, keysBefore, frame);
  final onAfter = keysOnFrame(now.on, keysAfter, frame);
  final onThere = keysOnFrame(other.on, keysThere, frame);
  if (onBefore.isNotEmpty && onAfter.isEmpty) {
    if (onThere.isEmpty) return null;
    return withKeys(theirs, [
      for (final (i, key) in keysThere.indexed)
        if (!onThere.contains(i)) key,
    ], held);
  }
  if (!moved) {
    return onBefore.isEmpty &&
            onAfter.isNotEmpty &&
            keysBefore.isNotEmpty &&
            keysThere.isNotEmpty &&
            onThere.isEmpty
        ? withKeys(
            theirs,
            keysWithKeyOnCurve(keysThere, other.on.timeOfFrame(frame: frame)),
            held)
        : null;
  }
  if (pickedThere.isNotEmpty && onBefore.any(pickedHere.contains)) {
    return withKeys(theirs, [
      for (final (i, key) in keysThere.indexed)
        pickedThere.contains(i)
            ? BridgeKeyframe(
                time: key.time,
                value: next(key.value),
                interpIn: key.interpIn,
                interpOut: key.interpOut)
            : key,
    ], held);
  }
  return scalarWithValueAt(theirs, next(held), other.on, frame);
}

class _Gesture {
  final Object? scrub;
  final Map<String, BridgeLayerEntry> start;
  final Map<String, Set<int>> picks = {};
  final Map<String, Set<String>> _wires = {};
  bool reached = false;
  _Gesture(this.scrub, this.start);

  bool wired(String id, String row) =>
      start[id]!.info.wired &&
      (_wires[id] ??= {
        for (final MapEntry(:key, :value)
            in drivenParamsOf(start[id]!.layer).entries)
          if (!value.adds) '${effectsPath(id)}/$key',
      })
          .contains(row);
}

List<GraphChannel> _withPartners(List<GraphChannel> channels) => [
      for (final channel in channels) ...[
        channel,
        if (linkedPartnerOf(channel) case final partner?) partner,
      ],
    ];

void _copyValue(BridgeLayerEntry from, BridgeLayerEntry to, String row,
    BridgeEffectValue value) {
  if (value is BridgeEffectValue_Clip || value is BridgeEffectValue_MaskPath) {
    return;
  }
  if (value case BridgeEffectValue_Layer(:final field0)) {
    final own = to.layer.internallayerId;
    if (field0 == own) return;
    if (field0 == from.layer.internallayerId) {
      value = BridgeEffectValue.layer(own);
    }
  }
  final [_, list, id, param] = row.split('/');
  final stack =
      list == 'styles' ? to.layer.getStyles() : to.layer.getEffects();
  for (final fx in stack) {
    if ('${fx.id()}' != id || fx.getValue(id: param) == value) continue;
    fx.setValue(id: param, value: value);
    to.layer.setEffects(effects: stack);
    return;
  }
}

BridgeEffectValue? _valueAt(BridgeLayerEntry entry, String row) {
  final parts = row.split('/');
  if (parts.length != 4) return null;
  return [...entry.info.effects, ...entry.info.styles]
      .where((fx) => '${fx.id}' == parts[2])
      .firstOrNull
      ?.values
      .where((v) => v.id == parts[3])
      .firstOrNull
      ?.value;
}

_Gesture? _gesture;

bool sharesOut(LumitUiState ui, String layerId) {
  final selected = ui.selectionInClickOrder;
  return selected.length > 1 && selected.any((id) => '$id' == layerId);
}

const _colourProps = {
  BridgeTransformProp.ownColourR,
  BridgeTransformProp.ownColourG,
  BridgeTransformProp.ownColourB,
};

bool _ofColour(GraphChannel c) =>
    c.param?.kind is BridgeParamKind_Colour && c.component < 3 ||
    _colourProps.contains(c.prop);

void fanEdit(
  LumitUiState ui,
  ProjectReference? project, {
  required String layerId,
  required bool typed,
  required void Function() edit,
  String? path,
  PicksOn? picksOn,
  Set<String> pickedLayers = const {},
}) {
  void again(void Function() staged) => fanEdit(ui, project,
      layerId: layerId,
      typed: typed,
      edit: staged,
      path: path,
      picksOn: picksOn,
      pickedLayers: pickedLayers);
  BridgeLayerEntry? entryOf(String id) =>
      ui.model.layers.where((e) => _idOf(e) == id).firstOrNull;
  final source = entryOf(layerId);
  final selected = [for (final id in ui.selectionInClickOrder) '$id'];
  final others = <String>{
    if (selected.contains(layerId)) ...selected,
    if (pickedLayers.contains(layerId)) ...pickedLayers,
  }..remove(layerId);
  if (source == null || others.isEmpty) return edit();

  final scrub = ValueScrub.current;
  var gesture = _gesture;
  if (scrub == null || gesture == null || !identical(gesture.scrub, scrub)) {
    gesture = _Gesture(scrub, {
      for (final entry in ui.model.layers)
        if (_idOf(entry) == layerId || others.contains(_idOf(entry)))
          if (!entry.info.switches.locked) _idOf(entry): entry,
    });
    _gesture = scrub == null ? null : gesture;
  }
  final start = gesture.start;
  final startOfSource = start[layerId];
  if (startOfSource == null || start.length < 2) return edit();
  Set<int> picked(String row) =>
      gesture!.picks[row] ??= picksOn?.call(row) ?? const {};
  if (path != null) picked(path);

  final staging = StagedEdit.armed;
  void whole() {
    EffectStackEditor.written = const {};
    StageFan.within(again, edit);
    final written = {
      if (!staging)
        for (final (effect, param) in EffectStackEditor.written) ...[
          '${effectPath(layerId, '$effect')}/$param',
          '${stylePath(layerId, '$effect')}/$param',
        ],
    };
    final now = staging
        ? BridgeLayerEntry(layer: source.layer, info: source.layer.stagedInfo())
        : entryOf(layerId);
    if (now == null) return;
    if (identical(now.info, source.info) && !typed) return;
    final rows = {
      ..._changedRows(startOfSource, now),
      if (path != null) path,
      if (typed) ...written,
    };
    final scope = ui.propertyScope;
    List<GraphChannel> channels(Iterable<BridgeLayerEntry> entries, List<String> paths) =>
        graphChannels(
            layers: [...entries], comp: ui.selectedComp, selected: paths, scope: scope);

    final order = [
      for (final id in selected)
        if (start.containsKey(id)) id,
    ];
    final spread = !typed &&
        shareKeysHeld() &&
        order.length > 1;
    double shareOf(String id) {
      final at = order.indexOf(id);
      return !spread || at < 0 ? 1 : at / (order.length - 1);
    }

    final edits = <GraphChannel, BridgeScalar>{};
    var copied = false;
    for (final row in rows) {
      final was = channels([startOfSource], [row]);
      final own = channels([now], [row]);
      if (was.length != own.length) continue;
      if (own.isEmpty) {
        final value = typed ? _valueAt(now, row) : null;
        if (value == null) continue;
        for (final id in start.keys) {
          final live = id == layerId ? null : entryOf(id);
          if (live == null) continue;
          for (final target in samePropertyOn(startOfSource, row, start[id]!)) {
            if (gesture!.wired(id, target)) continue;
            _copyValue(source, live, target, value);
            copied = true;
          }
        }
        continue;
      }
      final before = _withPartners(was), after = _withPartners(own);
      if (before.length != after.length) continue;
      final alone = typed &&
          (path == row || written.contains(row)) &&
          own.length == 1 &&
          _curveOf(was.single) == _curveOf(own.single);
      double shown(GraphChannel c) => sampledScalar(
          _curveOf(c), timeOfFrame(c.on, ui.playheadFrame.value));
      final recoloured = typed &&
          [
            for (final (i, c) in after.indexed)
              _ofColour(c) && shown(c) != shown(before[i])
          ].contains(true);
      final pickedHere = picked(row);
      if (shareOf(layerId) != 1) {
        for (final (i, channel) in own.indexed) {
          final next = followedScalar(
              was: was[i], now: channel, other: was[i], frame: ui.playheadFrame.value,
              typed: false, share: shareOf(layerId),
              pickedHere: pickedHere, pickedThere: pickedHere);
          if (next != null && next != _curveOf(channel)) edits[channel] = next;
        }
      }
      for (final id in start.keys) {
        if (id == layerId) continue;
        final live = entryOf(id);
        if (live == null) continue;
        for (final target in samePropertyOn(startOfSource, row, start[id]!)) {
          if (gesture!.wired(id, target)) continue;
          final theirs = channels([start[id]!], [target]);
          final current = channels([live], [target]);
          if (theirs.length != current.length) continue;
          for (final (i, other) in theirs.indexed) {
            for (final (j, channel) in after.indexed) {
              if (!_sameRole(channel, other) &&
                  (channel.prop == null ||
                      other.linkedPartner != channel.prop)) {
                continue;
              }
              final next = followedScalar(
                  was: before[j], now: channel, other: other, frame: ui.playheadFrame.value,
                  typed: typed, typedSame: alone || recoloured && _ofColour(channel), share: shareOf(id),
                  pickedHere: pickedHere, pickedThere: picked(target));
              final settled = next ??
                  (scrub != null && gesture.reached ? _curveOf(other) : null);
              if (settled == null) continue;
              if (settled != _curveOf(current[i])) edits[current[i]] = settled;
              if (next != null) break;
            }
          }
        }
      }
    }
    if (edits.isNotEmpty) {
      gesture!.reached = true;
      commitChannelEdits(withLinkedPartners(edits), replace: true);
    }
    if (staging) {
      if (scrub != null &&
          !typed &&
          rows.any((row) => row.startsWith('${transformPath(layerId)}/'))) {
        _publish(ui, now, edits);
      }
    } else if (copied || edits.isNotEmpty) {
      ui.model.refresh();
    }
  }

  staging ? whole() : asOneUndoStep(project, whole);
}

void _publish(LumitUiState ui, BridgeLayerEntry source,
    Map<GraphChannel, BridgeScalar> edits) {
  final live = {source.layer.internallayerId: source.info.transform};
  for (final MapEntry(key: channel, :value) in withLinkedPartners(edits).entries) {
    final prop = channel.prop;
    if (prop == null || channel.clip != null) continue;
    final id = channel.entry.layer.internallayerId;
    live[id] =
        writeScalar(live[id] ?? channel.entry.info.transform, prop, value);
  }
  ui.liveTransforms.value = live;
}
