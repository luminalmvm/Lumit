// The points of the selected effects, marked on the picture.
//
// A Centre or a Light is an x and a y in the panel, and nothing on the picture
// said where that was. With the effect selected, or either of the pair's rows
// in the Timeline, each point wears the anchor's mark.
//
// A point is in the layer's own pixels, since an effect runs on the layer's
// picture before its transform. So each mark goes through the layer's own map,
// the one the gizmo draws its box with, and sits where the effect has it on a
// layer that is scaled, moved, turned, parented or seen through a camera.
//
// With the Selection tool in hand a mark can be dragged: the point follows
// the pointer through the same preview a row's drag uses, and the release
// writes both halves as one undo step. Only the marks take the pointer, so the
// rest of the picture behaves as before. A point an expression works out is
// drawn in the number colour, and neither it nor a wired one moves.

import 'dart:math' as math;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import 'package:lumit_flutter/state/tools.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart' show sampledExpression, timeOfFrame;
import '../state/dock.dart' show Panel;
import '../state/effect_target.dart';
import '../state/grade_target.dart' show correctionName;
import '../state/os_keys.dart' show ctrlHeld;
import '../state/staged_edit.dart';
import '../widgets/controls.dart'
    show MenuDivider, ThemeScope, dragDevices, popupPressPasses, settleTyping;
import 'clip_curve_clock.dart';
import 'picture_crop.dart';
import 'viewer_artwork.dart' show clipPlacementMap, placedTransformMap;
import 'transform_rows_frb.dart' show writeScalar;
import '../widgets/drag_escape.dart';
import 'effect_param_row_frb.dart'
    show
        EffectStackEditor,
        cachedListPairs,
        cachedListParameters,
        disabledParams,
        scalarValueAt,
        seededStart;
import 'gradient_ramp.dart' show GradientRamp;
import 'gradient_stops_popover.dart' show RampEdits;
import 'graph_panel.dart' show drivenParamsOf;
import 'viewer_animation.dart';
import 'layer_fold_frb.dart'
    show effectPath, shapeOutlineAsFill, shapeScalarOf;
import 'shape_entries.dart';
import 'shape_ramp.dart';
import 'timeline_extras_frb.dart' show showMenuAt;
import 'timeline_snap.dart' show snapSuspended;
import 'viewer_anchor.dart' show constrainToAxis;
import 'viewer_gizmo.dart' show LayerBox, gizmoAnchorSlop;
import 'viewer_layer_map.dart' show ViewerLayerMap;
import 'viewer_menus.dart' show viewerRow;
import 'viewer_noise_sample.dart' show denoiseMatchName, sampleX;
import 'viewer_ramp_points.dart';
import 'viewer_tool_cursor.dart' show paintAnchorMark;

part 'viewer_crop.dart';

LayerBox? viewerTransformEffect(
    LumitUiState ui, CompositionReference comp, List<LayerBox> boxes) {
  final picked = ui.selectedEffects.value;
  final properties = ui.selectedProperties.value;
  if (picked.isEmpty && properties.isEmpty) return null;
  final owner = ui.selectedEffectTarget;
  final frame = ui.playheadFrame.value;
  final staged = EffectStackEditor.staging.value;

  for (final box in boxes) {
    final row = box.placement?.target.layer ?? box.layer;
    final clip = box.placement?.target.clip ?? box.clipId;
    final EffectTarget target = (layer: row, clip: clip);
    if (picked.isNotEmpty && target != owner) continue;
    if (picked.isEmpty && !properties.any((p) => p.startsWith('${target.path}/effects/'))) continue;
    final entry = ui.model.byId(row.internallayerId, placement: clip != null);
    if (entry == null || entry.info.switches.locked) continue;
    final placement = clip == null ? null : ui.model.placement(clip.toString());
    if (clip != null && placement == null) continue;
    final effects = placement == null ? entry.info.effects : placement.clip.effects;
    bool chosen(BridgeEffectInstanceInfo fx) {
      if (fx.name != 'transform' || fx.id == clip) return false;
      if (picked.isNotEmpty) return picked.contains(fx.id);
      final path = effectPath(target.path, '${fx.id}');
      return properties.any((p) => p == path || p.startsWith('$path/'));
    }
    final index = effects.indexWhere(chosen);
    if (index < 0 || box.map.projected) continue;
    final on = onClock(comp, row);
    final time = timeOfFrame(on, frame);
    var parent = box.map;
    var bounds = box.bounds;
    if (box.placement case final artwork?) {
      final host = boxes.where((b) => b.layer == row && !b.isClip).firstOrNull;
      if (host == null) continue;
      final picture = artwork.clip.placementTransform;
      parent = picture == null ? host.map :
          clipPlacementMap(picture, picture.transform, time, row: host.map);
      bounds = Size(artwork.sourceSize.width.toDouble(), artwork.sourceSize.height.toDouble());
    }
    for (var i = effects.length - 1; i >= index; i--) {
      final raw = effects[i];
      if (raw.name != 'transform' || !raw.enabled || raw.id == clip) continue;
      final fx = placement == null ? raw : clipEffectOnProgrammeClock(raw, placement);
      var tf = entry.info.transform;
      for (final channel in LayerBox.channels.entries) {
        final param = channel.value;
        final v = staged[(fx.id, param)] ??
            fx.values.where((v) => v.id == param).firstOrNull?.value;
        if (v is! BridgeEffectValue_Float || v.field0 is BridgeScalar_Expression) return null;
        tf = writeScalar(tf, channel.key, v.field0);
      }
      final map = placedTransformMap(tf, time, row: parent);
      if (i == index) {
        return LayerBox(
          layer: row, id: row.internallayerId, clipId: clip, transformEffect: fx.id,
          map: map, transform: tf, bounds: bounds,
          frameBounds: box.placement == null ? box.frameBounds : null,
          draggable: true, scalable: true,
          rotationDegrees: scalarValueAt(tf.rotation, on, frame) ?? 0,
        );
      }
      parent = map;
    }
  }
  return null;
}


/// A point's row changed in Effect controls or the Timeline picks its effect,
/// as After Effects does, so the point is on the picture to drag. A pick that
/// already holds it is left alone.
void pickForPoint(LumitUiState ui, LayerReference layer,
    BridgeEffectInstanceInfo fx, String param, {UuidValue? clip}) {
  if (ui.selectedEffectTarget == (layer: layer, clip: clip) &&
      ui.selectedEffects.value.contains(fx.id)) {
    return;
  }
  if (fx.name == 'crop' || cachedListPairs(fx.name).any((p) => p.x == param || p.y == param)) {
    ui.setEffectSelection(layer, [fx.id], clip: clip);
  }
}

class _Mark {
  final EffectTarget target;
  final UuidValue effect;
  final String matchName;
  final String x, y;

  /// The two halves as the document holds them, so a keyed half takes a key.
  final BridgeScalar? xWas, yWas;

  /// What a whole frame is worth in the pair's unit: the layer's own pixels,
  /// or a hundred.
  final Size span;

  /// The layer's own picture, in its own pixels, and where the layer puts
  /// those pixels on screen.
  final Size size;
  final ViewerLayerMap map;
  final Offset at;

  final bool driven;

  final RampPoint? ramp;

  final Offset origin;
  final bool locked;

  final String? far;

  final Rect? cup;

  Rect get grip =>
      cup ??
      Rect.fromCenter(
          center: at, width: gizmoAnchorSlop, height: gizmoAnchorSlop);

  const _Mark(this.target, this.effect, this.matchName, this.x, this.y, this.xWas, this.yWas,
      this.span, this.size, this.map, this.at, this.driven,
      {this.ramp, this.origin = Offset.zero, this.locked = false, this.far, this.cup});

  LayerReference get layer => target.layer;
  UuidValue? get clip => target.clip;
  String get key => '${target.path}/$effect/$x';
}

typedef _Slide = ({
  RampLine line,
  int stop,
  GradientRamp ramp,
  Offset patch,
  double grip,
  GradientRamp? now,
});

class ViewerEffectPoints extends StatefulWidget {
  final CompositionReference comp;
  final LumitUiState uiState;

  /// Every layer's box as the gizmo has it, asked for only once a point is
  /// to be drawn.
  final List<LayerBox> Function() boxes;
  final Color colour;

  final ToolMode tool;

  final Rect picture;
  final Size compSize;

  final VoidCallback onChanged;

  const ViewerEffectPoints({
    super.key,
    required this.comp,
    required this.uiState,
    required this.boxes,
    required this.colour,
    required this.tool,
    required this.picture,
    required this.compSize,
    required this.onChanged,
  });

  @override
  State<ViewerEffectPoints> createState() => _ViewerEffectPointsState();
}

class _ViewerEffectPointsState extends State<ViewerEffectPoints> {
  final EffectStackEditor _editor = EffectStackEditor();
  final StagedEdit _ramps = StagedEdit();
  final _clipRead = ProgrammeClipEffects();
  final DragEscape _escape = DragEscape();

  String? _hover;

  bool _hoverDriven = false;

  _Mark? _held;
  Offset _patch = Offset.zero;
  Offset _down = Offset.zero;
  Offset _from = Offset.zero;
  Offset? _to;
  double? _caughtX, _caughtY;
  _Slide? _slid;

  @override
  void dispose() {
    _escape.dispose();
    if (_slid case final slid? when slid.now != null) {
      _editsOf(slid.line).onCancel();
      final hand = _ui.rampInHand;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (hand.value case final held? when held.id == slid.line.id) {
          hand.value = (id: held.id, stop: held.stop, ramp: null, open: held.open);
        }
      });
    }
    _ramps.cancel();
    _editor.clear();
    super.dispose();
  }

  LumitUiState get _ui => widget.uiState;

  bool _lost(List<_Mark> marks, List<RampLine> lines) {
    if (_held == null && _slid == null) return false;
    if (widget.tool.group != ToolGroup.select) return true;
    if (_held case final m? when marks.every((o) => o.key != m.key)) {
      return true;
    }
    final slid = _slid;
    return slid != null &&
        (lines.every((l) => l.id != slid.line.id) || _changed(slid));
  }

  bool _changed(_Slide slid) =>
      !(_rampNow(slid.line)?.storedAs(slid.ramp) ?? false);

  GradientRamp? _rampNow(RampLine line) {
    for (final entry in _ui.model.layers) {
      if (entry.layer.internallayerId != line.layer.internallayerId) continue;
      final item = entry.info.shapeContents.items
          .where((i) => i.id == line.item)
          .firstOrNull;
      return item == null
          ? null
          : shapeRampOf(_ui, entry.layer,
              line.outline ? shapeOutlineAsFill(item) : item);
    }
    return null;
  }

  @override
  Widget build(BuildContext context) => Positioned.fill(
        child: ListenableBuilder(
          listenable: Listenable.merge([
            _ui.selectedEffects,
            _ui.selectedProperties,
            _ui.cutClip,
            _ui.model,
            _ui.playheadFrame,
            EffectStackEditor.staging,
            // A layer moved in the Viewer or scrubbed in its rows carries its
            // points with it.
            _ui.liveTransforms,
            _ui.rampInHand,
          ]),
          builder: (context, _) {
            final crops = <Widget>[];
            final lines = <RampLine>[];
            final all = _marks(crops, lines);
            if (_lost(all, lines)) {
              WidgetsBinding.instance.addPostFrameCallback((_) {
                if (mounted) _cancel();
              });
            }
            if (all.isEmpty) return crops.isEmpty ? const SizedBox.shrink() : Stack(children: crops);
            bool held(_Mark m) =>
                m.key == _held?.key || (m.key == _hover && !_hoverDriven);
            final marks = [
              for (final m in all)
                if (m.cup == null) m
            ];
            final cups = [
              for (final m in all)
                if (m.cup != null) m
            ];
            final lit = [
              for (final m in marks)
                if (held(m)) m.at
            ];
            return Stack(
              children: [
                ...crops,
                Positioned.fill(
                  child: IgnorePointer(
                    child: CustomPaint(
                      painter: _PointsPainter(
                          [for (final m in marks) m.at],
                          lit,
                          [for (final m in marks) m.driven],
                          widget.colour,
                          ThemeScope.of(context).theme.port.number,
                          lines: [
                            for (final m in marks)
                              if (_farOf(m, marks) case final end?)
                                (m.at, end.at),
                            if (_caughtX case final x?)
                              (
                                Offset(x, widget.picture.top),
                                Offset(x, widget.picture.bottom)
                              ),
                            if (_caughtY case final y?)
                              (
                                Offset(widget.picture.left, y),
                                Offset(widget.picture.right, y)
                              ),
                          ]),
                    ),
                  ),
                ),
                if (lines.isNotEmpty)
                  Positioned.fill(
                    child: IgnorePointer(
                      child: CustomPaint(
                        painter: RampLinesPainter(lines, [
                          for (var i = 0; i < lines.length; i++)
                            (held(cups[i * 2]), held(cups[i * 2 + 1])),
                        ]),
                      ),
                    ),
                  ),
                if (widget.tool.group == ToolGroup.select) ...[
                  for (final m in all) _grip(m),
                  for (final line in lines)
                    for (var i = 0; i < line.ramp.stops.length; i++)
                      if (i != line.lit) _stopGrip(line, i),
                  for (final line in lines)
                    if (line.lit case final i?) _stopGrip(line, i),
                ],
              ],
            );
          },
        ),
      );

  Widget _stopGrip(RampLine line, int stop) => Positioned.fromRect(
        key: ValueKey<String>('viewer-ramp-stop-${line.id}/$stop'),
        rect: line.ring(stop),
        child: MetaData(
          metaData: popupPressPasses,
          child: MouseRegion(
            cursor: line.locked || line.ramp.stops[stop].driven
                ? SystemMouseCursors.forbidden
                : SystemMouseCursors.grab,
            child: GestureDetector(
              supportedDevices: dragDevices,
              behavior: HitTestBehavior.opaque,
              onPanDown: (d) => _startStop(line, stop, d.localPosition),
              onPanUpdate: (d) => _slide(d.localPosition),
              onPanEnd: (_) => _endStop(),
              onPanCancel: _cancel,
            ),
          ),
        ),
      );

  void _share(RampLine line, int stop, [GradientRamp? ramp]) {
    final hand = _ui.rampInHand;
    hand.value = (
      id: line.id,
      stop: stop,
      ramp: ramp,
      open: hand.value?.id == line.id && hand.value!.open,
    );
  }

  void _startStop(RampLine line, int stop, Offset at) {
    _cancel();
    settleTyping();
    _share(line, stop);
    final patch = line.ring(stop).topLeft;
    final place = line.placeOf(patch + at);
    final ramp = _rampNow(line)?.held;
    final held = ramp?.stops.elementAtOrNull(stop);
    if (line.locked || place == null || held == null || held.driven) return;
    _escape.begin(_drop);
    _slid = (
      line: line,
      stop: stop,
      ramp: ramp!,
      patch: patch,
      grip: held.place - place,
      now: null,
    );
  }

  void _slide(Offset at) {
    final slid = _slid;
    if (slid == null) return;
    final (:line, :stop, :ramp, :patch, :grip, now: _) = slid;
    final under = line.placeOf(patch + at);
    if (under == null) return;
    var place = under + grip;
    if (HardwareKeyboard.instance.isShiftPressed) {
      place = (place / 5).round() * 5;
    }
    final now = ramp.withStop(
        stop, ramp.stops[stop].copyWith(position: place.clamp(0.0, 100.0)));
    _slid = (
      line: line,
      stop: stop,
      ramp: ramp,
      patch: patch,
      grip: grip,
      now: now,
    );
    _editsOf(line).onPreview(now);
    _share(line, stop, now);
  }

  void _endStop() {
    _escape.end();
    final slid = _slid;
    _slid = null;
    if (slid == null) return;
    if (slid.now case final now?) {
      _changed(slid)
          ? _editsOf(slid.line).onCancel()
          : _editsOf(slid.line).onCommit(now);
    }
    _share(slid.line, slid.stop);
  }

  RampEdits _editsOf(RampLine line) =>
      shapeRampEdits(_ui, line.layer, line.item,
          outline: line.outline, onChanged: widget.onChanged);

  Widget _grip(_Mark m) => Positioned.fromRect(
        key: ValueKey<String>('viewer-fx-point-${m.key}'),
        rect: m.grip,
        child: MetaData(
          metaData: m.cup == null ? null : popupPressPasses,
          child: MouseRegion(
            cursor: m.key != _hover
                ? MouseCursor.defer
                : _hoverDriven || m.locked
                    ? SystemMouseCursors.forbidden
                    : SystemMouseCursors.move,
            onEnter: (_) => setState(() {
              _hover = m.key;
              _hoverDriven = m.driven || _wired(m);
            }),
            onExit: (_) => setState(() => _hover = null),
            child: GestureDetector(
              supportedDevices: dragDevices,
              behavior: HitTestBehavior.opaque,
              onSecondaryTapUp: (d) => _menu(m, d.globalPosition),
              onPanDown: (d) => _start(m, d.localPosition),
              onPanUpdate: (d) => _move(d.localPosition),
              onPanEnd: (_) => _end(),
              onPanCancel: _cancel,
            ),
          ),
        ),
      );

  static _Mark? _farOf(_Mark m, List<_Mark> marks) => m.far == null
      ? null
      : marks.where((o) => o.key == m.far).firstOrNull;

  /// Both halves as one edit, so a point's move is one undo step.
  void _write(_Mark m, Offset to) {
    final frame = _ui.playheadFrame.value;
    if (m.ramp case final ramp?) {
      try {
        writeRampPoint(
            m.layer, ramp, to, onClock(widget.comp, m.layer), frame);
      } catch (_) {
        return;
      }
    } else {
      _editor.writeAll(m.layer, m.effect, {
        m.x: _value(m, m.xWas, to.dx, frame),
        m.y: _value(m, m.yWas, to.dy, frame),
      }, clip: m.clip);
    }
    widget.onChanged();
  }

  void _menu(_Mark m, Offset at) {
    final fixed = m.driven || m.locked || _wired(m);
    void place(Offset to) => _write(m, to);

    double? def(String id) => switch (cachedListParameters(m.matchName)
            .where((p) => p.id == id)
            .firstOrNull
            ?.kind) {
          BridgeParamKind_Float(:final default_) => default_,
          _ => null,
        };
    double start(String id, double fallback) =>
        switch (seededStart(_ui, m.layer.internallayerId, m.effect, id)) {
          BridgeEffectValue_Float(field0: BridgeScalar_Static(:final field0)) =>
            field0,
          _ => fallback,
        };
    final defX = def(m.x), defY = def(m.y);
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (closeWith) {
        void close() => closeWith(null);
        return [
          viewerRow(
              l10n.viewerMenuCentrePoint,
              fixed
                  ? null
                  : () => place(m.origin +
                      Offset(m.span.width / 2, m.span.height / 2)),
              close,
              id: 'viewer-fx-point-centre'),
          if (m.ramp == null) ...[
            viewerRow(
                l10n.viewerMenuResetPoint,
                fixed || defX == null || defY == null
                    ? null
                    : () => place(Offset(start(m.x, defX), start(m.y, defY))),
                close,
                id: 'viewer-fx-point-reset'),
            const MenuDivider(),
            viewerRow(l10n.viewerMenuPointReveal, () {
              _ui.setEffectSelection(m.layer, [m.effect], clip: m.clip);
              _ui.frontPanel(Panel.effectControls);
            }, close, id: 'viewer-fx-point-reveal'),
          ],
        ];
      },
    );
  }

  /// Whether a wire drives either half. The graph is read here, on a hover or
  /// a press, never in a build.
  bool _wired(_Mark m) {
    if (m.clip != null || m.ramp != null) return false;
    final driven = drivenParamsOf(m.layer);
    return driven.containsKey('${m.effect}/${m.x}') ||
        driven.containsKey('${m.effect}/${m.y}');
  }

  void _start(_Mark m, Offset at) {
    _cancel();
    if (m.locked || _wired(m)) return;
    final frame = _ui.playheadFrame.value;
    final x = scalarValueAt(m.xWas, onClock(widget.comp, m.layer), frame);
    final y = scalarValueAt(m.yWas, onClock(widget.comp, m.layer), frame);
    if (x == null || y == null) return;
    _escape.begin(_drop);
    setState(() {
      _held = m;
      _patch = m.grip.topLeft;
      _down = at;
      _from = Offset(x, y);
    });
  }

  /// The pointer's travel taken back through the layer's map into its own
  /// pixels, and the span says what a frame of those is worth.
  void _move(Offset at) {
    final m = _held;
    if (m == null) return;
    var d = at - _down;
    final axis = HardwareKeyboard.instance.isShiftPressed;
    if (axis) d = constrainToAxis(d);
    double? x, y;
    if (m.far != null &&
        _ui.tools.snapping &&
        !snapSuspended(controlPressed: ctrlHeld())) {
      (delta: d, :x, :y) = snapRampPoint(
        ui: _ui,
        boxes: widget.boxes(),
        picture: widget.picture,
        compSize: widget.compSize,
        at: m.at,
        delta: d,
        locked: axis,
        other: _farOf(m, _marks([]))?.at,
      );
    }
    if (m.map.depthAt(_patch + _down + d) == null) return;
    final from = m.map.layerOf(_patch + _down);
    final now = m.map.layerOf(_patch + _down + d);
    final to = _from +
        Offset((now.dx - from.dx) / m.size.width * m.span.width,
            (now.dy - from.dy) / m.size.height * m.span.height);
    final frame = _ui.playheadFrame.value;
    setState(() {
      _to = to;
      _caughtX = x;
      _caughtY = y;
    });
    if (m.ramp case final ramp?) {
      _ramps.tick(
          ProjectReference(internalid: m.layer.internalprojectId),
          () => writeRampPoint(
            m.layer, ramp, to, onClock(widget.comp, m.layer), frame));
      return;
    }
    for (final (id, was, v) in [(m.x, m.xWas, to.dx), (m.y, m.yWas, to.dy)]) {
      _editor.live(widget.comp, m.layer, m.effect, id, _value(m, was, v, frame),
          frame: frame, scale: _ui.viewerScale, clip: m.clip);
    }
  }

  /// A keyed half takes a key at the playhead and a still one stays still,
  /// the rule a typed value and a pick both follow.
  BridgeEffectValue _value(_Mark m, BridgeScalar? was, double v, int frame) =>
      BridgeEffectValue.float(was == null
          ? BridgeScalar.static_(v)
          : viewerValue(_ui, effectPath(m.target.path, '${m.effect}'), was, v,
              onClock(widget.comp, m.layer), frame));

  void _end() {
    _escape.end();
    final m = _held, to = _to;
    if (m != null && to != null) _write(m, to);
    _ramps.cancel();
    setState(_letGo);
  }

  void _cancel() {
    _escape.end();
    _drop();
  }

  void _drop() {
    if (_slid case final slid?) {
      _slid = null;
      if (slid.now != null) {
        _editsOf(slid.line).onCancel();
        _share(slid.line, slid.stop, slid.ramp);
        _share(slid.line, slid.stop);
      }
    }
    if (_held == null) return;
    _editor.clear();
    _ramps.cancel();
    setState(_letGo);
  }

  void _letGo() {
    _held = null;
    _to = null;
    _caughtX = _caughtY = null;
  }

  List<_Mark> _marks(List<Widget> crops, [List<RampLine>? lines]) {
    final picked = _ui.selectedEffects.value;
    final hand = _ui.rampInHand.value;
    final rows = [
      if (picked.isEmpty) ..._ui.selectedProperties.value,
      if (hand != null && hand.open) hand.id,
    ];
    if (picked.isEmpty && rows.isEmpty) return const [];
    final owner = _ui.selectedEffectTarget;
    final staged = EffectStackEditor.staging.value;
    final frame = _ui.playheadFrame.value;
    late final boxes = {for (final b in widget.boxes()) b.id: b};
    final out = <_Mark>[];
    void append(BridgeLayerEntry entry, EffectTarget target,
        List<BridgeEffectInstanceInfo> effects, {BridgeClip? clip}) {
      final box = boxes[entry.layer.internallayerId];
      if (box == null) return;
      final layerId = target.path;
      final comp = onClock(widget.comp, entry.layer);
      final picture = clip?.placementTransform;
      final size = picture == null ? box.bounds : Size(picture.width, picture.height);
      final map = picture == null || box.map.projected ? box.map :
          clipPlacementMap(picture, _ui.liveTransforms.value[clip!.id] ?? picture.transform,
              timeOfFrame(comp, frame), row: box.map);
      if (size.isEmpty) return;
      final cropSelected = rows.contains(target.cropPath);
      final stack = cropSelected && !effects.any((fx) => fx.transformCrop)
          ? [target.emptyCrop] : effects;
      for (final fx in stack) {
        final path = effectPath(target.path, '${fx.id}');
        final whole = (target == owner && picked.contains(fx.id)) ||
            rows.contains(path) || (cropSelected && fx.transformCrop);
        if (!whole && !rows.any((row) => row.startsWith('$path/'))) continue;
        BridgeScalar? scalar(BridgeEffectValue? v) => switch (v) {
              BridgeEffectValue_Float(:final field0) => field0,
              _ => null,
            };
        BridgeScalar? held(String id) =>
            scalar(fx.values.where((v) => v.id == id).firstOrNull?.value);
        // What a drag has staged first, so the mark follows the picture.
        double? at(String id) {
          final s = scalar(staged[(fx.id, id)]) ?? held(id);
          return s is BridgeScalar_Expression
              ? sampledExpression(s, timeOfFrame(comp, frame),
                  entry.layer, _ui.model.heldRevision,
                  row: BridgeExpressionRow.effect(effect: fx.id, param: id))
              : scalarValueAt(s, comp, frame);
        }
        if (fx.name == 'crop') {
          if (fx.enabled && widget.tool.group == ToolGroup.select) {
            bool enabled(String id) {
              final value = staged[(fx.id, id)] ??
                  fx.values.where((v) => v.id == id).firstOrNull?.value;
              return value is! BridgeEffectValue_Bool || value.field0;
            }
            crops.add(_CropGuide(
              key: ValueKey((target, fx.id)),
              owner: widget,
              target: target,
              effect: fx.id,
              creating: fx.transformCrop && fx.values.isEmpty,
              size: size,
              map: map,
              locked: entry.info.switches.locked,
              held: {for (final id in _cropRows) id: held(id)},
              values: {for (final id in _cropRows) id: at(id) ?? 0},
              corners: [for (final id in const ['top_left','top_right','bottom_left','bottom_right']) enabled(id)],
            ));
          }
          continue;
        }
        if (fx.name == 'transform' && !map.projected && fx.enabled &&
            !entry.info.switches.locked && !fx.values.any((v) =>
                scalar(v.value) is BridgeScalar_Expression)) {
          continue;
        }
        final params = cachedListParameters(fx.name);
        final resting = {
          ...fx.hiddenRows,
          ...disabledParams(
              fx.name, {for (final v in fx.values) v.id: v.value}),
        };
        for (final pair in cachedListPairs(fx.name)) {
          if (!pair.isPoint || resting.contains(pair.x)) continue;
          // Denoise's sample is a square, drawn by its own layer.
          if (fx.name == denoiseMatchName && pair.x == sampleX) continue;
          // A Correction's windows have handles of their own.
          if (fx.name == correctionName && pair.x.startsWith('win')) continue;
          if (!whole &&
              !rows.any((p) => p.split('/lane/').first == '$path/${pair.x}' ||
                  p.split('/lane/').first == '$path/${pair.y}')) {
            continue;
          }
          // px is the layer's own pixels, per cent is of its own frame, and
          // nothing else is a position.
          final unit = params.where((p) => p.id == pair.x).firstOrNull?.unit;
          final span = switch (unit) {
            BridgeUnit.px => size,
            BridgeUnit.percent => const Size(100, 100),
            _ => Size.zero,
          };
          if (span.isEmpty) continue;
          final x = at(pair.x), y = at(pair.y);
          if (x == null || y == null) continue;
          final lx = x / span.width * size.width;
          final ly = y / span.height * size.height;
          if (!map.inFront(lx, ly)) continue;
          out.add(_Mark(
            target,
            fx.id,
            fx.name,
            pair.x,
            pair.y,
            held(pair.x),
            held(pair.y),
            span,
            size,
            map,
            map.toScreen(lx, ly),
            entry.info.switches.locked || held(pair.x) is BridgeScalar_Expression ||
                held(pair.y) is BridgeScalar_Expression,
            far: fx.name != 'gradient'
                ? null
                : switch (pair.x) {
                    'start_x' => '$layerId/${fx.id}/end_x',
                    'end_x' => '$layerId/${fx.id}/start_x',
                    _ => null,
                  },
          ));
        }
      }
    }
    for (final entry in _ui.model.heldLayers) {
      final layerId = entry.layer.internallayerId;
      if (entry.info.kind == BridgeLayerKind.shape) {
        final ramps = pickedRamps(entry.info.shapeContents, '$layerId', rows);
        if (ramps.isNotEmpty) {
          if (boxes[layerId] case final box? when !box.bounds.isEmpty) {
            _rampMarks(out, lines, entry, box, ramps, onClock(widget.comp, entry.layer), frame);
          }
        }
      }
      final EffectTarget target = (layer: entry.layer, clip: null);
      if (target == owner || rows.any((p) => p == target.cropPath || p.startsWith('${target.path}/effects/'))) {
        append(entry, target, entry.info.effects);
      }
    }
    final EffectTarget? target = owner?.clip == null ? _ui.cutClip.value : owner;
    if (target != null && target.clip != null &&
        (target == owner || rows.any((p) => p == target.cropPath || p.startsWith('${target.path}/effects/')))) {
      final entry = _ui.model.byId(target.layer.internallayerId, placement: true);
      final clip = entry?.info.clips.where((c) => c.id == target.clip).firstOrNull;
      final at = _ui.frameOn(target.layer, frame);
      if (entry != null && clip != null && at >= clip.startFrame && at < clip.endFrame) {
        append(entry, target, _clipRead.read((entry: entry, clip: clip))
            .where((fx) => clip.isAppliedEffect(fx.id)).toList(), clip: clip);
      }
    }
    return out;
  }

  void _rampMarks(
      List<_Mark> out,
      List<RampLine>? lines,
      BridgeLayerEntry entry,
      LayerBox box,
      List<PickedRamp> ramps,
      CompositionReference comp,
      int frame) {
    final layer = '${entry.layer.internallayerId}';
    for (final (:item, :start, :end, :outline, :stops) in ramps) {
      Offset place(RampPoint point) =>
          (_held?.key == '$layer/${item.id}/${point.x.name}' ? _to : null) ??
          Offset(
              rampValueAt(
                  shapeScalarOf(item, point.x), entry.layer, comp, frame),
              rampValueAt(
                  shapeScalarOf(item, point.y), entry.layer, comp, frame));
      final from = place(start) - box.artOrigin;
      final to = place(end) - box.artOrigin;
      final id = shapeRampId(entry.layer, item.id, outline: outline);
      final hand = switch (_ui.rampInHand.value) {
        final hand? when hand.id == id => hand,
        _ => null,
      };
      final ramp = lines == null || !stops
          ? null
          : hand?.ramp ??
              shapeRampOf(_ui, entry.layer,
                  outline ? shapeOutlineAsFill(item) : item);
      final line = ramp != null &&
              box.map.inFront(from.dx, from.dy) &&
              box.map.inFront(to.dx, to.dy)
          ? RampLine(
              id: id,
              layer: entry.layer,
              item: item.id,
              outline: outline,
              locked: entry.info.switches.locked,
              ramp: ramp,
              lit: hand == null || hand.stop >= ramp.stops.length
                  ? null
                  : hand.stop,
              map: box.map,
              from: from,
              to: to,
            )
          : null;
      if (line != null) lines!.add(line);
      for (final (point, far, p) in [(start, end, from), (end, start, to)]) {
        final x = shapeScalarOf(item, point.x);
        final y = shapeScalarOf(item, point.y);
        if (!box.map.inFront(p.dx, p.dy)) continue;
        out.add(_Mark(
          (layer:entry.layer,clip:null), item.id, '',
          point.x.name,
          point.y.name,
          x,
          y,
          box.bounds,
          box.bounds,
          box.map,
          box.map.toScreen(p.dx, p.dy),
          x is BridgeScalar_Expression || y is BridgeScalar_Expression,
          ramp: point,
          origin: box.artOrigin,
          locked: entry.info.switches.locked,
          far: '$layer/${item.id}/${far.x.name}',
          cup: line?.cup(end: point == end),
        ));
      }
    }
  }
}

class _PointsPainter extends CustomPainter {
  final List<Offset> points;

  final List<Offset> lit;

  final List<bool> driven;
  final Color colour, drivenColour;

  final List<(Offset, Offset)> lines;

  const _PointsPainter(
      this.points, this.lit, this.driven, this.colour, this.drivenColour,
      {required this.lines});

  @override
  void paint(Canvas canvas, Size size) {
    final line = Paint()
      ..color = colour
      ..strokeWidth = 1;
    for (final (a, b) in lines) {
      canvas.drawLine(a, b, line);
    }
    for (var i = 0; i < points.length; i++) {
      paintAnchorMark(canvas, points[i], driven[i] ? drivenColour : colour);
    }
    for (final at in lit) {
      canvas.drawCircle(
          at, 4, Paint()..color = colour.withValues(alpha: 0.35));
      paintAnchorMark(canvas, at, colour, reach: 10);
    }
  }

  @override
  bool shouldRepaint(_PointsPainter old) =>
      old.colour != colour ||
      old.drivenColour != drivenColour ||
      !listEquals(old.points, points) ||
      !listEquals(old.driven, driven) ||
      !listEquals(old.lines, lines) ||
      !listEquals(old.lit, lit);
}
