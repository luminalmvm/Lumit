import 'effect_param_row_frb.dart' show scalarValueAt;
// The Puppet tools over the picture: the mesh ghost, the pins, and the gestures
// that place and move them (docs/impl/puppet.md §5, docs/07 §1.7).
//
// **In plain terms.** With a puppet tool in hand, a thin wireframe appears over
// the **selected layer**: that is the mesh, a net of small triangles laid over
// everything the layer draws. Clicking on it drives a pin in. Dragging a pin
// takes that spot of the picture with it, and the mesh bends to follow — every
// triangle turning and sliding rather than stretching, which is what makes an
// arm bend at the elbow instead of smearing.
//
// Four kinds of pin, one per tool. A **position** pin moves a spot. A **starch**
// pin stiffens the region round it. An **overlap** pin says which part draws in
// front where the picture folds over itself. A **bend** pin turns and scales the
// region round it without travelling — so a hand waves from the wrist.
//
// **The wireframe is the engine's own mesh, not a copy.** No triangle is in the
// document or in a project file; the render builds the mesh from the layer's
// alpha and leaves the one it just used where this can read it
// ([PuppetGhosts]). So the wireframe cannot disagree with the pixels, and a
// hover asks the engine nothing at all.
//
// **Two refusals, both calm.** A click on a layer with nothing opaque under it,
// and a click outside the mesh, are refused with a line in the status area and
// no dialogue — and no block is made, so nothing has to be undone.
//
// **One gesture is one undo step.** A pin is placed with one op, which for the
// first pin is the block and the pin together; a drag commits once on release,
// through the ordinary property rules, so with the stopwatch on a keyframe
// lands where every other keyframe does.

import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/puppet.dart';
import 'package:lumit_flutter/state/dock.dart' show Panel;
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/puppet_ghost.dart';
import '../state/staged_edit.dart';
import '../widgets/controls.dart';
import '../widgets/escape_ladder.dart';
import 'graph_maths.dart' show evaluateScalar;
import 'viewer_animation.dart';
import 'layer_fold_frb.dart' show puppetPinCopy;
import '../shell/theme_name_dialog.dart' show askThemeName;
import 'timeline_extras_frb.dart' show showMenuAt;
import 'viewer_gizmo.dart';
import 'viewer_menus.dart';
import 'viewer_layer_map.dart';
import 'viewer_tool_cursor.dart';

/// How near, in screen pixels, the pointer has to be to take hold of a pin.
const double puppetPinGrab = 9;

const double puppetPinRadius = 4;

BridgePuppetPinKind puppetKindFor(ToolMode tool) => switch (tool) {
      ToolMode.puppetStarch => BridgePuppetPinKind.starch,
      ToolMode.puppetOverlap => BridgePuppetPinKind.overlap,
      ToolMode.puppetBend => BridgePuppetPinKind.bend,
      _ => BridgePuppetPinKind.position,
    };

String puppetKindLabel(BridgePuppetPinKind kind) => switch (kind) {
      BridgePuppetPinKind.position => l10n.puppetPinPosition,
      BridgePuppetPinKind.starch => l10n.puppetPinStarch,
      BridgePuppetPinKind.overlap => l10n.puppetPinOverlap,
      BridgePuppetPinKind.bend => l10n.puppetPinBend,
    };

Offset puppetPinAt(BridgePuppetPin pin, {double seconds = 0}) => Offset(
      evaluateScalar(pin.x, seconds),
      evaluateScalar(pin.y, seconds),
    );

class ViewerPuppetLayer extends StatefulWidget {
  /// Whether a puppet tool is armed. Inert otherwise — and standing down is
  /// what takes the mesh preview off the render.
  final bool active;

  final ToolMode tool;
  final LumitState state;
  final LumitUiState uiState;
  final CompositionReference comp;

  /// Every layer with its box, top first — for the layer being pinned and the
  /// map that turns the pointer into layer coordinates.
  final List<LayerBox> boxes;

  final VoidCallback onChanged;

  final ViewerMenuHost menus;

  const ViewerPuppetLayer({
    super.key,
    required this.active,
    required this.tool,
    required this.state,
    required this.uiState,
    required this.comp,
    required this.boxes,
    required this.onChanged,
    required this.menus,
  });

  @override
  State<ViewerPuppetLayer> createState() => _ViewerPuppetLayerState();
}

class _ViewerPuppetLayerState extends State<ViewerPuppetLayer> {
  /// The engine's mesh for the layer being pinned, held against the frame and
  /// the document so a hover asks nothing.
  final PuppetGhosts _ghosts = PuppetGhosts();

  Offset? _pointer;

  /// The pin being dragged, and where the press landed. The framework only
  /// reports a drag once it has travelled its slop, and a drag that began 18 px
  /// along is the wrong drag.
  UuidValue? _dragging;
  LayerBox? _dragBox;
  Offset? _downAt;
  final StagedEdit _tick = StagedEdit();

  /// Where the dragged pin is now, in layer pixels — what the overlay draws
  /// while the pointer is down. The document still holds where it was.
  Offset? _dragTo;
  Offset _grip = Offset.zero;

  double? _dragRotation;
  double? _dragScale;

  /// What was last asked of the render's mesh preview, so arming it is a state
  /// change rather than something a rebuild does (no bridge calls in a rebuild
  /// path).
  ///
  /// It starts at "no layer", which is the truth: this widget is mounted with
  /// every Viewer whether or not a puppet tool is in hand, and standing down a
  /// preview nobody armed would be a bridge call for nothing on every panel that
  /// opens.
  ({UuidValue? layer, double density, double expansion}) _armed =
      (layer: null, density: 0, expansion: 0);

  late (double, double) _options;

  void _listen() {
    final tools = widget.uiState.tools;
    _options = (tools.puppetDensity, tools.puppetExpansion);
    tools.addListener(_onToolsChanged);
    widget.uiState.playing.addListener(_syncPreview);
  }

  VoidCallback? _escapeRelease;

  @override
  void initState() {
    super.initState();
    widget.uiState.penKeys.add(_onKey);
    _escapeRelease = EscapeLadder.register(EscapeRung.gesture, _escape);
    _listen();
    WidgetsBinding.instance.addPostFrameCallback((_) => _syncPreview());
  }

  @override
  void didUpdateWidget(ViewerPuppetLayer old) {
    super.didUpdateWidget(old);
    if (old.uiState != widget.uiState) {
      old.uiState.tools.removeListener(_onToolsChanged);
      old.uiState.playing.removeListener(_syncPreview);
      _listen();
    }
    WidgetsBinding.instance.addPostFrameCallback((_) => _syncPreview());
  }

  @override
  void dispose() {
    widget.uiState.tools.removeListener(_onToolsChanged);
    widget.uiState.playing.removeListener(_syncPreview);
    HardwareKeyboard.instance.removeHandler(_onKey);
    _escapeRelease?.call();
    _escapeRelease = null;
    // The preview is one flag in the engine, and leaving it set would keep a
    // layer's mesh being rebuilt for an overlay nobody is drawing.
    if (_armed.layer != null) {
      try {
        disarmPuppetPreview();
      } catch (_) {
      }
    }
    _tick.cancel();
    super.dispose();
  }

  /// Tell the render which layer wants a mesh, and at what density.
  ///
  /// This is what makes the **first** pin placeable: until a layer has a puppet
  /// there is no mesh to aim at, and the render builds one only because it was
  /// asked to. Guarded by what was last asked, so the rebuild that follows every
  /// movement of the pointer crosses the bridge exactly zero times.
  void _syncPreview() {
    if (!mounted) return;
    final tools = widget.uiState.tools;
    final box = widget.active && !widget.uiState.playing.value ? _target : null;
    final next = box == null
        ? (layer: null, density: 0.0, expansion: 0.0)
        : (
            layer: box.clipId ?? box.id,
            density: tools.puppetDensity,
            expansion: tools.puppetExpansion,
          );
    if (_armed == next) return;
    _armed = next;
    try {
      if (box == null) {
        disarmPuppetPreview();
      } else {
        box.toolOwner.armPuppetPreview(
          density: tools.puppetDensity,
          expansion: tools.puppetExpansion,
        );
        widget.uiState.requestFrame();
      }
    } catch (_) {
    }
  }

  /// A tool option moved, or a tool was picked.
  ///
  /// The document edit lives **here and not in [_syncPreview]**, which
  /// `didUpdateWidget` calls in the middle of the parent's build: an op
  /// committed there would refresh the read model mid-build, which is the one
  /// thing Flutter will not have. A toolbar drag is never in a build.
  void _onToolsChanged() {
    _syncPreview();
    final tools = widget.uiState.tools;
    final was = _options;
    _options = (tools.puppetDensity, tools.puppetExpansion);
    if (_options == was) return;
    final box = widget.active ? _target : null;
    if (box == null) return;
    // The mesh a puppeted layer already has is built from the numbers on its own
    // block, so the options are only live on it if they are written there — the
    // "re-meshing on commit" rule. One-way: the block takes what the toolbar
    // says, and the toolbar never reads it back.
    try {
      _pushMeshOptions(box, was);
    } catch (_) {
    }
  }

  void _pushMeshOptions(LayerBox box, (double, double) was) {
    final tools=widget.uiState.tools;
    final puppet = box.puppet;
    if (puppet == null) return;
    if (puppet.density == tools.puppetDensity &&
        puppet.expansion == tools.puppetExpansion) {
      return;
    }
    _edit(box, (layer) {
      final current = layer.getPuppet();
      if (current == null) return;
      layer.setPuppet(puppet: BridgePuppet(
        referenceTime: current.referenceTime,
        density: tools.puppetDensity,
        expansion: tools.puppetExpansion,
        pins: current.pins,
      ));
    });
  }

  LayerBox? get _target =>
      primarySelectedBox(widget.boxes, widget.uiState.selectedLayerIds);

  bool _edit(LayerBox box, void Function(LayerReference) write) {
    final target = _target;
    if (target?.toolOwner != box.toolOwner || target?.placement?.target != box.placement?.target) {
      return false;
    }
    final changed = box.edit(widget.uiState, write);
    if (changed) widget.onChanged();
    return changed;
  }

  bool _editPin(LayerBox box, UuidValue id,
      void Function(LayerReference, UuidValue) write) {
    if (box.puppet?.pins.any((pin) => pin.id == id) != true) return false;
    return _edit(box, (layer) => write(layer, box.member(layer, id)));
  }

  /// Escape abandons the drag in flight — the ladder's gesture rung, so it is
  /// taken back before a menu closes.
  bool _escape() {
    if (!widget.active || _dragging == null) return false;
    setState(_clearDrag);
    return true;
  }

  void _clearDrag() {
    _tick.cancel();
    _dragging = null;
    _dragBox = null;
    _dragTo = null;
    _dragRotation = null;
    _dragScale = null;
  }

  /// `Delete` removes the pin under the cursor — the note's own rule, and the
  /// reason it is the pointer rather than a selection that decides: a pin is
  /// aimed at on the picture, and there is nowhere else to aim from.
  bool _onKey(KeyEvent event) {
    if (!widget.active ||
        event is! KeyDownEvent ||
        widget.uiState.activePanel != Panel.viewer) {
      return false;
    }
    if (event.logicalKey != LogicalKeyboardKey.delete &&
        event.logicalKey != LogicalKeyboardKey.backspace) {
      return false;
    }
    final box = _target;
    final at = _pointer;
    if (box == null || at == null) return false;
    final pin = _pinNear(box, at);
    if (pin == null) return false;
    try {
      return _editPin(box, pin.id, (layer, id) => layer.deletePuppetPin(id: id));
    } catch (_) {
      return false;
    }
  }

  BridgePuppetPin? _pinNear(LayerBox box, Offset screen) {
    BridgePuppetPin? best;
    var nearest = puppetPinGrab;
    for (final pin in box.puppet?.pins ?? const <BridgePuppetPin>[]) {
      final at = puppetPinAt(pin, seconds: _secondsAt(box));
      final d = (box.map.toScreen(at.dx, at.dy) - screen).distance;
      if (d <= nearest) {
        nearest = d;
        best = pin;
      }
    }
    return best;
  }

  double _secondsAt(LayerBox? box) {
    final placement = box?.placement;
    return (placement?.shownFrame() ?? widget.uiState.playheadFrame.value) /
        (placement?.fps ?? widget.uiState.model.heldFps);
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.active) return const SizedBox.shrink();
    final t = ThemeScope.of(context).theme;
    final box = _target;
    return Positioned.fill(
      // The hardware crosshair leads: a pin is driven into a pixel,
      // and the OS pointer is the one that moves at input rate.
      child: DrawnPointerRegion(
        cursor: SystemMouseCursors.precise,
        onPointer: (at) => setState(() => _pointer = at),
        child: Listener(
          onPointerDown: (event) => _downAt = event.localPosition,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapUp: _onTapUp,
            onSecondaryTapUp: _onSecondaryTapUp,
            onPanStart: _onPanStart,
            onPanUpdate: _onPanUpdate,
            onPanEnd: (_) => _onPanEnd(),
            onPanCancel: () => setState(_clearDrag),
            child: Stack(
              children: [
                // **Under a listener of its own**, as the solved point cloud
                // is. The mesh moves when a *frame* lands, and a frame
                // landing moves neither the document's revision nor the
                // playhead — so without this the wireframe would hold the pose
                // it had at the last edit and only catch up when something
                // else happened to rebuild the panel.
                Positioned.fill(
                  child: ListenableBuilder(
                    listenable: Listenable.merge([
                      widget.uiState.frameArrived, widget.uiState.playheadFrame,
                      widget.uiState.playing,
                    ]),
                    builder: (context, _) {
                      // Held against the layer, the frame the engine last
                      // delivered and the document's revision — the three
                      // things that can move the mesh — so this costs a
                      // comparison on a hover and a call on none of them.
                      _ghosts.refresh(
                        layer: widget.uiState.playing.value && box?.puppet == null
                            ? null
                            : box?.toolOwner,
                        generation: widget.uiState.frameArrived.value,
                        revision: widget.uiState.model.heldRevision,
                      );
                      return CustomPaint(
                        painter: PuppetOverlayPainter(
                          ghost: _ghosts.ghost,
                          map: box?.map,
                          pins: box?.puppet?.pins ?? const [],
                          seconds: _secondsAt(box),
                          dragging: _dragging,
                          dragTo: _dragTo,
                          comp: onClock(widget.comp, box?.layer),
                          frame: widget.uiState.playheadFrame.value,
                          mesh: t.hairline,
                          pin: t.accent,
                          outline: t.surface0,
                          mark: t.textPrimary,
                        ),
                      );
                    },
                  ),
                ),
                ToolPointer(
                  at: _pointer,
                  tool: widget.tool,
                  mark: t.textPrimary,
                  outline: t.surface0,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  /// A click drives a pin of the armed tool's kind in.
  ///
  /// The engine decides whether it may: it looks the point up in the *deformed*
  /// mesh — the one the user aimed at — and carries it back to where that spot
  /// sits at rest, which is where a pin is stored. A click with no mesh under
  /// it, or outside the one there is, comes back as a refusal, and the status
  /// line says which.
  void _onTapUp(TapUpDetails details) {
    final box = _target;
    if (box == null) {
      widget.state.postNotice(
          whyNotDrawnOn(widget.uiState) ?? l10n.selectALayerToPin);
      return;
    }
    // A click on a pin takes hold of it rather than stacking a second one on
    // top: two pins at the same spot fight each other in the solve for ever.
    if (_pinNear(box, details.localPosition) != null) return;
    final at = box.map.layerOf(details.localPosition);
    final kind = puppetKindFor(widget.tool);
    final number = (box.puppet?.pins.length ?? 0) + 1;
    try {
      if (box.placement == null) {
        switch (box.toolOwner.addPuppetPinAt(
          frame: widget.uiState.playheadFrame.value,
          kind: kind,
          name: '${puppetKindLabel(kind)} $number',
          x: at.dx,
          y: at.dy,
        )) {
          case BridgePuppetPinOutcome_Placed():
            widget.onChanged();
          case BridgePuppetPinOutcome_NoMesh():
            widget.state.postNotice(l10n.puppetNoMesh);
          case BridgePuppetPinOutcome_OutsideMesh():
            widget.state.postNotice(l10n.puppetOutsideMesh);
        }
        return;
      }
      final puppet = box.toolOwner.puppetWithPinAt(
        frame: box.frameIn(widget.uiState.playheadFrame.value),
        kind: kind,
        name: '${puppetKindLabel(kind)} $number',
        x: at.dx,
        y: at.dy,
      );
      _edit(box, (layer) {
        layer.setPuppet(puppet: BridgePuppet(
          referenceTime: puppet.referenceTime,
          density: puppet.density,
          expansion: puppet.expansion,
          pins: [
            for (final pin in puppet.pins.take(puppet.pins.length - 1))
              puppetPinCopy(pin, id: box.member(layer, pin.id)),
            puppet.pins.last,
          ],
        ));
      });
    } catch (_) {
      widget.state.postNotice(
        _ghosts.ghost == null ? l10n.puppetNoMesh : l10n.puppetOutsideMesh,
      );
    }
  }

  void _onSecondaryTapUp(TapUpDetails details) {
    final box = _target;
    final pin = box == null ? null : _pinNear(box, details.localPosition);
    if (box == null || pin == null) {
      widget.menus.openPicture?.call(details);
      return;
    }
    void edit(void Function(LayerReference) write) {
      try {
        _edit(box, write);
      } catch (_) {
      }
    }

    showMenuAt<void>(
      context: context,
      position: details.globalPosition,
      rows: (closeWith) {
        void close() => closeWith(null);
        return [
          viewerRow(l10n.renameEllipsis, () async {
            final name = await askThemeName(context,
                title: l10n.rename, suggested: pin.name, confirm: l10n.rename);
            if (name == null || name.trim().isEmpty) return;
            try {
              _editPin(box, pin.id, (layer, id) => layer.setPuppetPin(
                  pin: puppetPinCopy(pin, id: id, name: name.trim())));
            } catch (_) {}
          }, close, id: 'viewer-pin-rename'),
          const MenuDivider(),
          viewerRow(l10n.viewerMenuDeletePins,
              () => edit((layer) => layer.setPuppet(puppet: null)), close,
              id: 'viewer-pin-delete-all'),
          viewerRow(l10n.deletePuppetPin,
              () {
                try {
                  _editPin(box, pin.id, (layer, id) => layer.deletePuppetPin(id: id));
                } catch (_) {}
              }, close,
              id: 'viewer-pin-delete'),
        ];
      },
    );
  }

  void _onPanStart(DragStartDetails details) {
    final box = _target;
    if (box == null) return;
    final from = _downAt ?? details.localPosition;
    final pin = _pinNear(box, from);
    if (pin == null) return;
    final seconds = _secondsAt(box);
    setState(() {
      _dragging = pin.id;
      _dragBox = box;
      final at = puppetPinAt(pin, seconds: seconds);
      _dragTo = at;
      _grip = box.map.toScreen(at.dx, at.dy) - from;
      _dragRotation = evaluateScalar(pin.rotation, seconds);
      _dragScale = evaluateScalar(pin.scale, seconds);
    });
  }

  void _onPanUpdate(DragUpdateDetails details) {
    _follow(details);
    _tick.tick(widget.state.project, () => _movePin(preview: true));
  }

  void _follow(DragUpdateDetails details) {
    final box = _dragBox;
    final id = _dragging;
    if (box == null || id == null) return;
    final pin = box.puppet?.pins.where((p) => p.id == id).firstOrNull;
    if (pin == null) return;
    final centre = puppetPinAt(pin, seconds: _secondsAt(box));
    // The bend tool on a bend pin turns the region round the pin instead of
    // moving it: the angle is the pointer's about the pin, and `Alt` swaps the
    // turn for a size (docs/impl/puppet.md §5).
    if (widget.tool == ToolMode.puppetBend &&
        pin.kind == BridgePuppetPinKind.bend) {
      double now(BridgeScalar s, double none) =>
          scalarValueAt(s, onClock(widget.comp, box.layer), widget.uiState.playheadFrame.value) ??
          none;
      final held = pin;
      final at = box.map.layerOf(details.localPosition);
      final was = box.map.layerOf(details.localPosition - details.delta);
      if (HardwareKeyboard.instance.isAltPressed) {
        final wasR = (was - centre).distance;
        final nowR = (at - centre).distance;
        if (wasR > 1e-6) {
          setState(() => _dragScale =
              ((_dragScale ?? now(held.scale, 100)) * nowR / wasR)
                  .clamp(1.0, 1000.0));
        }
        return;
      }
      final turn = (math.atan2(at.dy - centre.dy, at.dx - centre.dx) -
              math.atan2(was.dy - centre.dy, was.dx - centre.dx)) *
          180 /
          math.pi;
      setState(() => _dragRotation =
          (_dragRotation ?? now(held.rotation, 0)) +
          turn - 360 * (turn / 360).roundToDouble());
      return;
    }
    setState(() => _dragTo = box.map.layerOf(details.localPosition + _grip));
  }

  void _onPanEnd() {
    _movePin(preview: false);
    setState(_clearDrag);
  }

  void _movePin({required bool preview}) {
    final box = _dragBox;
    final id = _dragging;
    final to = _dragTo;
    final rotation = _dragRotation;
    final scale = _dragScale;
    if (box == null || id == null) return;
    final puppet = box.puppet;
    if (puppet == null) return;
    final was = puppet.pins.where((p) => p.id == id).firstOrNull;
    if (was == null) return;
    final frame = box.frameIn(widget.uiState.playheadFrame.value);
    final comp = box.compositionIn(widget.comp);
    BridgeScalar at(BridgeScalar s, double v) =>
        viewerValue(widget.uiState, box.animationOwner, s, v, comp, frame);
    final next = puppetPinCopy(
      was,
      x: to == null ? null : at(was.x, to.dx),
      y: to == null ? null : at(was.y, to.dy),
      rotation: rotation == null ? null : at(was.rotation, rotation),
      scale: scale == null ? null : at(was.scale, scale),
    );
    if (next == was) return;
    try {
      if (preview) {
        box.edit(widget.uiState, (layer) => layer.setPuppetPin(
            pin: puppetPinCopy(next, id: box.member(layer, id))));
      } else {
        _editPin(box, id, (layer, current) =>
            layer.setPuppetPin(pin: puppetPinCopy(next, id: current)));
      }
    } catch (_) {
    }
  }
}

/// The mesh ghost and the pins.
///
/// Everything is drawn from the theme (15-DESIGN: a hex literal in widget code
/// is a defect). The wireframe is one path rather than one line per edge: at the
/// engine's vertex cap that is nearly three thousand triangles, and nine
/// thousand `drawLine` calls a frame is a redraw budget spent on scaffolding.
class PuppetOverlayPainter extends CustomPainter {
  final BridgePuppetGhost? ghost;

  final ViewerLayerMap? map;

  final List<BridgePuppetPin> pins;
  final double seconds;

  /// The pin under the pointer, and where it has been dragged to in layer
  /// pixels — drawn there rather than where the document still has it.
  final UuidValue? dragging;
  final Offset? dragTo;

  final CompositionReference comp;
  final int frame;

  final Color mesh;
  final Color pin;
  final Color outline;
  final Color mark;

  const PuppetOverlayPainter({
    required this.ghost,
    required this.map,
    required this.pins,
    this.seconds = 0,
    required this.dragging,
    required this.dragTo,
    required this.comp,
    required this.frame,
    required this.mesh,
    required this.pin,
    required this.outline,
    required this.mark,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final m = map;
    if (m == null) return;
    _paintMesh(canvas, m);
    for (final p in pins) {
      final held = p.id == dragging;
      final at = (held ? dragTo : null) ?? puppetPinAt(p, seconds: seconds);
      final screen = m.toScreen(at.dx, at.dy);
      // The reach of a starch, overlap or bend pin, while it is being dragged
      // (docs/impl/puppet.md §5): a faint circle in the layer's own pixels, so
      // it turns and scales with the layer as the mesh does.
      if (held && p.kind != BridgePuppetPinKind.position) {
        final edge = m.toScreen(at.dx + p.extent, at.dy);
        canvas.drawCircle(
          screen,
          (edge - screen).distance,
          Paint()
            ..color = mesh
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1,
        );
      }
      _paintPin(canvas, screen, p.kind,
          inert: ghost?.inert.contains(p.id) ?? false);
    }
  }

  void _paintMesh(Canvas canvas, ViewerLayerMap m) {
    final g = ghost;
    if (g == null || g.triangles.isEmpty) return;
    final path = Path();
    for (var i = 0; i + 2 < g.triangles.length; i += 3) {
      Offset? corner(int slot) {
        final v = g.triangles[i + slot] * 2;
        if (v + 1 >= g.vertices.length) return null;
        return m.toScreen(g.vertices[v], g.vertices[v + 1]);
      }

      final a = corner(0);
      final b = corner(1);
      final c = corner(2);
      if (a == null || b == null || c == null) continue;
      path
        ..moveTo(a.dx, a.dy)
        ..lineTo(b.dx, b.dy)
        ..lineTo(c.dx, c.dy)
        ..close();
    }
    canvas.drawPath(
      path,
      Paint()
        ..color = mesh
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );
  }

  /// One pin: a filled dot, and the mark that says which kind it is.
  ///
  /// An **inert** pin — one whose rest position fell outside the mesh after it
  /// was rebuilt — is drawn hollow (§6). It is still in the document and comes
  /// back by itself if the mesh grows back, so it is shown rather than hidden.
  void _paintPin(Canvas canvas, Offset at, BridgePuppetPinKind kind,
      {required bool inert}) {
    final body = Paint()
      ..color = pin
      ..style = inert ? PaintingStyle.stroke : PaintingStyle.fill
      ..strokeWidth = 1.5;
    canvas.drawCircle(
      at,
      puppetPinRadius,
      Paint()
        ..color = outline
        ..style = PaintingStyle.stroke
        ..strokeWidth = 3,
    );
    canvas.drawCircle(at, puppetPinRadius, body);
    if (kind == BridgePuppetPinKind.position) return;
    // The three seasoning kinds each carry one extra mark, in the theme's ink
    // so it reads over the dot: starch a square (a region held rigid), overlap
    // a bar across (one side in front of the other), bend an arm (the turn it
    // makes).
    final ink = Paint()
      ..color = mark
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.25;
    const r = puppetPinRadius + 3;
    switch (kind) {
      case BridgePuppetPinKind.starch:
        canvas.drawRect(Rect.fromCircle(center: at, radius: r), ink);
      case BridgePuppetPinKind.overlap:
        canvas.drawLine(at + const Offset(-r, 0), at + const Offset(r, 0), ink);
      case BridgePuppetPinKind.bend:
        canvas.drawLine(at, at + const Offset(r, -r), ink);
      case BridgePuppetPinKind.position:
        break;
    }
  }

  @override
  bool shouldRepaint(PuppetOverlayPainter old) =>
      !identical(old.ghost, ghost) ||
      old.map != map ||
      old.pins != pins ||
      old.seconds != seconds ||
      old.dragging != dragging ||
      old.dragTo != dragTo ||
      old.frame != frame ||
      old.mesh != mesh ||
      old.pin != pin;
}
