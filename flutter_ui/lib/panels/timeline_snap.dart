// Snapping in the Timeline (docs/07-UI-SPEC.md §4.5).
//
// **In plain terms.** While you drag something along the Timeline it should
// want to land on the things already there — the start of a layer, a keyframe,
// a marker, the playhead — rather than a hair away from them. That wanting is
// snapping, and this file is the arithmetic of it: given where the pointer says
// the thing is, and everything it could land on, where does it actually go?
//
// **Two rules the spec fixes, and both matter.**
//
// *Distance is measured in screen pixels, never in time.* Zoomed out, a
// hundred frames may be ten pixels apart and snapping should be eager; zoomed
// in, one frame may be fifty pixels and it should not reach across three of
// them. Measuring in pixels makes the magnification the precision control,
// which is what makes the same slop feel right at every zoom.
//
// *What caught the drag is reported, not just where it landed.* The spec
// requires the target to be indicated at the moment of capture — otherwise a
// drag that jumps looks like a bug rather than a service. So the result carries
// the target, and the caller draws it.
//
// All of it is pure, so all of it is tested against hand-computed cases rather
// than by dragging in a widget tree.

import 'dart:collection';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart' show HardwareKeyboard;

import '../src/rust/api/beats.dart';
import '../src/rust/api/composition.dart';
import 'dart:math' as math;
import '../state/caption_tracks.dart';
import '../state/group_clock.dart';
import '../state/os_keys.dart';
import 'timeline_clip_window.dart';
import 'graph_maths.dart' show rationalSeconds;
import 'timeline_beat_grid.dart';
import 'timeline_extras_frb.dart' show ClockedAxis, TimelineAxis;

/// What a snap landed on. The kind is for the *indicator* — a snap to a marker
/// and a snap to the playhead are the same arithmetic and different news.
enum SnapKind {
  layerIn,
  layerOut,

  editPoint,

  keyframe,

  /// A composition or layer marker. **Beat markers are markers** — beat
  /// detection writes ordinary markers, so they are snap targets by being
  /// markers rather than by being a separate kind (docs/09-AUDIO.md).
  marker,
  beat,
  playhead,
  workAreaStart,
  workAreaEnd,
}

@immutable
class SnapTarget {
  final double frame;
  final SnapKind kind;
  final String? clipId;
  final String? layerId;
  final String? markerId;

  final double minPerFrame;
  const SnapTarget(this.frame, this.kind, {this.minPerFrame=0, this.clipId, this.layerId, this.markerId});

  @override
  bool operator ==(Object other) =>
      other is SnapTarget &&
      other.frame == frame &&
      other.kind == kind &&
      other.clipId == clipId && other.layerId == layerId && other.markerId == markerId;

  @override
  int get hashCode => Object.hash(frame, kind, clipId, layerId, markerId);

  @override
  String toString() => 'SnapTarget($frame, ${kind.name})';
}

abstract interface class NearTargets implements Iterable<SnapTarget> {
  Iterable<SnapTarget> near(double frame, double reach);
}

class _WhereTargets extends Iterable<SnapTarget> implements NearTargets {
  _WhereTargets(this._of, this._test);

  final NearTargets _of;
  final bool Function(SnapTarget) _test;

  @override
  Iterator<SnapTarget> get iterator => _all.iterator;

  Iterable<SnapTarget> get _all sync* {
    for (final target in _of) {
      if (_test(target)) yield target;
    }
  }

  @override
  Iterable<SnapTarget> where(bool Function(SnapTarget) test) =>
      _WhereTargets(this, test);

  @override
  Iterable<SnapTarget> followedBy(Iterable<SnapTarget> other) =>
      _FollowedTargets(this, other);

  @override
  Iterable<SnapTarget> near(double frame, double reach) =>
      _of.near(frame, reach).where(_test);
}

class _FollowedTargets extends Iterable<SnapTarget> implements NearTargets {
  _FollowedTargets(this._of, this._more);

  final NearTargets _of;
  final Iterable<SnapTarget> _more;

  @override
  Iterator<SnapTarget> get iterator => _all.iterator;

  Iterable<SnapTarget> get _all sync* {
    yield* _of;
    yield* _more;
  }

  @override
  Iterable<SnapTarget> near(double frame, double reach) =>
      _of.near(frame, reach).followedBy(_more);
}

/// Where a drag landed, and what caught it — null when nothing did, which is
/// what tells the caller to draw no indicator.
typedef SnapResult = ({double frame, SnapTarget? caught});

/// How near, in screen pixels, a drag has to come before a target takes it.
///
/// Twelve, the same reach the Viewer's anchor snap has. Eight felt too weak when
/// dragging across a marker, and `Ctrl` still lets a drag land beside one.
const double snapSlopPixels = 12;

/// How far a drag has travelled in whole frames, with the magnet applied, and
/// what it caught.
///
/// [sources] are the frames the grab actually moves: a trim moves one end, a
/// move moves both, and then the **nearer capture** is the one that takes the
/// drag. [rawFrames] is the pointer's own travel, and the caller must hand it
/// over afresh on every move rather than feeding back the snapped answer -
/// otherwise an end caught on a target could not be pulled off it again.
///
/// The dragged thing's own ends belong out of [targets]: a target standing
/// where a source already is is a magnet at zero travel, which pins the drag
/// where it started.
({int delta, SnapTarget? caught}) snappedDelta({
  required double rawFrames,
  required double perFrame,
  required List<double> sources,
  required Iterable<SnapTarget> targets,
  required bool magnet,
  Set<String> movingClipIds = const {},
  required TimelineDragSnap drag,
  bool Function(SnapTarget)? exclude,
}) =>
    drag.update(rawFrames, perFrame, sources, targets, magnet,
        exclude: (target) => movingClipIds.contains(target.clipId) ||
            (exclude?.call(target) ?? false));

/// Whether a drag in flight should ignore snapping this instant.
///
/// `Ctrl` held suspends it (docs/07 §4.5) — the escape hatch for the one time
/// in ten that the thing you want is exactly where a snap will not let you put
/// it. Held rather than toggled, because it is wanted for a moment inside a
/// gesture rather than for a session.
bool snapSuspended({required bool controlPressed}) => controlPressed;

bool keysSnap(bool magnet) =>
    (magnet || HardwareKeyboard.instance.isShiftPressed) &&
    !snapSuspended(controlPressed: ctrlHeld());

/// A scrub catches a frame only after crossing it. Continuing past the
/// catch distance, or reversing direction, gives control back to the pointer.
class PlayheadSnap {
  double? _previous;
  ({SnapTarget target, double direction})? _latch;

  void begin(double? frame) {
    _previous = frame;
    _latch = null;
  }

  SnapTarget? update({
    required double frame,
    required double perFrame,
    required Iterable<SnapTarget> targets,
    required bool enabled,
    int? lastFrame,
    bool includePlayhead = false,
    bool wholeFrames = true,
    bool Function(SnapTarget)? exclude,
  }) {
    final previous = _previous;
    _previous = frame;
    final held = _latch;
    _latch = null;
    if (!enabled || previous == null || perFrame <= 0) return null;

    double position(SnapTarget target) =>
        wholeFrames ? target.frame.roundToDouble() : target.frame;
    bool eligible(SnapTarget target) =>
        perFrame >= target.minPerFrame && (includePlayhead || target.kind != SnapKind.playhead) &&
        !(exclude?.call(target) ?? false) &&
        (lastFrame == null ||
            position(target) >= 0 && position(target) <= lastFrame);
    final direction = (frame - previous).sign;
    if (held != null && (direction == 0 || direction == held.direction)) {
      final distance =
          (frame - position(held.target)) * held.direction * perFrame;
      if (distance <= snapSlopPixels && eligible(held.target) && targets.contains(held.target)) {
        _latch = held;
        return held.target;
      }
    }

    if (direction == 0) return null;
    var nearest = double.infinity;
    // Latching tests rounded frame positions below. Include both sides
    // of a half-frame boundary when querying the raw marker positions.
    for (final target in _near(targets, frame,
        snapSlopPixels / perFrame + (wholeFrames ? 0.5 : 0))) {
      if (!eligible(target)) continue;
      final at = position(target);
      final distance = (frame - at) * direction * perFrame;
      if ((at - previous) * direction <= 0 ||
          distance < 0 ||
          distance > snapSlopPixels ||
          distance >= nearest) {
        continue;
      }
      nearest = distance;
      _latch = (target: target, direction: direction);
    }
    return _latch?.target;
  }
}

class TimelineDragSnap {
  final _anchors = <double, PlayheadSnap>{};
  double? _active;
  double? _previous = 0;
  double? _start = 0;

  void reset({double? from = 0}) {
    _anchors.clear();
    _active = null;
    _previous = from;
    _start = from;
  }

  ({int delta, SnapTarget? caught}) update(
    double raw, double perFrame, List<double> sources,
    Iterable<SnapTarget> targets, bool enabled, {
    bool Function(SnapTarget)? exclude,
  }) {
    final move = updateExact(raw, perFrame, sources, targets, enabled, exclude: exclude);
    return (delta: move.delta.round(), caught: move.caught);
  }

  ({double delta, SnapTarget? caught}) updateExact(
    double raw, double perFrame, List<double> sources,
    Iterable<SnapTarget> targets, bool enabled, {
    bool Function(SnapTarget)? exclude,
  }) {
    ({double source, SnapTarget target})? best;
    var nearest = double.infinity;
    for (final source in sources) {
      final anchor = _anchors.putIfAbsent(source,
          () => PlayheadSnap()..begin(source + (_previous ?? raw)));
      final target = anchor.update(
        frame: source + raw, perFrame: perFrame, targets: targets,
        enabled: enabled, includePlayhead: true, wholeFrames: false,
        exclude: exclude,
      );
      if (target == null) continue;
      final distance = (target.frame - source - raw).abs();
      if (source != _active && distance >= nearest) continue;
      nearest = source == _active ? -1 : distance;
      best = (source: source, target: target);
    }
    _anchors.removeWhere((source, _) => !sources.contains(source));
    _previous = raw;
    _active = best?.source;
    final start = _start;
    if (start != null && (raw - start).abs() * perFrame < 0.5) {
      return (delta: start, caught: null);
    }
    return best == null
        ? (delta: raw, caught: null)
        : (delta: best.target.frame - best.source, caught: best.target);
  }
}

/// One lane's keys, as the gatherer wants them: the row's id (so the lane
/// being dragged can leave its own keys out) and the frames its diamonds sit
/// on.
///
/// An `Iterable`, so a lane's frames can be read straight off its keys as the
/// gatherer walks them: a baked camera would otherwise cost a list of
/// thousands per property to build a list of thousands.
typedef SnapKeyRow = ({String rowId, Iterable<double> frames});

/// Everything on the Timeline a drag could land on, gathered from the read
/// model — so building the list costs no bridge calls.
///
/// The spec's list (docs/07 §4.5): **edit points** (the cuts inside a Sequence
/// layer), **layer in/out points**, **keyframes**, **markers** (composition and
/// layer, beat markers among them), **the playhead**, and the **work area
/// edges**.
///
/// [exceptRow] drops one lane's keys, so a key being dragged does not snap to
/// itself — which would pin it where it started and look like a broken drag.
///
/// Everything is in comp frames, which is what the lanes are drawn in.
///
/// [playhead] is the playhead itself rather than the frame it was on. A panel
/// gathers this list when it builds, and a panel does not build again because
/// the playhead moved, so a list holding [playheadFrame] alone goes on offering
/// the frame the playhead has since left. Given the listenable, the list reads
/// it each time a drag asks.
List<SnapTarget> snapTargetsOf({
  required List<BridgeLayerEntry> layers,
  required List<BridgeMarker> compMarkers,
  required List<SnapKeyRow> keyRows,
  required int playheadFrame,
  ({int start, int end, bool whole})? work,
  required double fps,
  CaptionTracks? captions,
  Set<String> wordRows = const {},
  bool cutTargets = false,
  String? exceptRow,
  ValueListenable<int>? playhead,
  BridgeBeatGrid? grid,
  int frames = 0,
}) {
  final out = <SnapTarget>[
    SnapTarget(playheadFrame.toDouble(), SnapKind.playhead),
  ];
  // The work area's edges, unless it is the whole comp — in which case they are
  // the comp's own ends and snapping to them says nothing.
  if (work != null && !work.whole) {
    out
      ..add(SnapTarget(work.start.toDouble(), SnapKind.workAreaStart))
      ..add(SnapTarget(work.end.toDouble(), SnapKind.workAreaEnd));
  }
  for (final marker in compMarkers) {
    final frame = rationalSeconds(marker.time) * fps;
    final id = marker.id.toString();
    out.add(SnapTarget(frame, SnapKind.marker, markerId: id));
    if ((marker.durationFrames ?? 0) > 0) {
      out.add(SnapTarget(frame + marker.durationFrames!, SnapKind.marker, markerId: id));
    }
  }
  final edits = <_EditPoints>[];
  var edgeCount = 0;
  for (final entry in layers) {
    final info = entry.info;
    final layerId = entry.layer.internallayerId.toString();
    final track = captions?.track(layerId);
    final clock = clockOf(entry.layer);
    if (clock != null) {
      void add(num frame, SnapKind kind, [String? clipId]) => out.addAll([
            for (final s in clock.showings(frame.toDouble()))
              SnapTarget(s.from, kind, layerId: layerId, clipId: clipId),
          ]);
      if (track != null && wordRows.contains(layerId)) {
        for (final s in track.speech) {
          final id = '$layerId/cue/${track.cues[s.at].index}/word/${s.word}';
          add(s.start, SnapKind.editPoint, id);
          add(s.end, SnapKind.editPoint, id);
        }
      }
      if (info.hasTimelineSpan && (!cutTargets || info.clips.isEmpty)) {
        for (final s in shownSpans(entry, fps)) {
          out
            ..add(SnapTarget(s.from, SnapKind.layerIn, layerId: layerId))
            ..add(SnapTarget(s.to, SnapKind.layerOut, layerId: layerId));
        }
      }
      for (final m in info.markers) {
        add(m.frame, SnapKind.marker);
      }
      for (final clip in info.clips) {
        add(clip.startFrame, SnapKind.editPoint, clip.id.toString());
        add(clip.endFrame, SnapKind.editPoint, clip.id.toString());
      }
      continue;
    }
    if (track != null && track.length > 0) {
      if (wordRows.contains(layerId) && track.speech.isNotEmpty) {
        edits.add(_EditPoints.cues(out.length, edgeCount, layerId, track, words: true));
        edgeCount += track.speech.length * 2;
      }
    }
    final layerTargets = [
      if (info.hasTimelineSpan && (!cutTargets || info.clips.isEmpty)) ...[
        SnapTarget(info.inFrame.toDouble(), SnapKind.layerIn, layerId: layerId),
        SnapTarget(info.outFrame.toDouble(), SnapKind.layerOut, layerId: layerId),
      ],
      for (final m in info.markers)
        SnapTarget(m.frame.toDouble(), SnapKind.marker, layerId: layerId),
    ];
    if (!cutTargets) out.addAll(layerTargets);
    if (info.clips.isNotEmpty) {
      final window = TimelineClipWindow.of(info.clips);
      edits.add(_EditPoints(out.length, edgeCount, layerId, window));
      edgeCount += window.clips.length * 2;
    }
    if (cutTargets) out.addAll(layerTargets);
  }
  // One target per frame, however many lanes are keyed on it. A baked import
  // keys all seven of a camera's curves on every frame, so what a drag can land
  // on is the two thousand frames rather than the seventeen thousand keys — and
  // the drag walks this list on every pointer move, so seven copies of a place
  // cost seven times what the place is worth. Nothing about where a drag lands
  final seen = <double>{};
  for (final row in keyRows) {
    if (row.rowId == exceptRow) continue;
    for (final frame in row.frames) {
      if (seen.add(frame)) out.add(SnapTarget(frame, SnapKind.keyframe));
    }
  }
  return _SnapTargets(out, playhead, edits, BeatGridLines.of(grid,fps:fps,frames:frames));
}

List<SnapTarget> withKeyTargets(List<SnapTarget> timeline,
    Set<SnapTarget> keys, ValueListenable<int> playhead) {
  if (keys.isEmpty) return timeline;
  if (timeline is _SnapTargets) {
    return _SnapTargets([...timeline.targets, ...keys], playhead, timeline.edits, timeline._beats);
  }
  return _SnapTargets([...timeline, ...keys], playhead, const [], BeatGridLines.none);
}

Iterable<SnapTarget> _near(Iterable<SnapTarget> targets, double frame, double radius) =>
    targets is NearTargets ? targets.near(frame, radius) : targets;

class _EditPoints {
  _EditPoints(this.before, this.offset, this.layer, this.window) : cues = null, words = false;
  _EditPoints.cues(this.before, this.offset, this.layer, this.cues, {this.words = false}) : window = null;
  final bool words;
  final CaptionTrack? cues;
  final int before;
  final int offset;
  final String layer;
  final TimelineClipWindow? window;
  int get start => before + offset;
  int get end => start + (words ? cues!.speech.length : cues?.length ?? window!.clips.length) * 2;

  Iterable<SnapTarget> near(double low, double high) sync* {
    final track = cues;
    if (words && track != null) {
      final last = track.speechBefore(high + 1);
      for (var i = math.max(0, track.speechBefore(low) - 1); i < last; i++) {
        final s = track.speech[i];
        if (s.start >= low && s.start <= high) yield edge(2 * i);
        if (s.end >= low && s.end <= high) yield edge(2 * i + 1);
      }
      return;
    }
    final (first, last) = track == null
        ? window!.window(low.floor(), high.ceil())
        : (track.firstFrom(low), track.before(high + 1));
    for (var i = first; i < last; i++) {
      final a = track?.starts[i] ?? window!.clips[i].startFrame.toDouble();
      final b = track?.ends[i] ?? window!.clips[i].endFrame.toDouble();
      if (a >= low && a <= high) yield edge(2*i);
      if (b >= low && b <= high) yield edge(2*i+1);
    }
  }

  SnapTarget edge(int index) {
    final track = cues;
    if (track != null) {
      final i = index ~/ 2;
      if (words) {
        final s = track.speech[i];
        return SnapTarget(index.isEven ? s.start : s.end, SnapKind.editPoint,
            layerId: layer, clipId: '$layer/cue/${track.cues[s.at].index}/word/${s.word}');
      }
      return SnapTarget(index.isEven ? track.starts[i] : track.ends[i],
          SnapKind.editPoint, layerId: layer, clipId: '$layer/cue/${track.cues[i].index}');
    }
    final clip = window!.clips[index ~/ 2];
    return SnapTarget(
        (index.isEven ? clip.startFrame : clip.endFrame).toDouble(),
        SnapKind.editPoint, clipId: clip.id.toString(), layerId: layer);
  }
}

class _SnapTargets extends ListBase<SnapTarget> implements NearTargets {
  final BeatGridLines _beats;
  late final _zooms = [for(final level in BeatLevel.values) _beats.minPerFrame(level)];
  @override
  Iterable<SnapTarget> where(bool Function(SnapTarget) test) => _WhereTargets(this,test);
  final List<SnapTarget> targets;
  final ValueListenable<int>? playhead;
  final List<_EditPoints> edits;
  final List<int> byFrame;

  _SnapTargets(this.targets, this.playhead, this.edits,this._beats)
      : byFrame = List.generate(targets.length - 1, (i) => i + 1)
          ..sort((a, b) => targets[a].frame.compareTo(targets[b].frame));

  int _bound(double frame, {required bool after}) {
    var lo = 0, hi = byFrame.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      final at = targets[byFrame[mid]].frame;
      if (at < frame || (after && at == frame)) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return lo;
  }

  @override
  Iterable<SnapTarget> near(double frame, double radius) sync* {
    yield this[0];
    final low = frame - radius;
    final high = frame + radius;
    final lo = _bound(low, after: false);
    final hi = _bound(high, after: true);
    final fixed = byFrame.sublist(lo, hi)..sort();
    var next = 0;
    for (final row in edits) {
      while (next < fixed.length && fixed[next] < row.before) {
        yield targets[fixed[next++]];
      }
      yield* row.near(low, high);
    }
    while (next < fixed.length) {
      yield targets[fixed[next++]];
    }
    if (_beats.length == 0) return;
    final (start,end) = _beats.indicesIn(low,high);
    for(var i=start;i<end;i++) {
      yield this[_builtLength+i];
    }
  }

  @override
  bool contains(Object? element) => element is SnapTarget &&
      near(element.frame, 0).contains(element);

  @override
  int get length => _builtLength + _beats.length;
  int get _builtLength => edits.isEmpty
      ? targets.length
      : edits.last.end + targets.length - edits.last.before;

  @override
  set length(int _) => throw UnsupportedError('snap targets are read-only');

  @override
  SnapTarget operator [](int index) {
    if (index >= _builtLength) {
      final i=index-_builtLength;
      return SnapTarget(_beats.frameAt(i), SnapKind.beat,
          minPerFrame:_zooms[_beats.levelAt(i).index]);
    }
    if (index == 0 && playhead != null) {
      return SnapTarget(playhead!.value.toDouble(), SnapKind.playhead);
    }
    var lo = 0, hi = edits.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      final row = edits[mid];
      if (index < row.start) {
        hi = mid;
      } else if (index >= row.end) {
        lo = mid + 1;
      } else {
        return row.edge(index - row.start);
      }
    }
    return targets[index - (lo == 0 ? 0 : edits[lo - 1].end - edits[lo - 1].before)];
  }

  @override
  void operator []=(int index, SnapTarget value) =>
      throw UnsupportedError('snap targets are read-only');
}

class HeldSnapTargets extends ListBase<SnapTarget> implements NearTargets {
  List<SnapTarget> Function() _gather = () => const [];
  List<SnapTarget>? _gathered;

  set gather(List<SnapTarget> Function() gather) {
    _gather = gather;
    _gathered = null;
  }

  List<SnapTarget> get held => _gathered ??= _gather();

  @override
  Iterable<SnapTarget> where(bool Function(SnapTarget) test) =>
      _WhereTargets(this, test);

  @override
  Iterable<SnapTarget> near(double frame, double reach) => switch (held) {
        final NearTargets live => live.near(frame, reach),
        _ => held,
      };

  @override
  int get length => held.length;

  @override
  set length(int _) => throw UnsupportedError('snap targets are read-only');

  @override
  SnapTarget operator [](int index) => held[index];

  @override
  void operator []=(int index, SnapTarget value) =>
      throw UnsupportedError('snap targets are read-only');
}

List<SnapTarget> onOwnClock(List<SnapTarget> targets, TimelineAxis axis) =>
    axis is ClockedAxis ? _OwnTargets(targets, axis) : targets;

SnapTarget? onShownClock(SnapTarget? caught, TimelineAxis axis) =>
    caught == null || axis is! ClockedAxis
        ? caught
        : SnapTarget(axis.clock.compWithin(caught.frame, axis.run), caught.kind,
            minPerFrame: caught.minPerFrame,
            clipId: caught.clipId,
            layerId: caught.layerId,
            markerId: caught.markerId);

class _OwnTargets extends ListBase<SnapTarget> {
  _OwnTargets(this._targets, this._axis);

  final List<SnapTarget> _targets;
  final ClockedAxis _axis;

  @override
  int get length => _targets.length;

  @override
  set length(int _) => throw UnsupportedError('snap targets are read-only');

  @override
  SnapTarget operator [](int index) {
    final target = _targets[index];
    final run = _axis.run;
    final shown = target.frame >= run.from && target.frame <= run.to;
    return SnapTarget(
        shown ? _axis.clock.ownAt(target.frame) : double.negativeInfinity,
        target.kind,
        minPerFrame: target.minPerFrame,
        clipId: target.clipId,
        layerId: target.layerId,
        markerId: target.markerId);
  }

  @override
  void operator []=(int index, SnapTarget value) =>
      throw UnsupportedError('snap targets are read-only');
}
