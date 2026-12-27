import 'dart:math' as math;

import 'package:flutter/foundation.dart' show listEquals, mergeSort;
import 'package:flutter/services.dart' show Clipboard, ClipboardData;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart' show BridgeGradientStop;

import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import 'layer_fold_frb.dart' show stillColour;

const int maxGradientStops = 16;

const int _mostPicked = 8;

const int oklabMixing = 0;
const int oklchMixing = 1;
const int rgbMixing = 2;
const int displayMixing = 3;

typedef KeyWriter = BridgeScalar Function(BridgeScalar was, double to);

BridgeScalar mirroredScalar(BridgeScalar at) {
  BridgeSideInterp turned(BridgeSideInterp side) => switch (side) {
        BridgeSideInterp_Bezier(:final field0) => BridgeSideInterp.bezier(
            BridgeBezierSide(
                speed: -field0.speed, influence: field0.influence)),
        BridgeSideInterp_Auto(:final field0) => BridgeSideInterp.auto(
            BridgeAutoSide(
                clamped: field0.clamped,
                speed: -field0.speed,
                influence: field0.influence)),
        _ => side,
      };
  return switch (at) {
    BridgeScalar_Static(:final field0) => BridgeScalar.static_(100 - field0),
    BridgeScalar_Keyframed(:final field0) => BridgeScalar.keyframed([
        for (final k in field0)
          BridgeKeyframe(
              time: k.time,
              value: 100 - k.value,
              interpIn: turned(k.interpIn),
              interpOut: turned(k.interpOut)),
      ]),
    _ => at,
  };
}

List<BridgeScalar> scalarsOf(BridgeGradientStop s) =>
    [s.position, s.colour.r, s.colour.g, s.colour.b, s.opacity];

class RampStop {
  final double position;
  final BridgeColourRgba colour;
  final double opacity;
  final double midpoint;
  final BridgeGradientStop? stored;
  final RampStop? was;

  const RampStop({
    required this.position,
    required this.colour,
    this.opacity = 100,
    this.midpoint = 50,
    this.stored,
    this.was,
  });

  RampStop copyWith({
    double? position,
    BridgeColourRgba? colour,
    double? opacity,
    double? midpoint,
  }) =>
      RampStop(
        position: position ?? this.position,
        colour: colour ?? this.colour,
        opacity: opacity ?? this.opacity,
        midpoint: midpoint ?? this.midpoint,
        stored: stored,
        was: was,
      );

  bool get driven => stored?.position is BridgeScalar_Expression;

  RampStop movedTo(double at) => driven ? this : copyWith(position: at);

  RampStop get held => RampStop(
        position: position,
        colour: colour,
        opacity: opacity,
        midpoint: midpoint,
        stored: stored,
        was: this,
      );

  RampStop get fresh => RampStop(
        position: position,
        colour: colour,
        opacity: opacity,
        midpoint: midpoint,
      );

  RampStop reading(RampStop other) => copyWith(
        position: other.position,
        colour: other.colour,
        opacity: other.opacity,
        midpoint: other.midpoint,
      );

  RampStop get mirrored => RampStop(
        position: 100 - position,
        colour: colour,
        opacity: opacity,
        midpoint: midpoint,
        stored: switch (stored) {
          final s? => BridgeGradientStop(
              position: mirroredScalar(s.position),
              colour: s.colour,
              opacity: s.opacity,
              midpoint: s.midpoint),
          null => null,
        },
        was: was?.mirrored,
      );

  BridgeGradientStop written(KeyWriter key) {
    final held = stored, from = was ?? this;
    if (held == null) {
      return BridgeGradientStop(
        position: BridgeScalar.static_(position),
        colour: stillColour(colour),
        opacity: BridgeScalar.static_(opacity),
        midpoint: midpoint,
      );
    }
    BridgeScalar at(BridgeScalar scalar, double was, double to,
            [double within = 0.05]) =>
        switch (scalar) {
          BridgeScalar_Static() => BridgeScalar.static_(to),
          BridgeScalar_Keyframed() when (was - to).abs() >= within =>
            key(scalar, to),
          _ => scalar,
        };
    return BridgeGradientStop(
      position: at(held.position, from.position, position),
      colour: BridgeColour(
        r: at(held.colour.r, from.colour.r, colour.r, 1e-4),
        g: at(held.colour.g, from.colour.g, colour.g, 1e-4),
        b: at(held.colour.b, from.colour.b, colour.b, 1e-4),
        a: held.colour.a,
      ),
      opacity: at(held.opacity, from.opacity, opacity),
      midpoint: midpoint,
    );
  }

  double get place => position.isFinite ? position.clamp(0.0, 100.0) : 0;

  double get alpha =>
      colour.a.clamp(0.0, 1.0) * opacity.clamp(0.0, 100.0) / 100;

  Color get solid =>
      PickedColour(colour.r, colour.g, colour.b).onScreen.clipped;

  Color get shown => solid.withValues(alpha: alpha);
}

double towardNext(double u, double midpoint) {
  final mid = midpoint.isFinite ? midpoint.clamp(0.0, 100.0) / 100 : 0.5;
  if (mid == 0.5 || u <= 0 || u >= 1) return u;
  if (mid == 0) return 1;
  if (mid == 1) return 0;
  return u / ((1 / (1 - mid) - 2) * (1 - u) + 1);
}

typedef Triple = (double, double, double);

Triple oklabOf(Triple linear) {
  final (r, g, b) = linear;
  double root(double v) =>
      v < 0 ? -math.pow(-v, 1 / 3).toDouble() : math.pow(v, 1 / 3).toDouble();
  final l = root(0.41222146 * r + 0.53633254 * g + 0.051445995 * b);
  final m = root(0.2119035 * r + 0.6806995 * g + 0.10739696 * b);
  final s = root(0.08830246 * r + 0.28171885 * g + 0.6299787 * b);
  return (
    0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
    1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
    0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
  );
}

Triple linearOfOklab(Triple lab) {
  final (l, a, b) = lab;
  double cube(double v) => v * v * v;
  final l_ = cube(l + 0.39633778 * a + 0.21580376 * b);
  final m_ = cube(l - 0.105561346 * a - 0.06385417 * b);
  final s_ = cube(l - 0.08948418 * a - 1.2914855 * b);
  return (
    4.0767417 * l_ - 3.3077116 * m_ + 0.23096994 * s_,
    -1.268438 * l_ + 2.6097574 * m_ - 0.34131938 * s_,
    -0.0041960863 * l_ - 0.7034186 * m_ + 1.7076147 * s_,
  );
}

Triple mixedColour(Triple from, Triple to, double k, int mixing) {
  double lerp(double a, double b) => a + (b - a) * k;
  Triple each(Triple a, Triple b) =>
      (lerp(a.$1, b.$1), lerp(a.$2, b.$2), lerp(a.$3, b.$3));
  Triple through(Triple c, double Function(double) f) =>
      (f(c.$1), f(c.$2), f(c.$3));
  if (mixing == displayMixing) {
    double shown(double v) => screenOf(v.clamp(0.0, 1.0));
    return through(each(through(from, shown), through(to, shown)), linearOf);
  }
  if (mixing == rgbMixing) return each(from, to);
  if (k <= 0) return from;
  if (k >= 1) return to;
  final a = oklabOf(from), b = oklabOf(to);
  if (mixing == oklabMixing) return linearOfOklab(each(a, b));
  double chroma(Triple c) => math.sqrt(c.$2 * c.$2 + c.$3 * c.$3);
  final (ca, cb) = (chroma(a), chroma(b));
  var ha = math.atan2(a.$3, a.$2), hb = math.atan2(b.$3, b.$2);
  if (ca < 1e-4) ha = hb;
  if (cb < 1e-4) hb = ha;
  final turn = (hb - ha + math.pi) % (2 * math.pi) - math.pi;
  final (c, h) = (lerp(ca, cb), ha + turn * k);
  return linearOfOklab((lerp(a.$1, b.$1), c * math.cos(h), c * math.sin(h)));
}

RampStop _between(RampStop a, RampStop b, double k, int mixing) {
  final (r, g, bl) = mixedColour((a.colour.r, a.colour.g, a.colour.b),
      (b.colour.r, b.colour.g, b.colour.b), k, mixing);
  return RampStop(
    position: a.place + (b.place - a.place) * k,
    colour: BridgeColourRgba(r: r, g: g, b: bl, a: 1),
    opacity: (a.alpha + (b.alpha - a.alpha) * k) * 100,
  );
}

class GradientRamp {
  final RampStop start;
  final RampStop end;
  final List<RampStop> between;
  final int choice;
  final int project;
  final bool display;

  const GradientRamp({
    required this.start,
    required this.end,
    this.between = const [],
    this.choice = 0,
    this.project = oklabMixing,
    this.display = false,
  });

  GradientRamp copyWith({
    RampStop? start,
    RampStop? end,
    List<RampStop>? between,
    int? choice,
  }) =>
      GradientRamp(
        start: start ?? this.start,
        end: end ?? this.end,
        between: between ?? this.between,
        choice: choice ?? this.choice,
        project: project,
        display: display,
      );

  int get mixing {
    final own = choice == 0 ? project : choice - 1;
    return own == rgbMixing && display ? displayMixing : own;
  }

  List<RampStop> get stops => [start, end, ...between];

  bool storedAs(GradientRamp other) =>
      choice == other.choice &&
      listEquals([for (final s in stops) s.stored],
          [for (final s in other.stops) s.stored]);

  GradientRamp withStops(List<RampStop> stops) => copyWith(
      start: stops[0], end: stops[1], between: [...stops.skip(2)]);

  GradientRamp withStop(int index, RampStop stop) =>
      withStops(stops..[index] = stop);

  List<int> get order {
    final all = stops;
    final inner = [for (var i = 2; i < all.length; i++) i];
    mergeSort(inner,
        compare: (a, b) => all[a].position.compareTo(all[b].position));
    final order = [0, ...inner, 1];
    mergeSort(order, compare: (a, b) => all[a].place.compareTo(all[b].place));
    return order;
  }

  List<RampStop> get ordered {
    final all = stops;
    return [for (final i in order) all[i]];
  }

  bool get full => between.length >= maxGradientStops;

  GradientRamp get held => withStops([for (final s in stops) s.held]);

  GradientRamp added(RampStop stop) => copyWith(between: [...between, stop]);

  RampStop at(double position) {
    final all = ordered;
    final i = all.lastIndexWhere((s) => s.place <= position);
    if (i < 0 || i == all.length - 1) {
      return all[math.max(i, 0)].fresh.copyWith(position: position);
    }
    final a = all[i], b = all[i + 1];
    final u = (position - a.place) / (b.place - a.place);
    return _between(a, b, towardNext(u, a.midpoint), mixing)
        .copyWith(position: position);
  }

  GradientRamp split(double position) {
    final order = this.order, all = stops, stop = at(position);
    final k = order.lastIndexWhere((i) => all[i].place <= position);
    if (k < 0 || k == order.length - 1) return added(stop);
    final from = all[order[k]], to = all[order[k + 1]];
    final mid = from.midpoint;
    if (mid <= 0 || mid >= 100) return added(stop.copyWith(midpoint: mid));
    final u = (position - from.place) / (to.place - from.place);
    final v = towardNext(u, mid);
    double reach(double v) => towardNext(v, 100 - mid);
    all[order[k]] = from.copyWith(
        midpoint: u <= 0 ? mid : reach(v / 2) / u * 100);
    return withStops([
      ...all,
      stop.copyWith(midpoint: (reach((1 + v) / 2) - u) / (1 - u) * 100),
    ]);
  }

  GradientRamp? removed(int index) {
    if (index >= 2) return withStops(stops..removeAt(index));
    if (between.isEmpty) return null;
    final order = this.order, here = order.indexOf(index);
    int away(int i) => (order.indexOf(i) - here).abs();
    final next = order
        .where((i) => i >= 2)
        .reduce((a, b) => away(b) < away(a) ? b : a);
    final all = stops;
    all[index] = all[next];
    return withStops(all..removeAt(next));
  }

  GradientRamp get reversed {
    final all = stops, order = this.order;
    final turned = [...all];
    for (final (k, i) in order.indexed) {
      turned[i] = all[i].mirrored.copyWith(
        midpoint: k == 0 ? 50 : 100 - all[order[k - 1]].midpoint,
      );
    }
    return copyWith(
        start: turned[1], end: turned[0], between: turned.sublist(2));
  }

  GradientRamp get spacedEvenly {
    final all = stops;
    final inner = order.where((i) => i >= 2).toList();
    final from = math.min(start.position, end.position);
    final to = math.max(start.position, end.position);
    for (final (k, i) in inner.indexed) {
      all[i] = all[i].copyWith(
          position: from + (k + 1) / (inner.length + 1) * (to - from));
    }
    return withStops(all);
  }

  GradientRamp taking(GradientRamp other) => copyWith(
        start: start.reading(other.start),
        end: end.reading(other.end),
        between: [for (final s in other.between) s.fresh],
        choice: other.choice,
      );

  List<(double, Color)> get drawn {
    final all = ordered, mixing = this.mixing;
    final out = [(all.first.place, all.first.shown)];
    for (var i = 0; i + 1 < all.length; i++) {
      final a = all[i], b = all[i + 1];
      if (a.midpoint >= 100) out.add((b.place, a.shown));
      if (a.midpoint <= 0) out.add((a.place, b.shown));
      if (a.midpoint > 0 && a.midpoint < 100 && b.place > a.place) {
        const steps = 24;
        final places = [
          for (var k = 1; k < steps; k++) ...[
            k / steps,
            if (a.midpoint != 50) towardNext(k / steps, 100 - a.midpoint),
          ],
        ]..sort();
        for (final u in places) {
          out.add((
            a.place + (b.place - a.place) * u,
            _between(a, b, towardNext(u, a.midpoint), mixing).shown,
          ));
        }
      }
      out.add((b.place, b.shown));
    }
    return out;
  }

  Map<String, dynamic> toJson() => {
        'mixing': choice,
        'stops': [
          for (final s in [start, ...between, end])
            [
              s.position,
              s.colour.r,
              s.colour.g,
              s.colour.b,
              s.colour.a,
              s.opacity,
              s.midpoint,
            ],
        ],
      };

  static GradientRamp? fromJson(Object? json) {
    if (json case {'stops': final List<dynamic> rows}) {
      final stops = <RampStop>[];
      for (final row in rows) {
        if (row
            case [
              final num at,
              final num r,
              final num g,
              final num b,
              final num a,
              final num opacity,
              final num midpoint,
            ] when row.every((v) => (v as num).isFinite)) {
          stops.add(RampStop(
            position: at.toDouble().clamp(0.0, 100.0),
            colour: BridgeColourRgba(
                r: r.toDouble(),
                g: g.toDouble(),
                b: b.toDouble(),
                a: a.toDouble()),
            opacity: opacity.toDouble().clamp(0.0, 100.0),
            midpoint: midpoint.toDouble().clamp(0.0, 100.0),
          ));
        }
      }
      final mixing = json['mixing'];
      return _fromStops(stops, mixing is int ? mixing.clamp(0, 3) : 0);
    }
    return null;
  }

  GradientRamp following(List<Color> line) {
    double place(int i) => i / (line.length - 1) * 100;
    final seen = [
      for (final c in line)
        switch (PickedColour.of(c).inLinear) {
          final p => (p.r, p.g, p.b),
        },
    ];
    final labs = [for (final c in seen) oklabOf(c)];
    RampStop stop(int i) => RampStop(
          position: place(i),
          colour: BridgeColourRgba(
              r: seen[i].$1, g: seen[i].$2, b: seen[i].$3, a: 1),
        );
    final marks = [0, line.length - 1];
    while (true) {
      final ramp = GradientRamp(
        start: stop(marks.first),
        end: stop(marks.last),
        between: [
          for (final i in marks.sublist(1, marks.length - 1)) stop(i),
        ],
        choice: choice,
        project: project,
        display: display,
      );
      if (marks.length == _mostPicked) return taking(ramp);
      var far = 0.03, next = -1;
      for (final (i, lab) in labs.indexed) {
        final c = ramp.at(place(i)).colour;
        final (l, a, b) = oklabOf((c.r, c.g, c.b));
        final off = math.sqrt(math.pow(l - lab.$1, 2) +
            math.pow(a - lab.$2, 2) +
            math.pow(b - lab.$3, 2));
        if (off <= far || marks.contains(i)) continue;
        far = off;
        next = i;
      }
      if (next < 0) return taking(ramp);
      marks
        ..add(next)
        ..sort();
    }
  }

  static GradientRamp? _fromStops(List<RampStop> stops, int choice) =>
      stops.length < 2
          ? null
          : GradientRamp(
              start: stops.first,
              end: stops.last,
              between: [
                ...stops
                    .sublist(1, stops.length - 1)
                    .take(maxGradientStops),
              ],
              choice: choice,
            );

  String get css {
    final all = ordered;
    String per(double v) {
      final text = v.toStringAsFixed(2);
      return '${text.replaceFirst(RegExp(r'\.?0+$'), '')}%';
    }

    return 'linear-gradient(${[
      switch (mixing) {
        oklabMixing => '90deg in oklab',
        oklchMixing => '90deg in oklch',
        rgbMixing => '90deg in srgb-linear',
        _ => '90deg',
      },
      for (final (i, s) in all.indexed) ...[
        '#${formatHex(s.solid)}'
            '${s.alpha < 1 ? _byte(s.alpha) : ''} ${per(s.place)}',
        if (i + 1 < all.length && s.midpoint != 50)
          per(s.place + (all[i + 1].place - s.place) * s.midpoint / 100),
      ],
    ].join(', ')})';
  }

  static GradientRamp? fromText(String text, {int choice = 0}) {
    if (text.length > 4096) return null;
    final open =
        RegExp(r'(?:linear|radial|conic)-gradient\(', caseSensitive: false)
            .firstMatch(text);
    final parts = open == null
        ? text.trim().split(RegExp(r'[\s,;]+'))
        : _arguments(text.substring(open.end).toLowerCase());
    final marks = <({List<double>? colour, double? at})>[];
    for (final (i, part) in parts.indexed) {
      final item = _item.firstMatch(part.trim());
      final word = item?.group(1);
      final colour = word == null || word.isEmpty ? null : _cssColour(word);
      final places = [
        for (final m in RegExp(r'(-?[\d.]+)%').allMatches(item?.group(2) ?? ''))
          double.tryParse(m.group(1)!)?.clamp(0.0, 100.0),
      ];
      if (item == null || colour == null && (word != null || places.isEmpty)) {
        if (open == null || i > 0 || !_prelude.hasMatch(part.trim())) {
          return null;
        }
        choice = switch (RegExp(r'\bin ([a-z-]+)').firstMatch(part)?.group(1)) {
          'oklab' => oklabMixing + 1,
          'oklch' => oklchMixing + 1,
          'srgb-linear' => rgbMixing + 1,
          _ => choice,
        };
        continue;
      }
      if (places.isEmpty) marks.add((colour: colour, at: null));
      for (final at in places) {
        marks.add((colour: colour, at: at));
      }
    }
    return _fromMarks(marks, choice);
  }

  static GradientRamp? _fromMarks(
      List<({List<double>? colour, double? at})> marks, int choice) {
    if (marks.length < 2 ||
        marks.first.colour == null ||
        marks.last.colour == null) {
      return null;
    }
    final at = [for (final m in marks) m.at];
    at.first ??= 0;
    at.last ??= 100;
    var far = 0.0;
    for (final (i, v) in at.indexed) {
      if (v != null) far = at[i] = math.max(far, v);
    }
    for (var i = 1; i < at.length; i++) {
      if (at[i] != null) continue;
      final next = at.indexWhere((v) => v != null, i);
      final from = at[i - 1]!;
      at[i] = from + (at[next]! - from) / (next - i + 1);
    }
    final stops = <RampStop>[];
    for (final (i, m) in marks.indexed) {
      final c = m.colour;
      if (c == null) {
        if (marks[i - 1].colour == null || marks[i + 1].colour == null) {
          return null;
        }
        final span = at[i + 1]! - at[i - 1]!;
        if (span > 0) {
          stops.last = stops.last
              .copyWith(midpoint: (at[i]! - at[i - 1]!) / span * 100);
        }
        continue;
      }
      stops.add(RampStop(
        position: at[i]!,
        colour: BridgeColourRgba(
            r: linearOf(c[0]), g: linearOf(c[1]), b: linearOf(c[2]), a: 1),
        opacity: c[3] * 100,
      ));
    }
    return _fromStops(stops, choice);
  }
}

String _byte(double v) => (v * 255)
    .round()
    .clamp(0, 255)
    .toRadixString(16)
    .padLeft(2, '0')
    .toUpperCase();

final RegExp _prelude = RegExp(
    r'^(?:(?:to|in|from|at|circle|ellipse|closest-\w+|farthest-\w+)\b|-?[\d.]+[a-z%]+)');

final RegExp _item = RegExp(
    r'^(#[0-9a-fA-F]+|[0-9a-fA-F]{6}|(?:rgba?|hsla?|oklab|oklch)\([^)]*\)|[a-z]+)?\s*((?:-?[\d.]+%\s*)*)$');

List<String> _arguments(String text) {
  final out = <String>[];
  var depth = 0, from = 0;
  for (var i = 0; i < text.length; i++) {
    final c = text[i];
    if (c == '(') depth++;
    if (c == ')' && depth-- == 0 || c == ',' && depth == 0) {
      out.add(text.substring(from, i));
      if (c == ')') return out;
      from = i + 1;
    }
  }
  return out;
}

List<double>? _cssColour(String word) {
  switch (word) {
    case 'black':
      return const [0, 0, 0, 1];
    case 'white':
      return const [1, 1, 1, 1];
    case 'transparent':
      return const [0, 0, 0, 0];
  }
  if (word.endsWith(')')) {
    final n = [
      for (final m in RegExp(r'(-?[\d.]+)(%?)').allMatches(word))
        (double.tryParse(m.group(1)!) ?? 0, m.group(2) == '%'),
    ];
    if (n.length < 3 || n.length > 4) return null;
    double part(int i, double whole) =>
        n[i].$2 ? n[i].$1 / 100 * whole : n[i].$1;
    final alpha = n.length == 3 ? 1.0 : part(3, 1).clamp(0.0, 1.0);
    if (word.startsWith('hsl')) {
      final c = HSLColor.fromAHSL(1, n[0].$1 % 360,
              (n[1].$1 / 100).clamp(0.0, 1.0), (n[2].$1 / 100).clamp(0.0, 1.0))
          .toColor();
      return [c.r, c.g, c.b, alpha];
    }
    if (word.startsWith('okl')) {
      final turn = n[2].$1 * math.pi / 180, chroma = part(1, 0.4);
      final (r, g, b) = linearOfOklab(word.startsWith('oklch')
          ? (part(0, 1), chroma * math.cos(turn), chroma * math.sin(turn))
          : (part(0, 1), chroma, part(2, 0.4)));
      return [
        for (final v in [r, g, b]) screenOf(v.clamp(0.0, 1.0)),
        alpha,
      ];
    }
    return [
      for (final (i, (v, share)) in n.indexed)
        (share ? v / 100 : i == 3 ? v : v / 255).clamp(0.0, 1.0),
      if (n.length == 3) 1,
    ];
  }
  var hex = word.replaceFirst('#', '');
  if (word.startsWith('#') && (hex.length == 3 || hex.length == 4)) {
    hex = hex.split('').map((c) => '$c$c').join();
  }
  final value = int.tryParse(hex, radix: 16);
  if (value == null || hex.length != 6 && hex.length != 8) return null;
  return [
    for (var i = 0; i + 1 < hex.length; i += 2)
      int.parse(hex.substring(i, i + 2), radix: 16) / 255,
    if (hex.length == 6) 1,
  ];
}

abstract final class GradientClipboard {
  static GradientRamp? _copied;
  static String? _text;

  static void copy(GradientRamp ramp) {
    _copied = ramp;
    _text = ramp.css;
    Clipboard.setData(ClipboardData(text: _text!));
  }

  static Future<GradientRamp?> read({int choice = 0}) async {
    final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text;
    if (_copied != null && (text == null || text == _text)) return _copied;
    return text == null ? null : GradientRamp.fromText(text, choice: choice);
  }
}

class GradientRampPainter extends CustomPainter {
  final GradientRamp ramp;
  final LumitTheme theme;
  final Rect? bar;
  final double pad;
  final Color? edge;

  const GradientRampPainter({
    required this.ramp,
    required this.theme,
    this.bar,
    this.pad = 0,
    this.edge,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final run = bar ?? Offset.zero & size;
    final box = Rect.fromLTRB(
        run.left - pad, run.top, run.right + pad, run.bottom);
    final face = RRect.fromRectAndRadius(
        box, Radius.circular(theme.tokens.rSm));
    final colours = ramp.drawn;
    canvas.save();
    canvas.clipRRect(face);
    if (ramp.stops.any((s) => s.alpha < 1)) {
      const cell = 5.0;
      canvas.drawRect(box, Paint()..color = theme.m.sunk);
      final check = Paint()..color = theme.m.lineStrong;
      for (var row = 0; row * cell < box.height; row++) {
        for (var col = row.isEven ? 0 : 1; col * cell < box.width; col += 2) {
          canvas.drawRect(
              Rect.fromLTWH(
                  box.left + col * cell, box.top + row * cell, cell, cell),
              check);
        }
      }
    }
    canvas.drawRect(
      box,
      Paint()
        ..shader = LinearGradient(
          colors: [for (final (_, colour) in colours) colour],
          stops: [for (final (at, _) in colours) (at / 100).clamp(0.0, 1.0)],
        ).createShader(run),
    );
    canvas.restore();
    canvas.drawRRect(
      face.deflate(0.5),
      Paint()
        ..color = edge ?? theme.hairlineStrong
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke,
    );
  }

  @override
  bool shouldRepaint(GradientRampPainter old) =>
      old.ramp != ramp ||
      old.theme != theme ||
      old.bar != bar ||
      old.pad != pad ||
      old.edge != edge;
}
