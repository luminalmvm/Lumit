
import '../src/rust/api/project.dart';
import '../state/property_changes.dart';
import '../state/os_keys.dart';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import '../l10n/strings.dart';
import '../state/staged_edit.dart';
import 'stagger.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'key_block.dart';
import 'timeline_extras_frb.dart';
import 'timeline_snap.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_lane_area_frb.dart';

/// The block-selection box's metrics, from the approved Keys drawing.
///
/// The box stands 4px inside its lane top and bottom — 14 of the drawing's
/// 22px row — so a block that covers three rows reads as one region with the
/// seams still visible through it. Its handles are the drawing's 3×6 marks,
/// centred on each end; the badge sits [_blockBadgeGap] past the right one.
const double _blockBoxInset = 4;
const double _blockHandleWidth = 3;
const double _blockHandleHeight = 6;
const double _blockBadgeGap = 6;

/// How wide a stretch handle's *hit target* is, against the 3px it draws.
///
/// The hit-target floor bends inside an 18px row but never to three pixels: a
/// mark that thin is a thing to see, not a thing to aim at. Eleven is the
/// width of the key it sits beside, so the two are grabbed with the same
/// accuracy.
const double _blockHandleGrab = 11;
/// The **block-selection box**: the box round everything the marquee caught, a
/// stretch handle at each end, and the badge saying how much it holds
/// (the approved Keys drawing).
///
/// In plain terms: pick several keyframes and they stop being several things
/// and become one. The box says where they reach, the badge counts them and
/// says how many frames they span, and the handles at its ends let the whole
/// run be squeezed or spread in time — the end you did not touch stays put,
/// and every key keeps its share of the span. The badge is also the way in to
/// the Ease popover, because the drawing anchors that popover to the selection
/// and the badge is the only part of the box that is a control.
///
/// **Shared, not Keys-only.** It is drawn by the lane area, which is the same
/// widget in Layers mode and in Keys mode, so Layers gains the block tools by
/// the same code rather than by a second copy of it.
class KeyBlockOverlay extends StatefulWidget {
  /// The selected keys, top to bottom, from the area's one walk.
  final List<SelectedKey> places;
  final TimelineAxis axis;
  final ValueNotifier<KeyStretch?> stretch;
  final bool magnet;

  /// Everything the stretched end can land on — the area's one gathered list,
  /// the same one a lane key's drag snaps against (§4.3, docs/07 §4.5). A
  /// handle used to reach whole frames and nothing else, so a block could not
  /// be pulled onto the marker or the playhead it was being aligned to.
  final List<SnapTarget> snapTargets;
  final int fpsNum;
  final int fpsDen;

  /// For a group header's rows, whose stack lives on the comp.
  final CompositionReference? comp;
  final PropertyScope scope;
  final ValueChanged<Offset> onEase;
  final ValueChanged<KeyStretch> onMove;
  final void Function(KeyStretch moved) onStage;

  /// A click on a handle falls through to the key beneath it: a handle stands
  /// exactly over the block's first and last key, and a control that took the
  /// click and did nothing with it would cost those two keys the ordinary
  /// gestures every other key answers (P5, §2.1).
  final void Function(String id, bool additive) onSelectKey;
  final void Function(String id, Offset position) onKeyMenu;

  const KeyBlockOverlay({super.key, 
    required this.places,
    required this.axis,
    required this.stretch,
    required this.magnet,
    required this.snapTargets,
    required this.fpsNum,
    required this.fpsDen,
    this.comp,
    required this.scope,
    required this.onEase,
    required this.onMove,
    required this.onStage,
    required this.onSelectKey,
    required this.onKeyMenu,
  });

  /// What the selection measures. Null when there is no block — fewer than two
  /// keys is a key, and a key has its own drag.
  static KeyBlock? blockOf(List<SelectedKey> places) {
    if (!KeyBlock.isBlock(places.length)) return null;
    var first = places.first.frame;
    var last = places.first.frame;
    for (final p in places) {
      if (p.frame < first) first = p.frame;
      if (p.frame > last) last = p.frame;
    }
    return KeyBlock(first: first, last: last, count: places.length);
  }

  @override
  State<KeyBlockOverlay> createState() => _KeyBlockOverlayState();
}

class _KeyBlockOverlayState extends State<KeyBlockOverlay> {
  /// Where the pointer has put the dragged end, in frames, **before the snap**.
  ///
  /// Kept apart from the stretch's own `to` for the reason every drag here
  /// keeps a running total: adding each event's travel to the *snapped* answer
  /// would make the snap sticky — a caught end would drag the next event's
  /// delta out of the target it had just landed on and back into it, so a
  /// block could not be pulled off a target it had passed.
  final _snap = PlayheadSnap();
  double _rawTo = 0;

  SnapTarget? _caught;

  /// The frames the block's own keys sit on, gathered when the handle was
  /// taken hold of: they all move, so none of them is a place to land.
  Set<double> _moving = const {};

  bool _draggingStart = false;

  /// `Escape` abandons the stretch: the box goes back over the keys it started
  /// on and nothing is written (P3, §4.3).
  final DragEscape _escape = DragEscape();

  final StagedEdit _tick = StagedEdit();

  @override
  void dispose() {
    _escape.dispose();
    _tick.cancel();
    super.dispose();
  }

  /// Whether a drag lands on whole frames — the magnet, suspended while Ctrl
  /// is held, exactly as a single key's drag reads it (docs/07 §4.5).
  bool get _whole =>
      widget.magnet &&
      !snapSuspended(
          controlPressed: ctrlHeld());

  /// Commit a finished stretch: every touched row re-timed, the whole set one
  /// undo step.
  ///
  /// Grouped by row before anything is written, so a row's keys move together
  /// and the strictly-ascending check inside [moveLaneKeys] sees the finished
  /// list rather than one key at a time.
  bool _write(KeyStretch moved) => commitKeyGesture(
        places: widget.places,
        moved: moved,
        whole: _whole,
        fpsNum: widget.fpsNum,
        fpsDen: widget.fpsDen,
        scope: widget.scope,
        comp: widget.comp,
      );

  void _abandon() {
    _tick.cancel();
    widget.stretch.value = null;
    if (!mounted) return;
    setState(() => _caught = null);
  }

  /// The id of the key the handle at the block's [start] (or last) end is
  /// standing over at [areaY] — what a click on the handle falls through to.
  ///
  /// Null where the handle covers a row with no selected key at that frame,
  /// which is every row the block merely spans: the box reaches from the top
  /// row to the bottom one whether or not the rows between it hold anything
  /// at that end. The block's resting frames, not the box's live ones — a tap
  /// is a gesture that never became a stretch.
  String? _keyUnderHandle({required bool start, required double areaY}) {
    final block = KeyBlockOverlay.blockOf(widget.places);
    if (block == null) return null;
    final frame = start ? block.first : block.last;
    for (final p in widget.places) {
      if (areaY < p.top || areaY >= p.top + p.height) continue;
      if ((p.frame - frame).abs() > 1e-9) continue;
      return '${p.rowId}#${p.index}';
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    if (KeyBlockOverlay.blockOf(widget.places) == null) {
      return const SizedBox.shrink();
    }
    return ValueListenableBuilder<KeyStretch?>(
      valueListenable: widget.stretch,
      builder: (context, live, _) {
        final block = KeyBlockOverlay.blockOf(widget.places);
        if (block == null) return const SizedBox.shrink();
        // While a stretch is in flight the box follows it, so the badge counts
        // the span the release will actually write rather than the one the
        // gesture started from.
        double frameOf(double f) =>
            live == null ? f : live.frameOf(f, whole: _whole);
        var top = widget.places.first.top;
        var bottom = widget.places.first.top + widget.places.first.height;
        for (final p in widget.places) {
          if (p.top < top) top = p.top;
          if (p.top + p.height > bottom) bottom = p.top + p.height;
        }
        // A stagger moves each row its own way, so the box measures the
        // keys where they are going.
        final fanned = live?.fan == null
            ? null
            : [
                for (final p in widget.places)
                  live!.frameOf(p.frame, whole: _whole, row: p.rowId)
              ];
        final first = fanned?.reduce(min) ?? frameOf(block.first);
        final last = fanned?.reduce(max) ?? frameOf(block.last);
        final left = widget.axis.xOf(first);
        final right = widget.axis.xOf(last);
        final inset = min(_blockBoxInset, (bottom - top) / 5);
        final boxTop = top + inset;
        final boxBottom = bottom - inset;
        final caught = _caught;
        return Stack(
          children: [
            if (live != null && caught != null)
              Positioned(
                key: const ValueKey('tl-block-snap-caught'),
                left: widget.axis.xOf(caught.frame) - 0.5,
                top: boxTop,
                height: boxBottom - boxTop,
                width: 1,
                child: IgnorePointer(child: ColoredBox(color: t.m.accentLine)),
              ),
            // The box ignores pointers: it covers the very keys it holds, and
            // one that ate their clicks would make a selected key the one key
            // that cannot be picked up again.
            Positioned(
              key: const ValueKey('tl-block-box'),
              // Half a pixel out at each end: the border is drawn inside the
              // box, so this puts each end line's middle on its key's middle.
              left: left - 0.5,
              top: boxTop,
              width: right - left + 1,
              height: boxBottom - boxTop,
              child: IgnorePointer(
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border.all(color: t.textPrimary),
                  ),
                ),
              ),
            ),
            // No handles on a block too narrow to hold them apart: one whose
            // keys all sit on one frame, or sit so close at this zoom that the
            // two would cover it between them. They would stand on the keys
            // and take the drag that moves them, and the ground between that
            // moves the block is gone by then too. Measured where the block
            // stood before the gesture, so a handle does not go from under
            // the hand that is stretching with it.
            if (widget.axis.xOf(block.last) - widget.axis.xOf(block.first) >
                _blockHandleGrab) ...[
              _handle(t, x: left, top: boxTop, bottom: boxBottom, start: true),
              _handle(t,
                  x: right, top: boxTop, bottom: boxBottom, start: false),
            ],
            // Measured from where the box is *now*, so the span it reports is
            // the one the release will write rather than the one the gesture
            // started from.
            _badge(t, KeyBlock(first: first, last: last, count: block.count),
                right: right, top: boxTop),
            // The stretch's own live readout, under the hand and gone on
            // release (§4.2, P1). Not for a **move**: the lane the hand is on
            // is already showing the frame the key has reached, and a second
            // pill saying the same thing in other words is two readouts for one
            // gesture.
            if (live != null && live.shift == 0)
              _stretchHint(first, last,
                  left: left, right: right, bottom: boxBottom),
          ],
        );
      },
    );
  }

  /// One end of the box: the drawing's 3x6 mark, inside a hit target wide
  /// enough to aim at.
  ///
  /// [start] is the earlier end, and dragging it anchors the *later* one — the
  /// end you are not holding is the end that stays put, which is the whole of
  /// what makes a stretch feel like a stretch rather than a move.
  Widget _handle(
    LumitTheme t, {
    required double x,
    required double top,
    required double bottom,
    required bool start,
  }) =>
      Positioned(
        key: ValueKey<String>('tl-block-handle-${start ? 'start' : 'end'}'),
        left: x - _blockHandleGrab / 2,
        top: top,
        width: _blockHandleGrab,
        height: bottom - top,
        child: MouseRegion(
          cursor: SystemMouseCursors.resizeLeftRight,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            supportedDevices: dragDevices,
            // **From the down, not from the slop.** A handle that also answers
            // a tap has a tap recogniser beside its drag one, and a drag that
            // has to out-wait a competitor starts where the slop was passed —
            // which leaves the mark a pointer's width behind the cursor for the
            // rest of the gesture. Taken from the down, the mark stays exactly
            // under the hand, which is what a precision handle is for.
            dragStartBehavior: DragStartBehavior.down,
            // **The click falls through to the key beneath** (§2.1). The
            // handle stands exactly over the block's end key and is opaque, so
            // without this the two keys a block cares about most were the only
            // two that could not be clicked or right-clicked at all.
            onTapUp: (d) {
              final id = _keyUnderHandle(
                  start: start, areaY: top + d.localPosition.dy);
              if (id == null) return;
              final keys = HardwareKeyboard.instance;
              widget.onSelectKey(
                  id,
                  keys.isShiftPressed ||
                      keys.isControlPressed ||
                      keys.isMetaPressed);
            },
            onSecondaryTapUp: (d) {
              final id = _keyUnderHandle(
                  start: start, areaY: top + d.localPosition.dy);
              if (id != null) widget.onKeyMenu(id, d.globalPosition);
            },
            onHorizontalDragStart: (_) {
              final block = KeyBlockOverlay.blockOf(widget.places);
              if (block == null) return;
              final from = start ? block.first : block.last;
              final anchor = start ? block.last : block.first;
              _rawTo = from;
              _snap.begin(from);
              _draggingStart = start;
              // Every key in hand moves, so none of them is a place to land.
              _moving = {for (final p in widget.places) p.frame};
              widget.stretch.value = KeyStretch(
                keys: {for (final p in widget.places) '${p.rowId}#${p.index}'},
                anchor: anchor,
                from: from,
                to: from,
              );
              _escape.begin(_abandon);
            },
            onHorizontalDragUpdate: (d) {
              final held = widget.stretch.value;
              if (held == null ||
                  widget.axis.perFrame <= 0 ||
                  !_escape.running) {
                return;
              }
              // The pointer's own answer first, held inside the block's bounds,
              // and the snap taken from that — so a caught end lets go again as
              // soon as the pointer has travelled past the target.
              _rawTo = clampStretch(
                anchor: held.anchor,
                from: held.from,
                to: _rawTo + d.delta.dx / widget.axis.perFrame,
              );
              final caught = _snap.update(
                frame: _rawTo,
                targets: widget.snapTargets,
                exclude: (s) => s.kind == SnapKind.keyframe && _moving.contains(s.frame),
                perFrame: widget.axis.perFrame,
                includePlayhead: true,
                wholeFrames: false,
                enabled: _whole,
              );
              setState(() => _caught = caught);
              final moved = held.movedTo(clampStretch(
                anchor: held.anchor,
                from: held.from,
                to: caught?.frame ?? (_whole ? _rawTo.roundToDouble() : _rawTo),
              ));
              widget.stretch.value = moved;
              _tick.tick(widget.scope.app.project, () => _write(moved));
            },
            onHorizontalDragEnd: (_) {
              final held = widget.stretch.value;
              widget.stretch.value = null;
              if (mounted) setState(() => _caught = null);
              // Nothing to commit when `Escape` already took the gesture: it
              // put the block back, and put back is put back whatever the
              // pointer did afterwards.
              if (_escape.end() && held != null) {
                widget.onMove(held);
                _tick.cancel();
              }
            },
            onHorizontalDragCancel: () {
              _escape.end();
              _abandon();
            },
            child: Center(
              child: SizedBox(
                width: _blockHandleWidth,
                height: _blockHandleHeight,
                child: ColoredBox(color: t.textPrimary),
              ),
            ),
          ),
        ),
      );

  Widget _badge(
    LumitTheme t,
    KeyBlock block, {
    required double right,
    required double top,
  }) =>
      Positioned(
        left: right + _blockBadgeGap,
        // Level with the top of the box, less the pixel of padding the badge
        // wears, so the two read as one mark rather than as a label that has
        // slipped.
        top: top - 1,
        child: Builder(
          builder: (badgeContext) => LumitTooltip(
            message: l10n.tipEaseTheBlock,
            child: HoverMark(
              swells: true,
              alignment: Alignment.centerLeft,
              builder: (context, lit) => GestureDetector(
                key: const ValueKey('tl-block-badge'),
                behavior: HitTestBehavior.opaque,
                onTap: () {
                  final box = badgeContext.findRenderObject() as RenderBox?;
                  if (box == null) return;
                  widget.onEase(box.localToGlobal(Offset.zero));
                },
                // At rest the drawing's own 2b3034, the ramp's top step, which
                // is what lifts a small label off the black lane ground it
                // sits on without giving it a border to carry.
                child: HintPill.face(
                  context,
                  l10n.keyBlockBadge(block.count, block.spanFrames),
                  lit: lit,
                  radius: 2,
                ),
              ),
            ),
          ),
        ),
      );

  /// The live readout a stretch summons: where the block's two ends have
  /// reached, under the hand and gone on release (§4.2, P1).
  ///
  /// Frames only — the badge above says how many keys and how wide, and a
  /// block of many keys has no one value to report. It rides at the *dragged*
  /// end, below the box, which is where the pointer is and clear of the badge
  /// at the top right.
  Widget _stretchHint(
    double first,
    double last, {
    required double left,
    required double right,
    required double bottom,
  }) {
    final x = _draggingStart ? left : right;
    const pill = 76.0;
    return Positioned(
      key: const ValueKey('tl-block-stretch-hint'),
      left: x + 8 + pill > widget.axis.width ? x - 8 - pill : x + 8,
      top: bottom + 2,
      child: HintPill(
        text: l10n.timelineStretchHint(first.round(), last.round()),
      ),
    );
  }
}

/// The ground inside the block box, as a grab that **moves** the block: every
/// key the same distance, where a handle would stretch them.
///
/// It sits behind the bars and the keys, so they keep their own gestures, and
/// it lets a click through to the ground beneath it.
class KeyBlockMoveGrab extends StatefulWidget {
  final List<SelectedKey> places;
  final TimelineAxis axis;
  final ValueNotifier<KeyStretch?> stretch;
  final bool magnet;
  final List<SnapTarget> snapTargets;

  final ValueChanged<KeyStretch> onMove;

  final void Function(KeyStretch moved)? onStage;

  final ProjectReference? project;

  final List<List<String>> Function()? staggerUnits;

  const KeyBlockMoveGrab({
    super.key,
    required this.places,
    required this.axis,
    required this.stretch,
    required this.magnet,
    required this.snapTargets,
    required this.onMove,
    this.onStage,
    this.project,
    this.staggerUnits,
  });

  @override
  State<KeyBlockMoveGrab> createState() => _KeyBlockMoveGrabState();
}

class _KeyBlockMoveGrabState extends State<KeyBlockMoveGrab> {
  /// Pixels the gesture has moved, as a running total. See the lane key's own.
  double _deltaPx = 0;

  final DragEscape _escape = DragEscape();

  /// A stagger drag's rows, grouped and in order, and the row under the
  /// hand. Null on a plain move.
  List<List<String>>? _units;
  String? _heldRow;

  @override
  void dispose() {
    _escape.dispose();
    _tick.cancel();
    super.dispose();
  }

  final StagedEdit _tick = StagedEdit();

  final _dragSnap = TimelineDragSnap();
  void _moveBy(double dx, KeyBlock block) {
    final perFrame = widget.axis.perFrame;
    if (!_escape.running || perFrame <= 0) return;
    _deltaPx += dx;
    var by = _deltaPx / perFrame;
    if (widget.magnet && !snapSuspended(controlPressed: ctrlHeld())) {
      final moving = {for (final p in widget.places) p.frame};
      by = snappedDelta(drag:_dragSnap,
        rawFrames: by,
        perFrame: perFrame,
        sources: _units == null ? [block.first, block.last] : const [],
        targets: widget.snapTargets.where((s) =>
            s.kind != SnapKind.keyframe || !moving.contains(s.frame)),
        magnet: true,
      ).delta.toDouble();
    }
    final back = block.first < 0 ? 0.0 : -block.first;
    final room = widget.axis.frames - block.last;
    by = by.clamp(back, room < 0 ? 0.0 : room).toDouble();
    final keys = {for (final p in widget.places) '${p.rowId}#${p.index}'};
    final units = _units;
    final moved = by == 0
        ? null
        : units != null
            ? KeyStretch.fan(
                keys: keys, byRow: staggerRows(units, _heldRow, by))
            : KeyStretch.shift(keys: keys, by: by);
    widget.stretch.value = moved;
    final stage = widget.onStage;
    if (moved == null) {
      _tick.cancel();
    } else if (stage != null) {
      _tick.tick(widget.project, () => stage(moved));
    }
  }

  @override
  Widget build(BuildContext context) {
    final block = KeyBlockOverlay.blockOf(widget.places);
    if (block == null) return const SizedBox.shrink();
    final left = widget.axis.xOf(block.first) + _blockHandleGrab / 2;
    final right = widget.axis.xOf(block.last) - _blockHandleGrab / 2;
    if (right <= left) return const SizedBox.shrink();
    var top = widget.places.first.top;
    var bottom = top + widget.places.first.height;
    for (final p in widget.places) {
      if (p.top < top) top = p.top;
      if (p.top + p.height > bottom) bottom = p.top + p.height;
    }
    final inset = min(_blockBoxInset, (bottom - top) / 5);
    return Stack(
      children: [
        Positioned(
          key: const ValueKey('tl-block-move'),
          left: left,
          top: top + inset,
          width: right - left,
          height: bottom - top - inset * 2,
          child: MouseRegion(
            cursor: SystemMouseCursors.grab,
            hitTestBehavior: HitTestBehavior.translucent,
            child: GestureDetector(
              behavior: HitTestBehavior.translucent,
              supportedDevices: dragDevices,
              // From the down, as the handles are, so the block stays under
              // the hand.
              dragStartBehavior: DragStartBehavior.down,
              onHorizontalDragStart: (d) {
                _dragSnap.reset();
                _deltaPx = 0;
                final units =
                    staggerKeysHeld() ? widget.staggerUnits?.call() : null;
                _units = units != null && units.length > 1 ? units : null;
                final y = top + inset + d.localPosition.dy;
                _heldRow = widget.places
                    .where((p) => y >= p.top && y < p.top + p.height)
                    .firstOrNull
                    ?.rowId;
                _escape.begin(() {
                  widget.stretch.value = null;
                  _tick.cancel();
                });
              },
              onHorizontalDragUpdate: (d) => _moveBy(d.delta.dx, block),
              onHorizontalDragEnd: (_) {
                final held = widget.stretch.value;
                widget.stretch.value = null;
                if (_escape.end() && held != null) widget.onMove(held);
                _tick.cancel();
              },
              onHorizontalDragCancel: () {
                _escape.end();
                widget.stretch.value = null;
                _tick.cancel();
              },
            ),
          ),
        ),
      ],
    );
  }
}

/// A lane's keyframe diamonds: one per key, in `animated` (§3.1) — the token
/// that means "this is animated or in hand" — and `text_primary` for the ones
/// the marquee has hold of. Neither is `accent`: the accent's job list is the
/// playhead, the one filled button and the active tab tick, and nothing else.
class LaneKeysPainter extends CustomPainter {
  /// Fractional, so a key placed between frames draws between them.
  final List<double> frames;
  final Set<int> selected;
  final TimelineAxis axis;
  final Color colour;
  final Color chosen;

  /// Half a key's height. [laneKeyHalf] on a property's own lane in either
  /// mode; half of that on a shut layer's row, where the marks are a summary
  /// rather than the things you drag (§12A.1).
  final double half;

  final double corner;

  final List<(KeyShape, KeyShape)>? shapes;

  /// The key under the pointer, drawn **half way** from [colour] to [chosen]
  /// (§4.2): far enough to answer the hand, short of the mark a selected key
  /// carries, so a hovered key is never mistaken for a caught one. Null on a
  /// summary row, whose marks are a statement rather than a target.
  final Set<int> unseen;
  final int? hovered;

  /// The hovered index as a listenable, for a dense lane whose hover must not
  /// rebuild the widget ([KeyLane]'s strip): the painter repaints itself when
  /// this moves and reads the index from it, and [hovered] is ignored while it
  /// is set. Null everywhere else, and everything is as it was.
  final ValueListenable<int?>? hoverOf;

  /// The keys other people in a shared project have selected: which key,
  /// whose colour, and how many rings are already inside this one. Each is
  /// drawn as a ring round the key's mark. Empty outside a shared project.
  final List<(int, Color, int)> rings;

  final ({double start, double end, Color tint})? ownership;

  final Animation<double>? motion;
  final List<double> before;
  final Set<int> beforeSelection;

  LaneKeysPainter({
    this.unseen = const {},
    this.motion,
    this.before = const [],
    this.beforeSelection = const {},
    this.ownership,
    required this.frames,
    required this.selected,
    required this.axis,
    required this.colour,
    required this.chosen,
    this.half = laneKeyHalf,
    this.corner = 0,
    this.shapes,
    this.hovered,
    this.hoverOf,
    this.rings = const [],
  }) : super(repaint: motion == null ? hoverOf : Listenable.merge([motion, hoverOf]));

  @override
  void paint(Canvas canvas, Size size) {
    final mid = size.height / 2;
    // Marks outside the recorded clip are invisible whatever they cost, and a
    // lane can be tens of thousands of pixels wide with the window showing a
    // few thousand of them — so the clip decides what is walked. A canvas with
    // nothing to say about its clip answers an infinite rect, and every mark
    // draws, exactly as before.
    final clip = canvas.getLocalClipBounds();
    final reach = half * 2;
    // One Paint per state, not one per key: an imported camera lane carries
    // thousands of marks, and the allocation per mark was most of the record.
    if (ownership case final owner? when frames.isNotEmpty) {
      final start = axis.xOf(owner.start);
      final end = axis.xOf(owner.end);
      final ink = owner.tint;
      final active = selected.isNotEmpty || (hoverOf?.value ?? this.hovered) != null;
      final paint = Paint()..color = ink.withValues(alpha: active ? 0.2 : 0.09);
      canvas.drawRect(Rect.fromLTRB(start, 0, end, size.height), paint);
      final line = Color.lerp(ink, chosen, active ? 0.48 : 0.18)!;
      paint.color = line.withValues(alpha: active ? 0.85 : 0.52);
      final left = axis.xOf(frames.reduce(min));
      final right = axis.xOf(frames.reduce(max));
      canvas.drawLine(Offset(min(left, end), mid), Offset(max(right, start), mid), paint);
      for (final edge in [start, end]) {
        canvas.drawLine(Offset(edge, 1), Offset(edge, size.height - 1), paint);
      }
    }
    final plain = Paint()..color = colour;
    final caught = Paint()..color = chosen;
    final under = Paint()..color = Color.lerp(colour, chosen, 0.5)!;
    final hovered = hoverOf == null ? this.hovered : hoverOf!.value;
    final round = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = corner * 2
      ..strokeJoin = StrokeJoin.round;
    final phase = motion == null ? 1.0 : Curves.easeOutCubic.transform(motion!.value);
    final moving = phase < 1 && before.length == frames.length;
    final resizing = phase < 1 && !moving;
    if (resizing) {
      for (final old in before) {
        if (frames.contains(old)) continue;
        final x = axis.xOf(old);
        final arm = half * (1 - phase);
        canvas.drawPath(keyMarkPath((KeyShape.diamond, KeyShape.diamond), x, mid, arm), plain);
      }
    }
    double position(int i) => axis.xOf(moving
        ? before[i] + (frames[i] - before[i]) * phase : frames[i]);
    final faint = Paint()..color = colour.withValues(alpha: colour.a * 0.35);
    var lastX = double.negativeInfinity;
    var lastShape = (KeyShape.diamond, KeyShape.diamond);
    for (var i = 0; i < frames.length; i++) {
      final x = position(i);
      if (x < clip.left - reach || x > clip.right + reach) continue;
      var state = selected.contains(i)
          ? caught
          : i == hovered
              ? under
              : unseen.contains(i)
                  ? faint
                  : plain;
      final (into, out) = shapes == null || i >= shapes!.length
          ? (KeyShape.diamond, KeyShape.diamond)
          : shapes![i];
      if (identical(state, plain) &&
          (into, out) == lastShape &&
          x - lastX >= 0 &&
          x - lastX < 1.0) {
        continue;
      }
      if (identical(state, plain)) {
        lastX = x;
        lastShape = (into, out);
      }
      // One path, one call: two anti-aliased halves meeting on the centre line
      // left a seam down the middle of every mark (§5).
      if (moving && beforeSelection.contains(i) != selected.contains(i)) {
        state = Paint()..color = Color.lerp(beforeSelection.contains(i) ? chosen : colour,
            state.color, phase)!;
      }
      final scale = resizing && !before.contains(frames[i]) ? phase : 1.0;
      final mark = keyMarkPath((into, out), x, mid, (half - corner * 1.4142) * scale);
      canvas.drawPath(mark, state);
      if (corner > 0) {
        canvas.drawPath(mark, round..color = state.color);
      }
    }
    if (rings.isEmpty) return;
    final ring = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5;
    for (final (index, colour, inside) in rings) {
      if (index < 0 || index >= frames.length) continue;
      final x = position(index);
      final far = half + 3 + 3.0 * inside;
      if (x < clip.left - far || x > clip.right + far) continue;
      ring.color = colour;
      canvas.drawPath(
        Path()
          ..moveTo(x, mid - far)
          ..lineTo(x + far, mid)
          ..lineTo(x, mid + far)
          ..lineTo(x - far, mid)
          ..close(),
        ring,
      );
    }
  }

  @override
  bool shouldRepaint(LaneKeysPainter old) =>
      motion != old.motion || before != old.before ||
      ownership != old.ownership ||
      !listEquals(old.frames, frames) ||
      !setEquals(old.selected, selected) ||
      old.colour != colour ||
      old.chosen != chosen ||
      old.half != half ||
      old.corner != corner ||
      old.hovered != hovered ||
      old.hoverOf != hoverOf ||
      !listEquals(old.rings, rings) ||
      !listEquals(old.shapes, shapes) ||
      !setEquals(old.unseen, unseen) ||
      old.axis.frames != axis.frames ||
      old.axis.width != axis.width;

  /// A background painter's default is to absorb hits across its whole rect,
  /// which would eat the keyframe marquee underneath (the diamonds are picked
  /// up by the box, not clicked).
  @override
  bool? hitTest(Offset position) => false;
}
