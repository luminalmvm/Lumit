import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ValueListenable, ValueNotifier;
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';

import '../theme/brand.dart';
import '../theme/theme.dart';
import 'controls.dart';

const String borderBeamNotice =
    'The pulse looks are ported from border-beam, https://libraries.dev/beam. '
    'Copyright (c) 2026 Jakub Antalik. MIT licence: permission is granted, free '
    'of charge, to any person obtaining a copy of this software and associated '
    'documentation files to deal in the software without restriction, including '
    'without limitation the rights to use, copy, modify, merge, publish, '
    'distribute, sublicense, and/or sell copies, subject to the following '
    'conditions: the above copyright notice and this permission notice shall be '
    'included in all copies or substantial portions of the software. The '
    'software is provided "as is", without warranty of any kind, express or '
    'implied, including but not limited to the warranties of merchantability, '
    'fitness for a particular purpose and noninfringement. In no event shall the '
    'authors or copyright holders be liable for any claim, damages or other '
    'liability, whether in an action of contract, tort or otherwise, arising '
    'from, out of or in connection with the software or the use or other '
    'dealings in the software.';

enum BeamMode { inside, outside, both }

class BorderBeam extends StatefulWidget {
  final Widget? child;
  final BeamMode mode;
  final double radius;

  final Color? fill, edge;

  final double strength;

  const BorderBeam({
    super.key,
    this.child,
    this.mode = BeamMode.both,
    required this.radius,
    this.fill,
    this.edge,
    this.strength = 1,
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
      mode: widget.mode,
      radius: widget.radius,
      dark: t.mode == ThemeMode2.dark,
      ratio: MediaQuery.maybeDevicePixelRatioOf(context) ?? 1,
    );
    return RepaintBoundary(
      child: CustomPaint(
        painter: _BeamPainter(_beam, _time, widget.strength,
            front: false, fill: widget.fill, edge: widget.edge),
        foregroundPainter: _BeamPainter(_beam, _time, widget.strength,
            front: true, fill: widget.fill, edge: widget.edge),
        child: widget.child,
      ),
    );
  }
}

class _BeamPainter extends CustomPainter {
  final _Beam beam;
  final ValueListenable<double> time;
  final double strength;
  final bool front;
  final Color? fill, edge;

  final int version;

  _BeamPainter(this.beam, this.time, this.strength,
      {required this.front, required this.fill, required this.edge})
      : version = beam.version,
        super(repaint: time);

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    if (front) {
      beam.paintFront(canvas, size, time.value, strength);
    } else {
      beam.paintBehind(canvas, size, time.value, strength, fill, edge);
    }
  }

  @override
  bool shouldRepaint(_BeamPainter old) =>
      old.version != version ||
      old.strength != strength ||
      old.fill != fill ||
      old.edge != edge;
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

const List<_Blob> _outerCore = [
  _Blob(0, 1, _tl, 0.27, 0, 80, 19),
  _Blob(6, 2, _tr, 0.73, -0.01, 74, 11),
  _Blob(7, 3, _tr, 1, 0.33, 15, 44),
  _Blob(8, 1, _br, 1.01, 0.72, 19, 38),
  _Blob(4, 2, _br, 0.67, 1, 84, 13),
  _Blob(1, 3, _bl, 0.24, 1.01, 60, 21),
  _Blob(2, 1, _bl, 0, 0.6, 17, 40),
  _Blob(3, 2, _tl, -0.01, 0.28, 13, 32),
];

const List<_Blob> _outerBloom = [
  _Blob(0, 1, _tl, 0.27, 0.03, 110, 30),
  _Blob(6, 2, _tr, 0.73, 0.01, 100, 20),
  _Blob(7, 3, _tr, 1, 0.33, 26, 62),
  _Blob(8, 1, _br, 1.01, 0.72, 30, 56),
  _Blob(4, 2, _br, 0.67, 0.99, 120, 22),
  _Blob(1, 3, _bl, 0.24, 0.99, 88, 32),
  _Blob(2, 1, _bl, 0, 0.6, 28, 58),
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

  final double glowBlur, bloomBlur;
  const _Look(this.stroke, this.glow, this.bloom, this.brightness,
      this.saturation,
      [this.glowBlur = 0, this.bloomBlur = 8]);
}

const _Look _insideDark = _Look(1.54, 0.44, 0.66, 1, 1.2);
const _Look _insideLight = _Look(0.9, 0.4, 0.8, 0.8, 1.4);
const _Look _outsideDark = _Look(0.94, 0.34, 0.3, 1.15, 1.2, 3, 22.5);
const _Look _outsideLight = _Look(1.96, 1.04, 0.6, 0.8, 1.4, 6, 15);

class _Breath {
  final double sp, dr, op, gh, bs, ss, ghs;
  const _Breath(this.sp, this.dr, this.op, this.gh, this.bs, this.ss, this.ghs);
}

const _Breath _breathInsideDark = _Breath(0.28, 33, 0.48, 0.34, 1.9, 2.6, 2.4);
const _Breath _breathInsideLight = _Breath(0.28, 40, 0.45, 0.22, 2.6, 4.6, 5.5);
const _Breath _breathOutsideDark = _Breath(0.28, 14, 0.46, 0.16, 2.3, 6.4, 2.4);
const _Breath _breathOutsideLight = _Breath(0.36, 19, 0, 0.58, 3.7, 4.6, 3.8);

const double _squeezeX = 0.95, _squeezeY = 0.9;

const double _referenceWidth = 350, _referenceHeight = 140;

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
  BeamMode _mode = BeamMode.both;
  double _radius = 0, _ratio = 1;
  bool _dark = true;

  int version = 0;

  final _Now _insideNow = _Now(), _outsideNow = _Now();
  final Paint _blobPaint = Paint();
  final Paint _layerPaint = Paint();
  final Paint _glowPaint = Paint();
  final Paint _maskPaint = Paint()..blendMode = BlendMode.dstIn;
  final Paint _fadePaint = Paint();
  final Paint _boxPaint = Paint();
  final Paint _edgePaint = Paint()
    ..style = PaintingStyle.stroke
    ..strokeWidth = 1;

  List<ui.Shader>? _insideShaders, _outsideShaders;
  ui.Shader? _cornerShader;
  ui.Shader? _fadeDown, _fadeAcross;
  ui.Image? _halo, _innerGlow;
  Path? _ringPath;
  Size _madeFor = Size.zero;

  _Look get _inside => _dark ? _insideDark : _insideLight;
  _Look get _outside => _dark ? _outsideDark : _outsideLight;
  _Breath get _insideBreath => _dark ? _breathInsideDark : _breathInsideLight;
  _Breath get _outsideBreath =>
      _dark ? _breathOutsideDark : _breathOutsideLight;

  void set(
      {required BeamMode mode,
      required double radius,
      required bool dark,
      required double ratio}) {
    if (mode == _mode && radius == _radius && dark == _dark && ratio == _ratio) {
      return;
    }
    _mode = mode;
    _radius = radius;
    _dark = dark;
    _ratio = ratio;
    version++;
    _forget();
  }

  void _forget() {
    for (final s in [...?_insideShaders, ...?_outsideShaders]) {
      s.dispose();
    }
    _insideShaders = _outsideShaders = null;
    _cornerShader?.dispose();
    _cornerShader = null;
    _glowPaint.imageFilter = null;
    _forgetSized();
  }

  void _forgetSized() {
    _fadeDown?.dispose();
    _fadeAcross?.dispose();
    _fadeDown = _fadeAcross = null;
    _halo?.dispose();
    _innerGlow?.dispose();
    _halo = _innerGlow = null;
    _ringPath = null;
  }

  void dispose() => _forget();

  double _arrival(double t) => Curves.ease.transform((t / 0.6).clamp(0, 1));

  double _insideX(Size size) =>
      math.sqrt(math.min(1, size.width / _tunedWidth));
  double _insideY(Size size) =>
      math.sqrt(math.min(1, size.height / _tunedHeight));

  double _scaleX(Size size) => (size.width / _referenceWidth).clamp(0.35, 4.0);
  double _scaleY(Size size) =>
      (size.height / _referenceHeight).clamp(0.35, 4.0);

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
  List<ui.Shader> get _outsideColours =>
      _outsideShaders ??= _shaders(_outside);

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
      _Now now, double sx, double sy,
      {bool held = false}) {
    for (var i = blobs.length - 1; i >= 0; i--) {
      final b = blobs[i];
      final rx = b.w * now.bw[b.region] * sx;
      final ry = b.h * now.bh[b.region] * now.gh * sy;
      var dx = now.bx[b.region], dy = now.by[b.region];
      if (held) {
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

  void _squeeze(Canvas canvas, Rect box) {
    canvas.translate(box.center.dx, box.center.dy);
    canvas.scale(_squeezeX, _squeezeY);
    canvas.translate(-box.center.dx, -box.center.dy);
  }

  void _makeFor(Size size) {
    if (size == _madeFor) return;
    _madeFor = size;
    _forgetSized();
  }

  double get _haloReach => 30 + _outside.bloomBlur * 3;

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

  ui.Image _haloFor(Size size) {
    final reach = _haloReach;
    return _halo ??= _picture(
        Size(size.width + reach * 2, size.height + reach * 2), (canvas) {
      final box = Offset(reach, reach) & size;
      final grown = box.inflate(30);
      final blur = _outside.bloomBlur;
      _squeeze(canvas, box);
      canvas.saveLayer(null,
          Paint()..imageFilter = ui.ImageFilter.blur(sigmaX: blur, sigmaY: blur));
      canvas.clipRRect(
          RRect.fromRectAndRadius(grown, Radius.circular(_radius + 30)));
      _still(canvas, grown, _outerBloom, _outsideColours,
          1 - _outsideBreath.op * 0.5, _scaleX(size), _scaleY(size));
      canvas.restore();
    });
  }

  ui.Image _innerGlowFor(Size size) => _innerGlow ??= _picture(size, (canvas) {
        final box = Offset.zero & size;
        final outer = RRect.fromRectAndRadius(box, Radius.circular(_radius));
        final blur = _inside.bloomBlur;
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

  void paintBehind(Canvas canvas, Size size, double t, double strength,
      Color? fill, Color? edge) {
    _makeFor(size);
    final box = Offset.zero & size;
    final outer = RRect.fromRectAndRadius(box, Radius.circular(_radius));

    if (_mode != BeamMode.inside) {
      final look = _outside;
      final arrive = _arrival(t) * strength;
      final now = _outsideNow..at(_outsideBreath, t);

      final grown = box.inflate(10);
      final blur = look.glowBlur;
      canvas.save();
      _squeeze(canvas, box);
      canvas.saveLayer(
          grown.inflate(blur * 3 + 1),
          _glowPaint
            ..imageFilter ??= ui.ImageFilter.blur(sigmaX: blur, sigmaY: blur)
            ..color = brandWordmarkInk
                .withValues(alpha: (look.glow * arrive).clamp(0.0, 1.0)));
      canvas.clipRRect(
          RRect.fromRectAndRadius(grown, Radius.circular(_radius + 10)));
      _live(canvas, grown, _outerCore, _outsideColours, now, _scaleX(size),
          _scaleY(size));
      canvas.restore();
      canvas.restore();

      final reach = _haloReach;
      final halo = _haloFor(size);
      canvas.drawImageRect(
          halo,
          Rect.fromLTWH(0, 0, halo.width.toDouble(), halo.height.toDouble()),
          box.inflate(reach),
          _fadedTo(look.bloom * arrive));
    }

    if (fill != null) canvas.drawRRect(outer, _boxPaint..color = fill);
    if (edge != null) {
      canvas.drawRRect(outer.deflate(0.5), _edgePaint..color = edge);
    }
  }

  void paintFront(Canvas canvas, Size size, double t, double strength) {
    _makeFor(size);
    final box = Offset.zero & size;
    final outer = RRect.fromRectAndRadius(box, Radius.circular(_radius));
    final arrive = _arrival(t) * strength;

    if (_mode != BeamMode.outside) {
      final look = _inside;
      final now = _insideNow..at(_insideBreath, t);
      final colours = _insideColours;

      canvas.save();
      canvas.clipRRect(outer);
      canvas.saveLayer(box, _fadedTo(look.glow * arrive));
      _live(canvas, box, _wash, colours, now, _insideX(size), _insideY(size),
          held: true);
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
      _live(canvas, box, _ring, colours, now, _insideX(size), _insideY(size),
          held: true);
      canvas.restore();
      canvas.drawImageRect(
          _innerGlowFor(size),
          Rect.fromLTWH(0, 0, _innerGlow!.width.toDouble(),
              _innerGlow!.height.toDouble()),
          box,
          _fadedTo(look.bloom * arrive));
      canvas.restore();
    }

    if (_mode != BeamMode.inside) {
      final look = _outside;
      final now = _outsideNow..at(_outsideBreath, t);
      canvas.save();
      _clipToRing(canvas, outer);
      canvas.saveLayer(box, _fadedTo(look.stroke * arrive));
      _live(canvas, box, _outerCore, _outsideColours, now, _scaleX(size),
          _scaleY(size));
      canvas.restore();
      canvas.restore();
    }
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
