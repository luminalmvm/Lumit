// The volume rubber band (the AudioWorkspace board): the layer's
// Volume drawn ON the waveform lane as a line the pointer can take hold of,
// with a diamond per keyframe and a dB readout while a drag runs.
//
// In plain terms: every NLE draws a "rubber band" across an audio track —
// drag it down, the track gets quieter; the line IS the volume. Lumit's
// Volume has always been an ordinary keyframable property; this widget is
// that property wearing the band's clothes on the lane where the sound is
// looked at. Nothing new is stored: the line reads `Layer.volume_db`, and a
// drag writes it back through the same `setVolumeDb` every other control
// uses, so the graph editor, the Audio panel and this band are three views
// of one curve.
//
// The band claims the pointer only **near its own line or a diamond**
// (the painter's hitTest): everywhere else the lane's marquee and ground
// keep their gestures. Dragging a key moves it in value and in time, whole
// frames at a time and never past its neighbours; `Shift` or `Alt` move it
// in time alone, and `Ctrl` moves the value a tenth as far with the time
// held, as the speed line does. Dragging the line between two keys moves
// both, and the line with no keys moves the whole level. Each commits once,
// on release. `Ctrl`-click plants a key on the line (the lane ground's own
// planting gesture, aimed at this row); `Alt`-click lifts one, the graph
// and envelope grammar.
//
// The same band draws Pan when asked ([BandKind.pan]): centre in the middle,
// left at the top and right at the bottom, as Vegas draws it. A double-click
// on a key puts it back to 0 dB or centre, and anywhere else on the line
// plants one. Right-click a key to type its value, reset or delete it, or the
// line for a point, the curve of the span under the pointer, Thin, Flip on pan,
// Copy, Paste, Reset and the switch that hides it. An expression's value or a
// locked layer is not for dragging: the first draws nothing, the second only
// the line.

import 'timeline_snap.dart';
import 'package:flutter/foundation.dart'
    show ValueListenable, listEquals, setEquals;
import 'package:flutter/gestures.dart' show DragStartBehavior, kDoubleTapSlop, kDoubleTapTimeout;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeClip;
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/app_state.dart' show LumitState;
import '../state/staged_edit.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import 'graph_maths.dart';
import 'layer_fold_frb.dart';
import 'timeline_metrics_frb.dart' show KeyShape, keyMarkPath, keyShapeOf;
import 'mixer_panel_frb.dart' show panLabel;
import 'timeline_extras_frb.dart';

/// The loudest the band's top means, in dB. A boost is real (+50 is the
/// property's ceiling) but the band is for riding a level, not for slamming
/// one — the value field takes the extremes.
const double volumeBandTopDb = 12;

/// The band's floor. −60 dB is where the ear stops caring and the property's
/// −100 knee reads "−inf" anyway; pixels spent below it say nothing.
const double volumeBandFloorDb = -60;

const double clipGainTopDb = 24;

/// The y a band [height] pixels tall draws [db] at, [topDb] a pixel in from the
/// top and the floor a pixel off the bottom.
///
/// Top-level, and taking its top, because a clip's gain line on the Audio
/// timeline is this same scale read from 0 dB down: the two draw one shape and
/// so are one mapping (docs/impl/audio-timeline.md §5).
double volumeBandY(double db, double height, {double topDb = volumeBandTopDb}) {
  final span = topDb - volumeBandFloorDb;
  final unit = ((topDb - db) / span).clamp(0.0, 1.0);
  return 1 + unit * (height - 2);
}

double volumeBandDbOfY(double y, double height,
        {double topDb = volumeBandTopDb}) =>
    topDb - (y - 1) / (height - 2) * (topDb - volumeBandFloorDb);

/// Which property a band draws and edits. A send's level and the master are
/// volumes: in dB, on the volume clipboard, with the volume menu's words.
enum BandKind { volume, pan }

/// How a value maps down a band: nought at the top, one at the foot.
///
/// The band over a clip reads dB in a straight line, as it always has, and a
/// clip's gain line shares that scale. An automation lane reads Volume on the
/// fader's taper instead, so the stretch near unity has the room a ride
/// needs. Pan is a straight line either way.
class BandScale {
  final double min;
  final double max;
  final double Function(double value) unitOf;
  final double Function(double unit) valueOf;

  final double hair;

  const BandScale({
    required this.min,
    required this.max,
    required this.unitOf,
    required this.valueOf,
    required this.hair,
  });

  static const volume = BandScale(
      min: volumeBandFloorDb,
      max: volumeBandTopDb,
      unitOf: _volumeUnit,
      valueOf: _volumeOfUnit,
      hair: 0.05);

  static const clipGain = BandScale(
      min: volumeBandFloorDb,
      max: clipGainTopDb,
      unitOf: _clipGainUnit,
      valueOf: _clipGainOfUnit,
      hair: 0.05);

  static const pan = BandScale(
      min: -100, max: 100, unitOf: _panUnit, valueOf: _panOfUnit, hair: 0.5);

  /// The fader's taper: silence at the foot, unity three quarters of the way
  /// up, +12 at the top, most of the travel spent near unity.
  static const fader = BandScale(
      min: volumeBandFloorDb,
      max: volumeBandTopDb,
      unitOf: _faderUnit,
      valueOf: _faderOfUnit,
      hair: 0.05);
}

double _volumeUnit(double db) =>
    (volumeBandTopDb - db) / (volumeBandTopDb - volumeBandFloorDb);
double _volumeOfUnit(double u) =>
    volumeBandTopDb - u * (volumeBandTopDb - volumeBandFloorDb);
double _clipGainUnit(double db) =>
    (clipGainTopDb - db) / (clipGainTopDb - volumeBandFloorDb);
double _clipGainOfUnit(double u) =>
    clipGainTopDb - u * (clipGainTopDb - volumeBandFloorDb);
double _panUnit(double pan) => (pan + 100) / 200;
double _panOfUnit(double u) => -100 + u * 200;

const List<(double, double)> _taper = [
  (0.0, volumeBandFloorDb),
  (0.1, -40),
  (0.22, -30),
  (0.36, -20),
  (0.55, -10),
  (0.75, 0),
  (0.9, 6),
  (1.0, volumeBandTopDb),
];

double _faderUnit(double db) {
  for (var i = 1; i < _taper.length; i++) {
    final (f0, d0) = _taper[i - 1];
    final (f1, d1) = _taper[i];
    if (db <= d1) return 1 - (f0 + (db - d0) / (d1 - d0) * (f1 - f0));
  }
  return 0;
}

double _faderOfUnit(double u) {
  final f = 1 - u;
  for (var i = 1; i < _taper.length; i++) {
    final (f0, d0) = _taper[i - 1];
    final (f1, d1) = _taper[i];
    if (f <= f1) return d0 + (f - f0) / (f1 - f0) * (d1 - d0);
  }
  return _taper.last.$2;
}

class BandTarget {
  final BridgeScalar scalar;
  final BandKind kind;
  final BandScale scale;

  final bool locked;

  final String id;

  /// Writes the next value; throws where the engine refuses.
  final void Function(BridgeScalar next) write;

  /// A drag's moves handed to the live mix, and its release. [touch] says
  /// whether the mix took the move; once it has, the release writes nothing,
  /// because what the mix records is the edit.
  final bool Function(double value)? touch;
  final VoidCallback? release;

  /// The comp frames the value is heard between: a layer's in and out. The
  /// line is drawn there and no further, out to any key that sits beyond.
  /// Null on the master, which is heard for the whole comp.
  final (int, int)? extent;

  final bool clip;

  const BandTarget({
    required this.scalar,
    required this.kind,
    required this.scale,
    required this.locked,
    required this.id,
    required this.write,
    this.touch,
    this.release,
    this.extent,
    this.clip = false,
  });

  BandTarget withLive(
          {required bool Function(double value) touch,
          required VoidCallback release}) =>
      BandTarget(
        scalar: scalar,
        kind: kind,
        scale: scale,
        locked: locked,
        id: id,
        write: write,
        touch: touch,
        release: release,
        extent: extent,
        clip: clip,
      );

  static (int, int) extentOf(BridgeLayerEntry entry) =>
      (entry.info.inFrame.toInt(), entry.info.outFrame.toInt());

  BandTarget.layer(BridgeLayerEntry entry, BandKind kind,
      {String? id, BandScale? scale})
      : scalar = kind == BandKind.pan ? entry.info.pan : entry.info.volumeDb,
        kind = kind,
        scale = scale ??
            (kind == BandKind.pan ? BandScale.pan : BandScale.volume),
        locked = entry.info.switches.locked,
        id = id ?? entry.layer.internallayerId.toString(),
        write = ((next) => kind == BandKind.pan
            ? entry.layer.setPan(value: next)
            : entry.layer.setVolumeDb(value: next)),
        touch = null,
        release = null,
        extent = extentOf(entry),
        clip = false;

  BandTarget.clip(BridgeLayerEntry entry, BridgeClip clip)
      : scalar = clip.gain,
        kind = BandKind.volume,
        scale = BandScale.clipGain,
        locked = entry.info.switches.locked,
        id = 'clip-gain-${clip.id}',
        write =
            ((next) => entry.layer.setClipGainKeys(clip: clip.id, value: next)),
        touch = null,
        release = null,
        extent = (clip.startFrame.toInt(), clip.endFrame.toInt()),
        clip = true;
}

void plantClipGain(BridgeLayerEntry entry, BridgeClip clip, double frame,
    int fpsNum, int fpsDen) {
  const linear = BridgeSideInterp.linear();
  entry.layer.setClipGainKeys(
      clip: clip.id,
      value: BridgeScalar.keyframed([
        BridgeKeyframe(
          time: timeOfSubframe(frame, fpsNum, fpsDen),
          value: clip.gainDb,
          interpIn: linear,
          interpOut: linear,
        ),
      ]));
}

final Map<BandKind, BridgeScalar> _bandClipboard = {};

/// Which rows draw their volume and pan lines: a line shows once asked for or
/// once its property has keys, and stays away once hidden. The Cut and Audio
/// timelines keep one each, so a layer answers alike in both.
class EnvelopesShown {
  final Set<String> _shown = {};
  final Set<String> _hidden = {};

  bool of(BridgeLayerEntry entry, String row, BandKind kind) {
    final key = '${kind.name}:$row';
    if (_hidden.contains(key)) return false;
    if (_shown.contains(key)) return true;
    final info = entry.info;
    return (kind == BandKind.volume ? info.volumeDb : info.pan)
        is BridgeScalar_Keyframed;
  }

  /// Show [kind]'s line on every one of [rows], or hide it on them all when
  /// each shows it already.
  void toggle(List<(BridgeLayerEntry, String)> rows, BandKind kind) {
    final show = !rows.every((r) => of(r.$1, r.$2, kind));
    for (final (_, row) in rows) {
      final key = '${kind.name}:$row';
      if (show) {
        _shown.add(key);
        _hidden.remove(key);
      } else {
        _hidden.add(key);
        _shown.remove(key);
      }
    }
  }
}

/// [keys] without the keys the curve does not need: each one whose going
/// moves the line by no more than a hair anywhere, first to last. The ends
/// stay.
List<BridgeKeyframe> thinnedKeys(List<BridgeKeyframe> keys, double hair) {
  final times = [for (final k in keys) rationalSeconds(k.time)];
  var kept = [...keys];
  for (var i = 1; i + 1 < kept.length;) {
    final without = [...kept]..removeAt(i);
    final t0 = rationalSeconds(kept[i - 1].time);
    final t1 = rationalSeconds(kept[i + 1].time);
    final near = [
      for (var s = 0; s <= 32; s++) t0 + (t1 - t0) * s / 32,
      ...times.where((t) => t > t0 && t < t1),
    ].every((t) =>
        (evaluateKeys(keys, t) - evaluateKeys(without, t)).abs() <= hair);
    if (near) {
      kept = without;
    } else {
      i++;
    }
  }
  return kept;
}

class VolumeBand extends StatefulWidget {
  final BridgeLayerEntry? entry;

  final BandTarget? target;
  final TimelineAxis axis;
  final double fps;
  final int fpsNum;
  final int fpsDen;

  /// The comp-frame shift of a bar move in flight (§6.26), so the band's
  /// diamonds travel with the bar exactly as the lane's other keys do.
  final num barShift;

  /// The lane's row height — the band maps its dB scale over this row, the
  /// one the pointer can actually reach (the wave's borrowed upper row
  /// belongs to the Waveform heading and takes no gestures).
  final double rowHeight;

  final VoidCallback onChanged;

  final BandKind kind;

  final VoidCallback? onHide;
  final List<SnapTarget> snapTargets;
  final bool magnet;

  /// The keys picked in a lane, by index, drawn lit; a plain press on a
  /// diamond picks it through [onSelectKey], Shift adding to the pick. The
  /// band over a clip passes neither.
  final Set<int> selected;
  final void Function(int index, bool additive)? onSelectKey;

  /// The keyed line's colour, and the flat line a value with no keys draws.
  /// Null takes the band's own: ink for volume, warning for pan.
  final Color? line;
  final Color? flat;

  const VolumeBand({
    super.key,
    this.entry,
    this.target,
    required this.axis,
    required this.fps,
    required this.fpsNum,
    required this.fpsDen,
    required this.barShift,
    required this.rowHeight,
    required this.onChanged,
    this.kind = BandKind.volume,
    this.onHide,
    this.snapTargets = const [],
    this.magnet = true,
    this.selected = const {},
    this.onSelectKey,
    this.line,
    this.flat,
  }) : assert(entry != null || target != null);

  @override
  State<VolumeBand> createState() => VolumeBandState();
}

class VolumeBandState extends State<VolumeBand> {
  /// The press a band took last, so the lane under it leaves that press
  /// alone: its own double-click would open the clip too.
  static int? claimed;

  /// The drag in flight: which key it holds (null while the property is
  /// static and the whole level moves), the value it has reached, and the
  /// value it began at. Travel in, travel out, so the line never teleports to
  /// the pointer.
  ({int? index, double value})? _drag;
  double _grabbedAt = 0;
  double _travelled = 0;

  double _dx = 0;
  double? _snappedTime;
  final _keySnap = PlayheadSnap();

  bool _timed = false;

  bool _span = false;

  double _grabX = 0;

  bool _live = false;

  /// The last plain click, so a second one close by makes a double-click
  /// without holding every single click back the way a double-tap gesture
  /// would.
  DateTime? _lastTap;
  Offset _lastTapAt = Offset.zero;

  /// Null while the pointer is off the band; on it, the diamond under it (null
  /// on the bare line). The painter listens, so hover repaints and rebuilds
  /// nothing.
  final ValueNotifier<({int? key})?> _hover = ValueNotifier(null);

  @override
  void didUpdateWidget(VolumeBand oldWidget) {
    super.didUpdateWidget(oldWidget);
    // The value changed under a held drag (an undo, say): let go, write
    // nothing.
    if (_drag != null && _targetOf(oldWidget).scalar != _scalar) {
      _escape.end();
      _dropLive();
      _tick.cancel();
      _drag = null;
    }
  }

  final StagedEdit _tick = StagedEdit();
  final DragEscape _escape = DragEscape();

  void _abandon() {
    _dropLive();
    _tick.cancel();
    setState(() => _drag = null);
  }

  BridgeScalar? _nextOf(int? index, double value) {
    final keys = _keys;
    if (index == null || keys.isEmpty) {
      return value == _grabbedAt ? null : BridgeScalar.static_(value);
    }
    final next = _dragged(keys, index, value);
    if (listEquals(next, keys)) return null;
    return BridgeScalar.keyframed(_reshaped(next));
  }

  void _dropLive() {
    if (!_live) return;
    _live = false;
    _target.release?.call();
  }

  @override
  void dispose() {
    _escape.dispose();
    _dropLive();
    _tick.cancel();
    _hover.dispose();
    super.dispose();
  }

  static BandTarget _targetOf(VolumeBand w) =>
      w.target ?? BandTarget.layer(w.entry!, w.kind);

  BandTarget get _target => _targetOf(widget);

  bool get _pan => _target.kind == BandKind.pan;

  BridgeScalar get _scalar => _target.scalar;

  List<BridgeKeyframe> get _keys => switch (_scalar) {
        BridgeScalar_Keyframed(:final field0) => field0,
        _ => const [],
      };

  double get _staticValue => switch (_scalar) {
        BridgeScalar_Static(:final field0) => field0,
        _ => 0,
      };

  double _y(double value) =>
      1 + _target.scale.unitOf(value).clamp(0.0, 1.0) * (widget.rowHeight - 2);

  double _valueOfY(double y) =>
      _clamped(_target.scale.valueOf((y - 1) / (widget.rowHeight - 2)));

  double _clamped(double v) => v.clamp(_target.scale.min, _target.scale.max);

  /// A key's x, on the comp clock its times cross in, carried along
  /// by a bar move in flight.
  double _xOfKey(BridgeKeyframe key) =>
      widget.axis.xOf(laneKeyFrame(key, widget.fps) + widget.barShift);

  List<BridgeKeyframe> _shown() {
    final keys = _keys;
    final held = _drag;
    if (held == null || held.index == null || keys.isEmpty) return keys;
    return _reshaped(_dragged(keys, held.index!, held.value));
  }

  List<BridgeKeyframe> _dragged(
      List<BridgeKeyframe> keys, int i, double value) {
    final by = value == _grabbedAt ? 0.0 : value - _clamped(_grabbedAt);
    return [
      for (var k = 0; k < keys.length; k++)
        if (k == i)
          _key(keys[k], value: value, time: _timed ? _movedTime(keys, i) : null)
        else if (_span && by != 0 && k == i + 1)
          _key(keys[k], value: _clamped(keys[k].value + by))
        else
          keys[k],
    ];
  }

  double _under(double frame) =>
      frame + widget.axis.travel(widget.axis.xOf(frame), _dx);

  /// Key [i]'s time after [_dx] of travel: whole frames, with at least one
  /// frame left between it and each neighbour. Null where it stays put.
  BridgeRational? _movedTime(List<BridgeKeyframe> keys, int i) {
    if (widget.axis.perFrame <= 0) return null;
    final fps = widget.fps;
    final was = laneKeyFrame(keys[i], fps) + widget.barShift;
    final now = _snappedTime ??
        (widget.magnet ? widget.axis.landed(was, _dx) : _under(was));
    if (now == was) return null;
    final gap = widget.axis is ClockedAxis ? 0.01 : 1;
    final lo = i > 0 ? laneKeyFrame(keys[i - 1], fps) + gap
        : double.negativeInfinity;
    final hi = i + 1 < keys.length
        ? laneKeyFrame(keys[i + 1], fps) - gap
        : double.infinity;
    if (lo > hi) return null;
    final at = (now - widget.barShift).clamp(lo, hi).toDouble();
    return timeOfSubframe(at, widget.fpsNum, widget.fpsDen);
  }

  /// Where the line starts and ends: the frames the value is heard between,
  /// or the comp's for the master, out to any key beyond them.
  (double, double) _reach(List<BridgeKeyframe> keys) {
    final axis = widget.axis;
    final extent = _target.extent;
    var from = extent == null
        ? axis.inset
        : axis.xOf(extent.$1 + widget.barShift);
    var to = extent == null
        ? axis.width - axis.inset
        : axis.xOf(extent.$2 + widget.barShift);
    if (keys.isNotEmpty) {
      from = from < _xOfKey(keys.first) ? from : _xOfKey(keys.first);
      to = to > _xOfKey(keys.last) ? to : _xOfKey(keys.last);
    }
    return (from, to);
  }

  List<Offset> _points(List<BridgeKeyframe> keys) {
    if (keys.isEmpty) {
      final y = _y(_drag?.value ?? _staticValue);
      final (from, to) = _reach(keys);
      return [Offset(from, y), Offset(to, y)];
    }
    return [
      for (final k in keys) Offset(_xOfKey(k), _y(k.value)),
    ];
  }

  /// The line through [keys], each span sampled along its curve so a fade's
  /// shape shows; a Hold steps at the next key.
  List<Offset> _line(List<BridgeKeyframe> keys, List<Offset> points) {
    if (keys.length < 2) return points;
    const steps = 16;
    final out = <Offset>[];
    for (var i = 0; i + 1 < keys.length; i++) {
      final (a, b) = (points[i], points[i + 1]);
      out.add(a);
      if (keys[i].interpOut is BridgeSideInterp_Hold) {
        out.add(Offset(b.dx, a.dy));
        continue;
      }
      final t0 = rationalSeconds(keys[i].time);
      final t1 = rationalSeconds(keys[i + 1].time);
      for (var s = 1; s < steps; s++) {
        out.add(Offset(a.dx + (b.dx - a.dx) * s / steps,
            _y(evaluateKeys(keys, t0 + (t1 - t0) * s / steps))));
      }
    }
    return out..add(points.last);
  }

  int? _spanAt(double x) {
    final keys = _keys;
    for (var i = 0; i + 1 < keys.length; i++) {
      if (x >= _xOfKey(keys[i]) && x < _xOfKey(keys[i + 1])) return i;
    }
    return null;
  }

  /// The nearest key within reach of [local], by x — the band is a line, so
  /// aim matters horizontally and the line answers vertically.
  int? _keyNear(Offset local) {
    final keys = _keys;
    int? best;
    var bestD = 12.0;
    for (var i = 0; i < keys.length; i++) {
      final d = (_xOfKey(keys[i]) - local.dx).abs();
      if (d < bestD) {
        bestD = d;
        best = i;
      }
    }
    return best;
  }

  void _startDrag(Offset local) {
    _escape.begin(_abandon);
    final keys = _keys;
    final key = keys.isEmpty ? null : _keyNear(local);
    // Off every key, the line between two takes the span, as Vegas does;
    // past the ends it moves the nearer end's level.
    final span = key == null ? _spanAt(local.dx) : null;
    bool drawn(int i) => keys[i].value == _clamped(keys[i].value);
    final whole = span != null && drawn(span) == drawn(span + 1);
    final end = span == null || whole || drawn(span) ? span : span + 1;
    final index = keys.isEmpty ? null : key ?? end ?? _nearestByX(local);
    final at = index == null ? _staticValue : keys[index].value;
    _snappedTime = null;
    _keySnap.begin(key == null ? null : laneKeyFrame(keys[key], widget.fps) + widget.barShift);
    setState(() {
      _grabbedAt = at;
      _grabX = local.dx;
      _travelled = 0;
      _dx = 0;
      _timed = key != null;
      _span = whole;
      _drag = (index: index, value: at);
    });
  }

  /// The nearest key by x alone, which a press on the line past the first or
  /// last key takes.
  int _nearestByX(Offset local) {
    final keys = _keys;
    var nearest = 0;
    var nearestD = double.infinity;
    for (var i = 0; i < keys.length; i++) {
      final d = (_xOfKey(keys[i]) - local.dx).abs();
      if (d < nearestD) {
        nearestD = d;
        nearest = i;
      }
    }
    return nearest;
  }

  void _moveDrag(Offset delta) {
    final held = _drag;
    if (held == null) return;
    final keyboard = HardwareKeyboard.instance;
    // Ctrl held is the fine trim, a tenth of the speed with the time held;
    // Shift or Alt move the key in time alone.
    final fine = keyboard.isControlPressed || keyboard.isMetaPressed;
    final timeOnly = keyboard.isShiftPressed || keyboard.isAltPressed;
    if (!timeOnly) _travelled += fine ? delta.dy / 10 : delta.dy;
    if (!fine) {
      _dx += delta.dx;
      if (_timed && held.index != null && widget.axis.perFrame > 0) {
        final keys = _keys;
        final base = laneKeyFrame(keys[held.index!], widget.fps) + widget.barShift;
        final caught = _keySnap.update(
          frame: _under(base),
          perFrame: widget.axis.perFrame,
          targets: widget.snapTargets,
          enabled: widget.magnet,
          wholeFrames: false,
          includePlayhead: true,
          exclude: (target) => target.kind == SnapKind.keyframe && target.frame == base,
        );
        _snappedTime = caught?.frame;
      }
    }
    final moved = _valueOfY(_y(_grabbedAt) + _travelled);
    final value = _travelled == 0 || moved == _clamped(_grabbedAt)
        ? _grabbedAt
        : moved;
    if (_target.touch?.call(value) ?? false) _live = true;
    setState(() => _drag = (index: held.index, value: value));
    final next = _live ? null : _nextOf(held.index, value);
    if (next != null) {
      _tick.tick(Provider.of<LumitState?>(context, listen: false)?.project,
          () => _target.write(next));
    }
  }

  void _commitDrag() {
    _escape.end();
    _commitHeld();
    _tick.cancel();
  }

  void _commitHeld() {
    final held = _drag;
    final keys = _keys;
    setState(() => _drag = null);
    if (held == null) return;
    if (_live) {
      _dropLive();
      widget.onChanged();
      return;
    }
    if (held.index == null || keys.isEmpty) {
      if (held.value != _grabbedAt) _write(BridgeScalar.static_(held.value));
      return;
    }
    final next = _dragged(keys, held.index!, held.value);
    if (listEquals(next, keys)) return;
    _write(BridgeScalar.keyframed(next));
  }

  BridgeScalar _withKey(List<BridgeKeyframe> keys, int index, double value) =>
      BridgeScalar.keyframed([
        for (var i = 0; i < keys.length; i++)
          i == index ? _key(keys[i], value: value) : keys[i],
      ]);

  void _write(BridgeScalar next) {
    // A steep side's speed follows its span, wherever the keys now sit.
    if (next case BridgeScalar_Keyframed(:final field0)) {
      next = BridgeScalar.keyframed(_reshaped(field0));
    }
    try {
      _target.write(next);
    } catch (_) {
      return;
    }
    widget.onChanged();
  }

  /// A double-click, as in Vegas: on a key it puts that key back to 0 dB or
  /// centre, and anywhere else on the line it plants one.
  void _reset(Offset local) {
    final keys = _keys;
    final index = keys.isEmpty ? null : _keyNear(local);
    if (index == null) return _plant(local);
    if (keys[index].value == 0) return;
    _write(_withKey(keys, index, 0));
  }

  /// `Ctrl`-click plants a key on the line at that moment, reading the value
  /// the band already draws there — a place to grab, not a change.
  /// `Alt`-click lifts the diamond under the pointer; lifting the last one
  /// leaves the level as a static at that key's value, which is what the
  /// curve read anyway. Two plain clicks close together are a double-click.
  void _tap(Offset local) {
    final keyboard = HardwareKeyboard.instance;
    final keys = _keys;
    if (keyboard.isAltPressed) {
      if (_keyNear(local) case final index?) _lift(keys, index);
      return;
    }
    if (!keyboard.isControlPressed && !keyboard.isMetaPressed) {
      if ((widget.onSelectKey, _keyNear(local)) case (final pick?, final i?)) {
        pick(i, keyboard.isShiftPressed);
      }
      final now = DateTime.now();
      final last = _lastTap;
      final twice = last != null &&
          now.difference(last) <= kDoubleTapTimeout &&
          (local - _lastTapAt).distance <= kDoubleTapSlop;
      _lastTap = twice ? null : now;
      _lastTapAt = local;
      if (twice) _reset(local);
      return;
    }
    _plant(local);
  }

  /// [keys] without key [index]; lifting the last leaves the level static at
  /// that key's value, which is what the curve read anyway.
  void _lift(List<BridgeKeyframe> keys, int index) {
    final left = [
      for (var i = 0; i < keys.length; i++)
        if (i != index) keys[i],
    ];
    _write(left.isEmpty
        ? BridgeScalar.static_(keys[index].value)
        : BridgeScalar.keyframed(left));
  }

  /// A key planted on the line at [local], at the value the line reads there.
  /// Between two keys both halves keep the span's curve.
  void _plant(Offset local) {
    final keys = _keys;
    final frame = widget.axis.frameAtExact(local.dx) - widget.barShift;
    final time = timeOfSubframe(frame, widget.fpsNum, widget.fpsDen);
    final at = rationalSeconds(time);
    final span = keys.indexWhere((k) => rationalSeconds(k.time) > at) - 1;
    final chosen = newKeySide();
    const linear = BridgeSideInterp.linear();
    final planted = BridgeKeyframe(
      time: time,
      value: keys.isEmpty ? _staticValue : evaluateKeys(keys, at),
      interpIn: chosen ?? (span >= 0 ? keys[span + 1].interpIn : linear),
      interpOut: chosen ?? (span >= 0 ? keys[span].interpOut : linear),
    );
    final grown = [...keys, planted]
      ..sort((a, b) => rationalSeconds(a.time).compareTo(
          rationalSeconds(b.time)));
    // Two keys on one moment is a curve the engine refuses; the click that
    // lands exactly on an existing key plants nothing.
    for (var i = 1; i < grown.length; i++) {
      if (rationalSeconds(grown[i].time) <=
          rationalSeconds(grown[i - 1].time)) {
        return;
      }
    }
    _write(BridgeScalar.keyframed(grown));
  }

  /// A value typed for key [index] in a field by the pointer at [global]. The
  /// key follows the field while it is scrubbed, and the value is written
  /// once, on Enter.
  Future<void> _setValue(
      List<BridgeKeyframe> keys, int index, Offset global) async {
    final t = ThemeScope.of(context).theme;
    _grabbedAt = keys[index].value;
    var open = true;
    final typed = await showLumitPopup<double>(
      context: context,
      position: global,
      builder: (close) {
        var value = keys[index].value;
        void take(num v) {
          value = v.toDouble();
          if (open && mounted) {
            setState(() {
              _timed = _span = false;
              _drag = (index: index, value: value);
            });
          }
        }

        return FloatSurface(
          width: 120,
          child: Padding(
            padding: const EdgeInsets.all(4),
            child: DragValueField(
              key: const ValueKey('band-value-field'),
              autofocus: true,
              value: value,
              min: _target.scale.min,
              max: _target.scale.max,
              decimals: 1,
              signed: true,
              suffix: _pan ? null : l10n.unitSymbolDb,
              fill: t.surface0,
              onChanged: take,
              onSubmitted: () => close(value),
            ),
          ),
        );
      },
    );
    open = false;
    if (!mounted) return;
    setState(() => _drag = null);
    if (typed == null || !listEquals(_keys, keys)) return;
    if (typed != keys[index].value) _write(_withKey(keys, index, typed));
  }

  Future<void> _menu(Offset local, Offset global) async {
    final keys = _keys;
    final key = keys.isEmpty ? null : _keyNear(local);
    final span = key == null ? _spanAt(local.dx) : null;
    final current = span == null ? null : _curveOf(keys, span);
    final changed = keys.isNotEmpty || _staticValue != 0;
    final names = {
      SpeedCurve.linear: l10n.speedCurveLinear,
      SpeedCurve.fast: l10n.speedCurveFast,
      SpeedCurve.slow: l10n.speedCurveSlow,
      SpeedCurve.smooth: l10n.speedCurveSmooth,
      SpeedCurve.sharp: l10n.speedCurveSharp,
      SpeedCurve.hold: l10n.speedCurveHold,
    };
    final picked = await showMenuAt<Object>(
      context: context,
      position: global,
      width: 220,
      rows: (close) => [
        if (key != null) ...[
          MenuRow(
              key: const ValueKey('band-set-point'),
              onPressed: () => close('set'),
              child: MenuLabel(l10n.envelopePointSet)),
          MenuRow(
              key: const ValueKey('band-reset-point'),
              onPressed: () => close('reset'),
              child: MenuLabel(l10n.envelopePointReset)),
          const MenuDivider(),
          MenuRow(
              key: const ValueKey('band-delete-point'),
              onPressed: () => close('delete'),
              child: MenuLabel(l10n.delete)),
        ] else ...[
          MenuRow(
              key: const ValueKey('band-add-point'),
              onPressed: () => close('add'),
              child: MenuLabel(l10n.speedPointAdd)),
          if (span != null) ...[
            const MenuDivider(),
            for (final MapEntry(key: curve, value: name) in names.entries)
              MenuRow.option(
                key: ValueKey<String>('band-curve-${curve.name}'),
                onPressed: () => close(curve),
                child: MenuLabel(name, ticked: curve == current),
              ),
          ],
          const MenuDivider(),
          if (keys.length > 2)
            MenuRow(
                key: const ValueKey('band-thin'),
                onPressed: () => close('thin'),
                child: MenuLabel(l10n.envelopeThin)),
          if (_pan)
            MenuRow(
                key: const ValueKey('band-flip'),
                enabled: changed,
                onPressed: () => close('flip'),
                child: MenuLabel(l10n.envelopeFlipAll,
                    enabled: changed)),
          if (!_target.clip) ...[
            MenuRow(
                key: const ValueKey('band-copy'),
                onPressed: () => close('copy'),
                child: MenuLabel(
                    _pan ? l10n.envelopeCopyPan : l10n.envelopeCopyVolume)),
            MenuRow(
                key: const ValueKey('band-paste'),
                enabled: _bandClipboard[_target.kind] != null,
                onPressed: () => close('paste'),
                child: MenuLabel(
                    _pan ? l10n.envelopePastePan : l10n.envelopePasteVolume,
                    enabled: _bandClipboard[_target.kind] != null)),
          ],
          MenuRow(
              key: const ValueKey('band-reset-all'),
              enabled: changed,
              onPressed: () => close('reset-all'),
              child: MenuLabel(
                  _target.clip
                      ? l10n.clipResetGain
                      : _pan
                          ? l10n.audioResetPan
                          : l10n.audioResetVolume,
                  enabled: changed)),
          if (widget.onHide != null) ...[
            const MenuDivider(),
            MenuRow(
                key: const ValueKey('band-hide'),
                onPressed: () => close('hide'),
                child: MenuLabel(
                    _pan ? l10n.cutPanEnvelope : l10n.cutVolumeEnvelope,
                    action:
                        _pan ? 'cut.envelope.pan' : 'cut.envelope.volume',
                    ticked: true)),
          ],
        ],
      ],
    );
    // The document moved on while the menu was up: its rows no longer mean
    // these keys.
    if (!mounted || picked == null || !listEquals(_keys, keys)) return;
    switch (picked) {
      case 'set':
        await _setValue(keys, key!, global);
      case 'thin':
        final thin = thinnedKeys(keys, _target.scale.hair);
        if (thin.length < keys.length) _write(BridgeScalar.keyframed(thin));
      case 'reset':
        if (keys[key!].value != 0) _write(_withKey(keys, key, 0));
      case 'delete':
        _lift(keys, key!);
      case 'add':
        _plant(local);
      case 'flip':
        _write(keys.isEmpty
            ? BridgeScalar.static_(_clamped(-_staticValue))
            : BridgeScalar.keyframed(
                [for (final k in keys) _flipped(k, _clamped(-k.value))]));
      case 'reset-all':
        if (keys.isNotEmpty || _staticValue != 0) {
          _write(const BridgeScalar.static_(0));
        }
      case 'copy':
        _bandClipboard[_target.kind] = _scalar;
      case 'paste':
        if (_bandClipboard[_target.kind] case final line?) _write(line);
      case 'hide':
        widget.onHide?.call();
      case final SpeedCurve curve:
        _write(BridgeScalar.keyframed(_withCurve(keys, span!, curve)));
    }
  }

  @override
  Widget build(BuildContext context) {
    // An expression drives the value: nothing here may write over it.
    if (_scalar is BridgeScalar_Expression) {
      return SizedBox(width: widget.axis.width, height: widget.rowHeight);
    }
    final t = ThemeScope.of(context).theme;
    final shown = _shown();
    final points = _points(shown);
    final (from, to) = _reach(shown);
    final held = _drag;
    final id = _target.id;
    // Pan in the warning tone, so the two lines on one lane never read as
    // each other. A lane hands its own: ink keyed, a hairline flat.
    final line = widget.line ?? (_pan ? t.warning : t.m.inkAt(0.6));
    return MouseRegion(
      cursor: SystemMouseCursors.resizeUpDown,
      // Only where the band itself answers (the painter's hitTest): the
      // region must not steal hover from the whole lane.
      opaque: false,
      hitTestBehavior: HitTestBehavior.deferToChild,
      onHover: (e) => _hover.value = (key: _keyNear(e.localPosition)),
      // A held drag keeps the line lit wherever the pointer wanders.
      onExit: (_) {
        if (_drag == null) _hover.value = null;
      },
      child: GestureDetector(
        key: ValueKey<String>(_pan ? 'tl-pan-band-$id' : 'tl-volume-band-$id'),
        behavior: HitTestBehavior.deferToChild,
        supportedDevices: dragDevices,
        onTapUp: (d) => _tap(d.localPosition),
        // Claimed here, so the lane's own right-click under the band only
        // hears presses away from the line.
        onSecondaryTapDown: (d) => _menu(d.localPosition, d.globalPosition),
        dragStartBehavior: DragStartBehavior.down,
        onPanStart: (d) => _startDrag(d.localPosition),
        onPanUpdate: (d) => _moveDrag(d.delta),
        onPanEnd: (_) => _commitDrag(),
        onPanCancel: _escape.revert,
        child: Listener(
          onPointerDown: (e) => claimed = e.pointer,
          child: SelectionPaint<int>(
            selected: {...widget.selected},
            builder: (motion) => CustomPaint(
              size: Size(widget.axis.width, widget.rowHeight),
              painter: VolumeBandPainter(axis:widget.axis, shapes:[for(final k in shown) keyShapeOf(k)],
                motion: motion,
                points: points,
                curve: _line(shown, points),
                from: from,
                to: to,
                line: _keys.isNotEmpty ? line : widget.flat ?? line,
                halo: t.surface0.withValues(alpha: 0.75),
                diamond: t.animated,
                chosen: t.textPrimary,
                selected: widget.selected,
                readout: held == null ? null : _readoutText(held.value),
                snapX:
                    held != null &&
                        held.index != null &&
                        _snappedTime != null &&
                        (_snappedTime! -
                                    laneKeyFrame(
                                      shown[held.index!],
                                      widget.fps,
                                    ) -
                                    widget.barShift)
                                .abs() <
                            1e-8
                    ? points[held.index!].dx
                    : null,
                readoutAt: held == null
                    ? null
                    : Offset(
                        held.index == null || _span
                            ? _grabX
                            : points[held.index!].dx,
                        _y(held.value),
                      ),
                readoutStyle: t.mono.copyWith(fontSize: 9, color: t.textMuted),
                keyed: _keys.isNotEmpty,
                hover: _hover,
                held: held != null,
                grabbable: !_target.locked,
              ),
            ),
          ),
        ),
      ),
    );
  }

  String _readoutText(double value) => _pan
      ? panLabel(value)
      : value <= volumeBandFloorDb
      ? l10n.volumeNegInf
      : '${fixedText(value, 1)} ${l10n.unitSymbolDb}';
}

BridgeKeyframe _key(
  BridgeKeyframe k, {
  double? value,
  BridgeRational? time,
  BridgeSideInterp? interpIn,
  BridgeSideInterp? interpOut,
}) => BridgeKeyframe(
  time: time ?? k.time,
  value: value ?? k.value,
  interpIn: interpIn ?? k.interpIn,
  interpOut: interpOut ?? k.interpOut,
);

// The fade curves on a plain value line, by Vegas's names. A side is flat
// (speed 0 at a third, the easy ease) or steep (reaching the far key's value
// at its control point), and the pair names the curve: Smooth flat both
// ends, Sharp steep both, Fast steep out of the first key, Slow steep into
// the second. A steep side's speed depends on the span, so [_reshaped] works
// it out again on every write.

const double _steepReach = 0.34;

bool _isSteep(BridgeSideInterp side) =>
    side is BridgeSideInterp_Bezier &&
    (side.field0.influence - _steepReach).abs() < 1e-3;

bool _isFlat(BridgeSideInterp side) =>
    side is BridgeSideInterp_Bezier &&
    side.field0.speed == 0 &&
    (side.field0.influence - 1 / 3).abs() < 1e-3;

SpeedCurve? _curveOf(List<BridgeKeyframe> keys, int span) {
  final out = keys[span].interpOut, into = keys[span + 1].interpIn;
  if (out is BridgeSideInterp_Hold) return SpeedCurve.hold;
  if (out is BridgeSideInterp_Linear && into is BridgeSideInterp_Linear) {
    return SpeedCurve.linear;
  }
  return switch ((
    _isSteep(out) || _isFlat(out) ? _isSteep(out) : null,
    _isSteep(into) || _isFlat(into) ? _isSteep(into) : null,
  )) {
    (false, false) => SpeedCurve.smooth,
    (true, true) => SpeedCurve.sharp,
    (true, false) => SpeedCurve.fast,
    (false, true) => SpeedCurve.slow,
    _ => null,
  };
}

List<BridgeKeyframe> _withCurve(
    List<BridgeKeyframe> keys, int span, SpeedCurve curve) {
  const linear = BridgeSideInterp.linear();
  const steep = BridgeSideInterp.bezier(
      BridgeBezierSide(speed: 0, influence: _steepReach));
  final (out, into) = switch (curve) {
    SpeedCurve.linear => (linear, linear),
    SpeedCurve.hold => (const BridgeSideInterp.hold(), linear),
    SpeedCurve.smooth => (easyEase, easyEase),
    SpeedCurve.sharp => (steep, steep),
    SpeedCurve.fast => (steep, easyEase),
    SpeedCurve.slow => (easyEase, steep),
  };
  return _reshaped([
    for (var i = 0; i < keys.length; i++)
      if (i == span)
        _key(keys[i], interpOut: out)
      else if (i == span + 1)
        _key(keys[i], interpIn: into)
      else
        keys[i],
  ]);
}

/// [keys] with every steep side's speed set from its span, so the side
/// reaches the far key's value at its control point.
List<BridgeKeyframe> _reshaped(List<BridgeKeyframe> keys) {
  BridgeSideInterp side(BridgeSideInterp s, int span) {
    if (!_isSteep(s) || span < 0 || span + 1 >= keys.length) return s;
    final dt = rationalSeconds(keys[span + 1].time) -
        rationalSeconds(keys[span].time);
    final chord = dt > 0 ? (keys[span + 1].value - keys[span].value) / dt : 0.0;
    return BridgeSideInterp.bezier(
        BridgeBezierSide(speed: chord / _steepReach, influence: _steepReach));
  }

  return [
    for (var i = 0; i < keys.length; i++)
      _key(keys[i],
          interpIn: side(keys[i].interpIn, i - 1),
          interpOut: side(keys[i].interpOut, i)),
  ];
}

/// The band's line, its diamonds, and the readout — and the hit test that
/// keeps the pointer's claim to the lane honest: only within reach of the
/// line or a diamond does the band answer at all.
class VolumeBandPainter extends CustomPainter {
  final TimelineAxis axis;
  final List<Offset> points;

  final List<Offset> curve;

  final double from;
  final double to;
  final Color line;
  final Color diamond;

  final List<(KeyShape, KeyShape)> shapes;
  final Set<int> selected;
  final Color? chosen;
  final String? readout;
  final TextStyle readoutStyle;

  final Offset? readoutAt;
  final double? snapX;

  /// A drag is held: the band answers everywhere until it lets go, so the
  /// line stays lit and the cursor stays put.
  final bool held;

  final bool grabbable;

  final Color? halo;

  final bool keyed;

  final ValueListenable<({int? key})?>? hover;

  final SelectionMotion<int> motion;

  VolumeBandPainter({required this.axis,
    required this.motion,
    required this.points,
    required this.curve,
    this.from = 0,
    this.to = double.infinity,
    required this.line,
    required this.diamond,
    required this.readout,
    required this.readoutStyle,
    required this.keyed,
    required this.shapes,
    this.selected = const {},
    this.chosen,
    this.halo,
    this.hover,
    this.readoutAt,
    this.snapX,
    this.held = false,
    this.grabbable = true,
  }) : super(repaint: Listenable.merge([motion, hover]));

  @override
  void paint(Canvas canvas, Size size) {
    if (points.isEmpty || curve.isEmpty) return;
    if (snapX case final x?) {
      canvas.drawLine(
        Offset(x, 0),
        Offset(x, size.height),
        Paint()..color = (chosen ?? line).withValues(alpha: 0.55),
      );
    }
    final over = hover?.value;
    final width = over != null ? 2.2 : 1.6;
    final stroke = Paint()
      ..color = line
      ..strokeWidth = width
      ..style = PaintingStyle.stroke;
    final path = Path()..moveTo(from, curve.first.dy);
    for (final p in curve) {
      path.lineTo(p.dx, p.dy);
    }
    path.lineTo(to.isFinite ? to : size.width, curve.last.dy);
    if (halo case final edge?) {
      canvas.drawPath(
        path,
        Paint()
          ..color = edge
          ..strokeWidth = width + 2
          ..style = PaintingStyle.stroke,
      );
    }
    canvas.drawPath(path, stroke);

    if (keyed) {
      final fill = Paint()..color = diamond;
      for (var i = 0; i < points.length; i++) {
        final p = points[i];
        final picked = selected.contains(i);
        final amount = motion.amount(i, picked);
        final r = over?.key == i ? 5.0 : 3.5 + 1.5 * amount;
        canvas.drawPath(
          keyMarkPath(shapes[i], p.dx, p.dy, r),
          fill..color = Color.lerp(diamond, chosen ?? diamond, amount)!,
        );
      }
    }

    if ((readout, readoutAt) case (final text?, final at?)) {
      final painter = TextPainter(
        text: TextSpan(text: text, style: readoutStyle),
        textDirection: TextDirection.ltr,
      )..layout();
      var x = at.dx + 8;
      if (x + painter.width > size.width) x = at.dx - 8 - painter.width;
      final above = at.dy - painter.height - 2;
      paintUpright(
          canvas, axis, painter, Offset(x, above >= 0 ? above : at.dy + 2));
    }
  }

  /// The band answers near its line or a diamond and nowhere else, so the
  /// marquee and the lane ground keep the rest of the row.
  @override
  bool? hitTest(Offset position) {
    if (!grabbable || points.isEmpty || curve.isEmpty) return false;
    if (held) return true;
    for (final p in points) {
      if ((p - position).distance <= 7) return true;
    }
    var previous = Offset(from, curve.first.dy);
    for (final p in [...curve, Offset(to, curve.last.dy)]) {
      final to = p.dx.isFinite ? p : Offset(position.dx + 1, p.dy);
      if (position.dx >= previous.dx - 4 && position.dx <= to.dx + 4) {
        final w = to.dx - previous.dx;
        final f = w <= 0 ? 0.0 : ((position.dx - previous.dx) / w).clamp(0.0, 1.0);
        final y = previous.dy + (to.dy - previous.dy) * f;
        if ((position.dy - y).abs() <= 5) return true;
      }
      previous = to;
    }
    return false;
  }

  @override
  bool shouldRepaint(VolumeBandPainter old) =>
      old.points != points ||
      old.curve != curve ||
      old.from != from ||
      old.to != to ||
      old.line != line ||
      old.halo != halo ||
      old.diamond != diamond ||
      old.chosen != chosen ||
      !listEquals(old.shapes, shapes) ||
      !setEquals(old.selected, selected) ||
      old.readout != readout ||
      old.readoutAt != readoutAt ||
      old.snapX != snapX ||
      old.held != held ||
      old.grabbable != grabbable ||
      old.keyed != keyed ||
      old.hover != hover;
}

BridgeKeyframe _flipped(BridgeKeyframe k, double value) {
  BridgeSideInterp side(BridgeSideInterp s) => switch (s) {
        BridgeSideInterp_Bezier(:final field0) => BridgeSideInterp.bezier(
            BridgeBezierSide(
                speed: -field0.speed, influence: field0.influence)),
        _ => s,
      };
  return _key(k,
      value: value, interpIn: side(k.interpIn), interpOut: side(k.interpOut));
}
