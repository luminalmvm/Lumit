import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/particle_wires.dart';
import 'package:lumit_flutter/state/tools.dart';

import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_time.dart' show onClock;
import '../state/effect_target.dart' show StackGraphReference;
import '../widgets/controls.dart' show ThemeScope, dragDevices;
import '../widgets/drag_escape.dart';
import 'clip_curve_clock.dart' show ProgrammeClipEffects;
import 'effect_param_row_frb.dart' show EffectStackEditor;
import 'graph_panel.dart' show drivenParamsOf;
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'particulate_systems.dart' show particulateShared;
import 'viewer_gizmo.dart' show LayerBox, gizmoAnchorSlop;
import 'viewer_gizmo_3d.dart' show Gizmo3d, Vec3;
import 'viewer_tool_cursor.dart' show paintAnchorMark;

final ValueNotifier<Map<String, BridgeParticleWires>> stagedParticleWires =
    ValueNotifier(const {});

class _System {
  final String key;
  final LayerReference layer;
  final BridgeEffectInstanceInfo fx;
  final int label;
  final LayerBox box;
  final BridgeParticleWires wires;
  final double scale;
  final Map<String, BridgeEffectValue>? values;

  const _System(this.key, this.layer, this.fx, this.label, this.box, this.wires,
      [this.scale = 1, this.values]);

  BridgeScalar? scalar(String row) => switch (values?[row] ??
          fx.values.where((v) => v.id == row).firstOrNull?.value) {
        BridgeEffectValue_Float(:final field0) => field0,
        _ => null,
      };

  bool expressed(BridgeParticleHandle h) =>
      h.rows.any((r) => scalar(r) is BridgeScalar_Expression);

  Offset? screen(double x, double y, double z) {
    final map = box.map;
    final p = map.inParent(x, y, wires.flat ? 0 : z);
    if (!map.parentInFront(p.$1, p.$2, p.$3)) return null;
    return map.parentToScreen(p.$1, p.$2, p.$3) * scale;
  }

  double _depth(Float64List points, int i) {
    final map = box.map;
    if (wires.flat || !map.projected) return points[i + 2];
    final p = map.inParent(points[i], points[i + 1], points[i + 2]);
    return map.parentDepthOf(p.$1, p.$2, p.$3);
  }

  void _openArc(List<Offset> arc) {
    final chord = arc.last - arc.first;
    final width = chord.distance;
    if (width < 12) return;
    final normal = Offset(-chord.dy, chord.dx) / width;
    final mid = arc[arc.length ~/ 2] - arc.first;
    final bow = mid.dx * normal.dx + mid.dy * normal.dy;
    final minimum = (width * 0.09).clamp(2.0, 20.0);
    if (bow.abs() >= minimum) return;
    final lift = normal * ((bow < -width * 0.02 ? -minimum : minimum) - bow);
    for (var i = 1; i < arc.length - 1; i++) {
      final t = i / (arc.length - 1);
      arc[i] += lift * (4 * t * (1 - t));
    }
  }

  bool _endOn(
      Float64List points, Offset at, double span, Path shafts, Path heads) {
    final depth = _depth(points, 3) - _depth(points, 0);
    if (!depth.isFinite || depth.abs() < 1e-7) return false;
    final dx = points[3] - points[0], dy = points[4] - points[1];
    final dz = points[5] - points[2];
    final zoom = box.map.viewScale * scale;
    final length2 = (dx * dx + dy * dy + dz * dz) * zoom * zoom;
    if (length2 < 24 * 24 || span * span > length2 * 0.01) return false;
    for (final handle in wires.handles) {
      final h = screen(handle.at[0], handle.at[1], handle.at[2]);
      if (h != null && (h - at).distance < 14) return false;
    }
    shafts.addOval(Rect.fromCircle(center: at, radius: 6));
    if (depth < 0) {
      heads.addOval(Rect.fromCircle(center: at, radius: 2.2));
    } else {
      shafts
        ..moveTo(at.dx - 2, at.dy - 2)
        ..lineTo(at.dx + 2, at.dy + 2)
        ..moveTo(at.dx + 2, at.dy - 2)
        ..lineTo(at.dx - 2, at.dy + 2);
    }
    return true;
  }

  (Path, Path) flow() {
    final shafts = Path(), heads = Path();
    final arc = <Offset>[];
    for (final points in wires.arrows) {
      arc.clear();
      for (var i = 0; i + 2 < points.length; i += 3) {
        final p = screen(points[i], points[i + 1], points[i + 2]);
        if (p == null || !p.isFinite) {
          if (arc.length > 1) shafts.addPolygon(arc, false);
          arc.clear();
        } else {
          arc.add(p);
        }
      }
      if (arc.length < 2) continue;
      if (arc.length > 2 && arc.length * 3 == points.length) _openArc(arc);
      final tip = arc.last;
      if (points.length == 6 &&
          (tip - arc.first).distance < 24 &&
          _endOn(points, (tip + arc.first) * 0.5, (tip - arc.first).distance,
              shafts, heads)) {
        continue;
      }
      shafts.addPolygon(arc, false);
      var run = 0.0;
      for (var i = 1; i < arc.length; i++) {
        run += (arc[i] - arc[i - 1]).distance;
      }
      if (run < 5) continue;
      final length = (run * 0.32).clamp(3.0, 9.0);
      var base = arc.length - 2;
      while (base > 0 && (tip - arc[base]).distance < length) {
        base--;
      }
      final delta = tip - arc[base];
      if (delta.distance < 1) continue;
      final along = delta * (length / delta.distance);
      final across = Offset(-along.dy, along.dx) * 0.53;
      final end = tip + along * 0.2;
      final a = end - along + across, b = end - along - across;
      heads
        ..moveTo(end.dx, end.dy)
        ..lineTo(a.dx, a.dy)
        ..lineTo(b.dx, b.dy)
        ..close();
    }
    return (shafts, heads);
  }

  Path path(Float64List l) {
    final path = Path();
    for (var i = 0; i + 5 < l.length; i += 6) {
      final a = screen(l[i], l[i + 1], l[i + 2]);
      final b = screen(l[i + 3], l[i + 4], l[i + 5]);
      if (a == null || b == null) continue;
      path
        ..moveTo(a.dx, a.dy)
        ..lineTo(b.dx, b.dy);
    }
    return path;
  }
}

class _Drag {
  final _System system;
  final BridgeParticleHandle handle;
  final Offset patch, down;
  final List<BridgeEffectInstance> Function() staged;
  Map<String, BridgeEffectValue> values = const {};
  BridgeParticleWires? wires;

  _Drag(this.system, this.handle, this.patch, this.down, this.staged);
}

class ParticleWiresHost {
  final LayerBox box;
  final BridgeEffectInstanceInfo fx;
  final Map<String, BridgeEffectValue> values;
  final BridgeParticleWires wires;
  final int label;
  final int frame;
  final double scale;
  final List<BridgeEffectInstance> Function() Function() staged;
  final VoidCallback cancel;
  final void Function(Map<String, BridgeEffectValue> values,
      {required bool done}) write;

  const ParticleWiresHost({
    required this.box,
    required this.fx,
    required this.values,
    required this.wires,
    required this.label,
    required this.frame,
    required this.scale,
    required this.staged,
    required this.write,
    required this.cancel,
  });
}

List<LayerBox> _noBoxes() => const [];

void _nothing() {}

class ViewerParticleWires extends StatefulWidget {
  final CompositionReference comp;
  final LumitUiState uiState;
  final List<LayerBox> Function() boxes;
  final ToolMode tool;
  final VoidCallback onChanged;
  final ParticleWiresHost? host;

  const ViewerParticleWires({
    super.key,
    required this.comp,
    required this.uiState,
    required this.boxes,
    required this.tool,
    required this.onChanged,
  }) : host = null;

  const ViewerParticleWires.designer({
    super.key,
    required this.comp,
    required this.uiState,
    required ParticleWiresHost this.host,
  })  : boxes = _noBoxes,
        tool = ToolMode.select,
        onChanged = _nothing;

  @override
  State<ViewerParticleWires> createState() => _ViewerParticleWiresState();
}

class _ViewerParticleWiresState extends State<ViewerParticleWires> {
  final EffectStackEditor _editor = EffectStackEditor();
  final DragEscape _escape = DragEscape();
  final Map<String, BridgeParticleWires?> _held = {};
  (int?, int)? _heldAt;
  _Drag? _drag;
  String? _hover;
  bool _hoverLocked = false;

  LumitUiState get _ui => widget.uiState;

  late Listenable _changes;

  void _listen() {
    _changes = Listenable.merge(widget.host == null
        ? [
            _ui.pickedEffects,
            _ui.model,
            _ui.playheadFrame,
          ]
        : const <Listenable>[]);
    _changes.addListener(_refresh);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _refresh();
    });
  }

  @override
  void initState() {
    super.initState();
    _listen();
  }

  @override
  void didUpdateWidget(ViewerParticleWires oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.uiState != _ui ||
        oldWidget.comp != widget.comp ||
        (oldWidget.host == null) != (widget.host == null) ||
        oldWidget.tool.group != widget.tool.group) {
      _changes.removeListener(_refresh);
      _held.clear();
      _listen();
    }
  }

  final ProgrammeClipEffects _clipRead = ProgrammeClipEffects();

  ({
    BridgeLayerEntry entry,
    UuidValue? clip,
    List<BridgeEffectInstanceInfo> effects,
  })? _pickedStack() {
    final target = _ui.selectedEffectTarget;
    if (target == null) return null;
    final clip = target.clip;
    final entry =
        _ui.model.byId(target.layer.internallayerId, placement: clip != null);
    if (entry == null) return null;
    if (clip == null) {
      return (entry: entry, clip: null, effects: entry.info.effects);
    }
    final frame = _ui.frameOn(target.layer);
    for (final c in entry.info.clips) {
      if (c.id != clip || frame < c.startFrame || frame >= c.endFrame) continue;
      final effects = _clipRead.read((entry: entry, clip: c));
      return (entry: entry, clip: clip, effects: effects);
    }
    return null;
  }

  void _refresh() {
    if (widget.host != null || widget.tool.group != ToolGroup.select) return;
    final picked = _ui.pickedEffects.value;
    final frame = _ui.playheadFrame.value;
    final at = (_ui.model.heldRevision, frame);
    if (at != _heldAt || picked.layer == null || picked.effects.isEmpty) {
      if (_held.isNotEmpty) setState(_held.clear);
      _heldAt = at;
    }
    if (picked.layer == null || picked.effects.isEmpty) return;
    final stack = _pickedStack();
    if (stack == null) return;
    final layer = stack.entry.layer;
    for (final fx in stack.effects) {
      if (fx.name != 'particulate' || !picked.effects.contains(fx.id)) continue;
      final key = '${layer.internallayerId}/${fx.id}';
      if (_held.containsKey(key)) continue;
      BridgeParticleWires? wires;
      try {
        wires = layer
            .getParticleWires(effect: fx.id, atFrame: frame, staged: const []);
      } catch (_) {
        continue;
      }
      setState(() => _held[key] = wires);
    }
  }

  @override
  void dispose() {
    _changes.removeListener(_refresh);
    _escape.dispose();
    _editor.clear();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Positioned.fill(
        child: ListenableBuilder(
          listenable: Listenable.merge([
            _ui.pickedEffects,
            _ui.model,
            _ui.playheadFrame,
            _ui.liveTransforms,
            stagedParticleWires,
          ]),
          builder: (context, _) {
            final systems = _systems();
            if (systems.isEmpty) return const SizedBox.shrink();
            final t = ThemeScope.of(context).theme;
            final grips = [
              for (final s in systems)
                for (final h in s.wires.handles)
                  if (s.screen(h.at[0], h.at[1], h.at[2]) case final at?)
                    (s, h, at),
            ];
            return Stack(
              children: [
                Positioned.fill(
                  child: IgnorePointer(
                    child: CustomPaint(
                      painter:
                          _WiresPainter(t.videoMonitorGround, t.textPrimary, [
                        for (final s in systems)
                          (
                            s.path(s.wires.lines),
                            s.path(s.wires.faint),
                            s.flow(),
                            t.labelColour(s.label),
                          ),
                      ], [
                        for (final (s, h, at) in grips)
                          (
                            at,
                            s.expressed(h)
                                ? t.port.number
                                : t.labelColour(s.label),
                            '${s.key}/${h.id}' == _hover && !_hoverLocked ||
                                (_drag?.system.key == s.key &&
                                    _drag?.handle.id == h.id),
                          ),
                      ]),
                    ),
                  ),
                ),
                for (final (s, h, at) in grips) _grip(s, h, at),
              ],
            );
          },
        ),
      );

  int get _frame => widget.host?.frame ?? _ui.playheadFrame.value;

  List<_System> _systems() {
    final host = widget.host;
    if (host != null) {
      final drag = _drag;
      return [
        _System('designer/${host.fx.id}', host.box.layer, host.fx, host.label,
            host.box, drag?.wires ?? host.wires, host.scale, host.values),
      ];
    }
    if (widget.tool.group != ToolGroup.select) return const [];
    final picked = _ui.pickedEffects.value;
    if (picked.layer == null || picked.effects.isEmpty) return const [];
    final stack = _pickedStack();
    if (stack == null) return const [];
    final entry = stack.entry;
    final id = entry.layer.internallayerId;
    final box = widget.boxes().where((b) => b.id == id).firstOrNull;
    if (box == null) return const [];
    final out = <_System>[];
    for (final fx in stack.effects) {
      if (fx.name != 'particulate' || !picked.effects.contains(fx.id)) continue;
      final key = '$id/${fx.id}';
      final drag = _drag;
      final wires = drag != null && drag.system.key == key
          ? drag.wires ?? drag.system.wires
          : stagedParticleWires.value[key] ?? _held[key];
      if (wires == null) continue;
      out.add(_System(key, entry.layer.forGraph(stack.clip), fx,
          entry.info.label, box, wires));
    }
    return out;
  }

  Widget _grip(_System s, BridgeParticleHandle h, Offset at) {
    final key = '${s.key}/${h.id}';
    return Positioned(
      key: ValueKey<String>('viewer-particle-handle-$key'),
      left: at.dx - gizmoAnchorSlop / 2,
      top: at.dy - gizmoAnchorSlop / 2,
      width: gizmoAnchorSlop,
      height: gizmoAnchorSlop,
      child: MouseRegion(
        cursor: key != _hover
            ? MouseCursor.defer
            : _hoverLocked
                ? SystemMouseCursors.forbidden
                : SystemMouseCursors.move,
        onEnter: (_) => setState(() {
          _hover = key;
          _hoverLocked = _locked(s, h);
        }),
        onExit: (_) => setState(() => _hover = null),
        child: GestureDetector(
          supportedDevices: dragDevices,
          behavior: HitTestBehavior.opaque,
          onPanDown: (d) => _start(
              s,
              h,
              at - const Offset(gizmoAnchorSlop / 2, gizmoAnchorSlop / 2),
              d.localPosition),
          onPanUpdate: (d) => _move(d.localPosition),
          onPanEnd: (_) => _end(),
          onPanCancel: _cancel,
        ),
      ),
    );
  }

  bool _locked(_System s, BridgeParticleHandle h) {
    if (s.expressed(h)) return true;
    final driven = drivenParamsOf(s.layer);
    return h.rows.any((r) => driven.containsKey('${s.fx.id}/$r'));
  }

  void _start(_System s, BridgeParticleHandle h, Offset patch, Offset down) {
    _cancel();
    if (_locked(s, h)) return;
    if (widget.host == null) _escape.begin(_cancel);
    final staged =
        widget.host?.staged() ?? () => const <BridgeEffectInstance>[];
    setState(() => _drag = _Drag(s, h, patch, down, staged));
  }

  List<double>? _target(_Drag d, Offset from, Offset to) {
    final map = d.system.box.map;
    from /= d.system.scale;
    to /= d.system.scale;
    final h = d.handle;
    final Vec3 at = (h.at[0], h.at[1], h.at[2]);
    final Vec3? axis =
        h.axis.length == 3 ? (h.axis[0], h.axis[1], h.axis[2]) : null;
    List<double> plus(Vec3 m, [double k = 1]) =>
        [at.$1 + m.$1 * k, at.$2 + m.$2 * k, at.$3 + m.$3 * k];
    if (!d.system.wires.flat && map.projected) {
      final g = Gizmo3d.inLayer(map, at: at, turns: const []);
      if (g == null) return null;
      if (axis != null) {
        final k = g.alongOf(axis, from, to);
        return k == null ? null : plus(axis, k);
      }
      final m = g.onScreen(from, to);
      return m == null ? null : plus(m);
    }
    final a = map.layerOf(from), b = map.layerOf(to);
    final dx = b.dx - a.dx, dy = b.dy - a.dy;
    if (axis == null) return plus((dx, dy, 0));
    final n = axis.$1 * axis.$1 + axis.$2 * axis.$2;
    if (n < 1e-9) return null;
    return plus(axis, (dx * axis.$1 + dy * axis.$2) / n);
  }

  void _move(Offset local) {
    final d = _drag;
    if (d == null) return;
    var travel = local - d.down;
    if (HardwareKeyboard.instance.isShiftPressed) {
      travel = travel.dx.abs() >= travel.dy.abs()
          ? Offset(travel.dx, 0)
          : Offset(0, travel.dy);
    }
    final to = _target(d, d.patch + d.down, d.patch + d.down + travel);
    if (to == null) return;
    final frame = _frame;
    final BridgeParticleDrag? r;
    try {
      r = d.system.layer.dragParticleHandle(
          effect: d.system.fx.id,
          atFrame: frame,
          handle: d.handle.id,
          to: to,
          staged: d.staged());
    } catch (_) {
      return;
    }
    if (r == null) return;
    final values = {
      for (final v in r.values)
        v.row:
            _value(d.system.layer, d.system.scalar(v.row), v.value, frame),
    };
    final host = widget.host;
    if (host != null) {
      host.write(values, done: false);
    } else {
      for (final e in values.entries) {
        _editor.live(
            widget.comp, d.system.layer.forGraph(null), _homeOf(d, e.key), e.key, e.value,
            frame: frame, scale: _ui.viewerScale,
            clip: d.system.layer.graphClip);
      }
    }
    setState(() {
      d.values = values;
      d.wires = r!.wires;
    });
  }

  BridgeEffectValue _value(
          LayerReference layer, BridgeScalar? was, double v, int frame) =>
      BridgeEffectValue.float(was == null
          ? BridgeScalar.static_(v)
          : scalarWithValueAt(
              was, v, onClock(widget.comp, layer), frame));

  UuidValue _homeOf(_Drag d, String row) => particulateShared.contains(row)
      ? d.system.fx.partOf ?? d.system.fx.id
      : d.system.fx.id;

  void _end() {
    _escape.end();
    final d = _drag;
    if (d != null && d.values.isNotEmpty) {
      if (widget.host case final host?) {
        host.write(d.values, done: true);
      } else {
        asOneUndoStep(Provider.of<LumitState>(context, listen: false).project,
            () {
          for (final home in {for (final row in d.values.keys) _homeOf(d, row)}) {
            _editor.writeAll(d.system.layer.forGraph(null), home, {
              for (final e in d.values.entries)
                if (_homeOf(d, e.key) == home) e.key: e.value,
            }, clip: d.system.layer.graphClip);
          }
        });
        widget.onChanged();
      }
    }
    setState(() => _drag = null);
  }

  void _cancel() {
    if (_drag == null) return;
    _escape.end();
    widget.host?.cancel();
    _editor.clear();
    setState(() => _drag = null);
  }
}

class _WiresPainter extends CustomPainter {
  final Color ground, highlight;
  final List<(Path, Path, (Path, Path), Color)> wires;
  final List<(Offset, Color, bool)> handles;

  const _WiresPainter(this.ground, this.highlight, this.wires, this.handles);

  @override
  void paint(Canvas canvas, Size size) {
    for (final (lit, faint, (shafts, heads), colour) in wires) {
      final stroke = Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1;
      canvas.drawPath(lit, stroke..color = colour);
      canvas.drawPath(faint, stroke..color = colour.withValues(alpha: 0.55));
      final ink = Color.lerp(colour, highlight, 0.32) ?? colour;
      final edge = ground.withValues(alpha: 0.65);
      stroke
        ..strokeJoin = StrokeJoin.round
        ..strokeCap = StrokeCap.round;
      canvas.drawPath(
          shafts,
          stroke
            ..color = edge
            ..strokeWidth = 3.5);
      canvas.drawPath(heads, stroke..strokeWidth = 2);
      canvas.drawPath(
          shafts,
          stroke
            ..color = ink
            ..strokeWidth = 1.75);
      canvas.drawPath(heads, Paint()..color = ink);
    }
    for (final (at, colour, hot) in handles) {
      if (hot) {
        canvas.drawCircle(
            at, 4, Paint()..color = colour.withValues(alpha: 0.35));
      }
      paintAnchorMark(canvas, at, colour, reach: hot ? 10 : 8);
    }
  }

  @override
  bool shouldRepaint(_WiresPainter old) => true;
}
