// The boot splash: a picture with Lumit's words on it, shown in a window of
// its own while everything Lumit loads at start-up is loaded.
//
// The window is the picture's shape. Its see-through pixels are see-through on
// the desktop too, so a picture can reach outside the card. Dart paints the
// whole thing and hands the runner finished pixels (lumit/window "splash"), so
// the three runners only have to put a bitmap on screen, and the picture and
// the words are drawn once, here.
//
// Lumit's own picture is a slow, looping card of colour (splash_field.dart),
// in the brand's green and blue or in the theme's colours. A `splash.png`
// beside the settings file is used in its place, at the template's size (640
// by 500, or a multiple). The words always go in the same places, so a
// home-made picture leaves those parts quiet.

import 'dart:async';
import 'dart:io' hide Platform;
import 'dart:ui' as ui;

import 'package:flutter/painting.dart' show HSLColor;
import 'package:flutter/services.dart';
import 'package:flutter_svg/flutter_svg.dart';

import '../state/workspace.dart';
import '../theme/brand.dart';
import '../theme/theme.dart';
import 'splash_field.dart';
import 'splash_pro_badge.dart';
import 'splash_raise.dart';
import 'wordmark.dart';
import 'package:lumit_flutter/state/page.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/page_web.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// The template, in logical pixels. The picture fills the canvas, and the card
/// it is drawn round sits 70 in from every edge, at 70, 70, 500 by 360.
const ui.Size splashCanvas = ui.Size(640, 500);
const ui.Rect _card = ui.Rect.fromLTWH(70, 70, 500, 360);
const ui.Offset _wordmarkAt = ui.Offset(104, 316);
const double _wordmarkHeight = 46;
const double _versionRight = 536, _versionBaseline = 104;
const double _lineLeft = 104, _lineRight = 536, _lineBaseline = 394;
const double _barTop = 404, _barHeight = 3;
const double _textSize = 12;

class BootSplash {
  BootSplash._(this._scale, this._art, this._wordmark, this._version,
      LumitTheme? theme, this._still, this._pro)
      : _light = theme?.mode == ThemeMode2.light,
        _ink = theme?.mode == ThemeMode2.light
            ? brandWordmarkInk
            : brandWordmarkPaper,
        _ramp = _rampFor(theme),
        _round = theme?.tokens.rLg ?? 14,
        _lightA = theme == null
            ? brandKeyJade
            : theme.mode == ThemeMode2.light
                ? ui.Color.lerp(theme.accent, brandWordmarkInk, 0.3)!
                : theme.accent,
        _lightB = theme == null
            ? brandKeyBlueLight
            : theme.mode == ThemeMode2.light
                ? theme.accent
                : ui.Color.lerp(theme.accent, brandWordmarkPaper, 0.45)!;

  static const _channel = MethodChannel('lumit/window');

  static bool _over = false;
  static BootSplash? _current;
  static bool get isUp => _current != null;

  final double _scale;
  final ui.Image? _art;
  final PictureInfo? _wordmark;
  final String _version;

  final ui.Color _lightA, _lightB;

  final SplashRamp _ramp;
  final double _round;
  final bool _still;

  final bool _pro;

  final bool _light;
  final ui.Color _ink;

  final Stopwatch _clock = Stopwatch()..start();
  Timer? _ticker;
  Uint8List? _pixels;
  ui.Image? _field;

  String _step = '';
  String _detail = '';
  double _fraction = 0;

  bool _drawing = false, _again = false, _closed = false;
  DateTime _last = DateTime.fromMillisecondsSinceEpoch(0);
  Timer? _waiting;

  /// Put the splash up, or null where the runner has no splash window (a
  /// start into the tray, or a platform that can't) and Lumit starts without
  /// one.
  ///
  /// [theme] colours the card in place of Lumit's own green and blue.
  static Future<BootSplash?> open(
      {required String version,
      required String step,
      LumitTheme? theme,
      bool still = false,
      bool pro = false}) async {
    try {
      final scale = await _channel.invokeMethod<double>('splashScale');
      if (_over || scale == null || scale <= 0) return null;
      final splash = BootSplash._(
          scale, await _picture(), await _lettering(theme?.mode == ThemeMode2.light), version, theme, still, pro)
        .._step = step;
      if (!await splash._draw()) return null;
      if (_over) {
        splash._closed = true;
        splash._field?.dispose();
        splash._field = null;
        return null;
      }
      if (!still && splash._art == null) {
        splash._ticker = Timer.periodic(
            const Duration(milliseconds: 33), (_) => splash._schedule());
      }
      return _current = splash;
    } catch (_) {
      return null;
    }
  }

  /// Say what is being loaded now. [fraction] is how far the whole start-up
  /// has got, 0 to 1, and only ever moves forwards.
  void say(String step, {String detail = '', double? fraction}) {
    _step = step;
    _detail = detail;
    if (fraction != null && fraction > _fraction) {
      _fraction = fraction.clamp(0, 1);
    }
    _schedule();
  }

  /// Take the splash down, if there is one, and let the main window show.
  /// Said whether or not a splash went up: the macOS window waits for it.
  static Future<void> handOver() async {
    _over = true;
    final splash = _current;
    _current = null;
    splash?._closed = true;
    splash?._waiting?.cancel();
    splash?._ticker?.cancel();
    splash?._field?.dispose();
    splash?._field = null;
    pageReady();
    try {
      await _channel.invokeMethod<void>('splashClose');
    } catch (_) {}
  }

  /// At most about 30 pictures a second, however fast the lines come.
  void _schedule() {
    if (_closed || _waiting != null) return;
    if (_drawing) {
      _again = true;
      return;
    }
    final wait =
        const Duration(milliseconds: 33) - DateTime.now().difference(_last);
    _waiting = Timer(wait.isNegative ? Duration.zero : wait, () {
      _waiting = null;
      unawaited(_draw());
    });
  }

  /// Paint the splash and hand it to the runner. False if it didn't show.
  Future<bool> _draw() async {
    if (_closed || _over) return false;
    _drawing = true;
    _last = DateTime.now();
    try {
      final width = (splashCanvas.width * _scale).round();
      final height = (splashCanvas.height * _scale).round();
      if (_art == null) await _drawField();
      if (_closed) return false;
      final picture = _paint();
      final image = await picture.toImage(width, height);
      picture.dispose();
      // Premultiplied RGBA, which is what every runner's window wants.
      final bytes = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
      image.dispose();
      if (bytes == null || _closed || _over) return false;
      return await _channel.invokeMethod<bool>('splash', {
            'width': width,
            'height': height,
            'bytes': bytes.buffer
                .asUint8List(bytes.offsetInBytes, bytes.lengthInBytes),
          }) ??
          false;
    } finally {
      _drawing = false;
      if (_again) {
        _again = false;
        _schedule();
      }
    }
  }

  Future<void> _drawField() async {
    final phase = _still
        ? 0.0
        : (_clock.elapsedMilliseconds / 1000 / splashLoopSeconds) % 1;
    final w = _card.width.round(), h = _card.height.round();
    final pixels = _pixels =
        splashField(w, h, phase, _ramp, deepBelow: !_light, out: _pixels);
    final done = Completer<ui.Image>();
    ui.decodeImageFromPixels(pixels, w, h, ui.PixelFormat.rgba8888, done.complete);
    final next = await done.future;
    if (_closed) {
      next.dispose();
      return;
    }
    _field?.dispose();
    _field = next;
  }

  ui.Picture _paint() {
    final recorder = ui.PictureRecorder();
    final canvas = ui.Canvas(recorder)..scale(_scale);
    final art = _art;
    if (art != null) {
      canvas.drawImageRect(
          art,
          ui.Rect.fromLTWH(0, 0, art.width.toDouble(), art.height.toDouble()),
          ui.Offset.zero & splashCanvas,
          ui.Paint()..filterQuality = ui.FilterQuality.medium);
    } else {
      _paintCard(canvas);
    }

    final wordmark = _wordmark;
    if (wordmark != null) {
      final box = ui.Rect.fromLTWH(
          _wordmarkAt.dx,
          _wordmarkAt.dy,
          wordmark.size.width * _wordmarkHeight / wordmark.size.height,
          _wordmarkHeight);
      paintRaised(canvas, box, _light, () {
        canvas.save();
        canvas.translate(_wordmarkAt.dx, _wordmarkAt.dy);
        canvas.scale(_wordmarkHeight / wordmark.size.height);
        canvas.drawPicture(wordmark.picture);
        canvas.restore();
      });
      if (_pro) {
        paintSplashProBadge(
            canvas,
            _wordmarkAt.dx +
                wordmark.size.width * _wordmarkHeight / wordmark.size.height +
                12,
            _wordmarkAt.dy + _wordmarkHeight / 2);
      }
    }

    final quiet = _ink.withValues(alpha: 0.62);
    final version =
        _text(_version, quiet, ui.FontWeight.w400, 200, ui.TextAlign.right);
    canvas.drawParagraph(
        version,
        ui.Offset(_versionRight - 200,
            _versionBaseline - version.alphabeticBaseline));

    final step = _text(_step, _ink, ui.FontWeight.w500,
        _lineRight - _lineLeft, ui.TextAlign.left);
    final stepWidth = step.longestLine;
    canvas.drawParagraph(
        step, ui.Offset(_lineLeft, _lineBaseline - step.alphabeticBaseline));
    final room = _lineRight - _lineLeft - stepWidth - 24;
    if (_detail.isNotEmpty && room > 0) {
      final detail = _text(_detail, _ink.withValues(alpha: 0.6),
          ui.FontWeight.w400, room, ui.TextAlign.right);
      canvas.drawParagraph(
          detail,
          ui.Offset(
              _lineRight - room, _lineBaseline - detail.alphabeticBaseline));
    }

    const track =
        ui.Rect.fromLTRB(_lineLeft, _barTop, _lineRight, _barTop + _barHeight);
    const round = ui.Radius.circular(_barHeight / 2);
    canvas.drawRRect(ui.RRect.fromRectAndRadius(track, round),
        ui.Paint()..color = _ink.withValues(alpha: 0.1));
    if (_fraction > 0) {
      final fill = ui.Rect.fromLTWH(
          track.left, track.top, track.width * _fraction, track.height);
      canvas.drawRRect(
          ui.RRect.fromRectAndRadius(fill, round),
          ui.Paint()
            ..shader = ui.Gradient.linear(
                track.centerLeft, track.centerRight, [_lightA, _lightB]));
    }
    return recorder.endRecording();
  }

  void _paintCard(ui.Canvas canvas) {
    final shape =
        ui.RRect.fromRectAndRadius(_card, ui.Radius.circular(_round));
    canvas.drawRRect(
        shape.shift(const ui.Offset(0, 10)),
        ui.Paint()
          ..color = brandWordmarkInk.withValues(alpha: 0.55)
          ..maskFilter = const ui.MaskFilter.blur(ui.BlurStyle.normal, 18));
    canvas.save();
    canvas.clipRRect(shape);
    final field = _field;
    if (field != null) {
      canvas.drawImageRect(
          field,
          ui.Rect.fromLTWH(0, 0, field.width.toDouble(), field.height.toDouble()),
          _card,
          ui.Paint()..filterQuality = ui.FilterQuality.medium);
    }
    if (!_light) {
      canvas.drawRect(
          _card,
          ui.Paint()
            ..shader = ui.Gradient.linear(
                _card.bottomCenter.translate(0, -150), _card.bottomCenter, [
              brandWordmarkInk.withValues(alpha: 0),
              brandWordmarkInk.withValues(alpha: 0.5),
            ]));
      final corner = ui.Offset(_card.right - 30, _card.top + 34);
      canvas.drawCircle(
          corner,
          110,
          ui.Paint()
            ..shader = ui.Gradient.radial(corner, 110, [
              brandWordmarkInk.withValues(alpha: 0.3),
              brandWordmarkInk.withValues(alpha: 0),
            ]));
    }
    canvas.restore();
    canvas.drawRRect(
        shape.deflate(0.5),
        ui.Paint()
          ..style = ui.PaintingStyle.stroke
          ..strokeWidth = 1
          ..color = _ink.withValues(alpha: 0.07));
  }

  static SplashRamp _rampFor(LumitTheme? theme) {
    int rgb(ui.Color c) => c.toARGB32();
    ui.Color mix(ui.Color a, ui.Color b, double t) => ui.Color.lerp(a, b, t)!;
    if (theme == null) {
      return [
        rgb(mix(brandWordmarkInk, brandKeyBlue, 0.35)),
        rgb(brandKeyBlue),
        rgb(brandKeyJade),
        rgb(brandKeyBlueLight),
        rgb(mix(brandKeyBlueLight, brandWordmarkPaper, 0.3)),
      ];
    }
    final accent = theme.accent;
    final hsl = HSLColor.fromColor(accent);
    final onward = (hsl.hue + 40) % 360;
    final partner = hsl
        .withHue(onward >= 55 && onward <= 110 ? (hsl.hue + 330) % 360 : onward)
        .withLightness((hsl.lightness + 0.08).clamp(0.45, 0.8))
        .toColor();
    const paper = brandWordmarkPaper;
    if (theme.mode == ThemeMode2.light) {
      return [
        rgb(mix(accent, paper, 0.12)),
        rgb(mix(accent, paper, 0.42)),
        rgb(mix(partner, paper, 0.62)),
        rgb(mix(accent, paper, 0.82)),
        rgb(mix(paper, partner, 0.1)),
      ];
    }
    final ground = theme.surface0;
    return [
      rgb(mix(ground, accent, 0.30)),
      rgb(mix(ground, accent, 0.75)),
      rgb(accent),
      rgb(partner),
      rgb(mix(partner, paper, 0.3)),
    ];
  }

  static ui.Paragraph _text(String text, ui.Color colour, ui.FontWeight weight,
      double width, ui.TextAlign align) {
    final builder = ui.ParagraphBuilder(ui.ParagraphStyle(
      textAlign: align,
      maxLines: 1,
      ellipsis: '…',
      fontFamily: LumitTheme.fontFamily,
      fontSize: _textSize,
      fontWeight: weight,
    ))
      ..pushStyle(ui.TextStyle(
          color: colour,
          fontFamily: LumitTheme.fontFamily,
          fontFamilyFallback: LumitTheme.fontFamilyFallback,
          fontSize: _textSize,
          fontWeight: weight))
      ..addText(text);
    return builder.build()..layout(ui.ParagraphConstraints(width: width));
  }

  /// The person's own picture if there is one that reads. Null draws
  /// Lumit's card.
  static Future<ui.Image?> _picture() async {
    final own = File('${Workspace.storeFile().parent.path}'
        '${Platform.pathSeparator}splash.png');
    try {
      if (own.existsSync()) return await _decode(await own.readAsBytes());
    } catch (_) {
    }
    return null;
  }

  static Future<ui.Image> _decode(Uint8List bytes) async {
    final codec = await ui.instantiateImageCodec(bytes);
    return (await codec.getNextFrame()).image;
  }

  static Future<PictureInfo?> _lettering(bool onLight) async {
    try {
      return await vg.loadPicture(
          SvgAssetLoader(lumitWordmarkAsset,
              theme: SvgTheme(
                  currentColor:
                      onLight ? brandWordmarkInk : brandWordmarkPaper)),
          null);
    } catch (_) {
      return null;
    }
  }
}
