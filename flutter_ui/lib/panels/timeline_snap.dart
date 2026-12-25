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

import '../src/rust/api/beats.dart';
import '../src/rust/api/composition.dart';
import 'graph_maths.dart' show rationalSeconds;
import 'timeline_beat_grid.dart';
import 'timeline_extras_frb.dart' show ClockedAxis, TimelineAxis;
import 'package:lumit_flutter/state/group_clock.dart';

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
  final double minPerFrame;

  const SnapTarget(this.frame, this.kind, {this.minPerFrame = 0});

  @override
  bool operator ==(Object other) =>
      other is SnapTarget && other.frame == frame && other.kind == kind;

  @override
  int get hashCode => Object.hash(frame, kind);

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

/// Where `frame` should land.
///
/// With [magnet] off nothing moves: the frame is returned as the pointer put
/// it, which is what lets a key sit *between* frames when that is wanted
/// (docs/07 §4.5 — the time stays an exact rational either way, it is simply
/// not a whole number of frames).
///
/// With it on, the nearest target within [snapSlopPixels] of the pointer wins
/// and the frame lands exactly on it. Failing that the drag falls back to the
/// whole frame, which is the magnet's original and much narrower behaviour
/// and stays the answer when there is nothing else nearby.
///
/// [perFrame] is the axis's pixels-per-frame, and is what turns the pixel slop
/// into a frame distance. A zero or negative one (a collapsed axis) snaps to
/// whole frames and reaches for nothing, rather than dividing by it.
SnapResult snapFrame({
  required double frame,
  required Iterable<SnapTarget> targets,
  required double perFrame,
  required bool magnet,
  double slopPx = snapSlopPixels,
}) {
  if (!magnet) return (frame: frame, caught: null);
  if (perFrame <= 0) return (frame: frame.roundToDouble(), caught: null);

  SnapTarget? best;
  var bestPx = slopPx;
  final near = targets is NearTargets
      ? targets.near(frame, slopPx / perFrame)
      : targets;
  for (final target in near) {
    if (perFrame < target.minPerFrame) continue;
    final px = ((target.frame - frame) * perFrame).abs();
    // Strictly nearer, so the first of two equally close targets keeps it and
    // the answer does not depend on the order a caller happened to gather them.
    if (px < bestPx) {
      bestPx = px;
      best = target;
    }
  }
  if (best != null) return (frame: best.frame, caught: best);
  return (frame: frame.roundToDouble(), caught: null);
}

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
}) {
  if (!magnet || perFrame <= 0) {
    return (delta: rawFrames.round(), caught: null);
  }
  if (rawFrames.abs() * perFrame < 0.5) return (delta: 0, caught: null);
  var best = rawFrames.round();
  var bestPx = double.infinity;
  SnapTarget? caught;
  for (final source in sources) {
    final on = snapFrame(
      frame: source + rawFrames,
      targets: targets,
      perFrame: perFrame,
      magnet: true,
    ).caught;
    if (on == null) continue;
    final px = ((on.frame - (source + rawFrames)) * perFrame).abs();
    if (px >= bestPx) continue;
    bestPx = px;
    caught = on;
    best = (on.frame - source).round();
  }
  return (delta: best, caught: caught);
}

/// Whether a drag in flight should ignore snapping this instant.
///
/// `Ctrl` held suspends it (docs/07 §4.5) — the escape hatch for the one time
/// in ten that the thing you want is exactly where a snap will not let you put
/// it. Held rather than toggled, because it is wanted for a moment inside a
/// gesture rather than for a session.
bool snapSuspended({required bool controlPressed}) => controlPressed;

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
  required ({int start, int end, bool whole}) work,
  required double fps,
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
  if (!work.whole) {
    out
      ..add(SnapTarget(work.start.toDouble(), SnapKind.workAreaStart))
      ..add(SnapTarget(work.end.toDouble(), SnapKind.workAreaEnd));
  }
  for (final marker in compMarkers) {
    out.add(SnapTarget(rationalSeconds(marker.time) * fps, SnapKind.marker));
  }
  for (final entry in layers) {
    final info = entry.info;
    final clock = clockOf(entry.layer);
    void add(num frame, SnapKind kind) => clock == null
        ? out.add(SnapTarget(frame.toDouble(), kind))
        : out.addAll([
            for (final s in clock.showings(frame.toDouble()))
              SnapTarget(s.from, kind),
          ]);
    for (final s in shownSpans(entry, fps)) {
      out
        ..add(SnapTarget(s.from, SnapKind.layerIn))
        ..add(SnapTarget(s.to, SnapKind.layerOut));
    }
    for (final m in info.markers) {
      add(m.frame, SnapKind.marker);
    }
    // A Sequence layer's cuts. A clip's start frame is already the comp frame
    // its box is drawn at, so it is taken as it stands: the row's start offset
    // is in it, and an in point is not the same thing. Its end too, which is
    // the next clip's start only where nothing lies between them.
    for (final clip in info.clips) {
      add(clip.startFrame, SnapKind.editPoint);
      add(clip.endFrame, SnapKind.editPoint);
    }
  }
  // One target per frame, however many lanes are keyed on it. A baked import
  // keys all seven of a camera's curves on every frame, so what a drag can land
  // on is the two thousand frames rather than the seventeen thousand keys — and
  // the drag walks this list on every pointer move, so seven copies of a place
  // cost seven times what the place is worth. Nothing about where a drag lands
  // changes: [snapFrame] keeps the *first* of two equally close targets, so a
  // second target on a frame already in the list could never have won.
  final seen = <double>{};
  for (final row in keyRows) {
    if (row.rowId == exceptRow) continue;
    for (final frame in row.frames) {
      if (seen.add(frame)) out.add(SnapTarget(frame, SnapKind.keyframe));
    }
  }
  final beats = BeatGridLines.of(grid, fps: fps, frames: frames);
  return playhead == null && beats.length == 0
      ? out
      : _LiveTargets(out, playhead, beats);
}

/// A gathered target list whose playhead entry is read when it is asked for.
///
/// The playhead is always the list's first entry (see [snapTargetsOf]), so
/// that is the one answered from [_playhead]. The rest is the list as built.
class _LiveTargets extends ListBase<SnapTarget> implements NearTargets {
  _LiveTargets(this._built, this._playhead, this._beats);

  final List<SnapTarget> _built;
  final ValueListenable<int>? _playhead;
  final BeatGridLines _beats;
  late final _zooms = [
    for (final level in BeatLevel.values) _beats.minPerFrame(level),
  ];

  @override
  Iterable<SnapTarget> where(bool Function(SnapTarget) test) =>
      _WhereTargets(this, test);

  @override
  Iterable<SnapTarget> near(double frame, double reach) sync* {
    for (var i = 0; i < _built.length; i++) {
      yield this[i];
    }
    if (_beats.length == 0) return;
    final (start, end) = _beats.indicesIn(frame - reach, frame + reach);
    for (var i = start; i < end; i++) {
      yield this[_built.length + i];
    }
  }

  @override
  int get length => _built.length + _beats.length;

  @override
  set length(int _) => throw UnsupportedError('snap targets are read-only');

  @override
  SnapTarget operator [](int index) {
    final playhead = _playhead;
    if (index == 0 && playhead != null) {
      return SnapTarget(playhead.value.toDouble(), SnapKind.playhead);
    }
    if (index < _built.length) return _built[index];
    final beat = index - _built.length;
    return SnapTarget(
      _beats.frameAt(beat),
      SnapKind.beat,
      minPerFrame: _zooms[_beats.levelAt(beat).index],
    );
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
    axis is ClockedAxis
        ? _MovedTargets(targets, (frame) {
            final shown = frame >= axis.run.from && frame <= axis.run.to;
            return shown ? axis.clock.ownAt(frame) : double.negativeInfinity;
          })
        : targets;

List<SnapTarget> shiftedBy(List<SnapTarget> targets, int frames) =>
    _MovedTargets(targets, (frame) => frame + frames);

class _MovedTargets extends ListBase<SnapTarget> {
  _MovedTargets(this._targets, this._place);

  final List<SnapTarget> _targets;
  final double Function(double frame) _place;

  @override
  int get length => _targets.length;

  @override
  set length(int _) => throw UnsupportedError('snap targets are read-only');

  @override
  SnapTarget operator [](int index) {
    final target = _targets[index];
    return SnapTarget(_place(target.frame), target.kind,
        minPerFrame: target.minPerFrame);
  }

  @override
  void operator []=(int index, SnapTarget value) =>
      throw UnsupportedError('snap targets are read-only');
}
