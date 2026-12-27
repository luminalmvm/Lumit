import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ValueListenable, ValueNotifier;
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';

import '../theme/brand.dart';
import '../theme/theme.dart';
import 'controls.dart';

class BorderBeam extends StatefulWidget {
  final Widget? child;
  final double radius;

  const BorderBeam({
    super.key,
    this.child,
    required this.radius,
  });

  @override
  State<BorderBeam> createState() => _BorderBeamState();
}

class _BorderBeamState extends State<BorderBeam>
    with SingleTickerProviderStateMixin {
  final ValueNotifier<double> _time = ValueNotifier(0);
  final _Beam _beam = _Beam();
  Ticker? _ticker;
  Duration _last = Duration.zero;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (ThemeScope.of(context).motion.carries) {
      _ticker ??= createTicker((elapsed) {
        if ((elapsed - _last).inMilliseconds < 31) return;
        _last = elapsed;
        _time.value = elapsed.inMicroseconds / 1e6;
      });
      if (!_ticker!.isActive) {
        _last = Duration.zero;
        _ticker!.start();
      }
    } else {
      _ticker?.stop();
      _time.value = 3.4;
    }
  }

  @override
  void dispose() {
    _ticker?.dispose();
    _time.dispose();
    _beam.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    _beam.set(
      radius: widget.radius,
      dark: t.mode == ThemeMode2.dark,
      ratio: MediaQuery.maybeDevicePixelRatioOf(context) ?? 1,
    );
    return RepaintBoundary(
      child: CustomPaint(
        foregroundPainter: _BeamPainter(_beam, _time),
        child: widget.child,
      ),
    );
  }
}

class _BeamPainter extends CustomPainter {
  final _Beam beam;
  final ValueListenable<double> time;

  final int version;

  _BeamPainter(this.beam, this.time)
      : version = beam.version,
        super(repaint: time);

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    beam.paintFront(canvas, size, time.value);
  }

  @override
  bool shouldRepaint(_BeamPainter old) => old.version != version;
}

class _Blob {
  final int colour, region, quad;
  final double x, y, w, h;
  const _Blob(
      this.colour, this.region, this.quad, this.x, this.y, this.w, this.h);
}

const int _tl = 0, _tr = 1, _bl = 2, _br = 3;

const List<_Blob> _ring = [
  _Blob(0, 1, _tl, 0.33, -0.074, 70, 40),
  _Blob(1, 2, _tl, 0.12, -0.05, 60, 35),
  _Blob(2, 3, _bl, 0.021, 0.683, 40, 70),
  _Blob(3, 1, _bl, 0.021, 0.683, 20, 35),
  _Blob(4, 2, _br, 0.744, 1, 180, 32),
  _Blob(5, 3, _br, 0.55, 1, 85, 26),
  _Blob(6, 1, _tr, 0.939, 0, 74, 32),
  _Blob(7, 2, _tr, 1, 0.271, 26, 42),
  _Blob(8, 3, _tr, 1, 0.271, 52, 48),
];

const List<_Blob> _wash = [
  _Blob(0, 1, _tl, 0.33, -0.074, 65, 35),
  _Blob(1, 2, _tl, 0.12, -0.05, 55, 30),
  _Blob(2, 3, _bl, 0.021, 0.683, 35, 65),
  _Blob(3, 1, _bl, 0.021, 0.683, 15, 30),
  _Blob(4, 2, _br, 0.744, 1, 173, 28),
  _Blob(5, 3, _br, 0.55, 1, 80, 22),
  _Blob(6, 1, _tr, 0.939, 0, 69, 28),
  _Blob(7, 2, _tr, 1, 0.271, 22, 38),
  _Blob(8, 3, _tr, 1, 0.271, 47, 44),
];

const List<_Blob> _innerBloom = [
  _Blob(0, 1, _tl, 0.33, -0.074, 84, 48),
  _Blob(1, 2, _tl, 0.12, -0.05, 72, 42),
  _Blob(2, 3, _bl, 0.021, 0.683, 48, 84),
  _Blob(4, 2, _br, 0.744, 1, 216, 38),
  _Blob(5, 3, _br, 0.55, 1, 102, 31),
  _Blob(6, 1, _tr, 0.939, 0, 89, 38),
  _Blob(8, 3, _tr, 1, 0.271, 62, 58),
];

const List<Color> _palette = [
  brandKeyJade,
  brandKeyLime,
  brandKeyJade,
  brandKeyBlueLight,
  brandKeyBlue,
  brandKeyBlueLight,
  brandKeyBlueLight,
  brandKeyJade,
  brandKeyBlue,
];

class _Look {
  final double stroke, glow, bloom, brightness, saturation;

  const _Look(this.stroke, this.glow, this.bloom, this.brightness,
      this.saturation);
}

const _Look _insideDark = _Look(1.54, 0.44, 0.66, 1, 1.2);
const _Look _insideLight = _Look(0.9, 0.4, 0.8, 0.8, 1.4);

class _Breath {
  final double sp, dr, op, gh, bs, ss, ghs;
  const _Breath(this.sp, this.dr, this.op, this.gh, this.bs, this.ss, this.ghs);
}

const _Breath _breathInsideDark = _Breath(0.28, 33, 0.48, 0.34, 1.9, 2.6, 2.4);
const _Breath _breathInsideLight = _Breath(0.28, 40, 0.45, 0.22, 2.6, 4.6, 5.5);

const double _tunedWidth = 250, _tunedHeight = 94;

const double _hold = 0.35;

double _pingPong(double phase) => (1 - math.cos(2 * math.pi * phase)) / 2;

double _osc(double t, double a, double b, double period, [double delay = 0]) =>
    a + (b - a) * _pingPong((t - delay) / period);

class _Now {
  final List<double> bw = [1, 1, 1, 1], bh = [1, 1, 1, 1];
  final List<double> bx = [0, 0, 0, 0], by = [0, 0, 0, 0];
  final List<double> op = [1, 1, 1, 1];
  double gh = 1;
  double _at = double.nan;

  void at(_Breath p, double t) {
    if (t == _at) return;
    _at = t;
    final sp = p.sp, dr = p.dr, bs = p.bs, ss = p.ss;
    bw[1] = _osc(t, 1 - sp, 1 + sp * 1.1, ss * 0.9);
    bh[1] = _osc(t, 1 + sp * 0.9, 1 - sp * 0.85, ss * 1.26);
    bx[1] = _osc(t, -dr, dr * 0.9, bs * 1.6);
    by[1] = _osc(t, dr * 0.55, -dr * 0.7, bs * 1.6);
    bw[2] = _osc(t, 1 + sp, 1 - sp * 0.85, ss * 1.1);
    bh[2] = _osc(t, 1 - sp * 0.8, 1 + sp * 1.05, ss * 0.81);
    bx[2] = _osc(t, dr * 0.8, -dr * 0.9, bs * 1.88);
    by[2] = _osc(t, -dr, dr * 0.65, bs * 1.88);
    bw[3] = _osc(t, 1 - sp * 0.6, 1 + sp * 1.15, ss * 0.98);
    bh[3] = _osc(t, 1 + sp * 0.75, 1 - sp, ss * 1.4);
    bx[3] = _osc(t, -dr * 0.6, dr, bs * 1.45);
    by[3] = _osc(t, -dr * 0.85, dr * 0.45, bs * 1.45);
    gh = _osc(t, 1 - p.gh, 1 + p.gh, p.ghs);
    op[_tl] = _osc(t, 1 - p.op, 1, bs);
    op[_tr] = _osc(t, 1 - p.op, 1, bs * 1.32, bs * 0.28);
    op[_bl] = _osc(t, 1 - p.op, 1, bs * 0.84, bs * 0.55);
    op[_br] = _osc(t, 1 - p.op, 1, bs * 1.58, bs * 0.83);
  }
}

class _Beam {
  double _radius = 0, _ratio = 1;
  bool _dark = true;

  int version = 0;

  final _Now _insideNow = _Now();
  final Paint _blobPaint = Paint();
  final Paint _layerPaint = Paint();
  final Paint _maskPaint = Paint()..blendMode = BlendMode.dstIn;
  final Paint _fadePaint = Paint();

  List<ui.Shader>? _insideShaders;
  ui.Shader? _cornerShader;
  ui.Shader? _fadeDown, _fadeAcross;
  ui.Image? _innerGlow;
  Path? _ringPath;
  Size _madeFor = Size.zero;

  _Look get _inside => _dark ? _insideDark : _insideLight;
  _Breath get _insideBreath => _dark ? _breathInsideDark : _breathInsideLight;

  void set(
      {required double radius, required bool dark, required double ratio}) {
    if (radius == _radius && dark == _dark && ratio == _ratio) return;
    _radius = radius;
    _dark = dark;
    _ratio = ratio;
    version++;
    _forget();
  }

  void _forget() {
    for (final s in [...?_insideShaders]) {
      s.dispose();
    }
    _insideShaders = null;
    _cornerShader?.dispose();
    _cornerShader = null;
    _forgetSized();
  }

  void _forgetSized() {
    _fadeDown?.dispose();
    _fadeAcross?.dispose();
    _fadeDown = _fadeAcross = null;
    _innerGlow?.dispose();
    _innerGlow = null;
    _ringPath = null;
  }

  void dispose() => _forget();

  double _arrival(double t) => Curves.ease.transform((t / 0.6).clamp(0, 1));

  double _insideX(Size size) =>
      math.sqrt(math.min(1, size.width / _tunedWidth));
  double _insideY(Size size) =>
      math.sqrt(math.min(1, size.height / _tunedHeight));

  static Color _graded(Color c, _Look look) {
    double unit(double v) => v.clamp(0.0, 1.0);
    final b = look.brightness, s = look.saturation;
    final r = unit(c.r * b), g = unit(c.g * b), bl = unit(c.b * b);
    const lr = 0.213, lg = 0.715, lb = 0.072;
    final grey = (lr * r + lg * g + lb * bl) * (1 - s);
    return Color.from(
        alpha: 1,
        red: unit(grey + s * r),
        green: unit(grey + s * g),
        blue: unit(grey + s * bl));
  }

  static ui.Shader _unit(Color c) => ui.Gradient.radial(
      Offset.zero, 1, [c, c.withValues(alpha: 0)]);

  List<ui.Shader> _shaders(_Look look) =>
      [for (final c in _palette) _unit(_graded(c, look))];

  List<ui.Shader> get _insideColours => _insideShaders ??= _shaders(_inside);

  static const Rect _unitSquare = Rect.fromLTRB(-1, -1, 1, 1);

  void _blob(Canvas canvas, ui.Shader shader, double alpha, double cx,
      double cy, double rx, double ry) {
    if (rx < 0.25 || ry < 0.25 || alpha <= 0) return;
    canvas.save();
    canvas.translate(cx, cy);
    canvas.scale(rx, ry);
    _blobPaint
      ..shader = shader
      ..color = brandWordmarkInk.withValues(alpha: math.min(alpha, 1));
    canvas.drawRect(_unitSquare, _blobPaint);
    canvas.restore();
  }

  void _live(Canvas canvas, Rect on, List<_Blob> blobs, List<ui.Shader> colours,
      _Now now, double sx, double sy) {
    for (var i = blobs.length - 1; i >= 0; i--) {
      final b = blobs[i];
      final rx = b.w * now.bw[b.region] * sx;
      final ry = b.h * now.bh[b.region] * now.gh * sy;
      var dx = now.bx[b.region], dy = now.by[b.region];
      dx *= sx;
      dy *= sy;
      if (b.y <= 0.05) {
        dy = _eased(dy, ry * _hold);
      } else if (b.y >= 0.95) {
        dy = -_eased(-dy, ry * _hold);
      } else if (b.x <= 0.5) {
        dx = _eased(dx, rx * _hold);
      } else {
        dx = -_eased(-dx, rx * _hold);
      }
      _blob(canvas, colours[b.colour], now.op[b.quad],
          on.left + on.width * b.x + dx, on.top + on.height * b.y + dy, rx, ry);
    }
  }

  static double _eased(double inward, double limit) => inward <= 0 || limit <= 0
      ? math.min(inward, 0)
      : limit * (1 - math.exp(-inward / limit));

  void _still(Canvas canvas, Rect on, List<_Blob> blobs,
      List<ui.Shader> colours, double alpha, double sx, double sy) {
    for (var i = blobs.length - 1; i >= 0; i--) {
      final b = blobs[i];
      _blob(canvas, colours[b.colour], alpha, on.left + on.width * b.x,
          on.top + on.height * b.y, b.w * sx, b.h * sy);
    }
  }

  void _clipToRing(Canvas canvas, RRect outer) => canvas.clipPath(_ringPath ??=
      (Path()
        ..fillType = PathFillType.evenOdd
        ..addRRect(outer)
        ..addRRect(outer.deflate(1))));

  Paint _fadedTo(double opacity) => _layerPaint
    ..color = brandWordmarkInk.withValues(alpha: opacity.clamp(0.0, 1.0));

  void _makeFor(Size size) {
    if (size == _madeFor) return;
    _madeFor = size;
    _forgetSized();
  }

  ui.Image _picture(Size size, void Function(Canvas) draw) {
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder)..scale(_ratio);
    draw(canvas);
    final picture = recorder.endRecording();
    final image = picture.toImageSync(
        (size.width * _ratio).ceil(), (size.height * _ratio).ceil());
    picture.dispose();
    return image;
  }

  ui.Image _innerGlowFor(Size size) => _innerGlow ??= _picture(size, (canvas) {
        final box = Offset.zero & size;
        final outer = RRect.fromRectAndRadius(box, Radius.circular(_radius));
        const blur = 8.0;
        _clipToRing(canvas, outer);
        canvas.saveLayer(
            null,
            Paint()
              ..imageFilter = ui.ImageFilter.blur(sigmaX: blur, sigmaY: blur));
        canvas.clipRRect(outer);
        _still(canvas, box, _innerBloom, _insideColours,
            1 - _insideBreath.op * 0.5, _insideX(size), _insideY(size));
        canvas.restore();
      });

  void paintFront(Canvas canvas, Size size, double t) {
    _makeFor(size);
    final box = Offset.zero & size;
    final outer = RRect.fromRectAndRadius(box, Radius.circular(_radius));
    final arrive = _arrival(t);

    final look = _inside;
    final now = _insideNow..at(_insideBreath, t);
    final colours = _insideColours;

    canvas.save();
    canvas.clipRRect(outer);
    canvas.saveLayer(box, _fadedTo(look.glow * arrive));
    _live(canvas, box, _wash, colours, now, _insideX(size), _insideY(size));
    final corner = _cornerShader ??=
        _unit(_dark ? brandWordmarkPaper : brandWordmarkInk);
    final cornerAlpha = _dark ? 0.18 : 0.08;
    _blob(canvas, corner, cornerAlpha * now.op[_tl], 0, 0, 42, 42);
    _blob(canvas, corner, cornerAlpha * now.op[_tr], size.width, 0, 42, 42);
    _blob(canvas, corner, cornerAlpha * now.op[_bl], 0, size.height, 42, 42);
    _blob(canvas, corner, cornerAlpha * now.op[_br], size.width,
        size.height, 42, 42);
    _clearMiddle(canvas, box);
    canvas.restore();
    canvas.restore();

    canvas.save();
    _clipToRing(canvas, outer);
    canvas.saveLayer(box, _fadedTo(look.stroke * arrive));
    _live(canvas, box, _ring, colours, now, _insideX(size), _insideY(size));
    canvas.restore();
    canvas.drawImageRect(
        _innerGlowFor(size),
        Rect.fromLTWH(0, 0, _innerGlow!.width.toDouble(),
            _innerGlow!.height.toDouble()),
        box,
        _fadedTo(look.bloom * arrive));
    canvas.restore();
  }

  void _clearMiddle(Canvas canvas, Rect box) {
    final reach = math.min(28.0, box.shortestSide * 0.45);
    ui.Shader fade(Offset from, Offset to, double extent) =>
        ui.Gradient.linear(from, to, [
          brandWordmarkPaper,
          brandWordmarkPaper.withValues(alpha: 0),
          brandWordmarkPaper.withValues(alpha: 0),
          brandWordmarkPaper,
        ], [
          0,
          reach / extent,
          1 - reach / extent,
          1
        ]);
    canvas.saveLayer(box, _maskPaint);
    canvas.drawRect(
        box,
        _fadePaint
          ..shader = _fadeDown ??=
              fade(box.topLeft, box.bottomLeft, box.height));
    canvas.drawRect(
        box,
        _fadePaint
          ..shader = _fadeAcross ??=
              fade(box.topLeft, box.topRight, box.width));
    canvas.restore();
  }
}
