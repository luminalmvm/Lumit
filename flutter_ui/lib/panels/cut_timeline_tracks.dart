// The Cut timeline's rows, and the arithmetic over them: which layers are
// tracks, which side of the dividing line each stands on, which clips are in
// the visible stretch of time, and what a press at a point takes hold of.
//
// Pure, so the painter, the pointer handlers and the drop all read one answer
// and cannot disagree about where a clip is. Nothing here walks every clip on
// a pointer move: the clips are sorted once when the model changes, and a
// window of them is found by binary search.
//
// This panel calls its rows tracks, in its own strings and files only. Every
// one of them is a layer, and the ones that hold clips are Sequence layers.

import '../state/group_clock.dart';
import 'dart:math';
import 'dart:ui' show Rect;

import 'package:flutter/foundation.dart' show listEquals;

import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../state/timeline_update.dart' show TimelinePlacements;
import 'timeline_clip_window.dart';
import 'audio_timeline_clips_frb.dart' show audioClipHeader;
import 'timeline_bar_frb.dart' show BarGrab, barGrabAt;
import 'timeline_clip.dart' show clipChevronMinWidth, clipStripHeight;
import 'timeline_disclosure.dart' show timelineDisclosureSize;
import 'timeline_extras_frb.dart' show ClockedAxis, TimelineAxis, clipEdgeWidth;
import 'timeline_snap.dart' show SnapTarget;

/// The tools the strip offers, in the strip's order. Select moves and trims
/// without moving anything else; Ripple trims and closes or opens the room
/// behind the edge; Roll moves an edit point between two clips; Slip changes
/// which frames a clip shows without moving it; Slide moves a clip between
/// its neighbours, which trim to keep against it.
enum CutTool { select, razor, ripple, roll, slip, slide }

enum CutTrackKind {
  picture,

  sound,

  plain,

  /// The sound of an uncut footage layer, which also stands above the line
  /// as its plain bar: one bar with the layer's waveform. A second row for
  /// the same layer, so the document holds nothing new.
  layerSound,

  bus,
}

class CutTrackIndex {
  int? layer(UuidValue id) => _byLayer[id];
  CutTrackIndex(this._placements, List<CutTrack> tracks) : _byLayer = {
    for (final (i, track) in tracks.indexed)
      if (track.takesClips) track.entry.layer.internallayerId: i,
  };
  const CutTrackIndex.empty() : _placements = null, _byLayer = const {};

  final TimelinePlacements? _placements;
  final Map<UuidValue, int> _byLayer;

  int? operator [](String id) => _byLayer[_placements?[id]?.entry.layer.internallayerId];
  bool containsKey(String id) => this[id] != null;

  Set<String> expand(Iterable<String> ids) =>
      _placements?.links.expand(ids, visible: containsKey) ?? ids.toSet();

  Iterable<String> mates(String id) =>
      _placements?.links.contains(id) == true ? expand([id]) : const [];
}

class CutTrack {
  final BridgeLayerEntry entry;
  final String id;
  final CutTrackKind kind;

  /// The layer's clips sorted by start frame, with a prefix of how far the
  /// clips up to each index reach, so the clips over a stretch of time are
  /// found by two binary searches rather than a walk.
  final TimelineClipWindow _window;
  List<BridgeClip> get clips => _window.clips;
  late final bool hasRetime = clips.any((c) => c.retimed);
  List<BridgeClip> get keyedClips => _window.keyed;
  late final _clipsById = {for (final clip in clips) clip.id.toString(): clip};
  late final bool allSolid = clips.every((c) => c.solid != null);
  late final bool hasFades =
      clips.any((c) => c.fadeIn.seconds > 0 || c.fadeOut.seconds > 0);
  late final int longestClip =
      clips.fold(0, (n, c) => max(n, (c.endFrame - c.startFrame).toInt()));
  bool get hasOverlaps => _window.hasOverlaps;
  Rect headerBox(BridgeClip clip, Rect box, double perFrame,
      [(num, num) Function(BridgeClip)? span]) {
    if (sound || !hasOverlaps) return box;
    final (before, after) = _window.headerInsets(clip, perFrame, span);
    return Rect.fromLTRB(box.left + before, box.top, box.right - after, box.bottom);
  }
  static final _main = Expando<CutTrack>();
  static final _sound = Expando<CutTrack>();

  factory CutTrack._(BridgeLayerEntry entry, String id, CutTrackKind kind,
      {bool pictureCarriesAudio = false}) {
    final cache = kind == CutTrackKind.layerSound ? _sound : _main;
    final found = cache[entry];
    if (found != null && found.kind == kind &&
        found.pictureCarriesAudio == pictureCarriesAudio) {
      return found;
    }
    final track = CutTrack._read(entry, id, kind, pictureCarriesAudio);
    cache[entry] = track;
    return track;
  }

  CutTrack._read(this.entry, this.id, this.kind, this.pictureCarriesAudio)
      : _window = TimelineClipWindow.of(entry.info.clips);

  bool get sound => kind == CutTrackKind.sound;

  bool get bus => kind == CutTrackKind.bus;

  final bool pictureCarriesAudio;

  bool get layerWave => kind == CutTrackKind.layerSound ||
      (sound && clips.isEmpty && entry.info.source != null);

  bool holdsRipple(CutDrag? drag) {
    final switches = entry.info.switches;
    return switches.locked ||
        (switches.excludeFromRipple &&
            (drag == null || !drag.clips.any(_clipsById.containsKey)));
  }

  bool get below => sound || bus || kind == CutTrackKind.layerSound;

  /// Whether clips can land on the row. A plain bar is not a Sequence layer.
  bool get takesClips => kind == CutTrackKind.picture || sound;

  /// The index range `[lo, hi)` of the clips touching `[from, to]` in comp
  /// frames. Both ends by binary search: the starts are sorted, and the
  /// prefix reach is monotone by construction.
  (int, int) window(int from, int to) => _window.window(from, to);

  BridgeClip? clip(String id) => _clipsById[id];
}

/// Every track the panel draws: the picture and plain rows in stack order,
/// then the sound rows in stack order, so the top-most layer still wins the
/// picture and every sound row stands below the dividing line. Last come the
/// sound rows of the uncut footage layers [hasAudio] says carry sound, by
/// layer id: after the sound tracks, so those stay next to each other and a
/// clip crosses between them as it always did. The bus tracks stand last.
///
/// With [anyOrder] there is no dividing line: every track stands in stack
/// order, and an uncut footage layer's sound row stands under its bar.
///
/// A Camera, a Light or a Null has no picture and no sound, so there is
/// nothing on it to cut. It gets no row here, and the Timeline keeps it.
List<CutTrack> cutTimelineTracks(List<BridgeLayerEntry> layers,
    {Map<String, bool> hasAudio = const {}, bool anyOrder = false}) {
  final above = <CutTrack>[];
  final below = <CutTrack>[];
  final own = <CutTrack>[];
  final buses = <CutTrack>[];
  for (final entry in layers) {
    final info = entry.info;
    final id = entry.layer.internallayerId.toString();
    final clips = info.clips;
    final sound = info.sourceSound ?? hasAudio[id] ?? false;
    if (info.kind == BridgeLayerKind.audio) {
      (anyOrder ? above : below).add(CutTrack._(entry, id, CutTrackKind.sound));
    } else if (info.kind == BridgeLayerKind.bus) {
      (anyOrder ? above : buses).add(CutTrack._(entry, id, CutTrackKind.bus));
    } else if (clips.isNotEmpty || info.kind == BridgeLayerKind.sequence) {
      above.add(CutTrack._(entry, id, CutTrackKind.picture,
          pictureCarriesAudio: sound));
    } else {
      above.add(CutTrack._(entry, id, CutTrackKind.plain));
      if (info.kind == BridgeLayerKind.footage && sound) {
        (anyOrder ? above : own).add(CutTrack._(entry, '$id-sound', CutTrackKind.layerSound));
      }
    }
  }
  if (anyOrder) return above;
  return [...above, ...below, ...own, ...buses];
}

/// Whether a track can be moved to where [to] stands from [from]'s place:
/// the same side of the line, and a bus among the buses.
bool cutSameSide(CutTrack from, CutTrack to) =>
    from.below == to.below && from.bus == to.bus;

/// Row displacement is counted among tracks of the grabbed kind. Plain
/// layers and audio tracks interleaved with video do not consume a step.
typedef CutDestination = ({int from, int? track, int delta});

class CutMoveRows {
  final List<CutTrack> tracks;
  final _lanes = <CutTrackKind, List<int?>>{};
  final _position = <int, int>{};

  CutMoveRows(this.tracks, {List<CutTrack>? allTracks}) {
    final visible = allTracks == null ? null : {for (final (i, track) in tracks.indexed) track.id: i};
    for (final (i, track) in (allTracks ?? tracks).indexed) {
      if (!track.takesClips) continue;
      final rows = _lanes[track.kind] ??= [];
      final index = visible == null ? i : visible[track.id];
      if (index != null) _position[index] = rows.length;
      rows.add(index);
    }
  }

  int? moved(CutDestination target, int row, {bool reverse = false}) {
    final kind = tracks[target.from].kind;
    if (tracks[row].kind != kind) return row;
    final lanes = _lanes[kind]!;
    final at = _position[row]! + (reverse ? -target.delta : target.delta);
    return at < 0 || at >= lanes.length ? null : lanes[at];
  }

  CutDestination? target(int from, int over, Set<int> rows, {required bool create}) {
    final kind = tracks[from].kind;
    final lanes = _lanes[kind];
    if (lanes == null || !_position.containsKey(from)) return null;
    bool valid(CutDestination destination) => rows.every((row) {
      if (destination.track == null && row == destination.from) return true;
      final dest = moved(destination, row);
      return dest != null && !tracks[dest].entry.info.switches.locked;
    });
    if (create) {
      final audio = tracks[from].sound;
      final outer = rows.where((r) => tracks[r].kind == kind)
          .fold<int>(from, (a, b) => audio ? max(a, b) : min(a, b));
      final fresh = (from: outer, track: null,
          delta: (audio ? lanes.length : -1) - _position[outer]!);
      if (valid(fresh)) return fresh;
    }
    final step = (over - from).sign;
    for (var to = over; to != from; to -= step) {
      if (tracks[to].kind != kind || !_position.containsKey(to)) continue;
      final destination = (from: from, track: to, delta: _position[to]! - _position[from]!);
      if (valid(destination)) return destination;
    }
    return null;
  }
}

/// Sound nudges are committed as integral 48 kHz ticks. Round towards
/// the legal side of zero when the very first placement is between ticks.
(int, double) cutBoundMove(int whole, double sub, double earliest, double fps,
    {bool fractional = false}) {
  final limit = -earliest;
  if (!fractional && sub == 0) return (max(whole, limit.ceil()), 0);
  final ticksPerFrame = 48000 / fps;
  if (whole + (sub * ticksPerFrame).round() / ticksPerFrame >= limit) {
    return (whole, sub);
  }
  final frame = limit.floor();
  final ticks = ((limit - frame) * ticksPerFrame).ceil();
  return (frame, ticks / ticksPerFrame);
}

/// The project clips were last copied in, which is as far as a paste of them
/// reaches.
Object? cutClipsCopiedIn;

bool cutClipsHeld(Object? project) =>
    project != null && identical(project, cutClipsCopiedIn);

/// How far a copy of [picked] lands from them: straight after them, or at the
/// far end of the [tracks] they sit on where something is in the way, since a
/// clip that lands on another overwrites it.
int cutDuplicateFrames(
    List<BridgeClip> picked, Iterable<List<BridgeClip>> tracks) {
  final ids = {for (final clip in picked) clip.id.toString()};
  final from = picked.map((clip) => clip.startFrame.toInt()).reduce(min);
  final to = picked.map((clip) => clip.endFrame.toInt()).reduce(max);
  final span = to - from;
  var last = to;
  var clear = true;
  for (final clips in tracks) {
    for (final clip in clips) {
      if (ids.contains(clip.id.toString())) continue;
      last = max(last, clip.endFrame.toInt());
      if (clip.startFrame.toInt() < to + span && clip.endFrame.toInt() > to) {
        clear = false;
      }
    }
  }
  return clear ? span : last - from;
}

int cutPictureCount(List<CutTrack> tracks) {
  final at = tracks.indexWhere((track) => track.below);
  return at < 0 ? tracks.length : at;
}

/// Where a picture clip's opacity line stands in a track [height] tall: at
/// the box's top at full, at its foot at none, as Vegas draws event opacity.
double cutOpacityY(double opacity, double height) =>
    2 + (1 - opacity.clamp(0.0, 1.0)) * max(0.0, height - 4);

/// Whether the join of [a] and [b] on one row is a through edit: a cut with
/// nothing changed across it. [b] starts where [a] ends, both play the same
/// source, [b] carries straight on in it from where [a] stops, neither is
/// retimed, and the two are set alike. A cut between two angles of one multicam clip is one.
bool cutThroughEdit(BridgeClip a, BridgeClip b) =>
    a.source == b.source &&
    a.endFrame == b.startFrame &&
    a.sourceOut == b.sourceIn &&
    !a.retimed &&
    !b.retimed &&
    a.fadeOut.seconds == 0 &&
    b.fadeIn.seconds == 0 &&
    b.transition == null &&
    a.fx == b.fx &&
    a.audible == b.audible &&
    a.gainDb == b.gainDb &&
    a.opacity == b.opacity &&
    listEquals(a.takes, b.takes) &&
    listEquals([for (final fx in a.effects) fx.name],
        [for (final fx in b.effects) fx.name]);

/// Where each track's top stands, measured down from the top of the first,
/// with the foot of the last on the end: one more entry than [heights].
List<double> cutTrackTops(List<double> heights) {
  final tops = List<double>.filled(heights.length + 1, 0);
  for (var i = 0; i < heights.length; i++) {
    tops[i + 1] = tops[i] + heights[i];
  }
  return tops;
}

/// Where something dragged onto the Cut timeline would land: its track (null
/// for a new one under the rest), its first frame and length, the name it is
/// drawn with, and what its start or end caught.
typedef CutLanding = ({
  int? track,
  bool sound,
  int fresh,
  int frame,
  int length,
  String label,
  SnapTarget? caught,
});

/// Which track the point [y] lands on, measured down from the top of the
/// first track, with [tops] from [cutTrackTops]. Null above the first or
/// below the last. By binary search, since a pointer move asks it.
int? cutTrackAt(List<CutTrack> tracks, double y, List<double> tops) {
  if (y < 0 || tops.length <= tracks.length || y >= tops.last) return null;
  var lo = 0;
  var hi = tracks.length - 1;
  while (lo < hi) {
    final mid = (lo + hi) >> 1;
    if (tops[mid + 1] <= y) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  return lo;
}

/// The tracks whose rows cross the stretch from [top] to [bottom], as the
/// range `[first, last)`.
(int, int) cutTracksBetween(List<double> tops, double top, double bottom) {
  final count = tops.length - 1;
  var first = 0;
  while (first < count && tops[first + 1] <= top) {
    first++;
  }
  var last = first;
  while (last < count && tops[last] < bottom) {
    last++;
  }
  return (first, last);
}

/// How short and how tall a track may be dragged, against the usual height.
const double cutTrackMinScale = 0.5;
const double cutTrackMaxScale = 4;

GroupClock? cutClock(CutTrack track) =>
    track.bus ? null : clockOf(track.entry.layer);

List<TimelineAxis> cutAxesOf(CutTrack track, TimelineAxis axis) =>
    switch (cutClock(track)) {
      null => [axis],
      final clock => [
          for (final run in clock.runs)
            ClockedAxis(axis, clock, run, mirrored: run.backwards),
        ],
    };

(TimelineAxis, double) cutAxisAt(
    CutTrack? track, TimelineAxis axis, double x) {
  if (track == null || cutClock(track) == null) return (axis, x);
  final frame = axis.frameAtExact(x);
  final all = cutAxesOf(track, axis).cast<ClockedAxis>();
  final on = all.lastWhere((on) => on.run.from <= frame,
      orElse: () => all.first);
  return (on, on.mirrored ? axis.width - x : x);
}

(double, double) cutOwnWindow(CutTrack track, double from, double to) =>
    cutClock(track)?.ownWindow(from, to) ?? (from, to);

double cutShownAt(CutTrack track, num own, {num? near}) =>
    cutClock(track)?.compAt(own.toDouble(), near: near?.toDouble()) ??
    own.toDouble();

(double, double) cutShownSpan(CutTrack track, BridgeClip clip) {
  final (a, b) = (clip.startFrame.toDouble(), clip.endFrame.toDouble());
  final shown = cutClock(track)?.spansOrEdge(a, b);
  return shown == null ? (a, b) : (shown.first.from, shown.last.to);
}

/// Where a clip's box begins and how wide it is drawn: never under two pixels,
/// so a clip of one frame is still something the pointer can find.
num cutOpens(BridgeClip clip, (num, num) span, CutDrag? held,
    {required bool sound}) {
  if (!sound) return span.$1;
  final moved = held != null &&
      held.grab == BarGrab.move &&
      held.clips.contains(clip.id.toString());
  return span.$1 + clip.startExact - clip.startFrame + (moved ? held.sub : 0);
}

(double, double) cutClipBox(TimelineAxis axis, num start, num end) {
  final left = axis.xOf(start);
  return (left, (axis.xOf(end) - left).clamp(2.0, double.infinity));
}

(double, double) cutPlacedBox(TimelineAxis axis, BridgeClip clip,
        {required bool sound}) =>
    sound
        ? cutClipBox(axis, clip.startExact, clip.endExact)
        : cutClipBox(axis, clip.startFrame, clip.endFrame);

/// Which clip a press at [x] takes hold of, and what of it, or null on empty
/// ground. Every clip's edges are hit before any clip's body, which is what
/// keeps the earlier clip's tail reachable under the later clip of a
/// crossfade. Only the clips near [x] are looked at.
({BridgeClip clip, BarGrab grab})? cutClipGrabAt(
    CutTrack track, TimelineAxis axis, double x) {
  final frame = axis.frameAtExact(x);
  final slack = axis.framesOfPx(8).ceil();
  final (lo, hi) = track.window(frame.floor() - slack, frame.ceil() + slack);
  for (var i = hi - 1; i >= lo; i--) {
    final clip = track.clips[i];
    final (left, width) = cutPlacedBox(axis, clip, sound: track.sound);
    if (x < left || x > left + width) continue;
    final grab = barGrabAt(x - left, width);
    if (grab != BarGrab.move) return (clip: clip, grab: grab);
  }
  for (var i = hi - 1; i >= lo; i--) {
    final clip = track.clips[i];
    final (left, width) = cutPlacedBox(axis, clip, sound: track.sound);
    if (x >= left && x <= left + width) return (clip: clip, grab: BarGrab.move);
  }
  return null;
}

/// How big a fade handle's target is: the Audio timeline's own corner handle,
/// standing across the top of the track with its middle on the fade's inner
/// end.
const double cutFadeHandleWidth = 12;
const double cutFadeHandleHeight = 14;

/// The narrowest box that offers its corners: room for a handle at each end
/// clear of the other end's trim zone.
const double cutFadeHandleMinWidth = 24;

/// How long the fade at one end of [clip] is, in frames, with a corner drag
/// of [shift] frames carried into it: a start corner lengthens its fade by
/// moving right and an end corner by moving left, and neither passes the
/// clip's other end.
int cutFadeFrames(BridgeClip clip, double fps,
    {required bool into, int shift = 0}) {
  final length = clip.endFrame.toInt() - clip.startFrame.toInt();
  final now = ((into ? clip.fadeIn : clip.fadeOut).seconds * fps).round();
  return (now + (into ? shift : -shift)).clamp(0, max(0, length));
}

double cutFadeWidth(BridgeClip clip, TimelineAxis axis, double width, double fps,
        {required bool into, int shift = 0}) =>
    (into ? clip.transitionIn : clip.transitionOut) != null ? 0 :
    min(width, _fadePixels(clip, axis,
        cutFadeFrames(clip, fps, into: into, shift: shift), into: into));

double _fadePixels(BridgeClip clip, TimelineAxis axis, int frames,
        {required bool into}) =>
    axis is! ClockedAxis
        ? frames * axis.perFrame
        : into
            ? axis.xOf(clip.startFrame + frames) - axis.xOf(clip.startFrame)
            : axis.xOf(clip.endFrame) - axis.xOf(clip.endFrame - frames);

double cutFadeOffset(double pixels, bool joined) =>
    joined ? max(5.5, pixels) : pixels;

/// Which fade handle a press at [x], [y] down from the track's top, takes
/// hold of, or null. Asked before [cutClipGrabAt], so the handle has the whole of its own
/// box, as the Audio timeline's has, and the edge is trimmed from below it.
/// Only the clips near [x] are looked at.
({BridgeClip clip, bool into})? cutFadeGrabAt(
    CutTrack track, TimelineAxis axis, double x, double y, double fps) {
  if (y < 0 || y > cutFadeHandleHeight || fps <= 0) return null;
  final frame = axis.frameAtExact(x);
  final slack = axis.framesOfPx(cutFadeHandleWidth / 2).ceil();
  final (lo, hi) = track.window(frame.floor() - slack, frame.ceil() + slack);
  for (var i = hi - 1; i >= lo; i--) {
    final clip = track.clips[i];
    final (left, width) = cutPlacedBox(axis, clip, sound: track.sound);
    if (width < cutFadeHandleMinWidth) continue;
    for (final into in const [true, false]) {
      if ((into ? clip.transitionIn : clip.transitionOut) != null) continue;
      final other = cutClipAcross(track, clip, endEdge: !into);
      if (other != null && (into
          ? other.endFrame > clip.startFrame
          : other.startFrame < clip.endFrame)) {
        continue;
      }
      final pixels = cutFadeWidth(clip, axis, width, fps, into: into);
      final offset = cutFadeOffset(pixels, other != null);
      final inward = into ? x - left : left + width - x;
      if (other != null && (inward <= 2.5 || (pixels < 6 && (inward > 10 || y > 9)))) continue;
      final at = into ? left + offset : left + width - offset;
      if ((x - at).abs() <= cutFadeHandleWidth / 2) {
        return (clip: clip, into: into);
      }
    }
  }
  return null;
}

/// The ids of every clip whose box the marquee [left]..[right] crosses on
/// [track], in timeline pixels.
Set<String> cutClipsBetween(CutTrack track, TimelineAxis axis, double left, double right) {
  final (lo, hi) = track.window(
      axis.frameAtExact(left - 2).floor(), axis.frameAtExact(right).ceil());
  final hits = <String>{};
  for (var i = lo; i < hi; i++) {
    final clip = track.clips[i];
    final (x, width) = cutPlacedBox(axis, clip, sound: track.sound);
    if (x + width >= left && x <= right) hits.add(clip.id.toString());
  }
  return hits;
}

/// A clip gesture in flight, as the painters read it: which tool, which clips
/// travel, what the hand has hold of, how far it has gone in whole frames,
/// which track it began on and how many tracks down it has crossed, for a
/// roll the edit point that is moving, for a ripple the frame everything
/// after moves from, for a slide the neighbours' edges that follow, by
/// clip id as (start, end) shifts, and for a fade handle which end's fade is
/// in hand, the start's when [fade] is true, the end's when it is false, with
/// the travel in [shift] and no box moving at all. [sub] is the part of a
/// frame a move of sound alone carries past [shift] while Frames is off, and
/// nought for everything else. [copy] is a move laying copies, so the originals
/// stay where they were, and [overlap] is whether a clip dropped over a
/// neighbour keeps the overlap as a transition (Auto crossfade) rather than
/// overwriting it.
typedef CutDrag = ({
  CutTool tool,
  Set<String> clips,
  BarGrab grab,
  int shift,
  int? track,
  CutDestination? destination,
  int? editPoint,
  int? rippleFrom,
  Map<String, (int, int)> others,
  bool? fade,
  double sub,
  bool copy,
  bool overlap,
});

/// How far a ripple moves what follows: the engine's rule. Everything from a
/// trimmed clip's old end moves by its change of length, and with the Ripple
/// switch on everything after a moved clip moves as far as it does. Zero for
/// any other gesture.
int cutRippleOf(CutDrag? drag) {
  if (drag == null || drag.rippleFrom == null) return 0;
  if (drag.grab == BarGrab.move) return drag.shift;
  if (drag.tool != CutTool.ripple) return 0;
  return drag.grab == BarGrab.trimIn ? -drag.shift : drag.shift;
}

int cutSourceShift(BridgeClip clip, CutDrag? drag) {
  if (drag == null || drag.fade != null) return 0;
  final id = clip.id.toString();
  if (drag.others[id] case (final head, _)) return head;
  if (!drag.clips.contains(id)) return 0;
  if (drag.tool == CutTool.roll) {
    return clip.startFrame == drag.editPoint ? drag.shift : 0;
  }
  if (drag.tool == CutTool.slip || drag.grab == BarGrab.trimIn) {
    return drag.shift;
  }
  return 0;
}

(double, double) cutPreviewBox(TimelineAxis axis, BridgeClip clip, (num, num) span, CutDrag? held,
    {required bool sound}) {
  if (!sound) return cutClipBox(axis, span.$1, span.$2);
  var start = span.$1 + (clip.startExact - clip.startFrame.toInt());
  var end = span.$2 + (clip.endExact - clip.endFrame.toInt());
  if (held != null &&
      held.sub != 0 &&
      held.grab == BarGrab.move &&
      held.clips.contains(clip.id.toString())) {
    start += held.sub;
    end += held.sub;
  }
  return cutClipBox(axis, start, end);
}

/// Where a clip's box stands while [drag] is on: its own frames shifted by
/// what the gesture has done to them. A roll moves the edges of its two
/// clips, and their links, that stand on the edit point; a slip and a fade
/// handle move no box at all; a rippled head keeps the box's start and
/// shortens its end, as the engine will, and everything from the trimmed
/// clip's old end follows on every track that is not [locked].
(int, int) cutDraggedSpan(BridgeClip clip, CutDrag? drag,
    {bool locked = false}) {
  final start = clip.startFrame.toInt();
  final end = clip.endFrame.toInt();
  if (drag == null || drag.fade != null) return (start, end);
  final id = clip.id.toString();
  if (drag.others[id] case (final a, final b)) return (start + a, end + b);
  final mine = drag.clips.contains(id);
  if (drag.tool == CutTool.roll) {
    final at = drag.editPoint;
    if (!mine || at == null) return (start, end);
    return (
      start == at ? start + drag.shift : start,
      end == at ? end + drag.shift : end,
    );
  }
  if (drag.tool == CutTool.slip) return (start, end);
  final ripple = locked ? 0 : cutRippleOf(drag);
  if (!mine) {
    return ripple != 0 && start >= drag.rippleFrom!
        ? (start + ripple, end + ripple)
        : (start, end);
  }
  if (ripple != 0 && drag.grab != BarGrab.move) return (start, end + ripple);
  return switch (drag.grab) {
    BarGrab.move => (start + drag.shift, end + drag.shift),
    BarGrab.trimIn => (start + drag.shift, end),
    BarGrab.trimOut => (start, end + drag.shift),
  };
}

/// Where the clip's whole source would sit while [drag] pulls at it, in comp
/// frames: the reach, moved along by a slip or a rippled head, which keep the
/// box still and move the frames under it. Null at rest, on a move, on a
/// fade handle, where the reach is not known, and where the box already
/// fills it.
(int, int)? cutReachSpan(BridgeClip clip, CutDrag drag) {
  if (drag.fade != null || !drag.clips.contains(clip.id.toString())) {
    return null;
  }
  final reachStart = clip.reachStartFrame?.toInt();
  final reachEnd = clip.reachEndFrame?.toInt();
  if (reachStart == null || reachEnd == null) return null;
  final int along;
  switch (drag.tool) {
    case CutTool.slip:
      along = -drag.shift;
    case CutTool.roll:
      final at = drag.editPoint;
      if (clip.startFrame.toInt() != at && clip.endFrame.toInt() != at) {
        return null;
      }
      along = 0;
    case CutTool.select || CutTool.ripple:
      if (drag.grab == BarGrab.move) return null;
      along = drag.tool == CutTool.ripple && drag.grab == BarGrab.trimIn
          ? -drag.shift
          : 0;
    case CutTool.razor || CutTool.slide:
      return null;
  }
  final (start, end) = cutDraggedSpan(clip, drag);
  final a = reachStart + along;
  final b = reachEnd + along;
  return a < start || b > end ? (a, b) : null;
}

/// The clip standing on frame [at] of [track], or null on empty room. Where
/// two sound clips overlap in a crossfade, the later one, as a press finds.
BridgeClip? cutClipUnder(CutTrack track, int at) {
  at = cutClock(track)?.ownAt(at.toDouble()).floorNear ?? at;
  final (lo, hi) = track.window(at, at);
  for (var i = hi - 1; i >= lo; i--) {
    final clip = track.clips[i];
    if (clip.startFrame.toInt() <= at && at < clip.endFrame.toInt()) {
      return clip;
    }
  }
  return null;
}

/// The nearest edit point on [track] strictly before or after frame [at]: a
/// clip's start or end. Found from the clips either side of [at] by binary
/// search, never by a walk.
int? cutEditPointNear(CutTrack track, int at, {required bool before}) {
  final clips = track.clips;
  if (clips.isEmpty) return null;
  if (cutClock(track) case final clock?) {
    final all = [
      for (final clip in clips)
        for (final edge in [clip.startFrame, clip.endFrame])
          for (final s in clock.showings(edge.toDouble())) s.from.floorNear,
    ].where((frame) => before ? frame < at : frame > at);
    return all.isEmpty ? null : all.reduce(before ? max : min);
  }
  var lo = 0;
  var hi = clips.length;
  while (lo < hi) {
    final mid = (lo + hi) >> 1;
    if (clips[mid].startFrame.toInt() <= at) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  int? best;
  void offer(int frame) {
    if (before ? frame >= at : frame <= at) return;
    if (best == null || (before ? frame > best! : frame < best!)) best = frame;
  }

  // A few clips either side: the one under the playhead and its neighbours
  // hold the nearest edges, with room for a crossfade's overlap.
  for (var i = lo - 3; i < lo + 2; i++) {
    if (i < 0 || i >= clips.length) continue;
    offer(clips[i].startFrame.toInt());
    offer(clips[i].endFrame.toInt());
  }
  return best;
}

/// The clip across one edge of [clip] on the same track: the one that meets
/// the edge, or already runs into it, by the engine's own rule for what a
/// transition joins. Null where nothing stands across it, which is where a
/// transition is a fade.
BridgeClip? cutClipAcross(CutTrack track, BridgeClip clip,
    {required bool endEdge}) {
  final start = clip.startFrame.toInt();
  final end = clip.endFrame.toInt();
  final edge = endEdge ? end : start;
  final (lo, hi) = track.window(edge, edge);
  BridgeClip? into;
  for (var i = lo; i < hi; i++) {
    final other = track.clips[i];
    if (other.id == clip.id) continue;
    final a = other.startFrame.toInt();
    final b = other.endFrame.toInt();
    final across = endEdge
        ? start <= a && a <= end && end <= b
        : a <= start && start <= b && b <= end;
    if (!across) continue;
    if (endEdge) return other;
    if (into == null || into.endFrame.toInt() < b) into = other;
  }
  return into;
}

bool cutEdgeOverlaps(CutTrack track, BridgeClip clip, {required bool endEdge}) {
  final other = cutClipAcross(track, clip, endEdge: endEdge);
  if (other == null) return false;
  return endEdge
      ? other.startFrame.toInt() < clip.endFrame.toInt()
      : other.endFrame.toInt() > clip.startFrame.toInt();
}

BridgeClip? cutClipAfter(CutTrack track, BridgeClip clip) {
  final end = clip.endFrame.toInt();
  final (lo, hi) = track.window(end, end);
  for (var i = lo; i < hi; i++) {
    if (track.clips[i].startFrame.toInt() == end) return track.clips[i];
  }
  return null;
}

/// [shift] held to what the source can give. The engine allows overrun, a
/// held frame past the media's end, but an edit that reaches for frames the
/// file has not got is nearly always a slip of the hand, so the drag stops at
/// the reach where it is known. An edge never passes the clip's other edge.
/// [next] is the clip on the far side of a rolled edit point.
int cutClampShift({
  required BridgeClip clip,
  required BarGrab grab,
  required CutTool tool,
  required int shift,
  BridgeClip? next,
}) {
  final start = clip.startFrame.toInt();
  final end = clip.endFrame.toInt();
  final reachStart = clip.reachStartFrame?.toInt();
  final reachEnd = clip.reachEndFrame?.toInt();
  var lo = -1 << 30;
  var hi = 1 << 30;
  switch (tool) {
    case CutTool.slip:
      if (reachStart != null) lo = reachStart - start;
      if (reachEnd != null) hi = reachEnd - end;
    case CutTool.roll:
      if (grab == BarGrab.trimOut) {
        if (reachEnd != null) hi = reachEnd - end;
        lo = -(end - start - 1);
        if (next != null) {
          hi = min(hi, next.endFrame.toInt() - next.startFrame.toInt() - 1);
          if (next.reachStartFrame case final reach?) {
            lo = max(lo, reach - next.startFrame.toInt());
          }
        }
      } else {
        hi = end - start - 1;
        if (reachStart != null) lo = reachStart - start;
        if (next != null) {
          lo = max(lo, -(next.endFrame.toInt() - next.startFrame.toInt() - 1));
          if (next.reachEndFrame case final reach?) {
            hi = min(hi, reach - next.endFrame.toInt());
          }
        }
      }
    case CutTool.select || CutTool.ripple:
      if (grab == BarGrab.trimIn) {
        hi = end - start - 1;
        if (reachStart != null) lo = reachStart - start;
      } else if (grab == BarGrab.trimOut) {
        lo = -(end - start - 1);
        if (reachEnd != null) hi = reachEnd - end;
      }
    case CutTool.razor || CutTool.slide:
      break;
  }
  if (lo > hi) return 0;
  return shift.clamp(lo, hi);
}

double cutPictureHeader(double height) =>
    height >= clipStripHeight * 2 ? clipStripHeight : height;

Rect? cutClipChevron(Rect box, {bool sound = false}) {
  if (box.width < clipChevronMinWidth || box.height < clipStripHeight) return null;
  final band = !sound
      ? cutPictureHeader(box.height)
      : box.height >= audioClipHeader * 2 ? audioClipHeader : box.height;
  return Rect.fromLTWH(box.left + clipEdgeWidth + 1, box.top,
      timelineDisclosureSize, band);
}
