// The dropper's magnifier: the viewfinder that follows the pointer over the
// Viewer while a pick is armed.
//
// Every colour and corner here comes from the theme; the only colours not from
// it are the sampled pixels themselves, which are the document's (docs/15 §11).

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';

import '../l10n/strings.dart';
import '../state/dropper.dart';
import '../theme/theme.dart';
import 'controls.dart';

const double _cell = 13;
const double _pad = 6;
const double _barHeight = 20;

/// The corner of the outline round the region about to be averaged. Its own
/// number rather than the control radius: under Round a control is a capsule,
/// and a square region ringed at half its own width would be a circle.
const double _regionRadius = 4;

/// The hairline round the whole viewfinder. Counted in the size below because
/// a border is laid out *inside* the box: leaving it out is two pixels the
/// content does not have, which the grid then overflows by.
const double _border = 1;

/// The whole viewfinder's size — fixed, so the panel that positions it can keep
/// it inside the picture without measuring.
const Size dropperViewfinderSize = Size(
  _cell * dropperGrid + (_pad + _border) * 2,
  _cell * dropperGrid + (_pad + _border) * 2 + _barHeight + _pad,
);

/// A part pick's viewfinder: its name and no pixels, whose colours only say
/// which number a part goes by. A fixed width, so it doesn't jump between names.
const Size dropperPartTagSize = Size(200, 30);

const Offset dropperViewfinderOffset = Offset(18, 18);

/// Where the viewfinder goes for a pointer at [cursor], within [bounds], the
/// window's content area. It is drawn in the application's overlay, so the
/// panel's edges mean nothing to it.
///
/// It **flips to the other side of the pointer** on whichever axis would run
/// off, so it never creeps over the pixel being read.
Offset dropperViewfinderOrigin(Offset cursor, Rect bounds,
    {Size size = dropperViewfinderSize}) {
  double place(double at, double offset, double size, double low, double high) {
    final after = at + offset;
    if (after + size <= high) return after;
    final before = at - offset - size;
    if (before >= low) return before;
    // Neither side fits — a window barely bigger than the viewfinder itself.
    // Show as much of it as there is rather than nothing.
    return high - size < low ? low : high - size;
  }

  return Offset(
    place(cursor.dx, dropperViewfinderOffset.dx, size.width, bounds.left,
        bounds.right),
    place(cursor.dy, dropperViewfinderOffset.dy, size.height, bounds.top,
        bounds.bottom),
  );
}

class DropperViewfinder extends StatelessWidget {
  final DropperArm arm;

  /// The window last read back, or null while the first read is in flight. The
  /// magnifier's nine-by-nine is cut out of it here, around [centre], so moving
  /// the pointer inside the window costs nothing at all.
  final BridgeSampledPixels? window;

  /// The pixel under the pointer, in the picture's own grid.
  final (int, int) centre;

  final int region;

  final (Color, String)? word;

  const DropperViewfinder({
    super.key,
    required this.arm,
    required this.window,
    required this.centre,
    required this.region,
    this.word,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    if (arm.reads == DropperReads.part) {
      return _PartTag(arm: arm, window: window, centre: centre);
    }
    final grid = _cell * dropperGrid;
    return Container(
      width: dropperViewfinderSize.width,
      height: dropperViewfinderSize.height,
      decoration: BoxDecoration(
        color: t.m.overlay,
        borderRadius: BorderRadius.circular(t.m.rLg),
        border: Border.all(color: t.m.inkAt(0), width: _border),
        boxShadow: t.m.popShadow,
      ),
      padding: const EdgeInsets.all(_pad),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ClipRRect(
            borderRadius: BorderRadius.circular(
              (t.tokens.cardRadius - _pad).clamp(0.0, _cell),
            ),
            child: SizedBox(
              width: grid,
              height: grid,
              child: CustomPaint(
                painter: _GridPainter(
                  window: window,
                  centre: centre,
                  region: region,
                  hairline: t.hairline,
                  accent: t.accent,
                  empty: t.surface2,
                ),
              ),
            ),
          ),
          const SizedBox(height: _pad),
          SizedBox(height: _barHeight, child: _infoBar(t)),
        ],
      ),
    );
  }

  /// What is about to be picked, said in the terms of whatever armed the
  /// dropper (docs/07 §6.1).
  Widget _infoBar(LumitTheme t) {
    final held = window;
    // Only read when the window actually holds every pixel the region needs.
    // A window the pointer has outrun — a frame just changed, a fast sweep —
    // would otherwise average whatever cells happened to be inside it and show
    // that as the value about to be picked, which is worse than saying nothing.
    final covered = held != null && windowCovers(held, centre.$1, centre.$2);
    final sample =
        covered ? sampleFromWindow(held, region, centre.$1, centre.$2) : null;
    return Container(
      decoration: BoxDecoration(
        color: t.m.wash,
        borderRadius: BorderRadius.circular(t.m.rSm),
      ),
      padding: const EdgeInsets.symmetric(horizontal: 8),
      child: Row(
        children: [
          if (word case (final colour, final text)?) ...[
            _swatch(t, colour),
            const SizedBox(width: 6),
            Expanded(
              child: Text(text,
                  style: t.small.copyWith(color: t.textSecondary),
                  overflow: TextOverflow.ellipsis),
            ),
          ] else if (arm.reads == DropperReads.colour && sample != null) ...[
            _swatch(
                t,
                documentColour(srgbEncode(sample.r), srgbEncode(sample.g),
                    srgbEncode(sample.b), 0xff)),
            const SizedBox(width: 6),
            Expanded(
              child: Text(
                '${srgbEncode(sample.r)} ${srgbEncode(sample.g)} '
                '${srgbEncode(sample.b)}',
                style: t.mono.copyWith(color: t.textSecondary),
                overflow: TextOverflow.ellipsis,
              ),
            ),
          ] else if (sample != null) ...[
            Expanded(
              child: Text(
                _readingLabel(sample, held!),
                style: t.small.copyWith(color: t.textSecondary),
                overflow: TextOverflow.ellipsis,
              ),
            ),
          ] else
            Expanded(
              child: Text(
                l10n.dropperReading,
                style: t.small.copyWith(color: t.textMuted),
              ),
            ),
          if (word == null) ...[
            const SizedBox(width: 6),
            Text('$region×$region',
                style: t.small.copyWith(color: t.textMuted)),
          ],
        ],
      ),
    );
  }

  /// The line a non-colour pick shows. The source is taken from the *patch*
  /// rather than from what was asked for: the reply says whether it is of one
  /// layer alone or of the composite.
  String _readingLabel(DropperSample sample, BridgeSampledPixels window) {
    final from = window.layerAlone
        ? (arm.sampleLayerName ?? l10n.dropperThatLayer)
        : l10n.dropperComposite;
    return switch (arm.reads) {
      DropperReads.depth => '$from · ${sample.depth.toStringAsFixed(3)}',
      DropperReads.position => '${sample.x}, ${sample.y}',
      DropperReads.part => '',
      DropperReads.colour => '',
    };
  }

  Widget _swatch(LumitTheme t, Color colour) => Container(
        width: 12,
        height: 12,
        decoration: BoxDecoration(
          color: colour,
          borderRadius: BorderRadius.circular(t.tokens.rSm),
          border: Border.all(color: t.hairlineStrong),
        ),
      );
}

/// A part pick's whole viewfinder: the name of the part under the pointer. It
/// holds the name it has while the next window is read, so the tag doesn't blink
/// as the pointer travels.
class _PartTag extends StatefulWidget {
  final DropperArm arm;
  final BridgeSampledPixels? window;
  final (int, int) centre;

  const _PartTag({required this.arm, this.window, required this.centre});

  @override
  State<_PartTag> createState() => _PartTagState();
}

class _PartTagState extends State<_PartTag> {
  bool _read = false;
  String? _name;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final (held, (x, y), name) = (widget.window, widget.centre, widget.arm.partName);
    if (held != null && name != null && windowCovers(held, x, y)) {
      _read = true;
      _name = name(partNear(held, x, y, name));
    }
    return Container(
      width: dropperPartTagSize.width,
      height: dropperPartTagSize.height,
      alignment: AlignmentDirectional.centerStart,
      decoration: BoxDecoration(
        color: t.m.overlay,
        borderRadius: BorderRadius.circular(t.m.rLg),
        border: Border.all(color: t.m.inkAt(0), width: _border),
        boxShadow: t.m.popShadow,
      ),
      padding: const EdgeInsets.symmetric(horizontal: 10),
      child: Text(
        !_read ? l10n.dropperReading : _name ?? l10n.none,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: t.small.copyWith(color: _name == null ? t.textMuted : t.textPrimary),
      ),
    );
  }
}

class _GridPainter extends CustomPainter {
  final BridgeSampledPixels? window;

  final (int, int) centre;
  final int region;
  final Color hairline;
  final Color accent;
  final Color empty;

  const _GridPainter({
    required this.window,
    required this.centre,
    required this.region,
    required this.hairline,
    required this.accent,
    required this.empty,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final cell = size.width / dropperGrid;
    final held = window;

    // The pixels. Before the first read lands there is nothing to show, so the
    // grid draws as an empty surface rather than as black — which would look
    // like a picture of black pixels.
    for (var y = 0; y < dropperGrid; y++) {
      for (var x = 0; x < dropperGrid; x++) {
        final rect = Rect.fromLTWH(x * cell, y * cell, cell, cell);
        canvas.drawRect(rect, Paint()..color = _pixel(held, x, y) ?? empty);
      }
    }

    final dash = Paint()
      ..color = hairline
      ..strokeWidth = 1;
    for (var k = 1; k < dropperGrid; k++) {
      _dashed(canvas, Offset(k * cell, 0), Offset(k * cell, size.height), dash);
      _dashed(canvas, Offset(0, k * cell), Offset(size.width, k * cell), dash);
    }

    final n = region.clamp(1, dropperGrid);
    final from = (dropperGrid - n) / 2 * cell;
    final box = Rect.fromLTWH(from, from, n * cell, n * cell).deflate(0.8);
    canvas.drawRRect(
      RRect.fromRectAndRadius(box, const Radius.circular(_regionRadius)),
      Paint()
        ..color = accent
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.6,
    );
  }

  /// The grid cell at `(x, y)` — cut out of the window around the pointer, so
  /// the centre cell is always the pixel being aimed at. Null when there is no
  /// window to read yet.
  Color? _pixel(BridgeSampledPixels? window, int x, int y) {
    if (window == null) return null;
    final reach = dropperGrid ~/ 2;
    final px =
        windowPixel(window, centre.$1 + x - reach, centre.$2 + y - reach);
    if (px == null) return null;
    return documentColour(px.r, px.g, px.b, 0xff);
  }

  /// A dashed line, drawn as evenly spaced dots — the same mark the egui
  /// magnifier used, and cheap enough to run per rule per frame.
  void _dashed(Canvas canvas, Offset a, Offset b, Paint paint) {
    const step = 3.0;
    final span = b - a;
    final length = span.distance;
    if (length < 0.5) return;
    final dir = span / length;
    for (var t = 0.0; t <= length; t += step) {
      canvas.drawCircle(a + dir * t, 0.6, paint);
    }
  }

  @override
  bool shouldRepaint(_GridPainter old) =>
      old.window != window ||
      old.centre != centre ||
      old.region != region ||
      old.accent != accent ||
      old.hairline != hairline;
}
