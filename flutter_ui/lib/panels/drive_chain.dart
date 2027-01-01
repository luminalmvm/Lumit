// A driver wired onto a parameter as one undo step, from wherever the row is.
//
// The Audio panel's two templates and the parameter row menu's Drive with
// stage the same thing: new driver boxes, their wires and one setGraph, so the
// Graph panel shows exactly what was built and one undo takes it all away.
// A socket that already had a wire is re-routed rather than doubled, the rule
// a hand-drawn wire follows.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import 'effect_param_row_frb.dart' show instanceParameters;
import '../state/effect_target.dart';
import 'shader_editor.dart' show InstanceHome, editExpressionOn;

enum DriveKind { wiggle, audioLevel, beatTrigger, colourCycle, expression }

BridgeOutputRef? wiredInto(BridgeLayerGraph graph, BridgeInputRef target) {
  for (final e in graph.wiring.edges) {
    if (e.to == target) return e.from;
  }
  return null;
}

/// The box on a layer's graph whose instance id is [id]: an effect's or a
/// driver's. Null for an id the graph has no box for, which is a clip's or a
/// group's effect.
BridgeNodeRef? graphNodeWithId(BridgeLayerGraph graph, UuidValue id) {
  for (final n in graph.nodes) {
    switch (n.node) {
      case BridgeNodeRef_Effect(:final field0) when field0 == id:
      case BridgeNodeRef_Driver(:final field0) when field0 == id:
        return n.node;
      default:
        break;
    }
  }
  return null;
}

/// Audio level's and Beat trigger's Source row, the entry that reads one named
/// layer. A number because a Choice row crosses the bridge as its index.
const int _sourceLayer = 1;

/// The chain for [kind], wired into [target], committed as one step. False
/// when the engine refused any part of it, and nothing is written then.
///
/// [current] is the number the row shows and [low] and [high] its range, so a
/// Wiggle wobbles about the value that was there and a sound lifts it from
/// there to the top of its range. [listenTo] names the layer Audio level or
/// Beat trigger listens to; null is the whole composition. [outLow] and
/// [outHigh] override the audio chain's range where the caller knows better.
bool stageDrive({
  required LayerReference layer,
  required BridgeInputRef target,
  required DriveKind kind,
  double current = 0,
  double low = 0,
  double high = 100,
  UuidValue? listenTo,
  double? outLow,
  double? outHigh,
  bool colour = false,
  UuidValue? ears,
}) {
  final BridgeLayerGraph graph;
  final drivers = <BridgeEffectInstance>[];
  final edges = <BridgeGraphEdge>[];
  BridgeEffectInstance mint(String name) {
    final d = layer.newDriver(name: name);
    drivers.add(d);
    return d;
  }

  BridgeOutputRef out(UuidValue from, String port) =>
      BridgeOutputRef.driver(node: from, port: port);
  BridgeInputRef into(BridgeEffectInstance to, String port) =>
      BridgeInputRef.param(node: BridgeNodeRef.driver(to.id()), port: port);
  BridgeEffectValue number(double v) =>
      BridgeEffectValue.float(BridgeScalar.static_(v));
  final span = (high - low).abs() < 1e-6 ? 100.0 : (high - low);
  try {
    graph = layer.getGraph();
    switch (kind) {
      case DriveKind.wiggle:
        // Wiggle strays either side of nought, so Math adds the value that was
        // there: the row wobbles about its number rather than about zero.
        final wiggle = mint('wiggle');
        wiggle.setValue(id: 'amount', value: number(span / 10));
        final add = mint('math');
        add.setValue(id: 'operation', value: const BridgeEffectValue.choice(0));
        add.setValue(id: 'b', value: number(current));
        edges
          ..add(BridgeGraphEdge(from: out(wiggle.id(), 'value'), to: into(add, 'a')))
          ..add(BridgeGraphEdge(from: out(add.id(), 'value'), to: target));
      case DriveKind.audioLevel:
      case DriveKind.beatTrigger:
        if (ears == null) {
          final made = mint(
              kind == DriveKind.audioLevel ? 'audio_level' : 'beat_trigger');
          if (listenTo != null) {
            made.setValue(id: 'audio', value: BridgeEffectValue.layer(listenTo));
            made.setValue(
                id: 'source',
                value: const BridgeEffectValue.choice(_sourceLayer));
          }
          ears = made.id();
        }
        final remap = mint('remap');
        if (kind == DriveKind.audioLevel) {
          // A practical loudness window: RMS of finished music rarely clears
          // 0.3, so the chain reaches its far end on real material rather
          // than only on full scale.
          remap.setValue(id: 'in_high', value: number(0.3));
        }
        remap.setValue(
            id: 'out_low', value: number(outLow ?? (current < high ? current : low)));
        remap.setValue(id: 'out_high', value: number(outHigh ?? high));
        var last = remap;
        var fromPort = 'value';
        edges.add(BridgeGraphEdge(
            from: out(ears, kind == DriveKind.audioLevel ? 'amplitude' : 'envelope'),
            to: into(remap, 'value')));
        if (kind == DriveKind.audioLevel) {
          final smooth = mint('smooth');
          edges.add(BridgeGraphEdge(from: out(remap.id(), 'value'), to: into(smooth, 'value')));
          last = smooth;
          fromPort = 'value';
        }
        edges.add(BridgeGraphEdge(from: out(last.id(), fromPort), to: target));
      case DriveKind.colourCycle:
        final cycle = mint('colour_cycle');
        edges.add(BridgeGraphEdge(from: out(cycle.id(), 'colour'), to: target));
      case DriveKind.expression:
        final expression = mint('expression');
        edges.add(BridgeGraphEdge(
            from: out(expression.id(), colour ? 'colour' : 'value'), to: target));
    }
    final kept = [...graph.wiring.edges]..removeWhere((e) => e.to == target);
    layer.setGraph(
      drivers: [...layer.getGraphDrivers(), ...drivers],
      wiring: BridgeGraphWiring(
        edges: [...kept, ...edges],
        // No positions for the new boxes: the Graph panel places what has no
        // entry, as it does for a fresh layer.
        layout: graph.wiring.layout,
        exposed: graph.wiring.exposed,
        groups: graph.wiring.groups,
        outUnwired: graph.wiring.outUnwired,
      ),
    );
  } catch (_) {
    return false;
  }
  return true;
}

/// The Audio panel's templates: Audio level, Remap and Smooth into [target],
/// listening to [listenTo] or the whole composition. [inverted] is the duck,
/// silence in to 0 dB out and loud in to a bed 18 dB under.
bool stageAudioChain({
  required LayerReference layer,
  required BridgeInputRef target,
  required bool inverted,
  UuidValue? listenTo,
}) =>
    stageDrive(
      layer: layer,
      target: target,
      kind: DriveKind.audioLevel,
      listenTo: listenTo,
      outLow: 0,
      outHigh: inverted ? -18 : 100,
    );

/// Take the wire off [target], and with it every driver that fed only that
/// wire, so the chain Drive with built goes as one step. A driver still
/// feeding something else stays. False when the engine refused.
bool removeDriveFrom(LayerReference layer, BridgeInputRef target) {
  try {
    final graph = layer.getGraph();
    final edges = [...graph.wiring.edges];
    final gone = <UuidValue>{};
    final pending = <UuidValue>[];
    void unwire(BridgeInputRef to) {
      for (final e in edges.where((e) => e.to == to).toList()) {
        edges.remove(e);
        if (e.from case BridgeOutputRef_Driver(:final node)) pending.add(node);
      }
    }

    unwire(target);
    while (pending.isNotEmpty) {
      final id = pending.removeLast();
      if (gone.contains(id)) continue;
      if (edges.any((e) => _leaves(e.from, id))) continue;
      gone.add(id);
      final node = BridgeNodeRef.driver(id);
      for (final e in edges.where((e) => _lands(e.to, node)).toList()) {
        edges.remove(e);
        if (e.from case BridgeOutputRef_Driver(node: final from)) {
          pending.add(from);
        }
      }
    }
    _commit(layer, graph.wiring, edges, gone: gone);
  } catch (_) {
    return false;
  }
  return true;
}

void _commit(LayerReference layer, BridgeGraphWiring now,
    List<BridgeGraphEdge> edges,
    {Set<UuidValue> gone = const {},
    List<BridgeEffectInstance> made = const [],
    (UuidValue, double, double)? range}) {
  bool kept(BridgeNodeRef n) =>
      n is! BridgeNodeRef_Driver || !gone.contains(n.field0);
  final drivers = [
    for (final d in layer.getGraphDrivers())
      if (!gone.contains(d.id())) d,
    ...made,
  ];
  if (range case (final remap, final low, final high)) {
    for (final d in drivers) {
      if (d.id() != remap) continue;
      for (final (id, v) in [('out_low', low), ('out_high', high)]) {
        d.setValue(id: id, value: BridgeEffectValue.float(BridgeScalar.static_(v)));
      }
    }
  }
  layer.setGraph(
    drivers: drivers,
    wiring: BridgeGraphWiring(
      edges: edges,
      layout: [for (final p in now.layout) if (kept(p.node)) p],
      exposed: [for (final n in now.exposed) if (kept(n)) n],
      groups: [
        for (final g in now.groups)
          if (g.members.any(kept))
            BridgeNodeGroup(
              name: g.name,
              colour: g.colour,
              members: [for (final m in g.members) if (kept(m)) m],
            ),
      ],
      outUnwired: now.outUnwired,
    ),
  );
}

typedef DriverEnd = ({BridgeGraphEdge wire, String label});
typedef DriverTarget = ({
  BridgeInputRef to,
  String box,
  String row,
  bool driven,
});
typedef _RowRange = ({double low, double high, double start});

const passingDrivers = {'remap', 'smooth'};

Map<UuidValue, List<DriverEnd>> driverEnds(BridgeLayerGraph graph) {
  final names = _boxNames(graph);
  Iterable<DriverEnd> from(UuidValue driver, Set<UuidValue> seen) sync* {
    if (!seen.add(driver)) return;
    for (final wire in graph.wiring.edges) {
      if (!_leaves(wire.from, driver)) continue;
      if (_passedTo(graph, wire.to) case final next?) {
        yield* from(next, seen);
      } else if (wire.to case BridgeInputRef_Param(:final node, :final port)) {
        final row =
            _box(graph, node)?.inputs.where((p) => p.id == port).firstOrNull;
        yield (
          wire: wire,
          label: '${names[node]} › ${engineLabel(row?.label ?? port)}',
        );
      }
    }
  }

  return {
    for (final n in graph.nodes)
      if (n.node case BridgeNodeRef_Driver(:final field0))
        field0: [...from(field0, {})],
  };
}

Map<UuidValue, UuidValue> driverHosts(BridgeLayerGraph graph) {
  UuidValue? fedBy(UuidValue id, [int hops = 0]) {
    final node = BridgeNodeRef.driver(id);
    if (hops > graph.nodes.length ||
        !passingDrivers.contains(_box(graph, node)?.matchName)) {
      return hops == 0 ? null : id;
    }
    return switch (
        wiredInto(graph, BridgeInputRef.param(node: node, port: 'value'))) {
      BridgeOutputRef_Driver(node: final from) => fedBy(from, hops + 1),
      _ => null,
    };
  }

  return {
    for (final n in graph.nodes)
      if (n.node case BridgeNodeRef_Driver(:final field0))
        if (fedBy(field0) case final host?) field0: host,
  };
}

List<DriverTarget> driverTargets(BridgeLayerGraph graph, UuidValue driver,
    BridgeGraphEdge? wire, Set<String> hiddenRows) {
  final tail = _box(graph, BridgeNodeRef.driver(_tailOf(graph, driver, wire)));
  if (tail == null) return const [];
  final heard = {tail.node};
  for (var grew = true; grew;) {
    final before = heard.length;
    for (final e in graph.wiring.edges) {
      if (heard.contains(_into(e.to))) heard.add(_outOf(e.from));
    }
    grew = heard.length > before;
  }
  final types = {for (final o in tail.outputs) o.portType};
  final names = _boxNames(graph);
  return [
    for (final n in graph.nodes)
      if (!heard.contains(n.node))
        for (final p in n.inputs)
          if (types.contains(p.portType) &&
              (n.node is! BridgeNodeRef_Out || p.id == 'volume') &&
              (wire?.to == BridgeInputRef.param(node: n.node, port: p.id) ||
                  !hiddenRows.contains('${_idOf(n.node)}/${p.id}')))
            if (BridgeInputRef.param(node: n.node, port: p.id) case final to)
              (
                to: to,
                box: names[n.node]!,
                row: engineLabel(p.label),
                driven: p.wired && to != wire?.to,
              ),
  ];
}

bool driveTo({
  required LayerReference layer,
  required UuidValue driver,
  required BridgeGraphEdge? wire,
  required BridgeInputRef? to,
  required double Function(BridgeScalar) read,
}) {
  try {
    final graph = layer.getGraph();
    final edges = [
      for (final e in graph.wiring.edges)
        if (e != wire && e.to != to) e,
    ];
    if (to == null) {
      final gone = <UuidValue>{};
      var from = wire?.from;
      while (from is BridgeOutputRef_Driver) {
        final id = from.node;
        final on = BridgeNodeRef.driver(id);
        if (id == driver ||
            !passingDrivers.contains(_box(graph, on)?.matchName) ||
            edges.any((e) => _leaves(e.from, id))) {
          break;
        }
        gone.add(id);
        from = wiredInto(graph, BridgeInputRef.param(node: on, port: 'value'));
        edges.removeWhere((e) => _lands(e.to, on));
      }
      _commit(layer, graph.wiring, edges, gone: gone);
      return true;
    }
    final tail = _box(graph, BridgeNodeRef.driver(_tailOf(graph, driver, wire)))!;
    final type = switch (to) {
      BridgeInputRef_Param(:final node, :final port) =>
        _box(graph, node)!.inputs.firstWhere((p) => p.id == port).portType,
      _ => null,
    };
    final range = _rangeOf(layer, to, read);
    final kind = switch (tail.matchName) {
      'audio_level' => DriveKind.audioLevel,
      'beat_trigger' => DriveKind.beatTrigger,
      _ => null,
    };
    if (kind != null && wire == null && type == BridgePortType.number) {
      return stageDrive(
        layer: layer,
        target: to,
        kind: kind,
        current: range.start,
        low: range.low,
        high: range.high,
        ears: _idOf(tail.node),
      );
    }
    final ports = [
      for (final o in tail.outputs)
        if (o.portType == type) o.id,
    ];
    final held = switch (wire?.from) {
      BridgeOutputRef_Driver(:final port) when ports.contains(port) => port,
      _ => ports.first,
    };
    final from = BridgeOutputRef.driver(node: _idOf(tail.node)!, port: held);
    edges.add(BridgeGraphEdge(from: from, to: to));
    final path = _pathToRemap(graph, from);
    final shared = path.indexWhere(
        (id) => edges.where((e) => _leaves(e.from, id)).length > 1);
    final made = <BridgeEffectInstance>[];
    if (shared >= 0) {
      var into = shared == 0 ? to : _valueOf(path[shared - 1]);
      void feed(BridgeOutputRef from) => edges
        ..removeWhere((e) => e.to == into)
        ..add(BridgeGraphEdge(from: from, to: into));
      for (final id in path.skip(shared)) {
        final copy = _copyOf(layer, id);
        made.add(copy);
        feed(BridgeOutputRef.driver(node: copy.id(), port: 'value'));
        into = _valueOf(copy.id());
      }
      if (wiredInto(graph, _valueOf(path.last)) case final source?) feed(source);
    }
    final fits = made.isNotEmpty ||
        path.isNotEmpty &&
            _asFitted(layer, path.last,
                wire == null ? null : _rangeOf(layer, wire.to, read));
    _commit(
      layer,
      graph.wiring,
      edges,
      made: made,
      range: fits
          ? (made.lastOrNull?.id() ?? path.last, range.start, range.high)
          : null,
    );
  } catch (_) {
    return false;
  }
  return true;
}

void addDriver(LayerReference layer, String name) => layer.setGraph(
      drivers: [...layer.getGraphDrivers(), layer.newDriver(name: name)],
      wiring: layer.getGraph().wiring,
    );

bool removeDriver(LayerReference layer, UuidValue driver) {
  try {
    final graph = layer.getGraph();
    final on = BridgeNodeRef.driver(driver);
    final feed = passingDrivers.contains(_box(graph, on)?.matchName)
        ? wiredInto(graph, BridgeInputRef.param(node: on, port: 'value'))
        : null;
    final gone = {driver};
    for (final pending = [if (feed == null) driver]; pending.isNotEmpty;) {
      final at = pending.removeLast();
      for (final e in graph.wiring.edges) {
        if (!_leaves(e.from, at)) continue;
        if (_passedTo(graph, e.to) case final next? when gone.add(next)) {
          pending.add(next);
        }
      }
    }
    _commit(
      layer,
      graph.wiring,
      [
        for (final e in graph.wiring.edges)
          if (!gone.any((id) => _lands(e.to, BridgeNodeRef.driver(id))))
            if (!gone.any((id) => _leaves(e.from, id)))
              e
            else if (feed != null)
              BridgeGraphEdge(from: feed, to: e.to),
      ],
      gone: gone,
    );
  } catch (_) {
    return false;
  }
  return true;
}

BridgeGraphNode? _box(BridgeLayerGraph graph, BridgeNodeRef node) =>
    graph.nodes.where((n) => n.node == node).firstOrNull;

Map<BridgeNodeRef, String> _boxNames(BridgeLayerGraph graph) {
  final seen = <String, int>{};
  return {
    for (final n in graph.nodes)
      if (n.customName ?? engineLabel(n.label) case final name)
        n.node: switch (seen.update(name, (at) => at + 1, ifAbsent: () => 1)) {
          1 => name,
          final at => '$name $at',
        },
  };
}

UuidValue? _passedTo(BridgeLayerGraph graph, BridgeInputRef to) => switch (to) {
      BridgeInputRef_Param(
        node: final BridgeNodeRef_Driver on,
        port: 'value'
      )
          when passingDrivers.contains(_box(graph, on)?.matchName) =>
        on.field0,
      _ => null,
    };

UuidValue _tailOf(
    BridgeLayerGraph graph, UuidValue driver, BridgeGraphEdge? wire) {
  if (wire?.from case BridgeOutputRef_Driver(:final node)) return node;
  var at = driver;
  for (final _ in graph.nodes) {
    at = graph.wiring.edges
            .where((e) => _leaves(e.from, at))
            .map((e) => _passedTo(graph, e.to))
            .nonNulls
            .firstOrNull ??
        at;
  }
  return at;
}

_RowRange _rangeOf(LayerReference layer, BridgeInputRef to,
    double Function(BridgeScalar) read) {
  if (to case BridgeInputRef_Param(:final node, :final port)) {
    final stack = switch (node) {
      BridgeNodeRef_Effect() => layer.getEffects(),
      BridgeNodeRef_Driver() => layer.getGraphDrivers(),
      _ => const <BridgeEffectInstance>[],
    };
    for (final instance in stack) {
      if (instance.id() != _idOf(node)) continue;
      final info = instance.getInfo();
      final row = instanceParameters(info).where((p) => p.id == port).firstOrNull;
      if (row == null) break;
      final (low, high) = driveRange(row.kind);
      final rest = switch (instance.getValue(id: port)) {
        BridgeEffectValue_Float(:final field0) => read(field0),
        _ => low,
      };
      return (low: low, high: high, start: rest < high ? rest : low);
    }
  }
  return (low: 0, high: 100, start: 0);
}

BridgeInputRef _valueOf(UuidValue driver) =>
    BridgeInputRef.param(node: BridgeNodeRef.driver(driver), port: 'value');

List<UuidValue> _pathToRemap(BridgeLayerGraph graph, BridgeOutputRef from) {
  final path = <UuidValue>[];
  BridgeOutputRef? at = from;
  while (at is BridgeOutputRef_Driver) {
    path.add(at.node);
    switch (_box(graph, BridgeNodeRef.driver(at.node))?.matchName) {
      case 'remap':
        return path;
      case 'smooth':
        at = wiredInto(graph, _valueOf(at.node));
      default:
        return const [];
    }
  }
  return const [];
}

BridgeEffectInstance _copyOf(LayerReference layer, UuidValue driver) {
  final from = layer.getGraphDrivers().firstWhere((d) => d.id() == driver);
  final copy = layer.newDriver(name: from.name())
    ..setEnabled(enabled: from.enabled());
  for (final v in from.getInfo().values) {
    copy.setValue(id: v.id, value: v.value);
  }
  return copy;
}

bool _asFitted(LayerReference layer, UuidValue driver, _RowRange? was) {
  final remap = layer.getGraphDrivers().firstWhere((d) => d.id() == driver);
  final fresh = layer.newDriver(name: 'remap');
  bool holds(BridgeEffectValue? low, BridgeEffectValue? high) =>
      remap.getValue(id: 'out_low') == low &&
      remap.getValue(id: 'out_high') == high;
  BridgeEffectValue number(double v) =>
      BridgeEffectValue.float(BridgeScalar.static_(v));
  return holds(fresh.getValue(id: 'out_low'), fresh.getValue(id: 'out_high')) ||
      was != null && holds(number(was.start), number(was.high));
}

UuidValue? _idOf(BridgeNodeRef node) => switch (node) {
      BridgeNodeRef_Effect(:final field0) => field0,
      BridgeNodeRef_Driver(:final field0) => field0,
      _ => null,
    };

BridgeNodeRef _into(BridgeInputRef to) => switch (to) {
      BridgeInputRef_Param(:final node) => node,
      BridgeInputRef_Matte(:final effect) => BridgeNodeRef.effect(effect),
    };

BridgeNodeRef _outOf(BridgeOutputRef from) => switch (from) {
      BridgeOutputRef_Driver(:final node) => BridgeNodeRef.driver(node),
      BridgeOutputRef_SourceMatte() => const BridgeNodeRef.source(),
      BridgeOutputRef_EffectData(:final effect) ||
      BridgeOutputRef_EffectOutput(:final effect) ||
      BridgeOutputRef_EffectKey(:final effect) =>
        BridgeNodeRef.effect(effect),
    };

bool _lands(BridgeInputRef to, BridgeNodeRef on) => switch (to) {
      BridgeInputRef_Param(:final node) => node == on,
      _ => false,
    };

bool _leaves(BridgeOutputRef from, UuidValue driver) => switch (from) {
      BridgeOutputRef_Driver(:final node) => node == driver,
      _ => false,
    };

/// A row's range, for how far a drive moves it: a slider's own, a number's
/// soft one, a turn for an angle, and a thousand for a seed.
(double, double) driveRange(BridgeParamKind kind) => switch (kind) {
      BridgeParamKind_Slider(:final min, :final max) => (min, max),
      BridgeParamKind_Float(:final sliderMin, :final sliderMax) => (
          sliderMin,
          sliderMax
        ),
      BridgeParamKind_Int(:final sliderMin, :final sliderMax) => (
          sliderMin.toDouble(),
          sliderMax.toDouble()
        ),
      BridgeParamKind_Angle() => (0, 360),
      BridgeParamKind_Seed() => (0, 1000),
      _ => (0, 100),
    };

/// Wiggle as an expression, for a row with no socket: a transform's. [axis]
/// offsets the noise so a pair's two numbers stray apart.
String wiggleExpression(BridgeExpressionLanguage language, double current,
        double amount, int axis) =>
    switch (language) {
      BridgeExpressionLanguage.javaScript => 'wiggle(2, ${_short(amount)})',
      BridgeExpressionLanguage.rhai =>
        '${_short(current)} + (noise(time * 2 + ${axis * 100}) * 2 - 1) * ${_short(amount)}',
    };

String _short(double v) => double.parse(v.toStringAsFixed(3)).toString();

/// Open the editor of the Expression driver feeding [target], the step after
/// Drive with ▸ Expression: the box is picked on the graph so the Node panel
/// shows it, and the editor comes up over the panel.
void editDriveExpression(
    BuildContext context, LayerReference layer, BridgeInputRef target) {
  final ui = Provider.of<LumitUiState>(context, listen: false);
  final BridgeOutputRef? from;
  try {
    from = wiredInto(layer.getGraph(), target);
  } catch (_) {
    return;
  }
  if (from case BridgeOutputRef_Driver(:final node)) {
    ui.graphNode.value = BridgeNodeRef.driver(node);
    editExpressionOn(
      context: context,
      home: InstanceHome.drivers(layer),
      effect: node,
      param: 'edit',
      onApplied: ui.model.refresh,
    );
  }
}

/// The one notice a refused chain gets. Which part refused is not something
/// the user can act on differently, so they share a sentence.
void sayDriveRefused(BuildContext context) =>
    Provider.of<LumitState>(context, listen: false)
        .postNotice(l10n.driveNotBuilt, error: true);

List<(String, String)> get reactions => [
      ('pulse', l10n.reactionPulse),
      ('pulse_running', l10n.reactionPulseRunning),
      ('oscillate', l10n.reactionOscillate),
      ('oscillate_running', l10n.reactionOscillateRunning),
      ('wiggle', l10n.reactionWiggle),
      ('strobe', l10n.reactionStrobe),
      ('gate', l10n.reactionGate),
      ('step', l10n.reactionStep),
      ('step_back', l10n.reactionStepBack),
      ('rise', l10n.reactionRise),
      ('bounce', l10n.reactionBounce),
      ('shape', l10n.reactionShape),
    ];

const Map<String, String> _reactionSwitches = {
  'pulse': 'pulse_running',
  'oscillate': 'oscillate_running',
  'step': 'step_back',
};

List<(String, String)> get reactionKinds => [
      for (final r in reactions)
        if (!_reactionSwitches.containsValue(r.$1)) r,
    ];

String? reactionKindOf(String? id) =>
    _reactionSwitches.entries.where((e) => e.value == id).firstOrNull?.key ??
    id;

({String label, bool on, String other})? reactionSwitch(
    String? id, {bool colour = false}) {
  final kind = reactionKindOf(id);
  final switched = _reactionSwitches[kind];
  if (kind == null || switched == null || colour) return null;
  return (
    label: kind == 'step' ? l10n.reactionBackAndForth : l10n.reactionAddingUp,
    on: id == switched,
    other: id == switched ? kind : switched,
  );
}

const Set<String> colourReactions = {'pulse', 'gate', 'step'};

String bandName(BridgeBand band) =>
    l10n.reactionBand(band.from.round(), band.to.round());

BridgeBand? copiedBand;

List<BridgeBand> bandsOf(LayerReference layer, int frame) {
  try {
    return layer.frequencyBands(frame: frame);
  } catch (_) {
    return const [];
  }
}

UuidValue? stageReaction({
  required LayerReference layer,
  required UuidValue? effect,
  required List<String> params,
  required String reaction,
  required BridgeHearing hearing,
  required int frame,
}) {
  try {
    return layer.react(
        effect: effect,
        params: params,
        reaction: reaction,
        hearing: hearing,
        frame: frame);
  } catch (_) {
    return null;
  }
}

BridgeHearing likelySound(LumitUiState ui, LayerReference layer, int frame) {
  final held = ui.model.heldLayers;
  final made = [
    for (final e in held) ...[
      (e.layer, e.info.reactions),
      for (final clip in e.info.clips)
        (e.layer.forGraph(clip.id), clip.reactions),
    ],
  ];
  bool own((LayerReference, List<BridgeReacting>) m) => m.$1 == layer;
  final sources = {for (final (_, id) in soundLayers(ui)) id};
  for (final (on, all) in [
    ...made.where(own),
    ...made.where((m) => !own(m)),
  ]) {
    for (final r in all.reversed) {
      final now = reactionAt(on, r.effect, r.params.first, frame);
      if (now == null || now.hearsClip) continue;
      final source = now.hears;
      if (source == null) return const BridgeHearing.comp();
      if (sources.contains(source)) return BridgeHearing.layer(source);
    }
  }
  BridgeLayerInfo? longest;
  UuidValue? song;
  int length(BridgeLayerInfo i) => i.outFrame - i.inFrame;
  for (final e in held) {
    final id = e.layer.internallayerId;
    if (e.info.kind != BridgeLayerKind.audio || id == layer.internallayerId) {
      continue;
    }
    if (longest == null || length(e.info) > length(longest)) {
      (longest, song) = (e.info, id);
    }
  }
  return song == null
      ? const BridgeHearing.comp()
      : BridgeHearing.layer(song);
}

List<(String, UuidValue)> soundLayers(LumitUiState ui) => [
      for (final e in ui.model.heldLayers)
        if (const {
          BridgeLayerKind.footage,
          BridgeLayerKind.audio,
          BridgeLayerKind.sequence,
          BridgeLayerKind.precomp,
          BridgeLayerKind.bus,
        }.contains(e.info.kind))
          (e.info.name, e.layer.internallayerId),
    ];

BridgeReaction? reactionAt(
    LayerReference layer, UuidValue? effect, String param, int frame) {
  try {
    return layer.reactionOn(effect: effect, param: param, frame: frame);
  } catch (_) {
    return null;
  }
}
