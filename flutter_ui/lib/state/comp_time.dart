// One answer to "what time is frame N?", to "what markers does this comp
// have?" and to "what does this curve read now?" — shared by everything that
// draws.
//
// The conversion belongs to the engine (docs/17 §, `CompositionReference::
// time_of_frame` exists so no frontend does frame-rate arithmetic itself), but
// asking for it is a bridge call, and *every* animated row asks on *every*
// rebuild. A single click on the timeline ruler moved twenty of them, which is
// twenty crossings of the boundary for twenty copies of the same answer.
//
// So the answers are remembered here. The engine still works out all but plain
// curves, each of them once. The memory is thrown away whenever the engine
// reports a committed change, because a comp-settings edit — or an undo of one
// — is the only thing that can change a frame rate, and therefore the only
// thing that can make a remembered answer wrong.

import 'package:lumit_flutter/src/rust/api/beats.dart';
import 'package:lumit_flutter/src/rust/api/colour_expression.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show LayerReference;
import 'package:uuid/uuid.dart';

import '../panels/graph_maths.dart'
    show dynamicAt, evaluateScalar, rationalSeconds;
import 'group_clock.dart';

export 'group_clock.dart' show onClock, onGroupClock, clockOf;

/// Frame → comp time, per composition. Keyed by the reference itself, which
/// compares by project and comp id, so two panels holding their own handle to
/// the same comp share one set of answers.
final _times = <CompositionReference, Map<int, BridgeRational>>{};

/// How many frames one comp remembers before starting over. A long playback
/// scrubs through every frame it plays, and nothing commits a change while it
/// runs, so without a ceiling the memory grows for as long as the session does.
const _maxPerComp = 8192;

/// How many frames one crossing brings back, as a power of two so the page a
/// frame belongs to is a shift. Matches the engine's own cap
/// (`TIME_SPAN_MAX`), which is what a longer page would be trimmed to anyway.
const _pageBits = 9;
const _page = 1 << _pageBits;

/// The comp time of `frame`, from memory when it is there.
///
/// Prefer this to calling `comp.timeOfFrame` directly anywhere that runs during
/// a build or a paint: those paths must not make bridge calls.
///
/// **A miss warms the whole page the frame sits in, in one call.** Remembering
/// answers only helps a rebuild that asks twice; a scrub asks about a frame
/// nobody has asked about before, so it missed on every frame and paid ~0.6 ms
/// for each — a sweep across an unvisited span cost 88–308 ms of it
/// (docs/impl/ui-performance.md §3.4). A page of 512 is one crossing per ~8
/// seconds of 60 fps scrubbing instead of one per frame, and it is the same
/// arithmetic the engine was doing either way (§4.5).
BridgeRational timeOfFrame(CompositionReference comp, int frame) {
  if (comp is ClockedComp) return comp.timeOfFrame(frame: frame);
  final times = _times[comp] ??= {};
  final held = times[frame];
  if (held != null) return held;
  if (times.length >= _maxPerComp) times.clear();
  // Shifts, not `~/`: negative frames are real — a layer may start before the
  // comp does — and truncating division would put frame −1 in page 0 with
  // frame 511, which is a page that does not contain it.
  final first = (frame >> _pageBits) << _pageBits;
  final span = comp.timesOfFrames(first: first, count: _page);
  for (var i = 0; i < span.length; i++) {
    times[first + i] = span[i];
  }
  // Still asked one at a time when the page came back short, which is the
  // engine saying it cannot name that frame: the single call raises what it
  // would have raised before any of this existed.
  return times[frame] ??= comp.timeOfFrame(frame: frame);
}

/// Comp time → frame, per composition: the same trip the other way. The ruler
/// asks which frame each marker sits on, on every rebuild.
final _frames = <CompositionReference, Map<BridgeRational, int>>{};

/// The frame `time` falls on, from memory when it is there.
///
/// Times that mean the same thing but are written differently (2/4 and 1/2)
/// count as different questions here, so the worst a mismatch costs is a call
/// that would have happened anyway.
int frameAtTime(CompositionReference comp, BridgeRational time) {
  final marker = _markerFrames[comp]?[time];
  if (marker != null) return marker;
  final frames = _frames[comp] ??= {};
  if (frames.length >= _maxPerComp) frames.clear();
  return frames[time] ??= comp.frameAtTime(time: time);
}

/// A comp's markers, remembered until the document changes.
///
/// Same bargain as the two above, and the one that made it worth having: the
/// time ruler draws markers on every rebuild — sixty times a second while
/// playback runs — and `get_markers` walks the whole list across the boundary
/// each time. What it answers can only change when the document changes.
final _markers = <CompositionReference, List<BridgeMarker>>{};
final _markerFrames = <CompositionReference, Map<BridgeRational, int>>{};

void rememberRuler(CompositionReference comp,
    List<(BridgeMarker, int)>? markers, BridgeBeatGrid? grid) {
  _beatGrids[comp] = grid;
  if (markers == null) return;
  _markers[comp] = [for (final pair in markers) pair.$1];
  _markerFrames[comp] = {
    for (final (marker, frame) in markers) marker.time: frame
  };
}

/// The comp's markers, from memory when they are there.
///
/// Prefer this to `comp.getMarkers()` anywhere that runs during a build or a
/// paint. Anything that *writes* markers must go through [writeMarkers], which
/// is what keeps this honest.
List<BridgeMarker> markersOf(CompositionReference comp) =>
    _markers[flatComp(comp)] ??= comp.getMarkers();

/// The one way markers are written. A caller that reached for `setMarkers`
/// directly would leave [markersOf] answering the old list until something
/// else happened to clear it, which is the sort of bug that shows up as a
/// marker springing back after you drag it.
void writeMarkers(CompositionReference comp, List<BridgeMarker> markers) {
  comp.setMarkers(markers: markers);
  final saved = comp.getMarkers();
  _markers[comp] = saved;
  _markerFrames[comp] = {
    for (final marker in saved) marker.time: frameAtTime(comp, marker.time)
  };
}

/// A comp's confirmed beat grid, remembered until the document
/// changes — the ruler's beat band reads it on every rebuild, and what it
/// answers can only change when the document does. `null` is an answer too
/// (no grid confirmed), so presence in the map is what "asked already" means.
final _beatGrids = <CompositionReference, BridgeBeatGrid?>{};

/// The comp's beat grid, from memory when it is there. Prefer this to
/// `comp.getBeatGrid()` anywhere that runs during a build or a paint.
BridgeBeatGrid? beatGridOf(CompositionReference comp) {
  comp = flatComp(comp);
  if (_beatGrids.containsKey(comp)) return _beatGrids[comp];
  BridgeBeatGrid? grid;
  try {
    grid = comp.getBeatGrid();
  } catch (_) {
    // A comp mid-close answers nothing; ask again next time.
    return null;
  }
  _beatGrids[comp] = grid;
  return grid;
}

void writeBeatGrid(CompositionReference comp, BridgeBeatGrid? grid) {
  comp.setBeatGrid(grid: grid);
  _beatGrids.remove(comp);
}

/// The engine's answers to "what does this curve read at this time",
/// remembered per (scalar, time): the engine still computes each answer, once,
/// rather than once per rebuild of every row it reads. A freezed
/// scalar compares by value, so an edited curve is a new question here, never
/// a stale answer; the ceiling only stops a long session growing forever.
final Map<(BridgeScalar, BridgeRational), double> _scalarSamples = {};

/// The scalars the engine was asked for at [_hotTime] — which is to say the
/// expressions and dynamic eases on screen, as of the last frame anything drew.
///
/// **What makes the sampling one call a frame rather than one call a row.**
/// Remembering an answer helps a rebuild that asks the same question twice; it
/// cannot help a scrub, where every frame is a new time and so a new question
/// for every row at once. Playback with a `U` open therefore crossed the
/// boundary once per animated row per frame, and the crossings grew with the
/// number of lanes open — which is why frames the cache already held could
/// still arrive late.
///
/// So the *first* row to miss at a new time samples the whole set the previous
/// frame used, in one crossing, and every row after it reads its answer out of
/// memory. A row that has just appeared misses once and joins the set; one that
/// has gone falls out of it the next time the playhead moves. Nothing registers
/// or unregisters — the set is simply what was asked for last.
Set<BridgeScalar> _hot = {};
BridgeRational? _hotTime;

double _secondsOf(BridgeRational time) =>
    time.den == 0 ? 0 : rationalSeconds(time);

bool _engineReads(BridgeScalar scalar, BridgeRational time) =>
    scalar is BridgeScalar_Expression || dynamicAt(scalar, _secondsOf(time));

/// What [scalar] reads at [time]: worked out here for a still value or a plain
/// curve, and otherwise from memory when it is there and from one batched call
/// across the whole screen when it is not.
///
/// Prefer this to `sampleScalar` anywhere a row shows the value under the
/// playhead. `sampleScalarWithContext` is a different question — an expression
/// needs the layer it runs on — and stays as it is.
double sampledScalar(BridgeScalar scalar, BridgeRational time,
    {LayerReference? on}) {
  if (on != null && scalar is BridgeScalar_Expression) {
    return sampledExpression(scalar, time, on, _expressionRevision);
  }
  if (!_engineReads(scalar, time)) {
    return evaluateScalar(scalar, _secondsOf(time));
  }
  if (_scalarSamples.length >= 8192) _scalarSamples.clear();
  final held = _scalarSamples[(scalar, time)];
  if (held == null) _sampleHot(time, scalar: scalar);
  _markHot(scalar, time);
  return _scalarSamples[(scalar, time)] ?? 0;
}

void holdSample(BridgeScalar scalar, BridgeRational time, double value) {
  if (!_engineReads(scalar, time)) return;
  if (_scalarSamples.length >= 8192) _scalarSamples.clear();
  _scalarSamples[(scalar, time)] = value;
}

/// What the keyed Orientation [x], [y], [z] reads at [time], null when none
/// of the three is keyed and each reads as it is. Between keys the three turn
/// round together, as the render turns them, so it is asked of the engine in
/// the same one call a frame as the rows it reads.
(double, double, double)? sampledOrientation(
    BridgeScalar x, BridgeScalar y, BridgeScalar z, BridgeRational time) {
  if (![x, y, z].any((s) => s is BridgeScalar_Keyframed)) return null;
  if (_orientationSamples.length >= 2048) _orientationSamples.clear();
  final turn = (x, y, z);
  if (!_orientationSamples.containsKey((turn, time))) {
    _sampleHot(time, turn: turn);
  }
  _markHot(null, time, turn: turn);
  return _orientationSamples[(turn, time)] ?? (0.0, 0.0, 0.0);
}

typedef _Turn = (BridgeScalar, BridgeScalar, BridgeScalar);

final Map<(_Turn, BridgeRational), (double, double, double)>
    _orientationSamples = {};

Set<_Turn> _hotTurns = {};

/// The miss, and everything the last frame wanted that this one has not been
/// asked for yet: one call for the lot.
void _sampleHot(BridgeRational time, {BridgeScalar? scalar, _Turn? turn}) {
  final wanted = <BridgeScalar>[
    if (scalar != null) scalar,
    for (final other in _hot)
      if (other != scalar && !_scalarSamples.containsKey((other, time))) other,
  ];
  final turns = <_Turn>[
    if (turn != null) turn,
    for (final other in _hotTurns)
      if (other != turn && !_orientationSamples.containsKey((other, time)))
        other,
  ];
  final values = sampleScalarsAndTurns(
    scalars: wanted,
    turns: [for (final (x, y, z) in turns) ...[x, y, z]],
    time: time,
  );
  for (var i = 0; i < wanted.length && i < values.length; i++) {
    _scalarSamples[(wanted[i], time)] = values[i];
  }
  for (var i = 0; i < turns.length; i++) {
    final at = wanted.length + i * 3;
    if (at + 2 >= values.length) break;
    _orientationSamples[(turns[i], time)] =
        (values[at], values[at + 1], values[at + 2]);
  }
}

/// What an expression on [row] of [layer] reads at [time]. An expression can
/// read anything in the document, so its answers are only held until
/// [revision] moves. The halves of a point carry the same text and each
/// reads its own number, so the row is part of what is held.
double sampledExpression(BridgeScalar scalar, BridgeRational time,
    LayerReference layer, int? revision,
    {BridgeExpressionRow? row}) {
  if (_expressionRevision != revision || _expressionSamples.length >= 2048) {
    _expressionSamples.clear();
    _expressionRevision = revision;
  }
  return _expressionSamples[(scalar, layer.internallayerId, row, time)] ??=
      sampleScalarWithContext(
          scalar: scalar, time: time, layer: layer, row: row);
}

final Map<(BridgeScalar, Object, BridgeExpressionRow?, BridgeRational), double>
    _expressionSamples = {};
int? _expressionRevision;

/// Note that [scalar] or [turn] was wanted at [time], starting the sets over
/// when the time has moved on.
void _markHot(BridgeScalar? scalar, BridgeRational time, {_Turn? turn}) {
  if (_hotTime != time) {
    _hotTime = time;
    _hot = {};
    _hotTurns = {};
  }
  if (scalar != null) _hot.add(scalar);
  if (turn != null) _hotTurns.add(turn);
}

/// Forget everything. Called on every committed engine change.
/// Forget what the document has made stale.
///
/// **Frame ↔ time only when the item tree moved**. The two maps above
/// hold a *frame rate's* arithmetic, and the header of this file has always
/// said what can make one wrong: comp settings, or an undo of one — which is
/// an item-scoped change (`op_scope` sets the flag for it, because the name
/// travels with it). Emptying them on every committed change meant every
/// switch, every keyframe, every nudge threw away the whole rate table, and
/// the rows rebuilding behind that edit re-asked the engine for every key's
/// frame — the wave WP-5 exists to remove (docs/impl/ui-performance.md §4.5).
///
/// The other two are values, not arithmetic: markers and sampled curves change
/// with any edit at all, so they go every time.
void clearCompTimeCache({bool rate = true, CompositionReference? keepRuler}) {
  if (rate) {
    _times.clear();
    _frames.clear();
  }
  _markers.removeWhere((comp, _) => comp != keepRuler);
  _markerFrames.removeWhere((comp, _) => comp != keepRuler);
  _beatGrids.removeWhere((comp, _) => comp != keepRuler);
  _scalarSamples.clear();
  _expressionSamples.clear();
  _orientationSamples.clear();
  // [_hot] deliberately survives: it is not an answer that can go stale, only
  // the list of curves something drew last. Emptying it would cost the next
  // frame its batch — an edited scalar in it is sampled once for nothing and
  // then drops out.
}

List<double> sampledColour(
    BridgeColour colour, BridgeRational time, LayerReference layer) {
  final channels = [colour.r, colour.g, colour.b, colour.a];
  if (channels.every((s) => s is BridgeScalar_Static)) {
    return [for (final s in channels) sampledScalar(s, time)];
  }
  return sampleColourWithContext(
      colour: colour,
      time: time,
      layer: layer,
      effect: UuidValue.fromString('00000000-0000-0000-0000-000000000000'),
      param: '');
}
