import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/groups.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeRational;
import 'package:lumit_flutter/src/rust/api/layer.dart' show LayerReference;
import 'package:uuid/uuid.dart';

extension FloorNear on double {
  int get floorNear => (this + 1e-4).floor();
}

typedef Showing = ({double from, double to});

typedef ShownSpan = ({
  double from,
  double to,
  bool backwards,
  bool atIn,
  bool atOut
});

typedef Stretch = ({double from, double to, double ownFrom, double ownTo});

class GroupClock {
  GroupClock(this.comp, this.own)
      : _before = _slope(comp, own, 0, 1),
        _after = _slope(comp, own, comp.length - 1, -1);

  GroupClock.of(BridgeGroupClock read) : this(read.compFrames, read.ownFrames);

  final List<double> comp;
  final List<double> own;
  final double _before;
  final double _after;
  final Map<double, List<Showing>> _found = {};

  static const double _still = 1e-6;

  static double _slope(List<double> comp, List<double> own, int at, int step) {
    for (var i = at; i + step >= 0 && i + step < comp.length; i += step) {
      final run = comp[i + step] - comp[i];
      if (run == 0) continue;
      final slope = (own[i + step] - own[i]) / run;
      return slope.abs() < _still ? 1 : slope;
    }
    return 1;
  }

  double ownAt(double frame) {
    if (comp.isEmpty) return frame;
    if (frame <= comp.first) return own.first + (frame - comp.first) * _before;
    if (frame >= comp.last) return own.last + (frame - comp.last) * _after;
    var low = 0;
    var high = comp.length - 1;
    while (high - low > 1) {
      final middle = (low + high) >> 1;
      if (comp[middle] <= frame) {
        low = middle;
      } else {
        high = middle;
      }
    }
    final run = comp[high] - comp[low];
    if (run <= 0) return own[high];
    return own[low] + (own[high] - own[low]) * ((frame - comp[low]) / run);
  }

  (double, double) ownWindow(double from, double to) {
    var (low, high) = (ownAt(from), ownAt(to));
    if (low > high) (low, high) = (high, low);
    for (var i = 0; i < comp.length; i++) {
      if (comp[i] <= from || comp[i] >= to) continue;
      if (own[i] < low) low = own[i];
      if (own[i] > high) high = own[i];
    }
    return (low, high);
  }

  late final List<Stretch> stretches = [
    (
      from: double.negativeInfinity,
      to: comp.first,
      ownFrom: _before > 0 ? double.negativeInfinity : double.infinity,
      ownTo: own.first,
    ),
    for (var i = 1; i < comp.length; i++)
      if (comp[i] > comp[i - 1])
        (
          from: comp[i - 1],
          to: comp[i],
          ownFrom: own[i - 1],
          ownTo: own[i],
        ),
    (
      from: comp.last,
      to: double.infinity,
      ownFrom: own.last,
      ownTo: _after > 0 ? double.infinity : double.negativeInfinity,
    ),
  ];

  double _compIn(Stretch s, double at) {
    if (s.from.isInfinite) return s.to + (at - s.ownTo) / _before;
    if (s.to.isInfinite) return s.from + (at - s.ownFrom) / _after;
    return s.from + (s.to - s.from) * ((at - s.ownFrom) / (s.ownTo - s.ownFrom));
  }

  List<Showing> showings(double at) {
    if (_found.length > 8192) _found.clear();
    return _found[at] ??= _search(at);
  }

  List<Showing> _search(double at) {
    final out = <Showing>[];
    void add(double from, double to) {
      (from, to) = (_whole(from), _whole(to));
      if (out.isNotEmpty && from - out.last.to < 1e-3) {
        out.last = (from: out.last.from, to: to > out.last.to ? to : out.last.to);
      } else {
        out.add((from: from, to: to));
      }
    }

    for (final s in stretches) {
      if ((s.ownTo - s.ownFrom).abs() < _still) {
        if ((at - s.ownFrom).abs() < 1e-3) add(s.from, s.to);
        continue;
      }
      final (low, high) =
          s.ownFrom < s.ownTo ? (s.ownFrom, s.ownTo) : (s.ownTo, s.ownFrom);
      if (at < low - _still || at > high + _still) continue;
      final off = 6e-4 * (s.to - s.from) / (s.ownTo - s.ownFrom).abs();
      final c = _whole(_compIn(s, at), off.isNaN ? 0 : off);
      add(c, c);
    }
    return [
      for (final s in out)
        if (s.to > comp.first - 1e-3 && s.from < comp.last + 1e-3) s,
    ];
  }

  static double _whole(double frame, [double off = 0]) {
    if (frame.isInfinite) return frame;
    final whole = frame.roundToDouble();
    return (frame - whole).abs() < off.clamp(1e-3, 0.45) ? whole : frame;
  }

  bool shows(double at) => showings(at).isNotEmpty;

  double compAt(double at, {double? near}) {
    final all = showings(at);
    if (all.isEmpty) return _edge(at);
    if (near != null) {
      double off(Showing s) =>
          near < s.from ? s.from - near : (near > s.to ? near - s.to : 0);
      final best = all.reduce((a, b) => off(b) < off(a) ? b : a);
      return near.clamp(best.from, best.to).toDouble();
    }
    return all.first.from.clamp(comp.first, double.infinity).toDouble();
  }

  double _edge(double at) {
    var best = 0;
    for (var i = 1; i < own.length; i++) {
      if ((own[i] - at).abs() < (own[best] - at).abs() - _still) best = i;
    }
    return _whole(comp[best]);
  }

  List<ShownSpan> spans(double inFrame, double outFrame) {
    final out = <ShownSpan>[];
    for (final s in stretches) {
      final held = (s.ownTo - s.ownFrom).abs() < _still;
      if (held) {
        if (s.ownFrom < inFrame - _still || s.ownFrom >= outFrame - _still) {
          continue;
        }
        final last = out.lastOrNull;
        if (last != null && (last.to - s.from).abs() < _still) {
          out.last = (
            from: last.from,
            to: s.to,
            backwards: last.backwards,
            atIn: last.atIn,
            atOut: false
          );
        } else {
          out.add((
            from: s.from,
            to: s.to,
            backwards: false,
            atIn: false,
            atOut: false
          ));
        }
        continue;
      }
      final backwards = s.ownFrom > s.ownTo;
      final (low, high) =
          backwards ? (s.ownTo, s.ownFrom) : (s.ownFrom, s.ownTo);
      final (a, b) =
          (low > inFrame ? low : inFrame, high < outFrame ? high : outFrame);
      if (b - a <= _still) continue;
      final (ca, cb) = (_compIn(s, a), _compIn(s, b));
      final (from, to) = backwards ? (cb, ca) : (ca, cb);
      final (atIn, atOut) = (a >= inFrame - _still && inFrame >= low,
          b <= outFrame + _still && outFrame <= high);
      final last = out.lastOrNull;
      if (last != null &&
          (last.to - from).abs() < _still &&
          last.backwards == backwards &&
          !(backwards ? last.atIn : last.atOut)) {
        out.last = (
          from: last.from,
          to: to,
          backwards: backwards,
          atIn: last.atIn || atIn,
          atOut: last.atOut || atOut
        );
      } else {
        out.add((
          from: from,
          to: to,
          backwards: backwards,
          atIn: atIn,
          atOut: atOut
        ));
      }
    }
    return [
      for (final s in out)
        (
          from: _whole(s.from),
          to: _whole(s.to),
          backwards: s.backwards,
          atIn: s.atIn,
          atOut: s.atOut
        ),
    ];
  }

  late final List<ShownSpan> runs =
      _inComp(spans(double.negativeInfinity, double.infinity));

  List<ShownSpan> _inComp(List<ShownSpan> all) => [
        for (final s in all)
          if (s.to > comp.first + _still && s.from < comp.last - _still) s,
      ];

  double compWithin(double at, ShownSpan run) {
    Stretch? first;
    Stretch? last;
    for (final s in stretches) {
      if (s.to <= run.from ||
          s.from >= run.to ||
          (s.ownTo - s.ownFrom).abs() < _still) {
        continue;
      }
      first ??= s;
      last = s;
      final (low, high) =
          s.ownFrom < s.ownTo ? (s.ownFrom, s.ownTo) : (s.ownTo, s.ownFrom);
      if (at >= low && at <= high) {
        return _whole(_compIn(s, at).clamp(run.from, run.to));
      }
    }
    if (first == null || last == null) return run.from;
    return (at < first.ownFrom) != run.backwards ? run.from : run.to;
  }

  List<ShownSpan> spansOrEdge(double inFrame, double outFrame) {
    final all = _inComp(spans(inFrame, outFrame));
    if (all.isNotEmpty) return all;
    final edge = compAt(inFrame);
    return [
      (from: edge, to: edge, backwards: false, atIn: false, atOut: false),
    ];
  }

  @override
  bool operator ==(Object other) =>
      other is GroupClock &&
      listEquals(other.comp, comp) &&
      listEquals(other.own, own);

  @override
  int get hashCode => Object.hash(comp.length, comp.lastOrNull, own.lastOrNull);
}

final _clocks = <CompositionReference,
    ({Map<UuidValue, GroupClock> layers, Map<UuidValue, GroupClock> groups})>{};

final _moments = <CompositionReference, Map<int, List<BridgeShownFrames>>>{};

final _seconds = <CompositionReference, BridgeRational>{};

ValueListenable<int>? clockPlayhead;

void clearGroupClocks() {
  _seconds.clear();
  _clocks.clear();
  _moments.clear();
}

CompositionReference compOfLayer(LayerReference layer) => CompositionReference(
    internalproject: layer.internalprojectId, internalid: layer.internalcompId);

({Map<UuidValue, GroupClock> layers, Map<UuidValue, GroupClock> groups})
    _clocksOf(CompositionReference comp) {
  final held = _clocks[comp];
  if (held != null) return held;
  final layers = <UuidValue, GroupClock>{};
  final groups = <UuidValue, GroupClock>{};
  try {
    for (final read in comp.groupClocks()) {
      final clock = GroupClock.of(read);
      for (final id in read.layers) {
        layers[id] = clock;
      }
      for (final id in read.groups) {
        groups[id] = clock;
      }
    }
  } catch (_) {
    return (layers: layers, groups: groups);
  }
  return _clocks[comp] = (layers: layers, groups: groups);
}

GroupClock? clockOf(LayerReference layer) =>
    _clocksOf(compOfLayer(layer)).layers[layer.internallayerId];

GroupClock? clockOfGroup(CompositionReference comp, UuidValue group) =>
    _clocksOf(flatComp(comp)).groups[group];

bool anyClocks(CompositionReference comp) =>
    _clocksOf(flatComp(comp)).layers.isNotEmpty;

const int _pageBits = 9;

BridgeRational? momentOf(LayerReference layer, int frame) {
  final comp = compOfLayer(layer);
  final page = frame >> _pageBits;
  final List<BridgeShownFrames> read;
  try {
    read = (_moments[comp] ??= {})[page] ??=
        comp.shownFrames(first: page << _pageBits, count: 1 << _pageBits);
  } catch (_) {
    return null;
  }
  for (final group in read) {
    if (!group.layers.contains(layer.internallayerId)) continue;
    final i = frame - (page << _pageBits);
    return i < group.times.length ? group.times[i] : null;
  }
  return null;
}

class ClockedComp extends CompositionReference {
  ClockedComp(CompositionReference comp, this.clock, this.layer)
      : super(
            internalproject: comp.internalproject, internalid: comp.internalid);

  final GroupClock clock;
  final LayerReference? layer;

  CompositionReference get flat => CompositionReference(
      internalproject: internalproject, internalid: internalid);

  @override
  BridgeRational timeOfFrame({required int frame}) {
    final layer = this.layer;
    return (layer == null ? null : momentOf(layer, frame)) ??
        timeOfOwn(clock.ownAt(frame.toDouble()));
  }

  BridgeRational timeOfSubframe(double frame) {
    final whole = frame.round();
    return (frame - whole).abs() < 1e-6
        ? timeOfFrame(frame: whole)
        : timeOfOwn(clock.ownAt(frame));
  }

  late final (int, int) _rate = () {
    final at = _seconds[flat] ??= flat.timeOfFrame(frame: 1);
    return (at.den, at.num);
  }();

  double slopeAt(double frame) {
    final slope = clock.ownAt(frame + 0.5) - clock.ownAt(frame - 0.5);
    return slope.abs() < 1e-6 ? 1 : slope;
  }

  double get _perSecond => _rate.$1 / _rate.$2;

  BridgeRational timeOfOwn(double own) => BridgeRational(
      num: (own * 1000000).round() * _rate.$2, den: 1000000 * _rate.$1);

  @override
  List<BridgeRational> timesOfFrames({required int first, required int count}) =>
      [for (var i = 0; i < count; i++) timeOfFrame(frame: first + i)];

  @override
  int frameAtTime({required BridgeRational time}) {
    final own = _ownOf(time);
    return clock.shows(own)
        ? clock.compAt(own, near: clockPlayhead?.value.toDouble()).floorNear
        : -1;
  }

  double _ownOf(BridgeRational time) => time.num / time.den * _perSecond;

  Iterable<int> framesShowing(BridgeRational time, {int? besides}) => clock
      .showings(_ownOf(time))
      .where((s) =>
          besides == null || besides < s.from - 1e-3 || besides > s.to + 1e-3)
      .map((s) => s.from.floorNear);

  @override
  bool operator ==(Object other) =>
      other is ClockedComp &&
      other.internalproject == internalproject &&
      other.internalid == internalid &&
      other.clock == clock;

  @override
  int get hashCode => Object.hash(internalproject, internalid, clock);
}

CompositionReference flatComp(CompositionReference comp) =>
    comp is ClockedComp ? comp.flat : comp;

CompositionReference onClock(CompositionReference comp, LayerReference? layer) {
  final clock = layer == null ? null : clockOf(layer);
  return clock == null ? flatComp(comp) : ClockedComp(comp, clock, layer);
}

CompositionReference onGroupClock(CompositionReference comp, UuidValue group) {
  final clock = clockOfGroup(comp, group);
  return clock == null ? flatComp(comp) : ClockedComp(comp, clock, null);
}

GroupClock? clockIn(CompositionReference? comp) =>
    comp is ClockedComp ? comp.clock : null;

class KeyPlace {
  const KeyPlace(this.index, this.frame, this.until,
      {required this.shown, this.nth = 0});

  const KeyPlace.at(this.index, this.frame)
      : until = frame,
        shown = true,
        nth = 0;

  final int index;
  final double frame;
  final double until;
  final bool shown;
  final int nth;

  String get name => nth == 0 ? '$index' : '$index@$nth';
}

List<KeyPlace> keyPlacesOf(int index, GroupClock clock, double own) {
  final all = clock.showings(own);
  if (all.isEmpty) {
    final edge = clock.compAt(own);
    return [KeyPlace(index, edge, edge, shown: false)];
  }
  return [
    for (final (nth, s) in all.indexed)
      KeyPlace(index, s.from, s.to, shown: true, nth: nth),
  ];
}

int compFrameOf(LayerReference layer, num own, {num? near}) =>
    clockOf(layer)
        ?.compAt(own.toDouble(), near: near?.toDouble())
        .floorNear ??
    own.toInt();

double ownFrameOf(LayerReference layer, num frame) =>
    clockOf(layer)?.ownAt(frame.toDouble()) ?? frame.toDouble();

(double, double) ownWindowOf(LayerReference layer, double from, double to) =>
    clockOf(layer)?.ownWindow(from, to) ?? (from, to);

(double, double) ownSpan(BridgeLayerEntry entry, double fps) {
  final span = entry.info.span;
  double on(BridgeRational at) => at.num / at.den * fps;
  return (on(span.inPoint), on(span.outPoint));
}

List<ShownSpan> shownSpans(BridgeLayerEntry entry, double fps) {
  final info = entry.info;
  final clock = clockOf(entry.layer);
  if (clock == null) {
    return [
      (
        from: info.inFrame.toDouble(),
        to: info.outFrame.toDouble(),
        backwards: false,
        atIn: true,
        atOut: true
      ),
    ];
  }
  final (a, b) = ownSpan(entry, fps);
  return clock.spansOrEdge(a, b);
}

(double, double) shownEnds(BridgeLayerEntry entry, double fps) {
  final all = shownSpans(entry, fps);
  return (all.first.from, all.last.to);
}

double ownShiftOf(BridgeLayerEntry entry, double fps, num shift, {double? from}) {
  final clock = clockOf(entry.layer);
  if (clock == null) return shift.toDouble();
  if (shift == 0) return 0;
  final at = from ?? shownSpans(entry, fps).first.from;
  return clock.ownAt(at + shift) - clock.ownAt(at);
}

BridgeRational timeLess(BridgeRational a, BridgeRational b) {
  final shared = a.den.gcd(b.den);
  final (ofA, ofB) = (b.den ~/ shared, a.den ~/ shared);
  return BridgeRational(num: a.num * ofA - b.num * ofB, den: a.den * ofA);
}

BridgeRational travelOf(
    CompositionReference comp, BridgeLayerEntry entry, double fps, num shift,
    {ShownSpan? held}) {
  final on = onClock(comp, entry.layer);
  if (on is! ClockedComp) {
    return timeLess(comp.timeOfFrame(frame: shift.round()),
        comp.timeOfFrame(frame: 0));
  }
  final piece = held ?? shownSpans(entry, fps).first;
  return timeLess(
      on.timeOfSubframe(piece.from + shift),
      piece.atIn && !piece.backwards
          ? entry.info.span.inPoint
          : on.timeOfSubframe(piece.from));
}

void slideShown(CompositionReference comp, List<BridgeLayerEntry> entries,
    double fps, int delta,
    {int nudgeTicks = 0, Map<UuidValue, ShownSpan> held = const {}}) {
  final ids = [for (final e in entries) e.layer.internallayerId];
  if (entries.every((e) => clockOf(e.layer) == null)) {
    comp.slideLayers(layerIds: ids, delta: delta, nudgeTicks: nudgeTicks);
    return;
  }
  comp.fanLayers(layerIds: ids, travels: [
    for (final e in entries)
      travelOf(comp, e, fps, delta, held: held[e.layer.internallayerId]),
  ]);
}

double slopeOn(CompositionReference? on, double frame) =>
    on is ClockedComp ? on.slopeAt(frame) : 1;

BridgeRational timeOfFrameOn(CompositionReference on, double frame) =>
    on is ClockedComp
        ? on.timeOfSubframe(frame)
        : on.timeOfFrame(frame: frame.round());
