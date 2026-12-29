
import 'package:flutter/foundation.dart';
import '../theme/theme.dart';
import '../state/os_keys.dart';
import 'dart:collection' show SplayTreeMap;
import 'dart:math';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:uuid/uuid.dart';
import '../l10n/strings.dart';
import '../state/staged_edit.dart';

import '../widgets/controls.dart';
import 'project_graph_drop.dart';
import 'media_placement.dart';
import '../widgets/drag_escape.dart';
import '../widgets/share_marks.dart';
import '../state/caption_tracks.dart';
import 'copy_ends.dart';
import 'timeline_captions_frb.dart' show CaptionMarksPainter;
import 'timeline_clip.dart' show BarMarksPainter, clipKeyHeader;
import 'timeline_bar_trim.dart';
import 'timeline_extras_frb.dart';
import 'graph_maths.dart' show rationalSeconds;
import 'layer_fold_frb.dart';
import 'timeline_snap.dart';
import 'timeline_metrics_frb.dart' show KeyShape, keyMarkPath, keyShapeOf;
import 'timeline_layer_drag.dart' show LayerLift;
import 'timeline_outline_row_frb.dart' show showLayerRowMenu;
import 'stagger.dart';
import 'package:lumit_flutter/state/group_clock.dart';

/// The same on a **shut layer's** row: smaller than the keys you take hold
/// of, because these are a summary of everything keyed inside the layer.
///
/// **8 point to point, measured off the drawing** (2026-08-24). The mockup's
/// summary mark is a 4px square with a 1px border stood on its corner, which
/// renders 8×8 — not the 5.7 the square's own side had been read as, and not
/// the 5 the outline drew. Half of 8 is the number here. Twirl the layer open
/// and each property draws its own at full size, where they can be dragged.
const double _summaryKeyHalf = 4;

const double _trimGrab = 8;

double barTrimWidth(double width) => min(_trimGrab, width / 3);

/// Which part of a bar [width] pixels wide a press at [dx] takes hold of.
///
/// Each trim zone is [_trimGrab] wide but never more than a third of the bar,
/// so a bar only a few frames long still keeps a middle to move by — without
/// the cap, a short bar was all edge and could not be dragged along the
/// timeline at all.
BarGrab barGrabAt(double dx, double width) {
  final edge = barTrimWidth(width);
  if (dx < edge) return BarGrab.trimIn;
  if (dx > width - edge) return BarGrab.trimOut;
  return BarGrab.move;
}

/// The live preview of a bar drag in flight: how far each edge and the start
/// offset have moved, in frames. Published by the bar and read by the waveform
/// lane, so the transients travel with the bar rather than jumping on release.
/// Null between gestures.
class BarDragPreview {
  final String layerId;

  /// Every layer the drag carries: [layerId] alone, or the whole unlocked
  /// selection when the drag starts on a selected bar.
  final Set<String> layers;
  final int deltaIn;
  final int deltaOut;
  final int offsetShift;

  /// Each layer's own travel on a Ctrl+Alt move, which fans the bars out
  /// rather than moving them together. Null on every other drag.
  final Map<String, int>? fan;

  final Map<String, (double, double)> trims;
  final (double, double)? own;
  final double ownShift;
  const BarDragPreview(
      this.layerId, this.layers, this.deltaIn, this.deltaOut, this.offsetShift,
      {this.fan, this.trims = const {}, this.own, this.ownShift = 0});

  int shiftOf(String id) => fan?[id] ?? offsetShift;
}

/// What a grab of [grab] moved by [delta] frames does to a layer's span.
/// Moving carries the content with the bar, so the start offset travels too;
/// a trim leaves the content where it is and moves one edge over it.
/// [moving] is the selection travelling with a move, the grabbed
/// layer included.
BarDragPreview barDragPreview(String layerId, BarGrab grab, int delta,
        {Set<String>? moving,
        Map<String, (double, double)> trims = const {}}) =>
    switch (grab) {
      BarGrab.move =>
        BarDragPreview(layerId, moving ?? {layerId}, delta, delta, delta),
      BarGrab.trimIn => BarDragPreview(
          layerId, {layerId, ...trims.keys}, delta, 0, 0,
          trims: trims),
      BarGrab.trimOut => BarDragPreview(
          layerId, {layerId, ...trims.keys}, 0, delta, 0,
          trims: trims),
    };

/// How far a bar drag in flight moves [layerId]'s keyframes, in frames
/// (§6.26).
///
/// The **start offset's** travel, not an edge's: a keyframe's time is the
/// layer's own, carried onto the comp's clock by that offset, so a
/// move slides every key with the bar and a trim slides none. Answered for
/// **every** layer the drag carries, so a selection-mate's keys travel
/// with its bar; zero for a layer outside the drag, and zero between gestures.
double ownKeyShift(BarDragPreview? preview, BridgeLayerEntry entry, double fps) {
  final id = '${entry.layer.internallayerId}';
  if (preview == null || !preview.layers.contains(id)) return 0;
  return id == preview.layerId && preview.own != null
      ? preview.ownShift
      : ownShiftOf(entry, fps, preview.shiftOf(id));
}

int keyShiftOf(BarDragPreview? preview, String layerId) =>
    preview != null && preview.layers.contains(layerId)
        ? preview.shiftOf(layerId)
        : 0;

/// The selection's share of a move drag: every **unlocked** selected
/// layer — a locked layer sits still, exactly as it refuses its share of a
/// switch batch — and the wall the set stops at.
class SelectionMove {
  final List<BridgeLayerEntry> entries;

  List<UuidValue> get layerIds =>
      [for (final e in entries) e.layer.internallayerId];

  final List<int> inFrames;

  /// The earliest in frame among them: the whole set's travel stops where
  /// this one meets comp zero, so the set hits the wall with its shape
  /// intact — the same clamp the group bar's slide has.
  final int minIn;
  final List<UuidValue> staggerOrder;
  final List<BarBounds> bounds;

  const SelectionMove(this.entries, this.inFrames, this.minIn,
      {this.staggerOrder = const [], this.bounds = const []});
}

/// Each layer's travel when a stagger drag ([staggerKeysHeld]) moves
/// [grabbed] by [delta] frames, in the order the Stagger panel sets
/// ([staggerShare]). Each stops at comp zero on its own.
Map<String, int> fanShares(SelectionMove move, UuidValue grabbed, int delta) {
  final order = move.staggerOrder;
  final held = order.indexOf(grabbed);
  final ins = {
    for (final (i, id) in move.layerIds.indexed) id: move.inFrames[i],
  };
  return {
    for (final (rank, id) in order.indexed)
      '$id': max(
          staggerShare(
                  rank: rank, held: held, count: order.length, delta: delta)
              .round(),
          -max(ins[id] ?? 0, 0)),
  };
}

/// How far a layer's ends may be dragged, in comp frames.
///
/// **In plain terms:** a Footage, audio or Precomp layer can only show what its
/// source actually holds, so its bar stops where the media does — its head
/// cannot be dragged earlier than the source's first frame, and its tail cannot
/// be dragged past its last. Every generated kind — Solid, Text, Adjustment,
/// Null, Camera, Sequence — has no such source, so both its ends are free and
/// it is whatever length the user drags it to. A still image is free the same
/// way: one frame, held for as long as the bar runs. Switching **Retime** on frees
/// the ends too (docs/04-RETIMING.md): a retimed layer decides for itself which
/// source moment each of its own frames shows, so its length stops being the
/// source's business.
class BarBounds {
  /// The earliest frame the in point may be trimmed to; null = the head is free.
  final int? minIn;

  /// The latest frame the out point may be trimmed to; null = the tail is free.
  final int? maxOut;

  const BarBounds({this.minIn, this.maxOut});

  /// Both ends free: every generated kind, anything retimed, and any source
  /// whose length could not be read.
  static const BarBounds free = BarBounds();

  @override
  bool operator ==(Object other) =>
      other is BarBounds && other.minIn == minIn && other.maxOut == maxOut;

  @override
  int get hashCode => Object.hash(minIn, maxOut);
}

/// The bounds one layer's bar trims within.
///
/// [startOffsetFrame] is where the layer's own time zero sits on the comp
/// timeline, which is where its source's first frame shows; [sourceFrames] is
/// the source's length in comp frames, or null when the layer has no source of
/// its own — or when its length could not be read at all, which leaves the ends
/// free rather than pinning them to a guess (missing media must never silently
/// crop a layer).
BarBounds barBounds({
  required int startOffsetFrame,
  required int? sourceFrames,
  required bool retimed,
}) =>
    retimed || sourceFrames == null
        ? BarBounds.free
        : BarBounds(
            minIn: startOffsetFrame,
            maxOut: startOffsetFrame + sourceFrames,
          );

/// A footage source's length in comp frames, for [barBounds].
///
/// A still answers null. Its one frame holds for as long as the bar runs, so
/// there is nothing to run out of and both ends drag freely, the way a Solid's
/// do.
int? footageSourceFrames(BridgeMediaInfo info, int fpsNum, int fpsDen) =>
    info.isStill
        ? null
        : (info.duration.num / info.duration.den * fpsNum / fpsDen).round();

const unseenLayerKinds = {
  BridgeLayerKind.camera,
  BridgeLayerKind.nullLayer,
  BridgeLayerKind.audio,
  BridgeLayerKind.bus,
};

const soundingLayerKinds = {
  BridgeLayerKind.footage,
  BridgeLayerKind.precomp,
  BridgeLayerKind.sequence,
  BridgeLayerKind.audio,
  BridgeLayerKind.bus,
};

Future<BridgeMediaInfo?>? footageInfoOf(BridgeLayerEntry entry,
        Map<UuidValue, Future<BridgeMediaInfo?>> asked) =>
    switch (entry.info.source) {
      ItemReference_Footage(:final field0) =>
        asked[field0.internalid] ??= field0.mediaInfo(),
      _ => null,
    };

/// How far a grab of [grab] may actually travel when the gesture has moved
/// [delta] frames: inside the layer's source, and never far enough to turn the
/// bar inside out — a bar always keeps at least one frame.
///
/// A **move** is never clamped. Moving carries the start offset with the bar,
/// so a layer that sits inside its source stays inside it however far it
/// travels; only the two trims can run out of source.
///
/// A bound never drags an edge that is *already* outside it — a layer whose
/// Retime was switched off after being stretched keeps the length it has, and
/// its ends stay where the user left them until they are dragged back in.
int clampBarDelta({
  required BarGrab grab,
  required int delta,
  required int inFrame,
  required int outFrame,
  required BarBounds bounds,
  int? earliestFrame,
}) {
  if (earliestFrame != null && grab != BarGrab.trimOut) {
    delta = max(delta, min(0, earliestFrame - inFrame));
  }
  switch (grab) {
    case BarGrab.move:
      return delta;
    case BarGrab.trimIn:
      var want = inFrame + delta;
      final earliest = bounds.minIn;
      if (earliest != null) want = max(want, min(earliest, inFrame));
      return min(want, outFrame - 1) - inFrame;
    case BarGrab.trimOut:
      var want = outFrame + delta;
      final latest = bounds.maxOut;
      if (latest != null) want = min(want, max(latest, outFrame));
      return max(want, inFrame + 1) - outFrame;
  }
}

/// An exact time as a comp frame number, without asking the engine.
///
/// The same floor `FrameRate::frame_at` takes, in whole integers so a long
/// timeline cannot drift the way a double would: a time `num/den` seconds at
/// `fpsNum/fpsDen` frames a second is `num·fpsNum / (den·fpsDen)`, rounded
/// down — and down for negative times too, which is what a layer starting
/// before the comp needs.
int frameOfTime(BridgeRational time, int fpsNum, int fpsDen) {
  final den = time.den.toInt() * fpsDen;
  if (den <= 0) return 0;
  final scaled = time.num.toInt() * fpsNum;
  final quotient = scaled ~/ den;
  return scaled % den != 0 && scaled < 0 ? quotient - 1 : quotient;
}

/// The corner marks that say a bar has run out of source: a small
/// triangle in the top-left corner when the head is as early as its media
/// allows, and one in the top-right when the tail is as late. Drawn only on the
/// kinds that have a source to run out of, and never on a retimed layer, whose
/// ends are free.
class BarEndMarksPainter extends CustomPainter {
  final bool atIn;
  final bool atOut;
  final Color colour;

  /// The triangle's legs. Small enough to read as a corner cut on a 22px row
  /// rather than as a badge sitting on the bar.
  static const double leg = 5;

  const BarEndMarksPainter({
    required this.atIn,
    required this.atOut,
    required this.colour,
  });

  @override
  void paint(Canvas canvas, Size size) {
    if (size.width <= 0) return;
    // Never let the two marks meet in the middle of a very short bar: a bar
    // narrower than both legs draws marks scaled to fit it instead.
    final l = min(leg, size.width / 2);
    final paint = Paint()..color = colour;
    if (atIn) {
      canvas.drawPath(
        Path()
          ..moveTo(0, 0)
          ..lineTo(l, 0)
          ..lineTo(0, l)
          ..close(),
        paint,
      );
    }
    if (atOut) {
      canvas.drawPath(
        Path()
          ..moveTo(size.width, 0)
          ..lineTo(size.width - l, 0)
          ..lineTo(size.width, l)
          ..close(),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(BarEndMarksPainter old) =>
      old.atIn != atIn || old.atOut != atOut || old.colour != colour;
}

class Bar extends StatefulWidget {
  final CompositionReference comp;
  final BridgeLayerEntry entry;
  final TimelineAxis axis;
  final ScrollController? hScroll;
  final bool razor;

  /// Read when the razor is clicked, not captured when the bar is built.
  final int Function() playheadFrame;

  /// A razor click on this bar, at the frame under the pointer — the
  /// panel decides what that cuts, because Shift cuts layers this bar knows
  /// nothing about.
  final void Function(int frame) onRazor;

  /// Where a cut at screen x lands, in comp frames — the same function the
  /// blade's line is drawn with, so the two cannot disagree (docs/07 §4.5).
  final double Function(double x) razorFrameAt;

  final VoidCallback onSelect;

  /// Double-clicking this bar opens what double-clicking its name opens: a
  /// Sequence layer's view in place, or the comp a Precomp draws
  /// (owner, 2026-08-31) — the clips or the comp are what you came for, and
  /// the bar is where you were already looking. Null on every other kind.
  final VoidCallback? onOpenSequence;
  final VoidCallback onChanged;

  final ValueNotifier<BarDragPreview?> dragPreview;

  final BarBounds bounds;
  final int? earliestFrame;

  /// Whether this layer is in the selection. The bar is the only mark a
  /// selected layer has on the lane side, and with several chosen at once
  /// the outline's lit rows are off the side of the panel.
  final bool selected;

  /// Every key on the layer, drawn on its row at half scale while it is shut
  /// (§12A.1) — a summary, not a target: they are not draggable here, because
  /// several properties keyed on one frame are several keys under one diamond.
  /// Twirl the layer open and each property's lane draws its own.
  final List<BridgeKeyframe> summaryKeys;

  final double fps;

  final List<SnapTarget> snapTargets;

  /// Whether the magnet is on; `Ctrl` held suspends it for the moment.
  final bool magnet;

  /// Whether the layer's name is written along the bar — Settings ▸ Interface
  /// ▸ Panels, **off by default**. Handed down rather than read here,
  /// because a bar rebuilds on every hover and a build has no business
  /// reaching for a settings object.
  final bool showName;

  /// Whether an Audio layer moved by its bar lands on a whole frame. Off, it
  /// lands where the pointer let go, between frames. Handed down as
  /// [showName] is.
  final bool quantiseSound;

  /// What a move drag on a **selected** bar carries: the unlocked
  /// selection and its comp-zero wall. A callback rather than a value because
  /// it is read once, at drag start, from a handler — the selection at the
  /// moment the hand closes, not the one the panel last built with.
  final SelectionMove Function()? selectionMove;

  final CaptionTrack? captions;

  const Bar({
    super.key,
    required this.comp,
    required this.entry,
    required this.axis,
    this.hScroll,
    required this.razor,
    required this.selected,
    required this.playheadFrame,
    required this.onRazor,
    required this.razorFrameAt,
    required this.onSelect,
    this.onOpenSequence,
    required this.onChanged,
    required this.dragPreview,
    required this.bounds,
    this.earliestFrame,
    this.summaryKeys = const [],
    required this.fps,
    this.snapTargets = const [],
    this.magnet = true,
    this.showName = false,
    this.quantiseSound = true,
    this.selectionMove,
    this.captions,
  });

  @override
  State<Bar> createState() => _BarState();
}

class TimelineTrimSnapMark extends StatelessWidget {
  final LumitTheme theme;

  const TimelineTrimSnapMark({super.key, required this.theme});

  @override
  Widget build(BuildContext context) => IgnorePointer(
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: theme.m.ink,
            border: Border.all(color: theme.m.sunk, width: theme.m.edge),
            borderRadius: BorderRadius.circular(theme.m.markRadius),
          ),
        ),
      );
}

class _BarState extends State<Bar> {
  final _flags = TimelineMarkerMotion();
  /// Spots a double-click without putting a recogniser in the razor’s way.
  final DoubleTap _barTaps = DoubleTap();

  /// Frames the gesture has moved so far, held here rather than committed.
  ///
  /// A bar drag has no cheap preview to show — moving a layer in time changes
  /// what every frame contains — so the bar moves in Dart and the document
  /// learns about it once, on release.
  int _delta = 0;

  /// Pixels the gesture has moved so far. The frame delta is always derived
  /// from this running total: rounding each pointer event's own delta to
  /// frames and summing those threw the sub-frame remainders away, so a slow
  /// drag moved less than the pointer and a fast one more — which reads as
  /// mouse acceleration.
  double _deltaPx = 0;
  BarGrab? _grab;

  /// An end was taken with Shift held: the drag changes the layer's speed
  /// rather than its trim, so it is not held to its source.
  bool _stretch = false;

  /// `Escape` while the button is down puts the bar back and writes nothing
  /// (P3, §4.1). The gesture stages in Dart and commits one `set_span` on
  /// release, so abandoning it is simply not making that call.
  final DragEscape _escape = DragEscape();

  /// The selection travelling with this bar's move drag, read once at
  /// drag start; null for a trim or a single-layer move.
  SelectionMove? _moving;

  /// [_moving]'s ids as the preview publishes them, built once at drag start
  /// rather than sixty times a second in [_publishPreview].
  Set<String>? _movingIds;

  /// The selection move was started with Ctrl+Alt held, so it fans the bars
  /// out ([fanShares]) rather than carrying them together.
  bool _fanned = false;

  Map<String, int>? _fan;

  int get _moveShift => _fanned
      ? (_fan?['${widget.entry.layer.internallayerId}'] ?? 0)
      : _delta;

  /// How far a selection-mate's move drag says **this** bar travels:
  /// non-zero only while another selected bar is being dragged and this layer
  /// rides along. Fed by the shared preview notifier, so a drag repaints the
  /// bars it carries and nothing else — the panel never hears a pointer move.
  int _followShift = 0;
  (double, double)? _followTrim;

  List<TrimMate> _mates = const [];

  Map<String, (double, double)> _trims(int delta) => {
        for (final m in _mates)
          '${m.entry.layer.internallayerId}':
              trimmedEnds(m.entry, widget.fps, m.end, delta, m.bounds),
      };

  CompositionReference get _on => onClock(widget.comp, widget.entry.layer);

  GroupClock? get _clock => clockOf(widget.entry.layer);

  ShownSpan? _held;
  int _heldNth = 0;
  int _heldPieces = 0;

  (double, double) _ownNow(GroupClock clock) {
    final (from, to) = ownSpan(widget.entry, widget.fps);
    final grab = _grab;
    final held = _held;
    if (grab == null || held == null) {
      if (_followTrim case final trimmed?) return trimmed;
      final by = ownShiftOf(widget.entry, widget.fps, _followShift);
      return (from + by, to + by);
    }
    if (_delta == 0) return (from, to);
    if (grab == BarGrab.move) {
      final by =
          ownShiftOf(widget.entry, widget.fps, _moveShift, from: held.from);
      return (from + by, to + by);
    }
    return trimmedEnds(widget.entry, widget.fps, (grab: grab, held: held),
        _delta, _stretch ? BarBounds.free : widget.bounds);
  }

  double _ownShiftNow((double, double) own) =>
      _followTrim != null ||
              _grab == BarGrab.trimOut ||
              _grab == BarGrab.trimIn && !_stretch
          ? 0
          : own.$1 - ownSpan(widget.entry, widget.fps).$1;

  void _followSelectionDrag() {
    final p = widget.dragPreview.value;
    final id = widget.entry.layer.internallayerId.toString();
    final shift =
        p != null && p.layerId != id && p.layers.contains(id) ? p.shiftOf(id) : 0;
    final trim = p != null && p.layerId != id ? p.trims[id] : null;
    if ((shift != _followShift || trim != _followTrim) && mounted) {
      setState(() {
        _followShift = shift;
        _followTrim = trim;
      });
    }
  }

  @override
  void initState() {
    super.initState();
    widget.dragPreview.addListener(_followSelectionDrag);
  }

  bool _animateSpan = false;

  @override
  void didUpdateWidget(Bar old) {
    super.didUpdateWidget(old);
    _animateSpan = old.entry.layer == widget.entry.layer &&
        widget.axis.width == old.axis.width && widget.axis.frames == old.axis.frames &&
        widget.dragPreview.value == null && _grab == null && _followShift == 0 &&
        (old.entry.info.inFrame != widget.entry.info.inFrame ||
         old.entry.info.outFrame != widget.entry.info.outFrame);
    if (old.dragPreview != widget.dragPreview) {
      old.dragPreview.removeListener(_followSelectionDrag);
      widget.dragPreview.addListener(_followSelectionDrag);
    }
  }

  @override
  void dispose() {
    widget.dragPreview.removeListener(_followSelectionDrag);
    _escape.dispose();
    _tick.cancel();
    super.dispose();
  }

  final StagedEdit _tick = StagedEdit();

  void _abandon() {
    _tick.cancel();
    if (!mounted) return;
    setState(() {
      _delta = 0;
      _deltaPx = 0;
      _grab = null;
      _held = null;
      _stretch = false;
      _moving = null;
      _movingIds = null;
      _mates = const [];
      _fanned = false;
      _fan = null;
      _caught = null;
      widget.dragPreview.value = null;
    });
  }

  /// Where the pointer went DOWN, deciding edge-trim versus move. Down, not
  /// drag-start: a drag's start position is where the slop was exceeded,
  /// which read a fast edge grab as a grab of the middle.
  double _downDx = 0;

  /// Where the last primary press landed, globally — what the double-click
  /// counter measures the release against, so a drag's up never counts as a
  /// tap. Null between presses.
  Offset? _downAt;

  /// The last press landed on an already-selected bar and left the selection
  /// standing for a possible selection drag; the tap, if the gesture
  /// turns out to be one, owes the select the down withheld.
  bool _keptSelection = false;

  /// The pointer is over this bar's body (§4.1, polish 26). It lifts the
  /// leading edge and nothing else — no size change, no second outline — and
  /// leaves the moment the pointer does (P1).
  bool _hover = false;

  SnapTarget? _caught;

  /// How far the bar has travelled, in whole frames, with the magnet applied
  /// (§4.1: **both ends are sources**, nearest capture wins).
  ///
  /// The pointer's own travel is kept in [_deltaPx] and the snap taken from it
  /// afresh on every move, never from the snapped answer — otherwise a caught
  /// end could not be pulled off its target again.
  final _timelineDragSnap = TimelineDragSnap();

  int _snappedDelta(int inFrame, int outFrame) {
    if (_held case final held?) {
      (inFrame, outFrame) = (held.from.round(), held.to.round());
      if (_grab case final grab? when grab != BarGrab.move) {
        inFrame = outFrame = edgeOf((grab: grab, held: held)).round();
      }
    }
    final result = snappedDelta(
      // A *travel*, not a place: the axis's end padding must not be taken off
      // it.
      rawFrames: widget.axis.framesOfPx(_deltaPx),
      perFrame: widget.axis.perFrame,
      sources: switch (_grab ?? BarGrab.move) {
        BarGrab.move => [inFrame.toDouble(), outFrame.toDouble()],
        BarGrab.trimIn => [inFrame.toDouble()],
        BarGrab.trimOut => [outFrame.toDouble()],
      },
      // The bar's own ends are dropped, every kind at once: what makes a target
      // useless is the frame, not what is standing on it.
      targets: widget.snapTargets,
      exclude: (s) => s.layerId == widget.entry.layer.internallayerId.toString(),
      drag: _timelineDragSnap,
      magnet: widget.magnet &&
          !snapSuspended(
              controlPressed: ctrlHeld()),
    );
    _caught = result.caught;
    return result.delta;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // ZERO bridge calls: the span already mapped to comp frames, the
    // kind, and the clip split positions all ride in on the read model.
    final info = widget.entry.info;
    final hasBar = info.hasTimelineSpan;
    final label = info.kind == BridgeLayerKind.audio || info.kind == BridgeLayerKind.bus
        ? timelineAudioTint(t, info.label)
        : t.labelColour(info.label);
    final inFrame = info.inFrame;
    final outFrame = info.outFrame;
    final look = t.m.timeline;
    final keyHeader = widget.showName && hasBar && widget.summaryKeys.isNotEmpty
        ? clipKeyHeader(look.barHeight, 0) : 0.0;
    final muted = info.kind == BridgeLayerKind.audio
        ? !info.switches.audible
        : !info.switches.visible;
    final mark = ThemeScope.of(context).motion.mark;
    final barStyle =
        t.m.barPart(context, selected: widget.selected, muted: muted);

    final (drawIn, drawOut) = switch (_grab) {
      BarGrab.move => (inFrame + _moveShift, outFrame + _moveShift),
      BarGrab.trimIn => (inFrame + _delta, outFrame),
      BarGrab.trimOut => (inFrame, outFrame + _delta),
      // Not necessarily at rest: while a selection-mate's bar is being moved,
      // this bar rides along by the same frames.
      null => switch (_followTrim) {
          (final from, final to) => (from.round(), to.round()),
          null => (inFrame + _followShift, outFrame + _followShift),
        },
    };

    // An Audio layer may sit between two frames, and its bar is drawn where
    // it is: the part of a frame its in point stands past the whole one.
    final past = info.kind == BridgeLayerKind.audio && widget.fps > 0
        ? (info.span.inPoint.num / info.span.inPoint.den * widget.fps - inFrame)
            .clamp(-1.0, 1.0)
        : 0.0;
    final clock = _clock;
    final own = clock == null ? null : _ownNow(clock);
    final ownShift = own == null ? 0.0 : _ownShiftNow(own);
    final pieces = own == null
        ? [
            (
              from: drawIn + past,
              to: drawOut + past,
              backwards: false,
              atIn: true,
              atOut: true
            ),
          ]
        : clock!.spansOrEdge(own.$1, own.$2).toList();
    while (_grab != null && pieces.length < _heldPieces) {
      final end = pieces.last.to;
      pieces.add(
          (from: end, to: end, backwards: false, atIn: false, atOut: false));
    }

    // The source's reach travels with a move: sliding a layer along the
    // timeline carries its start offset, so the media it can show moves with
    // it. Without this the marks and the ghost stayed behind while the bar
    // went, and a bar at its limit looked as though it had left the limit.
    // A bar riding a selection-mate's drag is being moved too.
    final shift = _grab == BarGrab.move ? _moveShift : _followShift;
    final reach = own == null ? shift : ownShift;
    final minIn =
        widget.bounds.minIn == null ? null : widget.bounds.minIn! + reach;
    final maxOut =
        widget.bounds.maxOut == null ? null : widget.bounds.maxOut! + reach;
    final (nowIn, nowOut) = own ?? (drawIn, drawOut);
    final atMin = minIn != null && nowIn <= minIn + 1e-6;
    final atMax = maxOut != null && nowOut >= maxOut - 1e-6;
    // Where the untrimmed source would reach: drawn behind the bar, so
    // what shows past each end is exactly the material trimmed away. Only when
    // there is something to show — a bar filling its source draws no ghost.
    final ghost = !_stretch &&
            (minIn != null && maxOut != null) &&
            (nowIn > minIn || nowOut < maxOut)
        ? [
            if (clock == null)
              (widget.axis.xOf(minIn), widget.axis.xOf(maxOut))
            else
              for (final s in clock.spans(minIn.toDouble(), maxOut.toDouble()))
                (widget.axis.xOf(s.from), widget.axis.xOf(s.to)),
          ]
        : const <(double, double)>[];

    // **16 inside the row, whatever the row measures** (§12A.6's table): the
    // bar is one of the few heights the table gives the same under both
    // densities, so what changes with the setting is the lane ground above and
    // below it — three pixels under Compact, three and a half under Regular.
    // That ground is the point: a stack of bars reads as a stack rather than
    // as one continuous slab, and the row seams the lane overlay draws fall on
    // it instead of through a bar's edge. The bar used to fill the row's whole
    // height.
    Widget body(ShownSpan piece, int nth) {
      final left = widget.axis.xOf(piece.from);
      final width = (widget.axis.xOf(piece.to) - left).clamp(2.0, 1e6);
      final axis = switch (_clock) {
        final clock? => ClockedAxis(widget.axis, clock, piece),
        null => widget.axis,
      };
      final held = info.switches.locked;
      return AnimatedPositioned(
            duration: _animateSpan && _grab == null && widget.dragPreview.value == null
                ? ThemeScope.of(context).motion.makeWay.duration : Duration.zero,
            curve: ThemeScope.of(context).motion.makeWay.curve,
            key: ValueKey<String>(
                'tl-bar-body-${_pieceName(nth)}'),
            left: left,
            width: width,
            top: t.m.timeline.barInset,
            height: t.m.timeline.barHeight,
            // Selection on the raw DOWN, outside the gesture arena: the
            // bar's tap otherwise waits for the move/trim drag recognisers
            // to concede before the Effect controls learn the layer.
            child: ProjectGraphDrop(
              target: (layer: widget.entry.layer, clip: null),
              child: MouseRegion(
              key: ValueKey<String>(
                  'tl-bar-cursor-${_pieceName(nth)}'),
              // The bar's body is a handle, and the cursor says so before the
              // button goes down (P2, §4.1). The two end strips lie over this
              // one and keep their resize arrows; a **locked** bar, and an
              // armed razor, take the plain arrow instead — neither is a grab,
              // and `forbidden` belongs to a refused drop rather than to a
              // surface at rest (P1).
              cursor: held || widget.razor
                  ? SystemMouseCursors.basic
                  : _grab != null
                      ? SystemMouseCursors.grabbing
                      : SystemMouseCursors.grab,
              onEnter: (_) => setState(() => _hover = true),
              onExit: (_) => setState(() => _hover = false),
              child: Listener(
                onPointerDown: (event) {
                  if (event.buttons != kPrimaryButton) return;
                  // A plain press on a bar **already in the selection** leaves
                  // the selection standing: the gesture may be a move
                  // drag of the whole set, and collapsing on the way down
                  // threw the set away before the drag could carry it. A
                  // press that turns out to be only a click still collapses —
                  // in `onTap` below, which a won drag never reaches — so a
                  // click on a selected bar means what it always has. A
                  // modified press keeps its old manners (Ctrl toggles on the
                  // down), and so does the razor, whose click is a cut.
                  final keys = HardwareKeyboard.instance;
                  // The stagger keys keep it too: that press is the start of
                  // a stagger, not a toggle.
                  _keptSelection = !widget.razor &&
                      widget.selected &&
                      (staggerKeysHeld() ||
                          (!keys.isControlPressed &&
                              !keys.isMetaPressed &&
                              !keys.isShiftPressed));
                  if (!_keptSelection) widget.onSelect();
                  _downAt = event.position;
                },
                // The bar opens what its name opens on a double-click — a
                // Sequence layer's view, a Precomp's comp — counted
                // with raw timestamps rather than an `onDoubleTap` below,
                // because a double-tap recogniser beside the razor's `onTapUp`
                // makes the arena hold every single tap back, and the razor
                // stops cutting ([DoubleTap]). Counted on the **up**, and only
                // when the pointer stayed put: it used to count downs, so two
                // quick trim drags read as a double-click and opened the view
                // the hand was only resizing.
                onPointerUp: (event) {
                  final open = widget.onOpenSequence;
                  final downAt = _downAt;
                  _downAt = null;
                  if (open == null || downAt == null) return;
                  if ((event.position - downAt).distance > kTouchSlop) return;
                  if (_barTaps.tap()) open();
                },
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  // Armed razor: a click cuts this layer **where it was clicked**
                  // rather than starting a drag (docs/07 §4.4). At the playhead
                  // is what Cut-at-playhead is for; a razor's whole point is that
                  // the cut lands under the blade. A layer with nothing cuttable
                  // there says so through the engine's calm error, which is
                  // nothing on screen — the cut simply does not happen.
                  onTapUp: widget.razor && !held
                      ? (details) => widget.onRazor(
                            widget
                                .razorFrameAt(left + details.localPosition.dx)
                                .round(),
                          )
                      : null,
                  // Selection usually happened on the down; registering the tap
                  // keeps the click out of any parent recogniser's hands either
                  // way. When the down kept a multi-selection standing
                  // and no drag claimed the gesture, the tap is the click it
                  // turned out to be, and selects now — on the way up, exactly
                  // what the down used to do.
                  onTap: widget.razor && !held
                      ? null
                      : () {
                          if (!_keptSelection) return;
                          _keptSelection = false;
                          widget.onSelect();
                        },
                  // The row's own menu, on the bar. A bar outside the
                  // selection is selected first, so the menu is about it.
                  onSecondaryTapUp: (d) {
                    if (!widget.selected) widget.onSelect();
                    showLayerRowMenu(context,
                        widget.entry.layer.internallayerId, d.globalPosition);
                  },
                  onHorizontalDragDown: widget.razor || held
                      ? null
                      : (d) => _downDx = d.localPosition.dx,
                  supportedDevices: dragDevices,
                  dragStartBehavior: DragStartBehavior.down,
                  onHorizontalDragStart: widget.razor || held
                      ? null
                      // No select here: every drag begins with the down, and the
                      // down already selected.
                      : (d) {
                          // Someone else in a shared project is changing
                          // this layer, or one the drag would carry: it does
                          // not begin, and the release finds nothing to write.
                          if (heldByOthers({
                            '${widget.entry.layer.internallayerId}',
                            if (widget.selected)
                              ...?widget.selectionMove
                                  ?.call()
                                  .layerIds
                                  .map((id) => '$id'),
                          })) {
                            return;
                          }
                          setState(() {
                            _delta = 0;
                            _deltaPx = 0;
                            _timelineDragSnap.reset();
                            _grab = _grabOn(piece, barGrabAt(_downDx, width));
                      _held = _clock == null ? null : piece;
                      _heldNth = nth;
                      _heldPieces = pieces.length;
                            _stretch = _grab != BarGrab.move &&
                                HardwareKeyboard.instance.isShiftPressed &&
                                info.kind != BridgeLayerKind.sequence;
                            _moving = null;
                            _movingIds = null;
                            _mates = const [];
                            if (_grab case final grab?
                                when grab != BarGrab.move &&
                                    !_stretch &&
                                    widget.selected) {
                              final picked = widget.selectionMove?.call();
                              if (picked != null) {
                                _mates = trimMates(picked, widget.entry.layer,
                                    widget.fps, (grab: grab, held: piece));
                              }
                            }
                            if (_grab == BarGrab.move && widget.selected) {
                              final move = widget.selectionMove?.call();
                              final mine = widget.entry.layer.internallayerId;
                              if (move != null &&
                                  move.layerIds.length > 1 &&
                                  move.layerIds.contains(mine)) {
                                _moving = move;
                                _movingIds = {
                                  for (final id in move.layerIds) id.toString(),
                                };
                                _fanned = staggerKeysHeld();
                              }
                            }
                          });
                          _escape.begin(_abandon);
                        },
                  onHorizontalDragUpdate: widget.razor || held
                      ? null
                      // Nothing moves once `Escape` has taken the drag, though
                      // the pointer carries on: the bar is back where it started
                      // and stays there until the button comes up.
                      : (d) {
                          if (!_escape.running) return;
                          setState(() {
                            _deltaPx += d.delta.dx;
                            // The pointer keeps travelling; the bar does not.
                            // Held against the source's ends and against
                            // itself, so a trim can neither run past the media
                            // nor turn the bar inside out — and dragging back
                            // picks the edge up again from where it stuck.
                            final snapped = _snappedDelta(inFrame, outFrame);
                            _delta = _held != null ? snapped : clampBarDelta(
                              grab: _grab ?? BarGrab.move,
                              delta: snapped,
                              inFrame: inFrame,
                              outFrame: outFrame,
                              bounds: _stretch ? BarBounds.free : widget.bounds,
                              earliestFrame: widget.earliestFrame,
                            );
                            // The selection's wall: the earliest bar
                            // in the set meeting comp zero stops all of them,
                            // the same clamp the engine's slide applies — so
                            // the preview and the commit agree to the frame.
                            // A fan stops each bar at the wall on its own.
                            final moving = _moving;
                            if (moving != null && _fanned) {
                              _fan = fanShares(moving,
                                  widget.entry.layer.internallayerId, _delta);
                            } else if (moving != null) {
                              _delta = max(_delta, -moving.minIn);
                            }
                            if (_delta != snapped) _caught = null;
                            _publishPreview();
                          });
                          final write = _writeFor(inFrame, outFrame);
                          if (write != null || _tick.active) {
                            _tick.tick(
                                ProjectReference(
                                    internalid:
                                        widget.entry.layer.internalprojectId),
                                write ?? () {});
                          }
                        },
                  onHorizontalDragEnd: widget.razor || held
                      ? null
                      : (details) {
                          if (!_escape.end()) return;
                          final save = _grab == BarGrab.move
                              ? libraryTargetAt(context, details.globalPosition,
                                  layer: widget.entry.layer.internallayerId.toString())
                              : null;
                          if (save == null) {
                            _commit(inFrame, outFrame);
                          } else {
                            _abandon();
                            save();
                          }
                        },
                  onHorizontalDragCancel: widget.razor || held
                      ? null
                      : () {
                          _escape.end();
                          _abandon();
                        },
                  child: AnimatedContainer(
                    duration: mark.duration,
                    curve: mark.curve,
                    key: ValueKey<String>(
                        'tl-bar-fill-${_pieceName(nth)}'),
                    decoration: t.m.barBox(
                        context,
                        Color.lerp(label, t.textPrimary, _hover ? 0.12 : 0)!,
                        selected: widget.selected,
                        muted: muted,
                        style: barStyle),
                    child: Stack(
                      children: [
                        if (widget.showName)
                          Positioned(
                            left: look.barEdge + 6,
                            right: 2,
                            top: 0,
                            bottom: keyHeader > 0 ? look.barHeight - keyHeader : 0,
                            child: IgnorePointer(
                              child: Align(
                                alignment: Alignment.centerLeft,
                                child: Text(
                                  info.name,
                                  key: ValueKey<String>(
                                      'tl-bar-name-${_pieceName(nth)}'),
                                  style: t.small.copyWith(
                                      fontSize: 10,
                                      color: muted
                                          ? t.textDisabled
                                          : t.m.barLabel(label)),
                                  maxLines: 1,
                                  overflow: TextOverflow.clip,
                                  softWrap: false,
                                ),
                              ),
                            ),
                          ),
                        // A Sequence layer's bar stays a plain bar: the clips and
                        // their edit points are the sequence view's to draw, and
                        // split lines up here only said the same thing twice.
                        // What the bar does show is where its clips are
                        // *not* — the gaps, faint, the way a trimmed footage
                        // layer shows the source it is not using.
                        if (info.clips.isNotEmpty)
                          Positioned.fill(
                            child: IgnorePointer(
                              child: CustomPaint(
                                painter: SequenceGapsPainter(
                                  clips: info.clips,
                                  scroll: _animateSpan || shift != 0 ? null : widget.hScroll,
                                  axis: widget.axis,
                                  left: left - shift * widget.axis.perFrame,
                                  ink: t.surface0,
                                ),
                              ),
                            ),
                          ),
                        if (widget.captions case final track?)
                          Positioned.fill(
                            child: IgnorePointer(
                              child: CustomPaint(
                                painter: CaptionMarksPainter(
                                  track: track,
                                  axis: axis,
                                  left: left,
                                  ink: t.surface0,
                                ),
                              ),
                            ),
                          ),
                        // The two trim zones say so under the pointer: a bar
                        // whose ends can be taken hold of should not have to be
                        // discovered by trial. Inside the gesture detector, not
                        // over it, so hovering never costs the drag its events.
                        if (!held && !widget.razor) ...[
                          _trimCursor(width, left: true),
                          _trimCursor(width, left: false),
                        ],
                        if (info.copy case final copy?)
                          Positioned.fill(
                            child: IgnorePointer(
                              child: CustomPaint(
                                painter: CopyEndsPainter(
                                  copy: copy,
                                  pxPerSecond: widget.fps > 0
                                      ? (widget.axis.xOf(widget.fps.round()) -
                                          widget.axis.xOf(0))
                                      : 0,
                                  ink: t.surface0,
                                ),
                              ),
                            ),
                          ),
                        Positioned.fill(
                          child: IgnorePointer(
                            child: CustomPaint(
                              key: ValueKey<String>(
                                  'tl-bar-ends-${_pieceName(nth)}'),
                              painter: BarEndMarksPainter(
                                atIn: piece.backwards
                                    ? atMax && piece.atOut
                                    : atMin && piece.atIn,
                                atOut: piece.backwards
                                    ? atMin && piece.atIn
                                    : atMax && piece.atOut,
                                colour: t.surface0,
                              ),
                            ),
                          ),
                        ),
                        Positioned.fill(
                          child: IgnorePointer(
                            child: TweenAnimationBuilder<double>(
                              tween: Tween(end: widget.selected ? 1.0 : 0.0),
                              duration: mark.duration,
                              curve: mark.curve,
                              builder: (_, amount, __) => CustomPaint(
                              key: ValueKey<String>(
                                  'tl-bar-edge-${_pieceName(nth)}'),
                              painter: BarMarksPainter(
                                t.m,
                                _hover && !muted && !widget.selected
                                    ? Color.lerp(label, t.textPrimary, clipEdgeHoverLift)!
                                    : label,
                                radius: barStyle.radius,
                                selected: widget.selected,
                                amount: amount,
                                muted: muted,
                              ),
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            )),
          );
    }
    return SizedBox(
      height: t.density.laneRow,
      // **Both children are keyed.** The ghost comes and goes as the bar is
      // trimmed, and without keys the children were matched by position: the
      // ghost appearing took the bar's slot, so the bar's element — and with it
      // the gesture recogniser holding the drag — was rebuilt from scratch
      // mid-gesture. The bar moved by the first update's frames and then went
      // dead, which is what "dragging a footage edge only moves one frame"
      // was. Keys keep each child matched to its own element however many
      // there are.
      child: Stack(
        children: [
          // Lantern's selected row: accent_soft behind the bar, rounded as
          // the outline's row is. Not while the layer is in hand, when the
          // lifted card is that fill.
          if (!LayerLift.of(context))
            Positioned(
              key: ValueKey<String>(
                  'tl-bar-rowfill-${widget.entry.layer.internallayerId}'),
              left: 0,
              right: 0,
              top: 0,
              bottom: 0,
              child: IgnorePointer(
                child: AnimatedContainer(
                  duration: mark.duration,
                  curve: mark.curve,
                  color: t.m.fill.withValues(alpha: widget.selected ? t.m.fill.a : 0),
                ),
              ),
            ),
          // What the drag landed on, marked while it holds it (docs/07 §4.5) —
          // the same hairline the lane keys draw, because it is the same
          // service. Behind the bar, so the bar it caught is still legible.
          if (_caught != null)
            Positioned(
              key: ValueKey<String>(
                  'tl-bar-snap-caught-${widget.entry.layer.internallayerId}'),
              left: widget.axis.xOf(_caught!.frame) - 0.5,
              top: 0,
              bottom: 0,
              width: 1,
              child: IgnorePointer(child: ColoredBox(color: t.m.accentLine)),
            ),
          if (hasBar) for (final (nth,ghost) in ghost.indexed)
            Positioned(
              key: ValueKey<String>('tl-bar-ghost-${_pieceName(nth)}'),
              left: ghost.$1,
              width: (ghost.$2 - ghost.$1).clamp(1.0, 1e6),
              top: t.m.timeline.barInset,
              height: t.m.timeline.barHeight,
              child: IgnorePointer(
                child: Container(
                  decoration: BoxDecoration(
                    // A hairline and nothing inside it (§12A.1): the outline
                    // says how far this same clip *could* still be pulled, and
                    // a fill would read as a second, dimmer object sitting
                    // behind the bar rather than as the bar's own reach.
                    border: Border.all(
                      color: label.withValues(alpha: 0.25),
                      width: 1,
                    ),
                    // Follows the bar's own ends: this *is* the bar, drawn as
                    // far as its source goes, and a rectangle round a capsule
                    // would read as a second object rather than the same one.
                    borderRadius: BorderRadius.circular(t.m.timeline.barRadius),
                  ),
                ),
              ),
            ),
          if (hasBar) for (final (nth,piece) in pieces.indexed) body(piece,nth),
          if (widget.summaryKeys.isNotEmpty)
            Positioned.fill(
              top: keyHeader > 0 ? look.barInset + keyHeader : 0,
              bottom: keyHeader > 0 ? look.barInset : 0,
              key: ValueKey<String>(
                  'tl-bar-keys-${widget.entry.layer.internallayerId}'),
              child: KeySummary(
                keys: widget.summaryKeys,
                fps: widget.fps,
                shift: shift,
                on: _on, ownShift:ownShift,
                axis: widget.axis,
              ),
            ),
          // Someone else in a shared project is changing this layer: its
          // bar is theirs, dimmed under their name, and takes no press.
          if (hasBar) for (final piece in pieces)
          Positioned(
            left: widget.axis.xOf(piece.from),
            width: (widget.axis.xOf(piece.to)-widget.axis.xOf(piece.from)).clamp(2.0,1e6),
            top: t.m.timeline.barInset,
            height: t.m.timeline.barHeight,
            child: HeldVeil(names: ['${widget.entry.layer.internallayerId}']),
          ),
          // The layer's own markers, over the bar so they take the
          // pointer ahead of it — a flag is a much smaller target than a bar,
          // and a right-click meant for one must not open the bar's menu.
          // They travel with a move, because they are part of the layer.,
          ..._flags.exits(context, widget.entry.layer.internallayerId, widget.axis,
              info.markers.map((m) => (m.marker, clock == null
                  ? m.frame.toInt()
                  : clock.compAt(m.frame + ownShift).round())),
              shift: clock == null ? shift : 0),
          for (final m in info.markers)
            for (final place in clock == null
                ? [KeyPlace.at(0, m.frame.toDouble() + shift)]
                : keyPlacesOf(0, clock, m.frame + ownShift))
            Positioned(
              key: ValueKey((m.marker.id, place.nth)),
              left: widget.axis.xOf(place.frame) - MarkerFlag.width / 2,
              bottom: 0,
              child: MouseRegion(
                cursor: SystemMouseCursors.click,
                child: GestureDetector(
                  key: ValueKey<String>(
                      'tl-layer-marker-${m.marker.id}${place.nth == 0 ? '' : '@${place.nth}'}'),
                  behavior: HitTestBehavior.opaque,
                  onSecondaryTapUp: (d) =>
                      _markerMenu(context, m.marker, d.globalPosition),
                  // A left click on a flag is a click on its layer, which is
                  // what the bar under it would have done.
                  onTap: widget.onSelect,
                  child: MarkerFlag(
                    label: m.marker.label,
                    fill: markerColour(t, m.marker)
                        .withValues(alpha: place.shown ? 1 : 0.35),
                    text: markerLabelStyle(t),
                  ),
                ),
              ),
            ),
          if (_caught case final target? when _grab != null && _grab != BarGrab.move)
            Positioned(
              left: widget.axis.xOf(target.frame) - 2.5,
              top: t.m.timeline.barInset,
              height: t.m.timeline.barHeight,
              width: 5,
              child: TimelineTrimSnapMark(theme: t),
            ),
          if (_grab != null)
            if (_held == null) _dragHint(inFrame, drawIn, drawOut)
            else _dragHint(_held!.from, pieces[_heldNth].from.round(), pieces[_heldNth].to.round()),
        ],
      ),
    );
  }

  /// The `f<in>–f<out> · <frames> f` pill beside the pointer while the bar is
  /// moved or trimmed.
  String _pieceName(int nth) {
    final id = '${widget.entry.layer.internallayerId}';
    return nth == 0 ? id : '$id@$nth';
  }

  BarGrab _grabOn(ShownSpan piece, BarGrab side) {
    if (side == BarGrab.move) return side;
    final atIn = (side == BarGrab.trimIn) != piece.backwards;
    if (atIn) return piece.atIn ? BarGrab.trimIn : BarGrab.move;
    return piece.atOut ? BarGrab.trimOut : BarGrab.move;
  }

    Widget _dragHint(num restIn, int drawIn, int drawOut) {
    final moving = _moving;
    final text = _fanned && moving != null
        ? l10n.timelineBarFanHint(staggerGap(
            held: moving.staggerOrder
                .indexOf(widget.entry.layer.internallayerId),
            count: moving.staggerOrder.length,
            delta: _delta))
        : l10n.timelineBarDragHint(drawIn, drawOut, drawOut - drawIn);
    final x = widget.axis.xOf(restIn) + _downDx + _deltaPx;
    // Beside the pointer, or on its other side where the axis has run out.
    // The text is 8px mono, so its width is near enough five a letter.
    final pill = text.length * 5.0 + 8;
    return Positioned(
      key: const ValueKey<String>('tl-bar-drag-hint'),
      left: x + 8 + pill > widget.axis.width ? x - 8 - pill : x + 8,
      top: 1,
      child: HintPill(text: text),
    );
  }

  /// The right-click menu on a marker sitting on a layer's bar — the shared
  /// marker menu, with Delete all on it.
  ///
  /// Deleting here touches **this layer's** list and nothing else. A layer's
  /// markers are its own copy of whatever composition was dropped in, so a
  /// delete cannot reach into that comp — or into the other places it is used.
  void _markerMenu(BuildContext context, BridgeMarker marker, Offset at) {
    showMarkerMenuFrb(
      context: context,
      position: at,
      marker: marker,
      markers: () => [for (final m in widget.entry.info.markers) m.marker],
      write: (markers) {
        widget.entry.layer.setMarkers(markers: markers);
        widget.onChanged();
      },
      deleteAll: true,
      keyPrefix: 'tl-layer-marker',
    );
  }

  Widget _trimCursor(double width, {required bool left}) {
    final edge = barTrimWidth(width);
    return Positioned(
      left: left ? 0 : null,
      right: left ? null : 0,
      top: 0,
      bottom: 0,
      width: edge,
      child: const MouseRegion(
        cursor: SystemMouseCursors.resizeLeftRight,
        child: SizedBox.expand(),
      ),
    );
  }

  void _publishPreview() {
    final grab = _grab;
    if (grab == null) return;
    final id = widget.entry.layer.internallayerId.toString();
    // A stretch from the in end slides the layer, so its keys travel too.
    final fan = _fan;
    if (_clock case final clock?) {
      final own = _ownNow(clock);
      widget.dragPreview.value = BarDragPreview(
          id,
          fan?.keys.toSet() ??
              _movingIds ??
              {id, for (final m in _mates) '${m.entry.layer.internallayerId}'},
          _delta,
          _delta,
          grab == BarGrab.move ? _delta : 0,
          fan: fan,
          trims: _trims(_delta),
          own: own,
          ownShift: _ownShiftNow(own));
      return;
    }
    widget.dragPreview.value = _stretch && grab == BarGrab.trimIn
        ? BarDragPreview(id, {id}, _delta, 0, _delta)
        : _fanned && fan != null
            ? BarDragPreview(id, fan.keys.toSet(), _delta, _delta, _delta,
                fan: fan)
            : barDragPreview(id, grab, _delta,
                moving: _movingIds, trims: _trims(_delta));
  }

  /// One write for the whole gesture, so a move that shifted the in point
  /// and the start offset together is a single undo step — and a move that
  /// carried the whole selection is **still one**: a single
  /// `slide_layers` batch, not one `set_span` per layer.
  void _commit(int inFrame, int outFrame) {
    final write = _writeFor(inFrame, outFrame);
    setState(() {
      _stretch = false;
      _delta = 0;
      _deltaPx = 0;
      _grab = null;
      _held = null;
      _moving = null;
      _movingIds = null;
      _mates = const [];
      _fanned = false;
      _fan = null;
      _caught = null;
    });
    widget.dragPreview.value = null;
    if (write != null) {
      write();
      widget.onChanged();
    }
    _tick.cancel();
  }

  void Function()? _writeShown(ShownSpan held) {
    final grab = _grab;
    final moving = _moving;
    final fan = _fan;
    final delta = _delta;
    if (grab == null || delta == 0) return null;
    final entry = widget.entry;
    final fps = widget.fps;
    if (grab == BarGrab.move) {
      final mine = entry.layer.internallayerId;
      if (moving == null) {
        return () =>
            slideShown(widget.comp, [entry], fps, delta, held: {mine: held});
      }
      return () => widget.comp.fanLayers(layerIds: moving.layerIds, travels: [
            for (final e in moving.entries)
              travelOf(widget.comp, e, fps,
                  fan == null ? delta : fan['${e.layer.internallayerId}'] ?? 0,
                  held: e.layer.internallayerId == mine ? held : null),
          ]);
    }
    final stretch = _stretch;
    final span = trimmedSpan(widget.comp, entry, fps, (grab: grab, held: held),
        delta, stretch ? BarBounds.free : widget.bounds);
    if (stretch) {
      if (span == null) return null;
      return () {
        try {
          entry.layer.stretchTo(
              inPoint: span.inPoint, outPoint: span.outPoint);
        } catch (_) {}
      };
    }
    final mates = _mates;
    return () => trimLayers(widget.comp, fps, delta, entry, span, mates);
  }

  void Function()? _writeFor(int inFrame, int outFrame) {
    if (_held case final held? when _clock != null) return _writeShown(held);
    final grab = _grab;
    final moving = _moving;
    // Read before the gesture is cleared below: how far the pointer went, to
    // the part of a frame, and whether the bar was held on a snap target.
    final raw = widget.axis.framesOfPx(_deltaPx);
    final free = !widget.quantiseSound && _caught == null;
    // Clamped once more on the way out: a source length that arrived from its
    // probe part-way through the gesture only reaches the bar on the next
    // build, and what is committed must obey the bounds in force at release.
    var delta = grab == null
        ? 0
        : clampBarDelta(
            grab: grab,
            delta: _delta,
            inFrame: inFrame,
            outFrame: outFrame,
            bounds: _stretch ? BarBounds.free : widget.bounds,
            earliestFrame: widget.earliestFrame,
          );
    if (moving != null && !_fanned) delta = max(delta, -moving.minIn);
    final stretch = _stretch;
    final fan = _fanned ? _fan : null;
    if (grab == null) return null;

    if (fan != null && moving != null) {
      return () => widget.comp.fanLayers(layerIds: moving.layerIds, travels: [
            for (final e in moving.entries)
              travelOf(widget.comp, e, widget.fps,
                  fan['${e.layer.internallayerId}'] ?? 0),
          ]);
    }

    // Sound may sit between two frames. With the setting off an Audio layer
    // goes where the pointer let go, and with it on a layer that was left
    // between two frames lands on one. The engine takes the part of a frame
    // only when every layer that moves is sound.
    var ticks = 0;
    if (grab == BarGrab.move &&
        widget.entry.info.kind == BridgeLayerKind.audio) {
      final fps = widget.fps;
      if (fps > 0 && free) {
        delta = raw.floor();
        if (moving != null) delta = max(delta, -moving.minIn);
        ticks = ((raw - raw.floor()) / fps * 48000).round();
      } else if (fps > 0 && delta != 0) {
        final span = widget.entry.info.span.inPoint;
        final past = span.num / span.den * fps - inFrame;
        ticks = -(past / fps * 48000).round();
      }
    }
    if (delta == 0 && ticks == 0) return null;

    if (stretch) {
      final grabbedIn = grab == BarGrab.trimIn;
      return () {
        try {
          widget.entry.layer.stretchTo(
            inPoint: widget.comp.timeOfFrame(
                frame: grabbedIn ? inFrame + delta : inFrame),
            outPoint: widget.comp.timeOfFrame(
                frame: grabbedIn ? outFrame : outFrame + delta),
          );
        } catch (_) {}
      };
    }

    if (grab == BarGrab.move && (moving != null || ticks != 0)) {
      return () => slideShown(widget.comp, moving?.entries ?? [widget.entry],
          widget.fps, delta,
          nudgeTicks: ticks);
    }

    final span = widget.entry.info.span;
    if (grab == BarGrab.move) {
      return () => widget.entry.layer.setSpan(
            span: spanMoved(span,
                from: widget.comp.timeOfFrame(frame: 0),
                to: widget.comp.timeOfFrame(frame: delta)),
          );
    }
    final entry = widget.entry;
    final fps = widget.fps;
    final end = (grab: grab, held: shownSpans(entry, fps).first);
    final trimmed =
        trimmedSpan(widget.comp, entry, fps, end, delta, widget.bounds);
    final mates = _mates;
    return () => trimLayers(widget.comp, fps, delta, entry, trimmed, mates);
  }
}

BridgeSpan spanMoved(BridgeSpan span,
    {required BridgeRational from, required BridgeRational to}) {
  final common = [span.inPoint, span.outPoint, span.startOffset, from, to]
      .map((t) => t.den.toInt())
      .fold(1, (a, b) => a ~/ a.gcd(b) * b);
  int on(BridgeRational t) => t.num.toInt() * (common ~/ t.den.toInt());
  BridgeRational moved(BridgeRational t) =>
      BridgeRational(num: on(t) + on(to) - on(from), den: common);
  return BridgeSpan(
    inPoint: moved(span.inPoint),
    outPoint: moved(span.outPoint),
    startOffset: moved(span.startOffset),
  );
}

enum BarGrab { move, trimIn, trimOut }

/// What is keyed under a shut row, at half scale (§12A.1): a shut layer's
/// bar, and a shut heading among an effect's rows. A summary, not a target.
class KeySummary extends StatelessWidget {
  final List<BridgeKeyframe> keys;
  final double fps;

  /// How far the keys are drawn along, in frames: a bar being moved.
  final int shift;
  final CompositionReference? on;
  final double ownShift;
  final TimelineAxis axis;

  const KeySummary({
    super.key,
    required this.keys,
    required this.fps,
    required this.shift,
    this.on,
    this.ownShift = 0,
    required this.axis,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final clock = clockIn(on);
    final marks = summaryMarks(keys, fps, clock: clock, ownShift: ownShift);
    return IgnorePointer(
      child: SizedBox(
        width: axis.width,
        child: CustomPaint(
          painter: KeySummaryPainter(
            frames: marks.frames,
            shapes: marks.shapes,
            axis: axis,
            ink: summaryInk(t),
            shift: clock == null ? shift : 0,
          ),
        ),
      ),
    );
  }
}

typedef SummaryInk = ({Color colour, bool outlined});

SummaryInk summaryInk(LumitTheme t) => t.tokens.roomed
    ? (colour: t.textSecondary, outlined: true)
    : (colour: t.animated, outlined: false);

typedef SummaryMarks = ({List<double> frames, List<(KeyShape, KeyShape)> shapes});

const SummaryMarks noSummaryMarks = (frames: [], shapes: []);

SummaryMarks summaryMarks(Iterable<BridgeKeyframe> keys, double fps,
    {GroupClock? clock, double ownShift = 0}) {
  final marks = SplayTreeMap<double, (KeyShape, KeyShape)>();
  for (final key in keys) {
    final shape = keyShapeOf(key);
    for (final frame in clock == null
        ? [laneKeyFrame(key, fps)]
        : [for (final place in keyPlacesOf(0, clock,
            rationalSeconds(key.time) * fps + ownShift)) place.frame]) {
      marks.update(frame, (was) => (
        was.$1 == shape.$1 ? was.$1 : KeyShape.diamond,
        was.$2 == shape.$2 ? was.$2 : KeyShape.diamond,
      ), ifAbsent: () => shape);
    }
  }
  return (frames: [...marks.keys], shapes: [...marks.values]);
}

void paintSummaryFrames(Canvas canvas, Rect band, TimelineAxis axis,
    List<double> frames, SummaryInk ink,
    {double shift = 0, List<(KeyShape, KeyShape)> shapes = const []}) {
  if (frames.isEmpty || band.isEmpty || axis.perFrame <= 0) return;
  final half = min(ink.outlined ? 3.5 : _summaryKeyHalf,
      min(band.height / 2 - 1.5, band.width / 2 - 2));
  if (half < 1.5) return;
  final inset = min(half + 3, band.width / 2);
  final left = band.left + inset;
  final right = max(left, band.right - inset);
  final view = canvas.getLocalClipBounds().inflate(inset + half).intersect(band);
  if (view.isEmpty) return;
  final first = axis.frameAtExact(view.left) - shift - precisionErrorTolerance;
  final last = axis.frameAtExact(view.right) - shift + precisionErrorTolerance;
  final paint = Paint()
    ..color = ink.colour
    ..style = ink.outlined ? PaintingStyle.stroke : PaintingStyle.fill
    ..strokeWidth = 1;
  double previous = double.negativeInfinity;
  var lo = 0;
  var hi = frames.length;
  while (lo < hi) {
    final middle = (lo + hi) ~/ 2;
    if (frames[middle] < first) {
      lo = middle + 1;
    } else {
      hi = middle;
    }
  }
  for (var i = lo; i < frames.length; i++) {
    final frame = frames[i];
    if (frame > last) break;
    final x = axis.xOf(frame + shift).clamp(left, right);
    if (x - previous < half * 2 + 1) continue;
    canvas.drawPath(keyMarkPath(
        i < shapes.length ? shapes[i] : (KeyShape.diamond, KeyShape.diamond),
        x, band.center.dy, half), paint);
    previous = x;
  }
}

class KeySummaryPainter extends CustomPainter {
  final List<double> frames;
  final List<(KeyShape, KeyShape)> shapes;
  final TimelineAxis axis;
  final SummaryInk ink;
  final num shift;

  const KeySummaryPainter({
    required this.frames, this.shapes = const [],
    required this.axis, required this.ink, required this.shift,
  });

  @override
  void paint(Canvas canvas, Size size) =>
      paintSummaryFrames(canvas, Offset.zero & size, axis, frames, ink,
          shift: shift.toDouble(), shapes: shapes);

  @override
  bool shouldRepaint(KeySummaryPainter old) =>
      !listEquals(old.frames, frames) || !listEquals(old.shapes, shapes) ||
      old.ink != ink || old.shift != shift ||
      old.axis.frames != axis.frames || old.axis.width != axis.width ||
      old.axis.inset != axis.inset;

  // The marks are a statement, not a target: the marquee under them keeps
  // the pointer.
  @override
  bool? hitTest(Offset position) => false;
}
