import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

class Wave {
  static ui.FragmentProgram? _program, _band;
  static Future<void>? _loading;

  static bool get ready => _program != null;

  static Future<void> load() => _loading ??= _read();

  static Future<void> _read() async {
    try {
      _program = await ui.FragmentProgram.fromAsset('shaders/wave.frag');
      _band = await ui.FragmentProgram.fromAsset('shaders/band.frag');
    } on Object {
      _program = _band = null;
      return;
    }
    try {
      await _warm();
    } on Object {
      return;
    }
  }

  static ui.Image? _blank;

  static ui.Image get blank => _blank ??= _empty();

  static ui.Image _empty() {
    final recorder = ui.PictureRecorder();
    Canvas(recorder);
    return recorder.endRecording().toImageSync(1, 1);
  }

  static Future<void> _warm() async {
    final dot = blank;
    final wave = shader()!, band = Wave.band()!;
    for (var i = 0; i < 41; i++) {
      wave.setFloat(i, 1);
    }
    for (var i = 0; i < 18; i++) {
      band.setFloat(i, 1);
    }
    wave
      ..setImageSampler(0, dot)
      ..setImageSampler(1, dot);
    final recorder = ui.PictureRecorder();
    Canvas(recorder)
      ..drawRect(const Rect.fromLTWH(0, 0, 8, 8), Paint()..shader = wave)
      ..drawRect(const Rect.fromLTWH(0, 0, 8, 8), Paint()..shader = band);
    final picture = recorder.endRecording();
    (await picture.toImage(8, 8)).dispose();
    picture.dispose();
    wave.dispose();
    band.dispose();
  }

  static ui.FragmentShader? shader() => _program?.fragmentShader();

  static ui.FragmentShader? band() => _band?.fragmentShader();

  static ui.Image grounded(ui.Image was, Color ground) {
    final recorder = ui.PictureRecorder();
    Canvas(recorder)
      ..drawColor(ground, BlendMode.src)
      ..drawImage(was, Offset.zero, Paint());
    final picture = recorder.endRecording();
    final image = picture.toImageSync(was.width, was.height);
    picture.dispose();
    return image;
  }

  static ui.Image soften(ui.Image was, double ratio) {
    final w = (was.width / 4).ceil(), h = (was.height / 4).ceil();
    final recorder = ui.PictureRecorder();
    Canvas(recorder)
      ..scale(w / was.width, h / was.height)
      ..drawImage(
          was,
          Offset.zero,
          Paint()
            ..filterQuality = FilterQuality.medium
            ..imageFilter = ui.ImageFilter.blur(
                sigmaX: 9 * ratio,
                sigmaY: 9 * ratio,
                tileMode: TileMode.clamp));
    final picture = recorder.endRecording();
    final soft = picture.toImageSync(w, h);
    picture.dispose();
    return soft;
  }
}

class WaveSpec {
  final Rect from;
  final Offset? touch;
  final bool solid;
  final List<Color> inks;
  final Color ahead, behind, dot;

  const WaveSpec({
    required this.from,
    this.touch,
    this.solid = false,
    required this.inks,
    required this.ahead,
    required this.behind,
    required this.dot,
  });

  static const Duration duration = Duration(milliseconds: 2300);
  static const double gather = 0.13, landed = 0.72;
  static const double covered = gather + (landed - gather) * 0.8;
}

List<double> _lab(Color c, [double lighter = 0]) {
  double lin(double v) =>
      v <= 0.04045 ? v / 12.92 : math.pow((v + 0.055) / 1.055, 2.4).toDouble();
  final r = lin(c.r), g = lin(c.g), b = lin(c.b);
  double root(double v) => math.pow(v, 1 / 3).toDouble();
  final l = root(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  final m = root(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  final s = root(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  final light = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
  return [
    lighter >= 0 ? light + (1 - light) * lighter : light * (1 + lighter),
    1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
  ];
}

double _smooth(double a, double b, double x) {
  final t = ((x - a) / (b - a)).clamp(0.0, 1.0);
  return t * t * (3 - 2 * t);
}

class WavePainter extends CustomPainter {
  final ui.FragmentShader shader;
  final ui.Image was, soft;
  final WaveSpec spec;
  final Animation<double> run;

  WavePainter({
    required this.shader,
    required this.was,
    required this.soft,
    required this.spec,
    required this.run,
  }) : super(repaint: run);

  @override
  void paint(Canvas canvas, Size size) {
    final from = spec.from;
    final touch = spec.touch;
    final half = math.max(1.0, from.width / 2);
    final lean = touch == null
        ? 0.0
        : ((touch.dx - from.center.dx) / half).clamp(-1.0, 1.0);
    final shift = lean * half * 0.5;
    final origin = from.center.translate(shift, 0);
    final radius0 = math.min(from.height, from.width) / 2;
    final spine0 = (half - radius0 - shift.abs()).clamp(0.0, 220.0);
    final tilt = 0.22 * lean;
    const squash = 0.9;
    var reach = 0.0;
    for (final corner in [
      Offset.zero,
      Offset(size.width, 0),
      Offset(0, size.height),
      Offset(size.width, size.height),
    ]) {
      reach = math.max(reach, (corner - origin).distance);
    }
    reach += 130;

    final v = run.value;
    final gather = (v / WaveSpec.gather).clamp(0.0, 1.0);
    final travel = ((v - WaveSpec.gather) / (WaveSpec.landed - WaveSpec.gather))
        .clamp(0.0, 1.0);
    final launched = v >= WaveSpec.gather;
    final eased = const Cubic(0.25, 0.5, 0.5, 1).transform(travel);
    final seconds = v * WaveSpec.duration.inMilliseconds / 1000;

    const inhale = 40.0;
    final radius = launched
        ? radius0 + (reach - radius0) * eased
        : radius0 + inhale * (1 - Curves.easeIn.transform(gather));
    final spine = launched ? spine0 * (1 - _smooth(0, 0.3, eased)) : spine0;
    final energy = launched ? 1 - _smooth(0.6, 0.98, travel) : 0.0;
    final glow =
        launched ? 0.92 * (1 - _smooth(0.7, 1, travel)) : 0.36 * gather;
    final pull = 14.0 *
        (launched
            ? 1 - _smooth(0, 0.22, travel)
            : Curves.easeOut.transform(gather));
    final wipe = reach * Curves.easeInOut.transform(_smooth(0.3, 1, v));

    var i = 0;
    void put(Iterable<double> values) {
      for (final value in values) {
        shader.setFloat(i++, value);
      }
    }

    put([size.width, size.height, origin.dx, origin.dy]);
    put([math.cos(tilt), math.sin(tilt)]);
    put([spine, radius, squash, 0]);
    put([seconds, energy, pull, launched ? 1 : 0]);
    put(const [28, 150, 0.78, 18]);
    put([120, 280, glow, spec.solid ? 1 : 0]);
    put([spec.solid ? 0 : 0.82, 14, wipe, 240]);
    for (final ink in spec.inks) {
      put(_lab(ink));
    }
    put(_lab(spec.ahead, spec.solid ? 0 : 0.3));
    put(_lab(spec.behind, spec.solid ? 0 : -0.2));
    shader
      ..setImageSampler(0, was, filterQuality: FilterQuality.low)
      ..setImageSampler(1, soft, filterQuality: FilterQuality.low);
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);

    if (spec.solid) return;
    final random = math.Random(7);
    final paint = Paint();
    for (var n = 0; n < 56; n++) {
      final angle = random.nextDouble() * math.pi * 2;
      final lag = random.nextDouble();
      final far = 30 + random.nextDouble() * 120;
      final big = 0.6 + random.nextDouble() * 1.2;
      final double along, alpha;
      if (!launched) {
        final hop =
            Curves.easeIn.transform((gather * 1.4 - lag * 0.4).clamp(0.0, 1.0));
        along = radius0 + 24 + far * (1 - hop);
        alpha = hop * (1 - hop) * 4;
      } else {
        along = radius - 30 + far * (0.2 + lag) * 0.6;
        alpha = (1 - _smooth(0.25 + 0.4 * lag, 0.6 + 0.4 * lag, travel)) *
            _smooth(0, 0.06, travel);
      }
      if (alpha <= 0.01) continue;
      final direction = Offset(math.cos(angle), math.sin(angle) * 0.9);
      paint.color = spec.dot.withValues(alpha: alpha.clamp(0.0, 1.0) * 0.9);
      canvas.drawCircle(
          origin + Offset(direction.dx * (along + spine), direction.dy * along),
          big,
          paint);
    }
  }

  @override
  bool shouldRepaint(WavePainter old) =>
      old.was != was || old.spec != spec || old.run != run;
}

class BandPainter extends CustomPainter {
  final ui.FragmentShader shader;
  final Animation<double> run;
  final Color ground;
  final List<Color> inks;
  final double strength;
  final bool solid;

  BandPainter({
    required this.shader,
    required this.run,
    required this.ground,
    required this.inks,
    required this.strength,
    required this.solid,
  }) : super(repaint: run);

  @override
  void paint(Canvas canvas, Size size) {
    var i = 0;
    for (final value in [
      size.width,
      size.height,
      run.value,
      strength,
      solid ? 1.0 : 0.0,
      0.0,
      ground.r,
      ground.g,
      ground.b,
      for (final ink in inks) ..._lab(ink),
    ]) {
      shader.setFloat(i++, value);
    }
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
  }

  @override
  bool shouldRepaint(BandPainter old) =>
      old.ground != ground || old.strength != strength || old.solid != solid;
}

class WaveInks {
  final List<Color> inks;
  final Color ahead, behind;

  const WaveInks(this.inks, this.ahead, this.behind);

  factory WaveInks.of(Color accent, {required bool solid}) {
    final hsl = HSLColor.fromColor(accent);
    Color turned(double by, [double lighter = 0]) => solid
        ? accent
        : hsl
            .withHue((hsl.hue + by) % 360)
            .withLightness((hsl.lightness + lighter).clamp(0.0, 1.0))
            .toColor();
    return WaveInks(
        [accent, turned(42, 0.1), turned(-34, 0.06)], turned(-52), turned(62));
  }
}

class WaveRing {
  final Offset origin;
  final double radius, energy, glow, rim, seconds;

  const WaveRing(this.origin,
      {required this.radius,
      this.energy = 0,
      required this.glow,
      required this.rim,
      required this.seconds});

  factory WaveRing.sheen(
          Offset origin, double p, double shown, double seconds) =>
      WaveRing(origin,
          radius: 8 + 260 * Curves.easeOut.transform(p),
          glow: 0.22 * shown * _smooth(0, 0.2, p) * (1 - p),
          rim: 0.24 * shown,
          seconds: seconds);

  factory WaveRing.landing(
      Offset origin, Size size, double t, double eased, double seconds) {
    var reach = 0.0;
    for (final corner in [
      Offset.zero,
      Offset(size.width, 0),
      Offset(0, size.height),
      Offset(size.width, size.height),
    ]) {
      reach = math.max(reach, (corner - origin).distance);
    }
    return WaveRing(origin,
        radius: 4 + (reach + 60) * eased,
        energy: 1 - _smooth(0.45, 1, t),
        glow: 0.13 * (1 - _smooth(0.3, 1, t)),
        rim: 0.14 * (1 - _smooth(0.2, 1, t)),
        seconds: seconds);
  }
}

class RingPainter extends CustomPainter {
  final ui.FragmentShader shader;
  final WaveRing? Function(Size size) ring;
  final ui.Image? Function() picture;
  final WaveInks inks;

  RingPainter({
    required this.shader,
    required this.ring,
    required this.picture,
    required this.inks,
    super.repaint,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final r = ring(size);
    if (r == null || (r.glow <= 0 && r.rim <= 0 && r.energy <= 0)) return;
    final was = picture();
    var i = 0;
    for (final value in [
      size.width,
      size.height,
      r.origin.dx,
      r.origin.dy,
      1.0,
      0.0,
      0.0,
      r.radius,
      1.0,
      1.0,
      r.seconds,
      was == null ? 0.0 : r.energy,
      0.0,
      1.0,
      4.0,
      48.0,
      0.22,
      3.0,
      44.0,
      130.0,
      r.glow,
      0.0,
      r.rim,
      8.0,
      0.0,
      1.0,
      for (final ink in inks.inks) ..._lab(ink),
      ..._lab(inks.ahead, 0.3),
      ..._lab(inks.behind, -0.2),
    ]) {
      shader.setFloat(i++, value);
    }
    final image = was ?? Wave.blank;
    shader
      ..setImageSampler(0, image, filterQuality: FilterQuality.low)
      ..setImageSampler(1, image, filterQuality: FilterQuality.low);
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
  }

  @override
  bool shouldRepaint(RingPainter old) =>
      old.shader != shader || old.inks != inks;
}
