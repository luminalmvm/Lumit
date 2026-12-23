import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart' show VoidCallback;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_time.dart';
import 'effect_param_row_frb.dart' show instanceParameters;
import 'graph_maths.dart' show keyframeAmong, keysWithKeyOnCurve;
import 'keyframe_controls_frb.dart';
import 'layer_fold_frb.dart' show MaskValue, asOneUndoStep, maskScalarOf, maskWithScalar;
import 'transform_rows_frb.dart';

const _typed = #mirrorTyped;

void mirrorEdit(bool typed, VoidCallback edit) =>
    runZoned(edit, zoneValues: {_typed: typed});

class LayerMirror extends LayerReference {
  LayerMirror(
    LayerReference lead, {
    required this.comp,
    required this.frame,
    required this.others,
    required this.sounds,
  }) : super(
          internalprojectId: lead.internalprojectId,
          internalcompId: lead.internalcompId,
          internallayerId: lead.internallayerId,
        );

  final CompositionReference comp;
  final int Function() frame;
  final List<BridgeLayerEntry> Function() others;
  final bool Function(BridgeLayerEntry entry) sounds;

  void _together(void Function() edit) =>
      asOneUndoStep(ProjectReference(internalid: internalprojectId), edit);

  @override
  void setTransform(
          {required BridgeTransformProp prop, required BridgeScalar value}) =>
      setTransforms(props: [prop], values: [value]);

  @override
  void setTransforms(
          {required List<BridgeTransformProp> props,
          required List<BridgeScalar> values}) =>
      _together(() {
        final was = getTransform();
        super.setTransforms(props: props, values: values);
        for (final entry in others()) {
          final next = _transforms(entry, entry.layer.getTransform(), was, {
            for (final (i, prop) in props.indexed) prop: values[i],
          });
          if (next.isEmpty) continue;
          entry.layer.setTransforms(
              props: [...next.keys], values: [...next.values]);
        }
      });

  (BridgeTransform, BridgeTransform, int, Object?)? _followedFor;
  Map<UuidValue, BridgeTransform> _followed = const {};

  Map<UuidValue, BridgeTransform> followed(BridgeTransform staged) {
    final was = getTransform();
    final asked = (was, staged, frame(), Zone.current[_typed]);
    if (asked == _followedFor) return _followed;
    _followedFor = asked;
    return _followed = _follows(was, staged);
  }

  Map<UuidValue, BridgeTransform> _follows(
      BridgeTransform was, BridgeTransform staged) {
    final moved = {
      for (final prop in BridgeTransformProp.values)
        if (read(staged, prop) != read(was, prop)) prop: read(staged, prop),
    };
    final out = <UuidValue, BridgeTransform>{};
    for (final entry in others()) {
      var held = entry.info.transform;
      _transforms(entry, held, was, moved)
          .forEach((prop, value) => held = writeScalar(held, prop, value));
      out[entry.layer.internallayerId] = held;
    }
    return out;
  }

  Map<BridgeTransformProp, BridgeScalar> _transforms(
    BridgeLayerEntry entry,
    BridgeTransform held,
    BridgeTransform was,
    Map<BridgeTransformProp, BridgeScalar> now,
  ) {
    final info = entry.info;
    final groups = transformGroups(
      threeD: info.switches.threeD,
      modes: info.axisModes,
      kind: info.kind,
      twoNode: info.camera?.twoNode ?? false,
      light: info.light,
      material: info.material,
    );
    final time = timeOfFrame(comp, frame());
    final out = <BridgeTransformProp, BridgeScalar>{};
    for (final MapEntry(key: prop, value: next) in now.entries) {
      final group = groups
          .where((g) => g.axes.any((axis) => axis.prop == prop))
          .firstOrNull;
      if (group == null || out.containsKey(prop)) continue;
      final axis = group.axes.firstWhere((axis) => axis.prop == prop);
      final own = read(held, prop);
      final to = _follow(read(was, prop), next, own,
          min: axis.min, max: axis.max, absolute: group.colour);
      if (to == null) continue;
      out[prop] = to;
      final before = _reads(own, time), after = _reads(to, time);
      if (!group.isLinked || _same(before, after)) continue;
      for (final partner in group.axes) {
        if (partner.prop == prop) continue;
        final scalar = read(held, partner.prop);
        final ratio = before == 0 ? 1.0 : _reads(scalar, time) / before;
        out[partner.prop] = _at(scalar, after * ratio) ?? scalar;
      }
    }
    return out;
  }

  @override
  void setVolumeDb({required BridgeScalar value}) => _together(() {
        final was = getVolumeDb();
        super.setVolumeDb(value: value);
        for (final entry in others().where(sounds)) {
          final to = _follow(was, value, entry.layer.getVolumeDb(),
              min: -60, max: 12);
          if (to != null) entry.layer.setVolumeDb(value: to);
        }
      });

  @override
  void setEffects(
      {required List<BridgeEffectInstance> effects,
      UuidValue? clip,
      List<String>? lightNames}) {
    void write() =>
        super.setEffects(effects: effects, clip: clip, lightNames: lightNames);
    if (clip != null || effects.isEmpty) return write();
    final first = effects.first.id();
    final stackOf = [
      (LayerReference layer) => layer.getEffects(),
      (LayerReference layer) => layer.getStyles(),
    ].where((read) => read(this).any((e) => e.id() == first)).firstOrNull;
    if (stackOf == null) return write();
    final was = {
      for (final e in stackOf(this))
        if (e.getInfo() case final info) info.id: info,
    };
    final seen = <String, int>{};
    final changes = [
      for (final e in effects)
        if (e.getInfo() case final info)
          (
            info: info,
            nth: seen[info.name] = (seen[info.name] ?? -1) + 1,
            values: _changed(was[info.id], info),
          ),
    ].where((change) => change.values.isNotEmpty).toList();
    _together(() {
      write();
      if (changes.isEmpty) return;
      for (final entry in others()) {
        final stack = stackOf(entry.layer);
        final infos = [for (final e in stack) e.getInfo()];
        var wrote = false;
        for (final (:info, :nth, :values) in changes) {
          final at = [
            for (final (i, own) in infos.indexed)
              if (own.name == info.name) i,
          ].elementAtOrNull(nth);
          if (at == null) continue;
          final rows = instanceParameters(infos[at]);
          for (final (:id, :before, :after) in values) {
            final own =
                infos[at].values.where((v) => v.id == id).firstOrNull?.value;
            final kind = rows.where((p) => p.id == id).firstOrNull?.kind;
            final to =
                own == null ? null : _followValue(before, after, own, kind);
            if (to == null) continue;
            stack[at].setValue(id: id, value: to);
            wrote = true;
          }
        }
        if (wrote) {
          entry.layer.setEffects(effects: stack, lightNames: lightNames);
        }
      }
    });
  }

  static List<
      ({
        String id,
        BridgeEffectValue before,
        BridgeEffectValue after
      })> _changed(BridgeEffectInstanceInfo? was, BridgeEffectInstanceInfo now) {
    final before = {for (final v in was?.values ?? const []) v.id: v.value};
    return [
      for (final v in now.values)
        if (before[v.id] case final BridgeEffectValue old when old != v.value)
          (id: v.id, before: old, after: v.value),
    ];
  }

  BridgeEffectValue? _followValue(BridgeEffectValue was, BridgeEffectValue now,
      BridgeEffectValue own, BridgeParamKind? kind) {
    final (min, max) = switch (kind) {
      BridgeParamKind_Float(:final hardMin, :final hardMax) => (
          hardMin,
          hardMax
        ),
      BridgeParamKind_Int(:final hardMin, :final hardMax) => (
          hardMin?.toDouble(),
          hardMax?.toDouble()
        ),
      _ => (null, null),
    };
    BridgeScalar? each(BridgeScalar a, BridgeScalar b, BridgeScalar c,
            {bool absolute = false}) =>
        _follow(a, b, c, min: min, max: max, absolute: absolute);
    switch ((was, now, own)) {
      case (
          BridgeEffectValue_Float(field0: final a),
          BridgeEffectValue_Float(field0: final b),
          BridgeEffectValue_Float(field0: final c)
        ):
        final to = each(a, b, c);
        return to == null ? null : BridgeEffectValue.float(to);
      case (
          BridgeEffectValue_Seed(field0: final a),
          BridgeEffectValue_Seed(field0: final b),
          BridgeEffectValue_Seed(field0: final c)
        ):
        final to = each(a, b, c);
        return to == null ? null : BridgeEffectValue.seed(to);
      case (
          BridgeEffectValue_Point(field0: final a),
          BridgeEffectValue_Point(field0: final b),
          BridgeEffectValue_Point(field0: final c)
        ):
        final x = each(a.x, b.x, c.x), y = each(a.y, b.y, c.y);
        return x == null && y == null
            ? null
            : BridgeEffectValue.point(BridgePoint(x: x ?? c.x, y: y ?? c.y));
      case (
          BridgeEffectValue_Colour(field0: final a),
          BridgeEffectValue_Colour(field0: final b),
          BridgeEffectValue_Colour(field0: final c)
        ):
        final to = [
          each(a.r, b.r, c.r, absolute: true),
          each(a.g, b.g, c.g, absolute: true),
          each(a.b, b.b, c.b, absolute: true),
          each(a.a, b.a, c.a, absolute: true),
        ];
        return to.every((s) => s == null)
            ? null
            : BridgeEffectValue.colour(BridgeColour(
                r: to[0] ?? c.r,
                g: to[1] ?? c.g,
                b: to[2] ?? c.b,
                a: to[3] ?? c.a));
      default:
        return null;
    }
  }

  @override
  void setMask({required BridgeMask mask, BridgeRational? at}) {
    final masks = at == null ? getMasks() : const <BridgeMask>[];
    final index = masks.indexWhere((m) => m.id == mask.id);
    if (index < 0) return super.setMask(mask: mask, at: at);
    _together(() {
      super.setMask(mask: mask);
      for (final (entry, own) in _masksAt(index)) {
        var next = own;
        void follow(MaskValue value, [int vertex = -1]) {
          final to = _follow(
            maskScalarOf(masks[index], value, vertex),
            maskScalarOf(mask, value, vertex),
            maskScalarOf(own, value, vertex),
            min: value == MaskValue.expansion ? null : 0,
            max: value == MaskValue.opacity ? 100 : null,
          );
          if (to != null) next = maskWithScalar(next, value, to, vertex);
        }

        follow(MaskValue.opacity);
        follow(MaskValue.feather);
        follow(MaskValue.expansion);
        final vertices =
            math.min(mask.vertexFeather.length, own.vertexFeather.length);
        for (var vertex = 0; vertex < vertices; vertex++) {
          follow(MaskValue.vertexFeather, vertex);
        }
        if (!identical(next, own)) entry.layer.setMask(mask: next);
      }
    });
  }

  @override
  void toggleMaskPathKey(
          {required UuidValue id, required BridgeRational time}) =>
      _together(() {
        final masks = getMasks();
        final index = masks.indexWhere((m) => m.id == id);
        super.toggleMaskPathKey(id: id, time: time);
        if (index < 0) return;
        final keys = masks[index].pathKeys;
        final keyed = _keyAt(keys, time);
        for (final (entry, own) in _masksAt(index)) {
          if (keys.isEmpty && own.pathKeys.isNotEmpty) continue;
          if (_keyAt(own.pathKeys, time) != keyed) continue;
          entry.layer.toggleMaskPathKey(id: own.id, time: time);
        }
      });

  @override
  void clearMaskPathKeys(
          {required UuidValue id, required BridgeRational time}) =>
      _together(() {
        final index = getMasks().indexWhere((m) => m.id == id);
        super.clearMaskPathKeys(id: id, time: time);
        if (index < 0) return;
        for (final (entry, own) in _masksAt(index)) {
          if (own.pathKeys.isEmpty) continue;
          entry.layer.clearMaskPathKeys(id: own.id, time: time);
        }
      });

  Iterable<(BridgeLayerEntry, BridgeMask)> _masksAt(int index) sync* {
    for (final entry in others()) {
      final own = entry.layer.getMasks().elementAtOrNull(index);
      if (own != null) yield (entry, own);
    }
  }

  bool _keyAt(List<BridgeKeyframe> keys, BridgeRational time) {
    final at = frameAtTime(comp, time);
    return keys.any((k) => frameAtTime(comp, k.time) == at);
  }

  static bool _same(double a, double b) =>
      (a - b).abs() <= 1e-9 * math.max(1, math.max(a.abs(), b.abs()));

  static double _reads(BridgeScalar scalar, BridgeRational time) =>
      sampledScalar(
          switch (keysOfScalar(scalar)) {
            final keys? => BridgeScalar.keyframed(keys),
            null => scalar,
          },
          time);

  static bool _computed(BridgeScalar scalar) =>
      scalar is BridgeScalar_Expression && keysOfScalar(scalar) == null;

  BridgeScalar? _at(BridgeScalar own, double value, [int? at]) =>
      _computed(own) ? null : scalarWithValueAt(own, value, comp, at ?? frame());

  BridgeScalar? _follow(
    BridgeScalar was,
    BridgeScalar now,
    BridgeScalar own, {
    double? min,
    double? max,
    bool absolute = false,
  }) {
    if (was == now ||
        _computed(was) ||
        _computed(now) ||
        _computed(own) ||
        (was is BridgeScalar_Expression) != (now is BridgeScalar_Expression)) {
      return null;
    }
    final time = timeOfFrame(comp, frame());
    final typed = Zone.current[_typed] as bool?;

    BridgeScalar? moved(
        BridgeScalar held, double from, double to, BridgeRational when) {
      if (_same(from, to)) return null;
      var value =
          absolute || typed == true ? to : _reads(held, when) + (to - from);
      if (min != null) value = math.max(min, value);
      if (max != null) value = math.min(max, value);
      return _at(held, value, frameAtTime(comp, when));
    }

    final before = keysOfScalar(was), after = keysOfScalar(now);
    if (after == null) {
      final value = _reads(now, time);
      if (before == null) return moved(own, _reads(was, time), value, time);
      final keys = keysOfScalar(own);
      final still = switch (keys) {
        null => own,
        _ when togglingOneKey => _without(own, keys, [
            for (final k in before) frameAtTime(comp, k.time),
          ]),
        _ => withKeys(own, const [], _reads(own, time)),
      };
      final to = moved(still, _reads(was, time), value, time) ?? still;
      return identical(to, own) ? null : to;
    }
    if (before == null) {
      if (keysOfScalar(own) != null) return null;
      final value = _reads(own, time);
      return withKeys(
          own, [keyframeAmong(const [], after.first.time, value)], value);
    }

    var out = own;
    final kept = {for (final k in after) k.time};
    final gone = [
      for (final k in before)
        if (!kept.contains(k.time)) frameAtTime(comp, k.time),
    ];
    if (gone.isNotEmpty) {
      if (keysOfScalar(out) case final keys?) out = _without(out, keys, gone);
    }
    final had = before.toSet();
    final times = {for (final k in before) k.time};
    for (final key in after) {
      if (had.contains(key)) continue;
      final to = moved(out, _reads(was, key.time), key.value, key.time);
      if (to != null) {
        out = to;
      } else if (!times.contains(key.time)) {
        final keys = keysOfScalar(out);
        if (keys == null && typed != null) continue;
        if (keys != null && _keyAt(keys, key.time)) continue;
        final value = _reads(out, key.time);
        out = withKeys(
            out,
            keys == null
                ? [keyframeAmong(const [], key.time, value)]
                : keysWithKeyOnCurve(keys, key.time),
            value);
      }
    }
    return identical(out, own) ? null : out;
  }

  BridgeScalar _without(
      BridgeScalar own, List<BridgeKeyframe> keys, List<int> frames) {
    final rest = [
      for (final k in keys)
        if (!frames.contains(frameAtTime(comp, k.time))) k,
    ];
    return rest.length == keys.length
        ? own
        : withKeys(own, rest, _reads(own, timeOfFrame(comp, frame())));
  }
}
