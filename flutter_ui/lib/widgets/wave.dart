import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart' show RenderRepaintBoundary;
import 'package:flutter/widgets.dart';

import '../state/window_backdrop.dart';
import '../theme/style_sheet.dart';
import '../theme/theme.dart' show LumitTheme;
import 'controls/base.dart' show ThemeScope;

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
    for (var i = 0; i < 55; i++) {
      wave.setFloat(i, 1);
    }
    for (var i = 0; i < 18; i++) {
      band.setFloat(i, 1);
    }
    for (var i = 0; i < 4; i++) {
      wave.setImageSampler(i, dot);
    }
    final recorder = ui.PictureRecorder();
    Canvas(recorder)
      ..drawRect(const Rect.fromLTWH(0, 0, 512, 512), Paint()..shader = wave)
      ..drawRect(const Rect.fromLTWH(0, 0, 8, 8), Paint()..shader = band);
    final picture = recorder.endRecording();
    final drawn = await picture.toImage(512, 512);
    picture.dispose();
    wave.dispose();
    band.dispose();
    final ratio = ui.PlatformDispatcher.instance.implicitView?.devicePixelRatio ?? 1;
    final soft = [soften(drawn, ratio), soften(drawn, ratio * 0.5)];
    final again = ui.PictureRecorder();
    final canvas = Canvas(again);
    for (final image in soft) {
      canvas.drawImage(image, Offset.zero, Paint());
    }
    final both = again.endRecording();
    (await both.toImage(8, 8)).dispose();
    both.dispose();
    for (final image in [drawn, ...soft]) {
      image.dispose();
    }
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
                sigmaX: 12 * ratio,
                sigmaY: 12 * ratio,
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
  final WaveInks inks;
  final Color dot;
  final double corner;

  const WaveSpec({
    required this.from,
    this.touch,
    this.solid = false,
    required this.inks,
    required this.dot,
    this.corner = 0,
  });

  static const Duration duration = Duration(milliseconds: 2400);
  static const double gather = 0.21, landed = 0.78;
  static const double covered = gather + (landed - gather) * 0.4;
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

const Cubic _leave = Cubic(0.22, 1, 0.36, 1);

double _reach(Size size, Offset origin) {
  var reach = 0.0;
  for (final corner in [
    Offset.zero,
    Offset(size.width, 0),
    Offset(0, size.height),
    Offset(size.width, size.height),
  ]) {
    reach = math.max(reach, (corner - origin).distance);
  }
  return reach;
}

void _paintWave(
  Canvas canvas,
  Size size,
  ui.FragmentShader shader,
  List<double> head,
  WaveInks inks, {
  required ui.Image was,
  required ui.Image soft,
  ui.Image? now,
  ui.Image? nowSoft,
  bool solid = false,
}) {
  var i = 0;
  for (final value in [
    size.width,
    size.height,
    ...head,
    for (final ink in inks.inks) ..._lab(ink),
    ..._lab(inks.ahead, solid ? 0 : 0.3),
    ..._lab(inks.behind, solid ? 0 : -0.55),
  ]) {
    shader.setFloat(i++, value);
  }
  shader
    ..setImageSampler(0, was, filterQuality: FilterQuality.low)
    ..setImageSampler(1, soft, filterQuality: FilterQuality.low)
    ..setImageSampler(2, now ?? was, filterQuality: FilterQuality.low)
    ..setImageSampler(3, nowSoft ?? soft, filterQuality: FilterQuality.low);
  canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
}

void _warmWave(Canvas canvas, Size size, ui.FragmentShader shader) =>
    _paintWave(
      canvas,
      size,
      shader,
      [for (var i = 0; i < 28; i++) 0, -1e4, -1e4, 0, 0],
      WaveInks(List.filled(5, const Color(0x00000000)),
          const Color(0x00000000), const Color(0x00000000)),
      was: Wave.blank,
      soft: Wave.blank,
    );

class WavePainter extends CustomPainter {
  final ui.FragmentShader shader;
  final ui.Image was, soft;
  final (ui.Image, ui.Image)? now;
  final WaveSpec spec;
  final Animation<double> run;

  WavePainter({
    required this.shader,
    required this.was,
    required this.soft,
    this.now,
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
    const squash = 0.9;
    final reach = _reach(size, origin) + 130;

    final v = run.value;
    final gather = (v / WaveSpec.gather).clamp(0.0, 1.0);
    final travel = ((v - WaveSpec.gather) / (WaveSpec.landed - WaveSpec.gather))
        .clamp(0.0, 1.0);
    final launched = v >= WaveSpec.gather;
    final eased = _leave.transform(travel);
    final tilt = 0.4 * lean * _smooth(0, 0.1, travel);
    final seconds = v * WaveSpec.duration.inMilliseconds / 1000;

    const inhale = 56.0;
    final radius = launched
        ? radius0 + (reach - radius0) * eased
        : radius0 + inhale * (1 - Curves.easeIn.transform(gather));
    final spine = launched ? spine0 * (1 - _smooth(0, 0.3, eased)) : spine0;
    final energy =
        launched ? _smooth(0, 0.08, travel) * (1 - _smooth(0.22, 0.62, travel)) : 0.0;
    final glow =
        launched ? 0.92 * (1 - _smooth(0.3, 0.7, travel)) : 0.33 * gather;
    final pull = 10.0 *
        (launched
            ? 1 - _smooth(0, 0.08, travel)
            : Curves.easeOut.transform(gather));
    final wipe = reach * Curves.easeInOut.transform(_smooth(0.3, 1, v));

    _paintWave(
      canvas,
      size,
      shader,
      [
        origin.dx, origin.dy, math.cos(tilt), math.sin(tilt),
        spine, radius, squash, 0,
        seconds, energy, pull, launched ? 1 : 0,
        34, 160, 0.78, 16,
        150, 340, glow, spec.solid ? 1 : 0,
        spec.solid ? 0 : 1, 18, wipe, 260,
        spec.corner, launched ? 26 : 6, spec.solid ? 0 : 0.7,
        1 - _smooth(0.62, 0.76, v),
        from.center.dx, from.center.dy, from.width / 2, from.height / 2,
      ],
      spec.inks,
      was: was,
      soft: soft,
      now: now?.$1,
      nowSoft: now?.$2,
      solid: spec.solid,
    );

    if (spec.solid) return;
    final random = math.Random(7);
    final paint = Paint();
    for (var n = 0; n < 64; n++) {
      final angle = random.nextDouble() * math.pi * 2;
      final lag = random.nextDouble();
      final far = 30 + random.nextDouble() * 150;
      final big = 0.6 + random.nextDouble() * 1.2;
      final double along, alpha;
      if (!launched) {
        final hop =
            Curves.easeIn.transform((gather * 1.4 - lag * 0.4).clamp(0.0, 1.0));
        along = radius0 + 24 + far * (1 - hop);
        alpha = hop * (1 - hop) * 4;
      } else {
        along = radius - 40 - far * (0.2 + lag) * 0.8;
        alpha = (1 - _smooth(0.3 + 0.4 * lag, 0.7 + 0.3 * lag, travel)) *
            _smooth(0, 0.06, travel);
      }
      if (alpha <= 0.01 || along <= 0) continue;
      final direction = Offset(math.cos(angle), math.sin(angle) * 0.9);
      paint.color = spec.dot.withValues(alpha: alpha.clamp(0.0, 1.0) * 0.8);
      canvas.drawCircle(
          origin + Offset(direction.dx * (along + spine), direction.dy * along),
          big,
          paint);
    }
  }

  @override
  bool shouldRepaint(WavePainter old) =>
      old.was != was || old.now != now || old.spec != spec || old.run != run;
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

  factory WaveInks.of(LumitTheme t, {required bool solid}) {
    final accent = t.accent;
    if (solid) return WaveInks(List.filled(5, accent), accent, accent);
    Color label(int i) => t.labelColour(i);
    return WaveInks(
      [accent, label(1), label(3), label(11), label(2)],
      label(7),
      label(3),
    );
  }
}

class DropWave {
  final Offset origin;
  final double? spread;
  final double t, eased, seconds;

  const DropWave(this.origin,
      {this.spread,
      required this.t,
      required this.eased,
      required this.seconds});
}

class DropWavePainter extends CustomPainter {
  final ui.FragmentShader shader;
  final DropWave? Function() wave;
  final (ui.Image, ui.Image)? Function() picture;
  final bool Function() warm;
  final WaveInks inks;

  DropWavePainter({
    required this.shader,
    required this.wave,
    required this.picture,
    required this.warm,
    required this.inks,
    super.repaint,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final w = wave();
    if (w == null) {
      if (warm()) _warmWave(canvas, size, shader);
      return;
    }
    final pictures = picture();
    final open = w.spread == null;
    final far = w.spread ?? _reach(size, w.origin);
    final t = w.t;
    final radius = 6 + far * w.eased;
    final fade = 1 - _smooth(0.22, open ? 0.85 : 0.9, t);
    final glow = 0.45 * fade * _smooth(0, 0.05, t);
    _paintWave(
      canvas,
      size,
      shader,
      [
        w.origin.dx, w.origin.dy, 1, 0,
        0, radius, 1, 1,
        w.seconds, pictures == null ? 0 : fade * _smooth(0, 0.1, t), 0, 1,
        open ? 16 : 10, open ? 70 : 40, 0.6, 0,
        open ? 80 : 50, open ? 140 : 80, glow, 0,
        open ? 0.3 * fade : 0, 12, 0, open ? 36 : 24,
        0, (0.2 * radius).clamp(3.0, 28.0), 0, 1,
        -1e4, -1e4, 0, 0,
      ],
      inks,
      was: pictures?.$1 ?? Wave.blank,
      soft: pictures?.$2 ?? Wave.blank,
    );
  }

  @override
  bool shouldRepaint(DropWavePainter old) =>
      old.shader != shader || old.inks != inks;
}

class WaveHost extends StatefulWidget {
  final double corner;
  final Color ground;
  final Widget child;

  const WaveHost(
      {super.key,
      required this.corner,
      required this.ground,
      required this.child});

  @override
  State<WaveHost> createState() => WaveHostState();
}

class WaveHostState extends State<WaveHost>
    with SingleTickerProviderStateMixin {
  final _boundary = GlobalKey();
  late final _run = AnimationController(vsync: this)
    ..addStatusListener((status) {
      if (status == AnimationStatus.completed) _end();
    });
  ui.Image? _was, _soft;
  (ui.Image, ui.Image)? _now;
  ui.FragmentShader? _shader;
  WaveSpec? _spec;
  Offset? _touch;
  final _since = Stopwatch()..start();

  ui.FragmentShader? _warm;
  Timer? _settle;

  @override
  void initState() {
    super.initState();
    if (!Wave.ready) return;
    _settle = Timer(const Duration(milliseconds: 700), () {
      if (!mounted || _was != null) return;
      final warm = Wave.shader();
      if (warm == null) return;
      setState(() => _warm = warm);
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) setState(() => _warm = null);
        WidgetsBinding.instance.addPostFrameCallback((_) => warm.dispose());
      });
    });
  }

  Duration? start(Rect from) {
    final scope = context.getInheritedWidgetOfExactType<ThemeScope>();
    final box = _boundary.currentContext?.findRenderObject();
    if (scope == null ||
        !scope.motion.carries ||
        !Wave.ready ||
        WindowBackdrop.showing ||
        box is! RenderRepaintBoundary ||
        box.debugNeedsPaint) {
      return null;
    }
    final shader = Wave.shader();
    if (shader == null) return null;
    final ratio = MediaQuery.devicePixelRatioOf(context);
    final picture = box.toImageSync(pixelRatio: ratio);
    final was = Wave.grounded(picture, widget.ground);
    picture.dispose();
    _end();
    final t = scope.theme;
    final solid = StyleSheet.solid;
    final at = Rect.fromPoints(
        box.globalToLocal(from.topLeft), box.globalToLocal(from.bottomRight));
    final touch = _since.elapsedMilliseconds < 5000 ? _touch : null;
    setState(() {
      _was = was;
      _soft = Wave.soften(was, ratio);
      _shader = shader;
      _spec = WaveSpec(
        from: at,
        touch: touch != null && at.inflate(8).contains(touch) ? touch : null,
        solid: solid,
        inks: WaveInks.of(t, solid: solid),
        dot: t.m.knob,
        corner: widget.corner,
      );
    });
    _run
      ..duration = WaveSpec.duration
      ..forward(from: 0);
    WidgetsBinding.instance.addPostFrameCallback((_) => WidgetsBinding.instance
        .addPostFrameCallback((_) => unawaited(_take(box, ratio))));
    return WaveSpec.duration * WaveSpec.covered;
  }

  Future<void> _take(RenderRepaintBoundary box, double ratio) async {
    final was = _was;
    if (!mounted || was == null || !box.attached || box.debugNeedsPaint) {
      return;
    }
    final picture = await box.toImage(pixelRatio: ratio);
    if (!mounted || _was != was) {
      picture.dispose();
      return;
    }
    final now = Wave.grounded(picture, widget.ground);
    picture.dispose();
    setState(() => _now = (now, Wave.soften(now, ratio)));
  }

  void _end() {
    final (was, soft, now, shader) = (_was, _soft, _now, _shader);
    if (was == null) return;
    setState(() {
      _was = _soft = _shader = _spec = null;
      _now = null;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      was.dispose();
      soft?.dispose();
      now?.$1.dispose();
      now?.$2.dispose();
      shader?.dispose();
    });
  }

  @override
  void dispose() {
    _settle?.cancel();
    _run.dispose();
    _warm?.dispose();
    _was?.dispose();
    _soft?.dispose();
    _now?.$1.dispose();
    _now?.$2.dispose();
    _shader?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final spec = _spec;
    return Stack(
      children: [
        Listener(
          behavior: HitTestBehavior.translucent,
          onPointerDown: (event) {
            _touch = event.localPosition;
            _since.reset();
          },
          child: RepaintBoundary(key: _boundary, child: widget.child),
        ),
        if (_warm case final warm?
            when !WindowBackdrop.showing &&
                (context
                        .getInheritedWidgetOfExactType<ThemeScope>()
                        ?.motion
                        .carries ??
                    false))
          Positioned.fill(
            child: IgnorePointer(
              child: RepaintBoundary(
                child: CustomPaint(painter: _WarmPainter(warm)),
              ),
            ),
          ),
        if (spec != null)
          Positioned.fill(
            child: AnimatedBuilder(
              animation: _run,
              builder: (context, wave) => AbsorbPointer(
                  absorbing: _run.value < WaveSpec.covered, child: wave),
              child: RepaintBoundary(
                child: CustomPaint(
                  painter: WavePainter(
                    shader: _shader!,
                    was: _was!,
                    soft: _soft!,
                    now: _now,
                    spec: spec,
                    run: _run,
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }
}

class _WarmPainter extends CustomPainter {
  final ui.FragmentShader shader;

  const _WarmPainter(this.shader);

  @override
  void paint(Canvas canvas, Size size) => _warmWave(canvas, size, shader);

  @override
  bool shouldRepaint(_WarmPainter old) => old.shader != shader;
}
