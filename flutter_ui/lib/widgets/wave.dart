import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../state/window_backdrop.dart';
import '../theme/brand.dart';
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
    for (var i = 0; i < 58; i++) {
      wave.setFloat(i, 1);
    }
    for (var i = 0; i < 18; i++) {
      band.setFloat(i, 1);
    }
    for (var i = 0; i < 2; i++) {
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
  final Color ground;

  const WaveSpec({
    required this.from,
    this.touch,
    this.solid = false,
    required this.inks,
    required this.dot,
    this.corner = 0,
    required this.ground,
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
  ui.Image? soft,
  Color? ground,
  bool solid = false,
}) {
  var i = 0;
  for (final value in [
    size.width,
    size.height,
    ...head,
    ground?.r ?? 0.0,
    ground?.g ?? 0.0,
    ground?.b ?? 0.0,
    ground == null ? 0.0 : 1.0,
    for (final ink in inks.inks) ..._lab(ink),
    ..._lab(inks.ahead, solid ? 0 : 0.3),
    ..._lab(inks.behind, solid ? 0 : -0.55),
    ..._lab(inks.core),
  ]) {
    shader.setFloat(i++, value);
  }
  shader
    ..setImageSampler(0, was, filterQuality: FilterQuality.low)
    ..setImageSampler(1, soft ?? was, filterQuality: FilterQuality.low);
  canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
}

ui.Image? _soften(ui.Image live, Size size, double energy, double scale) =>
    energy <= 0 ? null : Wave.soften(live, live.width / size.width * scale);

void _warmWave(Canvas canvas, Size size, ui.FragmentShader shader) =>
    _paintWave(
      canvas,
      size,
      shader,
      [for (var i = 0; i < 28; i++) 0],
      WaveInks(List.filled(5, const Color(0x00000000)),
          const Color(0x00000000), const Color(0x00000000),
          const Color(0x00000000)),
      was: Wave.blank,
    );

class WavePainter {
  final ui.FragmentShader shader;
  final WaveSpec spec;
  final Animation<double> run;

  const WavePainter({
    required this.shader,
    required this.spec,
    required this.run,
  });

  void paint(Canvas canvas, Size size, ui.Image live) {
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

    final soft = _soften(live, size, energy, 1);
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
        spec.corner, launched ? 26 : 6, spec.solid ? 0 : 0.7, 1,
      ],
      spec.inks,
      was: live,
      soft: soft,
      ground: spec.ground,
      solid: spec.solid,
    );
    soft?.dispose();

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
  final Color ahead, behind, core;

  const WaveInks(this.inks, this.ahead, this.behind, this.core);

  factory WaveInks.of(LumitTheme t, {required bool solid}) {
    final accent = t.accent;
    if (solid) return WaveInks(List.filled(5, accent), accent, accent, accent);
    return WaveInks(
      [accent, brandKeyJade, brandKeyBlueLight, _turn(accent, 28, 0.1), brandKeyBlue],
      brandKeyLime,
      brandKeyBlue,
      brandWordmarkPaper,
    );
  }

  factory WaveInks.drop(LumitTheme t) {
    final accent = t.accent;
    return WaveInks(
      [
        accent,
        _turn(accent, 16, 0.06),
        _turn(accent, -16),
        _turn(accent, 0, 0.1),
        _turn(accent, 32, -0.06),
      ],
      _turn(accent, 20, 0.12),
      _turn(accent, -18, -0.12),
      _turn(accent, 0, 0.16),
    );
  }
}

Color _turn(Color c, double hue, [double light = 0]) {
  final hsl = HSLColor.fromColor(c);
  return hsl
      .withHue((hsl.hue + hue) % 360)
      .withSaturation(math.min(1.0, hsl.saturation * 1.2))
      .withLightness((hsl.lightness + light).clamp(0.0, 1.0))
      .toColor();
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

class DropWavePainter {
  final ui.FragmentShader shader;
  final DropWave wave;
  final WaveInks inks;
  final Color ground;

  const DropWavePainter({
    required this.shader,
    required this.wave,
    required this.inks,
    required this.ground,
  });

  void paint(Canvas canvas, Size size, ui.Image live) {
    final w = wave;
    final open = w.spread == null;
    final far = w.spread ?? _reach(size, w.origin);
    final radius = 6 + far * w.eased;
    final fade = (1 - _smooth(0, 1, w.t)) * _smooth(0, 0.15, w.t);
    final soft = _soften(live, size, fade, 0.5);
    _paintWave(
      canvas,
      size,
      shader,
      [
        w.origin.dx, w.origin.dy, 1, 0,
        0, radius, 1, 1,
        w.seconds, fade, 0, 1,
        open ? 16 : 10, open ? 70 : 40, 0.6, 0,
        open ? 80 : 50, open ? 140 : 80, 0.45 * fade, 0,
        open ? 0.3 * fade : 0, 12, 0, open ? 36 : 24,
        0, (0.2 * radius).clamp(3.0, 28.0), 0, 1,
      ],
      inks,
      was: live,
      soft: soft,
      ground: ground,
    );
    soft?.dispose();
  }
}

class WaveWarm extends CustomPainter {
  final ui.FragmentShader shader;
  final bool Function() once;

  const WaveWarm(this.shader, {this.once = _always});

  static bool _always() => true;

  @override
  void paint(Canvas canvas, Size size) {
    if (once()) _warmWave(canvas, size, shader);
  }

  @override
  bool shouldRepaint(WaveWarm old) => old.shader != shader;
}

typedef WaveDraw = void Function(Canvas canvas, Size size, ui.Image live);

class WaveSampler extends SingleChildRenderObjectWidget {
  final WaveDraw? draw;
  final Listenable? run;

  const WaveSampler({super.key, this.draw, this.run, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderWaveSampler(draw, run, MediaQuery.devicePixelRatioOf(context));

  @override
  void updateRenderObject(
          BuildContext context, covariant RenderObject renderObject) =>
      (renderObject as _RenderWaveSampler)
        ..draw = draw
        ..run = run
        ..ratio = MediaQuery.devicePixelRatioOf(context);
}

class _RenderWaveSampler extends RenderProxyBox {
  WaveDraw? _draw;
  Listenable? _run;
  double _ratio;

  _RenderWaveSampler(this._draw, this._run, this._ratio);

  set draw(WaveDraw? value) {
    if (value == _draw) return;
    final toggled = (value == null) != (_draw == null);
    _draw = value;
    if (toggled) {
      markNeedsCompositingBitsUpdate();
      markNeedsPaint();
    } else {
      markNeedsCompositedLayerUpdate();
    }
  }

  set run(Listenable? value) {
    if (value == _run) return;
    if (attached) {
      _run?.removeListener(_tick);
      value?.addListener(_tick);
    }
    _run = value;
  }

  set ratio(double value) {
    if (value == _ratio) return;
    _ratio = value;
    if (_draw != null) markNeedsCompositedLayerUpdate();
  }

  void _tick() {
    if (_draw != null) markNeedsCompositedLayerUpdate();
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _run?.addListener(_tick);
  }

  @override
  void detach() {
    _run?.removeListener(_tick);
    super.detach();
  }

  @override
  bool get isRepaintBoundary => _draw != null;

  @override
  bool get alwaysNeedsCompositing => _draw != null;

  @override
  OffsetLayer updateCompositedLayer(
          {required covariant _SampleLayer? oldLayer}) =>
      (oldLayer ?? _SampleLayer())
        ..draw = _draw
        ..size = size
        ..ratio = _ratio;
}

class _SampleLayer extends OffsetLayer {
  WaveDraw? draw;
  Size size = Size.zero;
  double ratio = 1;
  ui.Picture? _drawn;

  @override
  bool get alwaysNeedsAddToScene => true;

  @override
  void addToScene(ui.SceneBuilder builder) {
    final draw = this.draw;
    if (draw == null || size.isEmpty) return;
    final inner = ui.SceneBuilder()
      ..pushTransform(Matrix4.diagonal3Values(ratio, ratio, 1).storage);
    addChildrenToScene(inner);
    inner.pop();
    final scene = inner.build();
    final live = scene.toImageSync(
        (size.width * ratio).ceil(), (size.height * ratio).ceil());
    scene.dispose();
    final recorder = ui.PictureRecorder();
    try {
      draw(Canvas(recorder), size, live);
    } finally {
      live.dispose();
    }
    _drawn?.dispose();
    final drawn = _drawn = recorder.endRecording();
    builder.addPicture(offset, drawn);
  }

  @override
  void dispose() {
    _drawn?.dispose();
    _drawn = null;
    super.dispose();
  }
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
  late final _run = AnimationController(vsync: this)
    ..addStatusListener((status) {
      if (status == AnimationStatus.completed) _end();
    });
  WavePainter? _painter;
  Offset? _touch;
  final _since = Stopwatch()..start();

  ui.FragmentShader? _warm;
  Timer? _settle;

  @override
  void initState() {
    super.initState();
    if (!Wave.ready) return;
    _settle = Timer(const Duration(milliseconds: 700), () {
      if (!mounted || _painter != null) return;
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
    final box = context.findRenderObject();
    if (scope == null ||
        !scope.motion.carries ||
        !Wave.ready ||
        WindowBackdrop.showing ||
        box is! RenderBox ||
        !box.hasSize) {
      return null;
    }
    final shader = Wave.shader();
    if (shader == null) return null;
    _end();
    final t = scope.theme;
    final solid = StyleSheet.solid;
    final at = Rect.fromPoints(
        box.globalToLocal(from.topLeft), box.globalToLocal(from.bottomRight));
    final touch = _since.elapsedMilliseconds < 5000 ? _touch : null;
    setState(() {
      _painter = WavePainter(
        shader: shader,
        run: _run,
        spec: WaveSpec(
          from: at,
          touch: touch != null && at.inflate(8).contains(touch) ? touch : null,
          solid: solid,
          inks: WaveInks.of(t, solid: solid),
          dot: t.m.knob,
          corner: widget.corner,
          ground: widget.ground,
        ),
      );
    });
    _run
      ..duration = WaveSpec.duration
      ..forward(from: 0);
    return WaveSpec.duration * WaveSpec.covered;
  }

  void _end() {
    final painter = _painter;
    if (painter == null) return;
    setState(() => _painter = null);
    WidgetsBinding.instance
        .addPostFrameCallback((_) => painter.shader.dispose());
  }

  @override
  void dispose() {
    _settle?.cancel();
    _run.dispose();
    _warm?.dispose();
    _painter?.shader.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final painter = _painter;
    return Stack(
      children: [
        Listener(
          behavior: HitTestBehavior.translucent,
          onPointerDown: (event) {
            _touch = event.localPosition;
            _since.reset();
          },
          child: WaveSampler(
            draw: painter?.paint,
            run: _run,
            child: widget.child,
          ),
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
                child: CustomPaint(painter: WaveWarm(warm)),
              ),
            ),
          ),
        if (painter != null)
          Positioned.fill(
            child: AnimatedBuilder(
              animation: _run,
              builder: (context, _) => AbsorbPointer(
                  absorbing: _run.value < WaveSpec.covered,
                  child: const SizedBox.expand()),
            ),
          ),
      ],
    );
  }
}
