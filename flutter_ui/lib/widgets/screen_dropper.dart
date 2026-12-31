// The colour picker's eyedropper: a colour lifted off anything in the window
// by its pixels on screen.
//
// It reads the window and not the engine because a picker is often open where
// the Viewer's own dropper (state/dropper.dart) cannot reach: over a dialogue
// such as New Solid, or wanting a colour that is only on a panel.

import 'dart:async';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart' show kSecondaryMouseButton;
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../theme/theme.dart';
import 'colour_picker.dart' show formatHex;
import 'controls.dart';
import 'escape_ladder.dart';

/// The boundary around the whole window's picture, popups and dialogues
/// included. The shell puts it on its outermost repaint boundary.
final GlobalKey windowPictureKey = GlobalKey(debugLabel: 'window-picture');

/// The colour of the window's pixel under [global], a window position, or
/// null when there is no picture to read there.
Future<Color?> readWindowPixel(Offset global, double pixelRatio) async {
  final boundary = windowPictureKey.currentContext?.findRenderObject();
  if (boundary is! RenderRepaintBoundary || !boundary.hasSize) return null;
  // The layer rather than the render object, because only the layer takes a
  // rectangle (the Viewer snapshot's note, viewer_panel_frb.dart).
  // ignore: invalid_use_of_protected_member
  final layer = boundary.layer;
  if (layer is! OffsetLayer) return null;
  final local = boundary.globalToLocal(global);
  if (!(Offset.zero & boundary.size).contains(local)) return null;
  final side = 1 / pixelRatio;
  ui.Image? image;
  try {
    image = await layer.toImage(Rect.fromLTWH(local.dx, local.dy, side, side),
        pixelRatio: pixelRatio);
    final bytes = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    if (bytes == null || bytes.lengthInBytes < 4) return null;
    final a = bytes.getUint8(3);
    // Premultiplied, though the window is opaque wherever anything is drawn.
    int un(int c) => a == 0 ? 0 : (c * 255 / a).round().clamp(0, 255);
    return documentColour(un(bytes.getUint8(0)), un(bytes.getUint8(1)),
        un(bytes.getUint8(2)), 0xff);
  } catch (_) {
    return null;
  } finally {
    image?.dispose();
  }
}

Future<Color?> pickColourOnScreen(BuildContext context) {
  final overlay = Overlay.of(context);
  final completer = Completer<Color?>();
  late OverlayEntry entry;
  void finish(Color? colour) {
    if (completer.isCompleted) return;
    completer.complete(colour);
    entry.remove();
  }

  // Over everything, popups and dialogues included, so the click is the
  // pipette's and never the click-away of the picker it came from.
  entry = OverlayEntry(builder: (_) => _ScreenDropper(onDone: finish));
  overlay.insert(entry);
  return completer.future;
}

typedef _WindowPicture = ({
  ByteData bytes,
  int width,
  int height,
  Offset Function(Offset global) pixel,
});

Future<_WindowPicture?> _readWindow(double pixelRatio) async {
  final boundary = windowPictureKey.currentContext?.findRenderObject();
  if (boundary is! RenderRepaintBoundary || !boundary.hasSize) return null;
  ui.Image? image;
  try {
    image = await boundary.toImage(pixelRatio: pixelRatio);
    final bytes = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    if (bytes == null) return null;
    return (
      bytes: bytes,
      width: image.width,
      height: image.height,
      pixel: (global) => boundary.globalToLocal(global) * pixelRatio,
    );
  } catch (_) {
    return null;
  } finally {
    image?.dispose();
  }
}

List<Color> _coloursAlong(_WindowPicture picture, Offset from, Offset to) {
  const count = 65;
  final a = picture.pixel(from), b = picture.pixel(to);
  return [
    for (var i = 0; i < count; i++)
      () {
        final at = Offset.lerp(a, b, i / (count - 1))!;
        final sum = [0, 0, 0];
        for (var dy = -1; dy <= 1; dy++) {
          for (var dx = -1; dx <= 1; dx++) {
            final x = (at.dx.floor() + dx).clamp(0, picture.width - 1);
            final y = (at.dy.floor() + dy).clamp(0, picture.height - 1);
            for (var c = 0; c < 3; c++) {
              sum[c] +=
                  picture.bytes.getUint8((y * picture.width + x) * 4 + c);
            }
          }
        }
        return documentColour((sum[0] / 9).round(), (sum[1] / 9).round(),
            (sum[2] / 9).round(), 0xff);
      }(),
  ];
}

Future<bool> pickLineOnScreen(BuildContext context,
    {required ValueChanged<List<Color>> onLine}) {
  final overlay = Overlay.of(context);
  final completer = Completer<bool>();
  late OverlayEntry entry;
  entry = OverlayEntry(
    builder: (_) => _LineDropper(
      onLine: onLine,
      onDone: (taken) {
        if (completer.isCompleted) return;
        completer.complete(taken);
        entry.remove();
      },
    ),
  );
  overlay.insert(entry);
  return completer.future;
}

class _LineDropper extends StatefulWidget {
  final ValueChanged<List<Color>> onLine;
  final ValueChanged<bool> onDone;
  const _LineDropper({required this.onLine, required this.onDone});

  @override
  State<_LineDropper> createState() => _LineDropperState();
}

class _LineDropperState extends State<_LineDropper> {
  Offset? _from, _to;
  bool _lifted = false;
  _WindowPicture? _picture;
  VoidCallback? _escapeRelease;

  @override
  void initState() {
    super.initState();
    _escapeRelease = EscapeLadder.register(EscapeRung.gesture, () {
      widget.onDone(false);
      return true;
    });
  }

  @override
  void dispose() {
    _escapeRelease?.call();
    super.dispose();
  }

  bool get _drawn => switch ((_from, _to)) {
        (final from?, final to?) => (to - from).distance >= 4,
        _ => false,
      };

  Future<void> _press(PointerDownEvent e) async {
    if (_from != null) return;
    if (e.buttons == kSecondaryMouseButton) return widget.onDone(false);
    setState(() => _from = e.position);
    final picture = await _readWindow(View.of(context).devicePixelRatio);
    if (!mounted) return;
    if (picture == null) return widget.onDone(false);
    _picture = picture;
    _read();
  }

  void _read() {
    final picture = _picture;
    if (picture == null) return;
    if (_drawn) widget.onLine(_coloursAlong(picture, _from!, _to!));
    if (_lifted) widget.onDone(_drawn);
  }

  @override
  Widget build(BuildContext context) => MouseRegion(
        cursor: SystemMouseCursors.precise,
        child: Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: _press,
          onPointerMove: (e) {
            if (_from == null || !mounted) return;
            setState(() => _to = e.position);
            _read();
          },
          onPointerUp: (_) {
            if (_from == null) return;
            _lifted = true;
            _read();
          },
          onPointerCancel: (_) => widget.onDone(false),
          child: CustomPaint(
            size: Size.infinite,
            painter: _LinePainter(
              _drawn ? overlayLocal(context, _from!) : null,
              _drawn ? overlayLocal(context, _to!) : null,
            ),
          ),
        ),
      );
}

class _LinePainter extends CustomPainter {
  final Offset? from, to;
  const _LinePainter(this.from, this.to);

  @override
  void paint(Canvas canvas, Size size) {
    if ((from, to) case (final from?, final to?)) {
      paintLitLine(canvas, from, to);
    }
  }

  @override
  bool shouldRepaint(_LinePainter old) => old.from != from || old.to != to;
}

void paintLitLine(Canvas canvas, Offset from, Offset to) {
  for (final (colour, width) in [
    (documentColour(0, 0, 0, 0xaa), 3.5),
    (documentColour(0xff, 0xff, 0xff, 0xff), 1.5),
  ]) {
    canvas.drawLine(
        from,
        to,
        Paint()
          ..color = colour
          ..strokeWidth = width
          ..strokeCap = StrokeCap.round);
  }
}

class _ScreenDropper extends StatefulWidget {
  final void Function(Color? colour) onDone;
  const _ScreenDropper({required this.onDone});

  @override
  State<_ScreenDropper> createState() => _ScreenDropperState();
}

class _ScreenDropperState extends State<_ScreenDropper> {
  Offset? _at;

  Color? _under;

  bool _reading = false;
  Offset? _next;

  VoidCallback? _escapeRelease;

  @override
  void initState() {
    super.initState();
    // The gesture rung, above the popup's, so Escape puts the pipette away
    // and leaves the picker open.
    _escapeRelease = EscapeLadder.register(EscapeRung.gesture, () {
      widget.onDone(null);
      return true;
    });
  }

  @override
  void dispose() {
    _escapeRelease?.call();
    super.dispose();
  }

  double get _ratio => View.of(context).devicePixelRatio;

  /// Read the pixel under [global] for the tag, one read at a time: a move
  /// that arrives during a read is read next, and any in between are skipped.
  Future<void> _hover(Offset global) async {
    if (_reading) {
      _next = global;
      return;
    }
    _reading = true;
    final colour = await readWindowPixel(global, _ratio);
    _reading = false;
    if (!mounted) return;
    setState(() => _under = colour);
    final next = _next;
    _next = null;
    if (next != null) unawaited(_hover(next));
  }

  Future<void> _pick(Offset global) async {
    final colour = await readWindowPixel(global, _ratio);
    widget.onDone(colour ?? _under);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final at = _at;
    final colour = _under;
    final room = MediaQuery.sizeOf(context);
    return Stack(
      children: [
        Positioned.fill(
          child: MouseRegion(
            cursor: SystemMouseCursors.precise,
            child: Listener(
              behavior: HitTestBehavior.opaque,
              onPointerHover: (e) {
                setState(() => _at = e.localPosition);
                _hover(e.position);
              },
              onPointerDown: (e) {
                if (e.buttons == kSecondaryMouseButton) {
                  widget.onDone(null);
                  return;
                }
                _pick(e.position);
              },
              child: const SizedBox.expand(),
            ),
          ),
        ),
        // The colour under the pointer, beside it rather than under it, so it
        // never covers the pixel being read.
        if (at != null && colour != null)
          Positioned(
            left: at.dx + 120 < room.width ? at.dx + 18 : null,
            right:
                at.dx + 120 < room.width ? null : room.width - at.dx + 18,
            top: at.dy + 60 < room.height ? at.dy + 18 : null,
            bottom:
                at.dy + 60 < room.height ? null : room.height - at.dy + 18,
            child: IgnorePointer(
              child: Container(
                padding: const EdgeInsets.all(4),
                decoration: BoxDecoration(
                  color: t.m.overlay,
                  borderRadius: BorderRadius.circular(t.m.rSm),
                  border: Border.all(color: t.m.inkAt(0)),
                  boxShadow: t.m.popShadow,
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: 18,
                      height: 18,
                      decoration: BoxDecoration(
                        color: colour,
                        borderRadius:
                            BorderRadius.circular(t.tokens.rSm),
                        border: Border.all(color: t.hairlineStrong),
                      ),
                    ),
                    const SizedBox(width: 6),
                    Text('#${formatHex(colour)}',
                        style: t.mono.copyWith(color: t.textSecondary)),
                  ],
                ),
              ),
            ),
          ),
      ],
    );
  }
}
