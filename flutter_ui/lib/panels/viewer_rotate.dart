// The Rotation tool (docs/07 §1.7): the curved pointer, and the drag
// that turns whatever is selected about its own anchor point.
//
// **In plain terms.** With this tool in hand the pointer becomes a curved arrow
// — the mark After Effects uses — and dragging anywhere over the picture turns
// the selected layer(s). It turns them about their **anchor point**, which is
// the whole reason the anchor exists: it is the pin the layer spins on. Holding
// Shift locks the turn to 45° steps.
//
// A 3D layer, a light or a camera gets a ring per axis round its anchor,
// drawn through the camera (viewer_gizmo_3d.dart). A drag on a ring turns
// about that axis, and a drag off them turns the layer freely, as After
// Effects does. The turn goes on the Orientation, as After Effects' Rotation
// tool does by default, or, set to Rotation, on X, Y and Z Rotation, where a
// Local ring turns its own one.
//
// **Why the pointer is painted rather than picked.** No operating system ships a
// "rotate" cursor, and Flutter can only ask for cursors the platform has. So the
// system pointer is hidden over the picture and this draws its own — which is
// also what makes it able to *turn*: the arc leans the way the layer would turn
// from where the pointer is, sharper at a corner and shallower along an edge, so
// the pointer itself says which way the drag will go. That is a real cursor
// behaviour we could not otherwise have, and the only reason hiding the system
// one is worth it.
//
// The arithmetic — which way the arc leans, how tight it is, and what angle a
// drag has swept — is pure and tested; the widget only listens and commits.

import '../state/preview_throttle.dart';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart'
    show sampledOrientation, sampledScalar;
import '../state/staged_edit.dart';
import '../state/tools.dart' show GizmoAxes, RotateSets;
import '../theme/materials.dart' show Materials;
import '../widgets/controls.dart' show ThemeScope;
import 'viewer_animation.dart';
import '../widgets/drag_escape.dart';
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'viewer_anchor.dart' show constrainToAxis;
import 'viewer_gizmo.dart';
import 'viewer_gizmo_3d.dart';
import 'viewer_tool_cursor.dart';

/// How wide the drawn pointer's arc is, in radians: shallow when the pointer is
/// out along an edge, tight when it is out towards a corner.
///
/// The difference is the whole point of the two shapes. An edge is a *direction*
/// — the layer turns past you — so the arc is long and lazy; a corner is a
/// *pivot*, where both axes are turning at once, so the arc closes up. After
/// Effects draws the same distinction, and it is what tells you where you are on
/// the layer without looking away from the picture.
const double rotateCursorEdgeSweep = 1.1;
const double rotateCursorCornerSweep = 2.1;

/// How many positions the pointer takes: the four edges and the four corners,
/// and nothing between.
///
/// It used to lean by a continuously varying angle, which was true to the
/// geometry and worse to read — a mark that is never twice the same shape is a
/// mark the eye has to re-read every time. Eight settled shapes are eight things
/// to recognise, and the one that is showing says which quarter of the layer the
/// pointer is in, which is all it was ever telling you.
const int rotateCursorPositions = 8;

/// The radius the arc is drawn at, in screen pixels. A cursor, so a fixed size
/// on screen at any magnification.
const double rotateCursorRadius = 9;

/// How the rotation pointer is drawn at [pointer] for [box].
///
/// [angle] is the direction the arc faces, in radians, **snapped to one of the
/// eight compass points of the layer's own box** — north, north-east, east and
/// round. [sweep] follows from which of the eight it landed on: the four edges
/// take the long lazy arc, the four corners the tight one. So the pointer has
/// eight settled shapes rather than a continuum, and which one is showing says
/// which part of the layer you are over.
///
/// The compass is the *layer's*, not the screen's: it is measured in layer
/// space, so "the top-right corner" stays the top-right corner of the layer when
/// the layer is turned upside down, and the drawn arc turns with it.
///
/// With no box — nothing selected — there is nothing to lean round, so the arc
/// takes the edge shape and points up: a pointer that says "rotate" without
/// claiming a direction it cannot know.
({double angle, double sweep}) rotateCursorFor({
  required Offset pointer,
  LayerBox? box,
}) {
  const up = (angle: -math.pi / 2, sweep: rotateCursorEdgeSweep);
  if (box == null) return up;
  final rect = box.frameRect;
  final w = rect.width;
  final h = rect.height;
  if (w <= 0 || h <= 0) return up;

  // Where the pointer is over the box, in halves-of-the-box from its middle:
  // (0, 0) dead centre, (1, 1) the bottom-right corner. Normalising by the
  // box's own size is what makes "corner" mean the corner rather than 45° on
  // screen, which on a wide layer is nowhere near one.
  final p = box.map.layerOf(pointer) - rect.topLeft;
  final a = (p.dx / w - 0.5) * 2;
  final b = (p.dy / h - 0.5) * 2;
  if (a.abs() < 1e-9 && b.abs() < 1e-9) return up;

  final step =
      (math.atan2(b, a) / (2 * math.pi / rotateCursorPositions)).round();
  final settled = step * 2 * math.pi / rotateCursorPositions;
  final sweep = step.isOdd ? rotateCursorCornerSweep : rotateCursorEdgeSweep;

  // Back out to a screen direction through the box's own map, so the settled
  // direction is drawn where that part of the layer actually is.
  final centre = box.map.toScreen(rect.center.dx, rect.center.dy);
  final outward = box.map.toScreen(
    rect.center.dx + w / 2 * math.cos(settled),
    rect.center.dy + h / 2 * math.sin(settled),
  );
  final radial = outward - centre;
  if (radial.distance < 1e-6) return (angle: up.angle, sweep: sweep);
  return (angle: math.atan2(radial.dy, radial.dx), sweep: sweep);
}

class ViewerRotateLayer extends StatefulWidget {
  /// Whether the tool is armed. Inert otherwise — no pointer taken, no cursor
  /// hidden.
  final bool active;

  final CompositionReference comp;
  final LumitUiState uiState;

  /// Every layer with its box, top first — for the click that selects and for
  /// the anchors the turn happens about.
  final List<LayerBox> boxes;

  final Color mark;
  final Color outline;

  final VoidCallback onChanged;

  const ViewerRotateLayer({
    super.key,
    required this.active,
    required this.comp,
    required this.uiState,
    required this.boxes,
    required this.mark,
    required this.outline,
    required this.onChanged,
  });

  @override
  State<ViewerRotateLayer> createState() => _ViewerRotateLayerState();
}

class _ViewerRotateLayerState extends State<ViewerRotateLayer> {
  Offset? _pointer;

  /// Where the turn is measured from: the point the pointer went *down*, not
  /// where the framework recognised the drag.
  ///
  /// The same trap the gizmo's handles fell into: a pan is only
  /// recognised after the pointer has travelled its slop, so `DragStartDetails`
  /// is already some way round the circle — and every turn came out short by
  /// however far that was.
  Offset? _from;
  Offset? _downAt;

  /// Each selected layer's rotation when the drag began, by layer id. Captured
  /// once: every update adds the swept angle to *these*, so a drag that goes
  /// out and comes back leaves the layer where it started rather than
  /// accumulating a little error each frame.
  final Map<String, double> _startRotations = {};
  double _swept = 0;

  /// A turn of a 3D layer: the rings it is measured on as they stood when it
  /// began, the ring in hand (none for a free turn), and each selected 3D
  /// layer's box, X, Y and Z Rotation and Orientation then.
  Gizmo3d? _rings;
  RingTurn? _ring;
  final Map<UuidValue, (LayerBox, Vec3, Vec3)> _start3d = {};

  /// Where the drag last turned each of them, which the next move winds its
  /// values to so they never jump part way through.
  final Map<UuidValue, _Turn> _last3d = {};

  int? _hotRing;

  bool _drivenRing = false;

  final StagedEdit _tick = StagedEdit();
  final _throttle=PreviewThrottle();
  final DragEscape _escape = DragEscape();

  @override
  void dispose() {
    _throttle.cancel(); _tick.cancel();
    // A drag interrupted by the panel going away must not leave the boxes
    // turned to an angle nothing is committing.
    widget.uiState.liveRotations.value = const {};
    if (_rings != null) widget.uiState.liveTransforms.value = const {};
    super.dispose();
  }

  List<LayerBox> get _selected {
    final ids = widget.uiState.selectedLayerIds;
    if (ids.isEmpty) return const [];
    return [for (final box in widget.boxes) if (ids.contains(box.id)) box];
  }

  /// The box the pointer's shape leans round: the layer being turned, or — with
  /// nothing selected — the one under the pointer, so the cursor still reads as
  /// "this is what you would be turning".
  LayerBox? _shapeBox(Offset at) {
    final selected = _selected;
    if (selected.isNotEmpty) return selected.first;
    return layerAtPoint(widget.boxes, at);
  }

  bool _turnDriven(LayerBox box) {
    final tf = box.transform;
    final depth = tf?.depth;
    return tf != null &&
        [
          tf.rotationX,
          tf.rotationY,
          tf.rotation,
          if (depth != null) ...[
            depth.orientationX,
            depth.orientationY,
            depth.orientationZ
          ],
        ].any((s) => s is BridgeScalar_Expression);
  }

  /// The rings round [box]'s anchor, null for a 2D layer.
  Gizmo3d? _ringsOf(LayerBox box) {
    final tf = box.transform;
    if (!box.map.projected || tf == null) return null;
    final outside = box.map.depth?.outside;
    // Turning the Orientation, a Local ring turns about the layer's own axis;
    // turning the rotations, about the axis that rotation turns about.
    final rows = widget.uiState.tools.rotateSets == RotateSets.rotation;
    return Gizmo3d.of(box.map,
        at: (box.map.px, box.map.py, box.map.depth!.z),
        local: localAxesOfBox(box),
        turns: rows
            ? [
                for (final a in rotationAxes(turnOfBox(box),
                    ae: box.map.depth?.aeOrder ?? false))
                  outside == null ? a : turned3(outside, a)
              ]
            : null,
        mode: widget.uiState.tools.axes);
  }

  LayerBox? get _primary => primary3d(
      _selected, widget.uiState.selectedLayer.value?.internallayerId);

  Gizmo3d? get _shownRings {
    if (widget.uiState.pickedPart.value != null) return null;
    final first = _primary;
    return first == null ? null : _ringsOf(first);
  }

  bool get _shownDriven {
    final first = _primary;
    return first != null && _turnDriven(first);
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.active) return const SizedBox.shrink();
    final t = ThemeScope.of(context).theme;
    final at = _pointer;
    final shape = at == null
        ? null
        : rotateCursorFor(pointer: at, box: _shapeBox(at));
    final rings = _shownRings;
    final driven = _shownDriven;

    return Positioned.fill(
      // The system pointer is hidden, because what replaces it is drawn below —
      // and a system arrow sitting inside the curved mark would read as two
      // pointers.
      child: DrawnPointerRegion(
        cursor: _drivenRing
            ? SystemMouseCursors.forbidden
            : SystemMouseCursors.none,
        onPointer: (at) => setState(() {
          _pointer = at;
          if (_from == null) {
            final hot = at == null
                ? null
                : _shownRings?.pick(at, turning: true)?.axis;
            _drivenRing = hot != null && driven;
            _hotRing = driven ? null : hot;
          }
        }),
        child: Listener(
          onPointerDown: (event) => _downAt = event.localPosition,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
          // Clicking picks what to turn, exactly as it does with the Selection
          // tool: a rotation tool you cannot choose a layer with would send you
          // back to the toolbar between every turn.
            onTapUp: _onTapUp,
            onPanStart: _onPanStart,
            onPanUpdate: _onPanUpdate,
            onPanEnd: (_) => _onPanEnd(),
            onPanCancel: _onPanCancel,
            child: CustomPaint(
              painter: _RotateCursorPainter(
                // The system's no-entry sign stands in for the drawn pointer.
                at: _drivenRing ? null : at,
                angle: shape?.angle ?? 0,
                sweep: shape?.sweep ?? rotateCursorEdgeSweep,
                mark: widget.mark,
                outline: widget.outline,
                rings: rings,
                ringTint: driven ? t.port.number : null,
                hotRing: _hotRing,
                heldRing: _ring?.axis,
                readout: _rings == null ? const [] : _readout(),
                readoutStyle: t.small.copyWith(color: t.textPrimary),
                plate: t.m,
              ),
            ),
          ),
        ),
      ),
    );
  }

  void _onTapUp(TapUpDetails details) {
    final hit = layerAtPoint(widget.boxes, details.localPosition);
    if (hit == null) {
      widget.uiState.clearSelection();
      return;
    }
    if (hit.isClip) return;
    if (HardwareKeyboard.instance.isShiftPressed) {
      widget.uiState.toggleSelected(hit.layer);
    } else {
      widget.uiState.setSelection([hit.layer]);
    }
  }

  void _onPanStart(DragStartDetails details) {
    _escape.begin(_drop);
    final from = _downAt ?? details.localPosition;
    _swept = 0;
    _startRotations.clear();
    _start3d.clear();
    _last3d.clear();
    // A layer whose parent turns too turns with it, and only once.
    final riders = ridingAlong(
        widget.uiState.selectedLayerIds, widget.uiState.model.heldLayers);
    final rings = _shownDriven ? null : _shownRings;
    if (rings != null) {
      final first = primary3d(
          _selected, widget.uiState.selectedLayer.value?.internallayerId)!;
      for (final box in [first, ..._selected]) {
        // A 2D layer selected with them takes the Z ring's turn.
        final flat = !box.map.projected &&
            !box.marker &&
            box.transform != null &&
            box.transform!.rotation is! BridgeScalar_Expression;
        if (flat || (_ringsOf(box) != null && !_turnDriven(box))) {
          _start3d[box.id] ??= (box, turnOfBox(box), _orientationOf(box));
        }
      }
      _start3d.removeWhere((id, _) => riders.contains(id));
      final ring = rings.pick(from, turning: true);
      setState(() {
        _rings = rings;
        _ring = ring == null ? null : RingTurn(rings, ring.axis, from);
        _from = from;
        _pointer = details.localPosition;
      });
      return;
    }
    for (final box in _selected) {
      if (box.scalable &&
          !riders.contains(box.id) &&
          !(box.map.projected && _turnDriven(box))) {
        _startRotations[box.id.uuid] = box.rotationDegrees;
      }
    }
    setState(() {
      _from = from;
      _pointer = details.localPosition;
    });
  }

  void _onPanUpdate(DragUpdateDetails details) {
    setState(() => _pointer = details.localPosition);
    if (!_escape.running) return;
    if (_rings != null) return _preview3d();
    final turned = _rotations();
    // What the boxes over the picture are drawn at while the turn is in flight.
    // Published for every selected layer, not only the one that
    // previews: the wireframe follows the pointer whether or not the picture
    // underneath can.
    widget.uiState.liveRotations.value = {
      for (final (box, degrees) in turned) box.id: degrees,
    };
    if (turned.length != 1) return;
    // One layer previews live, as everywhere else: the engine patches a single
    // layer's transform into its clone of the document, so a set being turned
    // shows on release. The boxes turn either way.
    final (box, degrees) = turned.single;
    _throttle.request(() {
      try {
        widget.comp.renderFrameWithTransformPreview(
          occurrence: box.placement?.editTarget.occurrence,
          clip: box.clipId,
          frame: widget.uiState.playheadFrame.value,
          scale: widget.uiState.viewerScale,
          layer: box.layer,
          transform: transformWith(box.currentTransform, rotation: degrees),
        );
      } catch (_) {
        // A preview is a courtesy; the turn still lands.
      }
    });
  }

  void _write(List<(LayerBox, double)> turned) {
    asOneUndoStep(
      turned.length > 1
          ? Provider.of<LumitState>(context, listen: false).project
          : null,
      () {
        for (final (box, degrees) in turned) {
          try {
            final value = viewerValue(widget.uiState, box.animationOwner,
                box.transform?.rotation ?? BridgeScalar.static_(degrees),
                degrees, box.compositionIn(widget.comp), box.frameIn(widget.uiState.playheadFrame.value));
            box.edit(widget.uiState,
                (layer) => box.writeTransform(layer,
              props: const [BridgeTransformProp.rotation],
              values: [value],
            ));
          } catch (_) {
            // A layer deleted mid-drag. The rest still turn.
          }
        }
      },
    );
  }

  void _onPanCancel() {
    if (_escape.end()) _drop();
  }

  void _drop() {
    _tick.cancel();
    widget.uiState.liveRotations.value = const {};
    if (_rings != null) widget.uiState.liveTransforms.value = const {};
    setState(() {
      _from = null;
      _rings = null;
      _ring = null;
      _startRotations.clear();
      _start3d.clear();
      _last3d.clear();
    });
  }

  void _onPanEnd() {
    if (!_escape.end()) return;
    if (_rings != null) return _end3d();
    final turned = _rotations();
    // The document is about to hold the angle itself, so the in-flight one has
    // to go — a stale entry here would keep the box turned past the commit.
    widget.uiState.liveRotations.value = const {};
    _write(turned);
    _throttle.cancel(); _tick.cancel();
    setState(() {
      _from = null;
      _startRotations.clear();
    });
    if (turned.isNotEmpty) widget.onChanged();
  }

  /// Where every selected layer would be turned to, for the drag as it stands.
  ///
  /// The swept angle is measured about the **first** selected layer's anchor and
  /// applied to all of them, so a set turns as one gesture rather than each
  /// layer chasing a different angle from the same pointer. Each still turns
  /// about *its own* anchor, which is what the transform means.
  List<(LayerBox, double)> _rotations() {
    final from = _from;
    final to = _pointer;
    final selected = _selected;
    if (from == null || to == null || selected.isEmpty) return const [];
    _swept = sweptAbout(selected.first.anchorScreen,
        from: from, to: to, last: _swept);
    final uniform = HardwareKeyboard.instance.isShiftPressed;
    final out = <(LayerBox, double)>[];
    for (final box in selected) {
      final start = _startRotations[box.id.uuid];
      if (start == null) continue;
      out.add((
        box,
        rotationForDrag(
            swept: box.map.mirrored ? -_swept : _swept,
            current: start,
            uniform: uniform)
      ));
    }
    return out;
  }

  /// X, Y and Z Rotation and Orientation for each selected 3D layer, for the
  /// drag as it stands. The layer is turned about an axis in space and the
  /// Orientation, or the rotations, follow; set to Rotation, a Local ring
  /// changes that ring's one value. Shift turns in 45° steps, and keeps a free
  /// turn to the way the pointer has gone furthest.
  Map<UuidValue, _Turn> _turns3d() {
    final from = _from, to = _pointer, rings = _rings;
    if (from == null || to == null || rings == null) return const {};
    final shift = HardwareKeyboard.instance.isShiftPressed;
    final ring = _ring;
    final swept = ring?.sweptTo(to) ?? 0;
    const step = math.pi / 4;
    final local = widget.uiState.tools.axes == GizmoAxes.local;
    final out = <UuidValue, _Turn>{};
    for (final MapEntry(key: id, value: (box, start, orientation))
        in _start3d.entries) {
      if (!box.map.projected) {
        final own = box.map.mirrored ? -swept : swept;
        final by =
            shift && !local ? (own / step).roundToDouble() * step : own;
        var value = start.$3 + (ring?.axis == 2 ? by * 180 / math.pi : 0);
        if (shift && local && ring?.axis == 2) {
          value = (value / 45).roundToDouble() * 45;
        }
        out[id] = ((start.$1, start.$2, value), orientation);
        continue;
      }
      final rows = widget.uiState.tools.rotateSets == RotateSets.rotation;
      if (rows && ring != null && local) {
        final was = [start.$1, start.$2, start.$3];
        var value = was[ring.axis] + swept * 180 / math.pi;
        if (shift) value = (value / 45).roundToDouble() * 45;
        was[ring.axis] = value;
        out[id] = ((was[0], was[1], was[2]), orientation);
        continue;
      }
      // Each layer about the same axis in its own parent's space, the turn
      // going on its Orientation or its rotations, as the tool is set.
      final own = _ringsOf(box) ?? rings;
      final outside = box.map.depth?.outside ?? turnOfAe(orientation);
      final ae = box.map.depth?.aeOrder ?? false;
      _Turn about(_Turn was, Vec3 axis, double by) {
        if (rows) {
          return (
            rowsAbout(outside, was.$1, axis, by,
                ae: ae, near: _last3d[id]?.$1),
            orientation,
          );
        }
        // Each turn changes what is outside the rotations, so a second one is
        // measured from the first.
        final turned =
            orientedAbout(outside, was.$2, axis, by, near: _last3d[id]?.$2);
        return (was.$1, turned);
      }

      if (ring != null) {
        final by = shift ? (swept / step).roundToDouble() * step : swept;
        out[id] = about((start, orientation), own.turns[ring.axis], by);
        continue;
      }
      // Off the rings: across the screen turns about the screen's up, and
      // down it about its right, so the near side follows the pointer.
      var d = to - from;
      if (shift) d = constrainToAxis(d);
      const perPixel = 0.5 * math.pi / 180;
      if (rows) {
        final across = about((start, orientation), own.viewY, -d.dx * perPixel);
        out[id] = about(across, own.viewX, d.dy * perPixel);
        continue;
      }
      final across = turnAbout(own.viewY, -d.dx * perPixel);
      final down = turnAbout(own.viewX, d.dy * perPixel);
      out[id] = (
        start,
        eulerXyz(
            mul3(transpose3(mul3(outside, transpose3(turnOfAe(orientation)))),
                mul3(mul3(down, across), outside)),
            _last3d[id]?.$2 ?? orientation),
      );
    }
    return out;
  }

  void _preview3d() {
    final turned = _turns3d();
    _last3d.addAll(turned);
    final live = <UuidValue, BridgeTransform>{};
    for (final MapEntry(key: id, value: (turn, orientation))
        in turned.entries) {
      final tf = _start3d[id]?.$1.transform;
      if (tf == null) continue;
      live[id] = transformWith(tf,
          rotationX: turn.$1,
          rotationY: turn.$2,
          rotation: turn.$3,
          orientation: orientation);
    }
    widget.uiState.liveTransforms.value = live;
    _tick.tick(Provider.of<LumitState>(context, listen: false).project,
        () => _write3d(turned));
  }

  /// One op a layer for the values that changed, the lot as one undo step.
  /// A keyed value takes a key at the playhead, a still one stays still.
  void _end3d() {
    final Map<UuidValue, _Turn> turned =
        _from == null || _pointer == _from ? const {} : _turns3d();
    final landed = _write3d(turned);
    _throttle.cancel(); _tick.cancel();
    widget.uiState.liveTransforms.value = const {};
    setState(() {
      _from = null;
      _rings = null;
      _ring = null;
      _start3d.clear();
      _last3d.clear();
    });
    if (landed) widget.onChanged();
  }

  bool _write3d(Map<UuidValue, _Turn> turned) {
    var landed = false;
    asOneUndoStep(
      turned.length > 1
          ? Provider.of<LumitState>(context, listen: false).project
          : null,
      () {
        for (final MapEntry(key: id, value: (turn, orientation))
            in turned.entries) {
          final (box, start, was) = _start3d[id]!;
          final tf = box.transform!;
          final props = <BridgeTransformProp>[];
          final values = <BridgeScalar>[];
          for (final (prop, was, now) in [
            (BridgeTransformProp.rotationX, start.$1, turn.$1),
            (BridgeTransformProp.rotationY, start.$2, turn.$2),
            (BridgeTransformProp.rotation, start.$3, turn.$3),
            (BridgeTransformProp.orientationX, was.$1, orientation.$1),
            (BridgeTransformProp.orientationY, was.$2, orientation.$2),
            (BridgeTransformProp.orientationZ, was.$3, orientation.$3),
          ]) {
            if ((now - was).abs() < 1e-6) continue;
            final scalar = scalarOf(tf, prop);
            if (scalar == null) continue;
            props.add(prop);
            values.add(viewerValue(widget.uiState, box.animationOwner, scalar, now, box.compositionIn(widget.comp), box.frameIn(widget.uiState.playheadFrame.value)));
          }
          if (props.isEmpty) continue;
          try {
            box.layer.setTransforms(props: props, values: values);
            landed = true;
          } catch (_) {
            // A layer deleted mid-drag. The rest still turn.
          }
        }
      },
    );
    return landed;
  }

  List<String> _readout() {
    if (_start3d.isEmpty) return const [];
    final MapEntry(key: id, value: (_, start, was)) = _start3d.entries.first;
    final now = _turns3d()[id];
    if (now == null) return const [];
    final (turn, orientation) = now;
    List<String> lines(String label, Vec3 from, Vec3 to) {
      final d = [to.$1 - from.$1, to.$2 - from.$2, to.$3 - from.$3];
      if (d.every((v) => v.abs() < 0.05)) return const [];
      return [
        label,
        for (var i = 0; i < 3; i++)
          if (d[i].abs() >= 0.05)
            '${'xyz'[i]}  ${gizmoAmount(d[i], unit: '°')}',
      ];
    }

    final moved = [
      ...lines(l10n.transformOrientation, was, orientation),
      ...lines(l10n.transformRotation, start, turn),
    ];
    return moved.isEmpty ? [l10n.transformRotation] : moved;
  }

  /// [box]'s Orientation as it stands, nought on a layer with none.
  Vec3 _orientationOf(LayerBox box) {
    final d = box.transform?.depth;
    if (d == null) return (0, 0, 0);
    final time = widget.uiState.timeOn(box.layer, widget.comp);
    double read(BridgeScalar s) => switch (s) {
          BridgeScalar_Static(:final field0) => field0,
          _ => sampledScalar(s, time, on: box.layer),
        };
    return sampledOrientation(
            d.orientationX, d.orientationY, d.orientationZ, time) ??
        (read(d.orientationX), read(d.orientationY), read(d.orientationZ));
  }
}

/// X, Y and Z Rotation, and the Orientation.
typedef _Turn = (Vec3, Vec3);

/// The curved-arrow pointer, drawn at the pointer's own position.
///
/// Two passes: a thicker stroke in the outline colour and the mark over it, so
/// it stays readable over black, over white and over anything between — the
/// same trick every operating system's own cursors use.
class _RotateCursorPainter extends CustomPainter {
  final Offset? at;
  final double angle;
  final double sweep;
  final Color mark;
  final Color outline;

  final Gizmo3d? rings;
  final Color? ringTint;
  final int? hotRing;
  final int? heldRing;
  final List<String> readout;
  final TextStyle readoutStyle;
  final Materials plate;

  const _RotateCursorPainter({
    required this.at,
    required this.angle,
    required this.sweep,
    required this.mark,
    required this.outline,
    this.rings,
    this.ringTint,
    this.hotRing,
    this.heldRing,
    this.readout = const [],
    required this.readoutStyle,
    required this.plate,
  });

  @override
  void paint(Canvas canvas, Size size) {
    if (rings case final rings?) {
      paintGizmo3d(
        canvas,
        rings,
        turning: true,
        neutral: mark,
        outline: outline,
        hot: hotRing == null ? null : (kind: GizmoKind.ring, axis: hotRing!),
        held: heldRing == null ? null : (kind: GizmoKind.ring, axis: heldRing!),
        tint: ringTint,
      );
    }
    final centre = at;
    if (centre == null) return;
    paintGizmoReadout(canvas, centre, readout,
        style: readoutStyle, m: plate);
    canvas.save();
    canvas.translate(centre.dx, centre.dy);
    // The arc is drawn round the pointer and turned so its middle faces away
    // from the anchor: the curve then always reads as "round the pivot".
    canvas.rotate(angle);
    paintTwoPassStroke(outline, mark, (paint) => _draw(canvas, paint),
        outlineWidth: 3.4, markWidth: 1.6, rounded: true);
    canvas.restore();
  }

  void _draw(Canvas canvas, Paint paint) {
    final rect = Rect.fromCircle(center: Offset.zero, radius: rotateCursorRadius);
    canvas.drawArc(rect, -sweep / 2, sweep, false, paint);

    for (final end in [-sweep / 2, sweep / 2]) {
      final point = Offset(
        math.cos(end) * rotateCursorRadius,
        math.sin(end) * rotateCursorRadius,
      );
      final direction = end < 0 ? -1.0 : 1.0;
      final tangent =
          Offset(-math.sin(end), math.cos(end)) * direction;
      final normal = Offset(-tangent.dy, tangent.dx);
      const head = 4.0;
      canvas.drawLine(
          point, point - tangent * head + normal * head * 0.6, paint);
      canvas.drawLine(
          point, point - tangent * head - normal * head * 0.6, paint);
    }
  }

  @override
  bool shouldRepaint(_RotateCursorPainter old) =>
      old.at != at ||
      old.angle != angle ||
      old.sweep != sweep ||
      old.mark != mark ||
      old.outline != outline ||
      old.rings != rings ||
      old.ringTint != ringTint ||
      old.hotRing != hotRing ||
      old.heldRing != heldRing ||
      old.readout.join() != readout.join();
}
