// The Razor tool over the Timeline's lanes (docs/07 §4.4): the blade
// pointer, the line that shows where the cut lands, and which layers a click
// actually cuts.
//
// **In plain terms.** With the razor in hand the pointer becomes a blade and a
// vertical line follows it across the lanes: that line is where the cut will
// happen. Clicking a layer's bar cuts it *there* — not at the playhead — which
// is the whole difference between a razor and the Cut-at-playhead command.
// Holding Shift cuts every layer that spans that moment at once, the way
// Premiere's razor cuts all tracks.
//
// **Two kinds of cut, because there are two kinds of layer.** A Sequence layer
// holds clips, so cutting it makes an **edit point** inside it and the layer
// stays one layer. Everything else **splits into two layers**, which is what
// After Effects does — both halves keep the source, effects, masks and
// keyframes, and each takes half the span. The engine decides which is which;
// this only asks (`cut_clip_at` or `split_at`).

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';

import '../icons/icons.dart';
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'timeline_extras_frb.dart' show TimelineAxis;
import 'timeline_snap.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;

const double razorCursorSize = 16;

/// The layers a razor click at [frame] should cut.
///
/// [clicked] is the bar under the pointer, or null when the click landed on
/// empty lane space. Plain: only what was clicked. [allLayers] (Shift): every
/// layer whose span contains that moment, whether it was clicked or not —
/// including the clicked one.
///
/// A layer is only a target while the cut would land **strictly inside** it:
/// cutting at an end makes a layer of no length, which the engine refuses
/// anyway, and offering it would make Shift look as though it had done
/// something to layers it had not.
List<BridgeLayerEntry> razorTargets(
  List<BridgeLayerEntry> layers,
  int frame, {
  required BridgeLayerEntry? clicked,
  required bool allLayers,
}) {
  bool spans(BridgeLayerEntry entry) =>
      frame > entry.info.inFrame.toInt() && frame < entry.info.outFrame.toInt();

  if (allLayers) {
    return [
      for (final entry in layers)
        if (spans(entry)) entry,
    ];
  }
  if (clicked == null || !spans(clicked)) return const [];
  return [clicked];
}

/// Cut every layer in [targets] at [frame]: whether anything happened, and the
/// second half of every layer that split.
///
/// A Sequence layer gains an edit point; anything else splits in two. Each is a
/// single op, so each is a single undo step (docs/07 §4.7) — a Shift-cut across
/// five layers is five steps, which is honest: it is five edits.
///
/// The halves come back because the cut leaves them **selected**: after a
/// razor you carry on with the piece after the cut, not the piece before it.
/// A Sequence layer keeps its own row and adds nothing to the list.
///
/// A refusal is silence, not an error. An eased speed ramp is no longer one of
/// them — the engine splits the map's curve and both halves play what the whole
/// clip played — so what is left to refuse is a click on an edit point
/// that is already there, and a razor that threw a dialogue at the user for
/// clicking slightly wrong would be worse than one that does nothing.
({bool cut, List<LayerReference> halves}) razorCut(
    List<BridgeLayerEntry> targets, int frame) {
  var cut = false;
  final halves = <LayerReference>[];
  for (final entry in targets) {
    try {
      // The clip list, not the kind: an audio row is a Sequence layer that
      // answers Audio, because audio_only is looked at before the kind is
      // (docs/impl/audio-timeline.md §8). An empty Sequence layer has no clip
      // to cut but is still a clip row, so both tests stand.
      if (entry.info.clips.isNotEmpty ||
          entry.info.kind == BridgeLayerKind.sequence) {
        entry.layer.cutClipAt(frame: frame);
      } else {
        halves.add(entry.layer.splitAt(frame: frame));
      }
      cut = true;
    } catch (_) {
    }
  }
  return (cut: cut, halves: halves);
}

class RazorSnap {
  final _latch = PlayheadSnap();

  void reset() => _latch.begin(null);

  double frameAt(
      double x, TimelineAxis axis, List<SnapTarget> targets, bool enabled) {
    final frame = axis.frameAtExact(x);
    final target = _latch.update(
      frame: frame,
      perFrame: axis.perFrame,
      targets: targets,
      enabled: enabled,
      includePlayhead: true,
      lastFrame: axis.frames,
    );
    return (target?.frame ?? frame).roundToDouble();
  }
}

/// The blade pointer and the cut line, over whatever [child] draws.
///
/// Wrapped round the lanes rather than laid over them as a sibling: the line
/// has to span every row, and the pointer must not be clipped to one bar.
/// Neither takes a gesture — the bars keep their own clicks and drags.
class RazorOverlay extends StatefulWidget {
  final bool active;

  /// Where a cut at screen x would actually land, in this overlay's own pixels.
  ///
  /// The cut has always been quantised — `TimelineAxis.frameAt` rounds — while
  /// the line drawn under the blade followed the pointer continuously, so the
  /// two disagreed by up to half a frame and the mark was not where the edge
  /// bit. Given the same function the cut uses, the line says the truth (and,
  /// with the magnet on, says it about markers and edit points too).
  ///
  /// Null leaves the line under the pointer, which is what a caller with no
  /// axis to quantise against should get.
  final double Function(double x)? snapX;
  final VoidCallback? resetSnap;

  final Color mark;
  final Color outline;

  final Widget child;

  const RazorOverlay({
    super.key,
    required this.active,
    this.snapX,
    this.resetSnap,
    required this.mark,
    required this.outline,
    required this.child,
  });

  @override
  State<RazorOverlay> createState() => _RazorOverlayState();
}

class _RazorOverlayState extends State<RazorOverlay> {
  Offset? _pointer;
  bool _pressed = false;

  @override
  void didUpdateWidget(RazorOverlay oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.active != oldWidget.active) widget.resetSnap?.call();
  }

  /// Only an armed razor has a pointer to draw.
  void _follow(Offset? at) {
    if (at == null) widget.resetSnap?.call();
    if (widget.active || _pointer != null) setState(() => _pointer = at);
  }

  @override
  Widget build(BuildContext context) {
    final active = widget.active;
    // The same widgets whether armed or not, so arming the tool never rebuilds
    // the lanes underneath: a rebuilt scroll view starts back at the top.
    return Listener(
      // A held button sends moves, not hovers. Follow them, and drop the line
      // while one is down: a drag does not cut, so the line would only lie.
      onPointerDown: (_) => active ? setState(() => _pressed = true) : null,
      onPointerMove: (event) => active && _pointer != null
          ? setState(() => _pointer = event.localPosition)
          : null,
      onPointerUp: (_) => _pressed ? setState(() => _pressed = false) : null,
      onPointerCancel: (_) =>
          _pressed ? setState(() => _pressed = false) : null,
      child: MouseRegion(
        // Hidden and replaced, for the same reason the Rotation tool's is:
        // no platform ships a razor, and a system arrow inside the drawn
        // blade would read as two pointers.
        cursor: active ? SystemMouseCursors.none : MouseCursor.defer,
        onEnter: (event) => _follow(event.localPosition),
        onHover: (event) => _follow(event.localPosition),
        onExit: (_) => _follow(null),
        child: Stack(
          children: [
            widget.child,
            if (active)
              Positioned.fill(
                child: RepaintBoundary(
                  child: IgnorePointer(
                    child: Stack(
                      children: [
                        Positioned.fill(
                          child: CustomPaint(
                            painter: _RazorCutLinePainter(
                              at: _pointer,
                              // The line marks where the edge bites, not where
                              // the pointer is; the blade above still follows
                              // the hand.
                              lineX: _pointer == null || _pressed
                                  ? null
                                  : (widget.snapX?.call(_pointer!.dx) ??
                                      _pointer!.dx),
                              mark: widget.mark,
                            ),
                          ),
                        ),
                        if (_pointer != null)
                          Positioned(
                            left: _pointer!.dx - razorCursorSize / 2,
                            top: _pointer!.dy - razorCursorSize / 2,
                            // The application's own scissors, drawn twice:
                            // the halo copy a pixel down and across, then the
                            // ink over it, so it is legible on a bar of any
                            // label colour. The same trick the badged tool
                            // pointers use.
                            child: Stack(
                              children: [
                                Transform.translate(
                                  offset: const Offset(1, 1),
                                  child: lumitIcon(LumitIcon.razor,
                                      size: razorCursorSize,
                                      color: widget.outline),
                                ),
                                lumitIcon(LumitIcon.razor,
                                    size: razorCursorSize, color: widget.mark),
                              ],
                            ),
                          ),
                      ],
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// The line down the lanes that says where the cut lands.
///
/// **This is the mark that matters**, and it is now the only one drawn here:
/// the pointer itself is the application's own scissors, placed as a widget
/// above. A hand-drawn blade leaning off the point it cuts at needed a second
/// mark to say where the edge actually bit — and once the line says that, the
/// pointer only has to say *which tool is in hand*, which the toolbar's own
/// icon already says better than a bespoke drawing of one.
class _RazorCutLinePainter extends CustomPainter {
  final Offset? at;

  final double? lineX;
  final Color mark;

  const _RazorCutLinePainter({
    required this.at,
    required this.lineX,
    required this.mark,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final x = lineX;
    if (at == null || x == null) return;
    canvas.drawLine(
      Offset(x, 0),
      Offset(x, size.height),
      Paint()
        ..color = mark.withValues(alpha: 0.7)
        ..strokeWidth = 1,
    );
  }

  @override
  bool shouldRepaint(_RazorCutLinePainter old) =>
      old.at != at || old.lineX != lineX || old.mark != mark;
}

/// Split the selected layers at the playhead, the Split layer command, as one
/// undo step. The halves take the selection. False when nothing picked spans
/// the playhead.
bool splitSelectionAtPlayhead(LumitUiState ui, ProjectReference? project) {
  final frame = ui.playheadFrame.value;
  final selected = ui.selectedLayerIds;
  final targets = [
    for (final entry
        in razorTargets(ui.model.layers, frame, clicked: null, allLayers: true))
      if (selected.contains(entry.layer.internallayerId)) entry,
  ];
  if (targets.isEmpty) return false;
  var made = (cut: false, halves: <LayerReference>[]);
  asOneUndoStep(project, () => made = razorCut(targets, frame),
      name: 'Split');
  if (made.cut) {
    if (made.halves.isNotEmpty) ui.setSelection(made.halves);
    ui.model.refresh();
  }
  return true;
}
