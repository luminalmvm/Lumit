// The gradient editor: the ramp of a shape's gradient fill, with a handle for
// each colour along it.
//
// The two ends are the shape's own Fill and Gradient colour, and slide as any
// stop does. A click on the ramp puts a stop between them, a double click opens
// a handle's colour, and pulling a stop away from the ramp takes it off again.

import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable, mergeSort;
import 'package:flutter/gestures.dart' show kPrimaryButton;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart' show BridgeGradientStop;

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import 'timeline_extras_frb.dart' show showMenuAt;

/// The most stops between the two ends, `MAX_GRADIENT_STOPS` in `lumit-core`'s
/// `shape.rs`.
const int maxGradientStops = 16;

/// A stop between a gradient's two ends, as plain numbers: what it reads at
/// the playhead. [stored] is the stop it was read from, so a stop that is
/// keyed keeps its keys.
class RampStop {
  final double position;
  final BridgeColourRgba colour;
  final double opacity;
  final BridgeGradientStop? stored;
  final RampStop? was;

  const RampStop({
    required this.position,
    required this.colour,
    required this.opacity,
    this.stored,
    this.was,
  });
}

/// A gradient as the editor holds it: the two ends, and the stops between
/// them in the order they were made. Opacities are 0..100 and positions a per
/// cent of the ramp.
class GradientRamp {
  final BridgeColourRgba startColour;
  final double startOpacity;
  final BridgeColourRgba endColour;
  final double endOpacity;
  final double startPosition;
  final double endPosition;
  final List<RampStop> between;
  final GradientRamp? was;

  const GradientRamp({
    required this.startColour,
    required this.startOpacity,
    required this.endColour,
    required this.endOpacity,
    this.startPosition = 0,
    this.endPosition = 100,
    required this.between,
    this.was,
  });
}

Color _shown(BridgeColourRgba c, double opacity) =>
    PickedColour(c.r, c.g, c.b)
        .onScreen
        .clipped
        .withValues(alpha: c.a.clamp(0.0, 1.0) * opacity.clamp(0.0, 100.0) / 100);

class GradientRampPainter extends CustomPainter {
  final GradientRamp ramp;
  final LumitTheme theme;
  final Rect? bar;

  const GradientRampPainter({required this.ramp, required this.theme, this.bar});

  @override
  void paint(Canvas canvas, Size size) {
    final box = bar ?? Offset.zero & size;
    final colours = [
      (ramp.startPosition, _shown(ramp.startColour, ramp.startOpacity)),
      for (final s in ramp.between) (s.position, _shown(s.colour, s.opacity)),
      (ramp.endPosition, _shown(ramp.endColour, ramp.endOpacity)),
    ];
    mergeSort(colours, compare: (a, b) => a.$1.compareTo(b.$1));
    canvas.save();
    canvas.clipRect(box);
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
    canvas.drawRect(
      box,
      Paint()
        ..shader = LinearGradient(
          colors: [for (final (_, colour) in colours) colour],
          stops: [for (final (at, _) in colours) (at / 100).clamp(0.0, 1.0)],
        ).createShader(box),
    );
    canvas.restore();
    canvas.drawRect(
      box,
      Paint()
        ..color = theme.hairlineStrong
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke,
    );
  }

  @override
  bool shouldRepaint(GradientRampPainter old) =>
      old.ramp != ramp || old.theme != theme || old.bar != bar;
}

/// A gradient drawn small, as the button that opens its editor.
class RampChip extends StatefulWidget {
  final GradientRamp ramp;

  /// Called with where the editor should open, in window coordinates.
  final void Function(Offset at, ValueListenable<GradientRamp> live) onOpen;

  const RampChip({super.key, required this.ramp, required this.onOpen});

  @override
  State<RampChip> createState() => _RampChipState();
}

class _RampChipState extends State<RampChip> {
  late final ValueNotifier<GradientRamp> _live = ValueNotifier(widget.ramp);

  @override
  void didUpdateWidget(RampChip old) {
    super.didUpdateWidget(old);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _live.value = widget.ramp;
    });
  }

  @override
  void dispose() {
    _live.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: () {
        final box = context.findRenderObject();
        if (box is! RenderBox) return;
        widget.onOpen(
            box.localToGlobal(Offset(0, box.size.height + 4)), _live);
      },
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: CustomPaint(
          size: const Size(96, 18),
          painter: GradientRampPainter(ramp: widget.ramp, theme: t),
        ),
      ),
    );
  }
}

/// Open the gradient editor at [position].
///
/// [onPreview] is called while a handle or a number is being dragged, and
/// [onCommit] once it is let go, so a drag is one step to undo. With
/// [fixedEnds] the two ends are rows of their own and only the stops between
/// them are edited here.
Future<void> showGradientStopsPopover({
  required BuildContext context,
  required Offset position,
  required ValueListenable<GradientRamp> live,
  required ValueChanged<GradientRamp> onPreview,
  required ValueChanged<GradientRamp> onCommit,
  required VoidCallback onCancel,
  bool fixedEnds = false,
}) =>
    showLumitPopup<void>(
      context: context,
      position: position,
      builder: (close) => _GradientStopsPopover(
        live: live,
        onPreview: onPreview,
        onCommit: onCommit,
        onCancel: onCancel,
        fixedEnds: fixedEnds,
      ),
    );

/// One colour on the ramp while it is being edited. A class rather than a
/// record, as a stop being dragged past another has to stay the same stop.
class _Stop {
  final RampStop? was;
  double position;
  BridgeColourRgba colour;
  double opacity;
  _Stop(this.position, this.colour, this.opacity, [this.was]);
}

const double _width = 292;
const double _inset = 14;
const double _barTop = 10;
const double _barHeight = 22;
const double _handleHeight = 14;
const double _stripHeight = _barTop + _barHeight + _handleHeight + 8;

const double _grabRadius = 8;
const double _pullOff = 34;

class _GradientStopsPopover extends StatefulWidget {
  final ValueListenable<GradientRamp> live;
  final ValueChanged<GradientRamp> onPreview;
  final ValueChanged<GradientRamp> onCommit;
  final VoidCallback onCancel;
  final bool fixedEnds;

  const _GradientStopsPopover({
    required this.live,
    required this.onPreview,
    required this.onCommit,
    required this.onCancel,
    required this.fixedEnds,
  });

  @override
  State<_GradientStopsPopover> createState() => _GradientStopsPopoverState();
}

class _GradientStopsPopoverState extends State<_GradientStopsPopover> {
  late GradientRamp _was;
  late _Stop _start;
  late _Stop _end;
  late List<_Stop> _between;
  late _Stop _selected;

  final DragEscape _escape = DragEscape();
  Offset _pressedAt = Offset.zero;
  _Stop? _pressed;
  _Stop? _pressedBefore;
  final GlobalKey<ColourPickerTapState> _picker = GlobalKey();
  bool _sliding = false;

  @override
  void initState() {
    super.initState();
    _read();
    _selected = _start;
    widget.live.addListener(_onLive);
  }

  @override
  void dispose() {
    widget.live.removeListener(_onLive);
    _escape.dispose();
    super.dispose();
  }

  void _read() {
    final ramp = _was = widget.live.value;
    _start = _Stop(ramp.startPosition, ramp.startColour, ramp.startOpacity);
    _end = _Stop(ramp.endPosition, ramp.endColour, ramp.endOpacity);
    _between = [
      for (final s in ramp.between) _Stop(s.position, s.colour, s.opacity, s),
    ];
  }

  void _onLive() {
    if (_dragging == null && !_sliding) _reload();
  }

  void _reload() {
    final end = identical(_selected, _end);
    final at = _between.indexOf(_selected);
    setState(() {
      _read();
      _selected = end ? _end : _between.elementAtOrNull(at < 0 ? 16 : at) ?? _start;
    });
  }

  void _cancel() {
    _dragging = null;
    _pulledOff = false;
    _sliding = false;
    widget.onCancel();
    _reload();
  }

  _Stop? _dragging;
  double _grip = 0;
  bool _pulledOff = false;
  bool _dirty = false;

  Rect get _bar =>
      const Rect.fromLTWH(_inset, _barTop, _width - _inset * 2, _barHeight);

  bool _isEnd(_Stop s) => identical(s, _start) || identical(s, _end);

  double _xOf(_Stop s) => _bar.left + s.position / 100 * _bar.width;

  GradientRamp get _ramp {
    return GradientRamp(
      startColour: _start.colour,
      startOpacity: _start.opacity,
      endColour: _end.colour,
      endOpacity: _end.opacity,
      startPosition: _start.position,
      endPosition: _end.position,
      was: _was,
      between: [
        for (final s in _between)
          if (!(_pulledOff && identical(s, _dragging)))
            RampStop(
                position: s.position,
                colour: s.colour,
                opacity: s.opacity,
                stored: s.was?.stored,
                was: s.was),
      ],
    );
  }

  _Stop _sampled(double position) {
    final stops = [_start, ..._between, _end]
      ..sort((a, b) => a.position.compareTo(b.position));
    var before = stops.first;
    var after = stops.last;
    for (final s in stops) {
      if (s.position <= position) before = s;
    }
    for (final s in stops.reversed) {
      if (s.position >= position) after = s;
    }
    final span = after.position - before.position;
    final u = span <= 0 ? 0.0 : (position - before.position) / span;
    double mix(double a, double b) => a + (b - a) * u;
    return _Stop(
      position,
      BridgeColourRgba(
        r: mix(before.colour.r, after.colour.r),
        g: mix(before.colour.g, after.colour.g),
        b: mix(before.colour.b, after.colour.b),
        a: mix(before.colour.a, after.colour.a),
      ),
      mix(before.opacity, after.opacity),
    );
  }

  void _grab(Offset local) {
    _pressedAt = local;
    (_pressed, _pressedBefore) = (null, _pressed);
    _Stop? best;
    var bestD = _grabRadius;
    for (final s in [_start, _end, ..._between]) {
      final d = (local.dx - _xOf(s)).abs();
      if (d > bestD) continue;
      bestD = d;
      best = s;
    }
    if (best != null) {
      setState(() {
        _selected = _pressed = best!;
        _dragging = best;
        _grip = _xOf(best) - local.dx;
        _pulledOff = false;
        _dirty = false;
      });
      _escape.begin(_cancel);
      return;
    }
    if (local.dx < _bar.left ||
        local.dx > _bar.right ||
        _between.length >= maxGradientStops) {
      return;
    }
    final made =
        _sampled((local.dx - _bar.left) / _bar.width * 100);
    setState(() {
      _between.add(made);
      _selected = _pressed = made;
      _dragging = made;
      _grip = 0;
      _pulledOff = false;
      _dirty = true;
    });
    _escape.begin(_cancel);
    widget.onPreview(_ramp);
  }

  void _drag(Offset local) {
    final held = _dragging;
    if (held == null ||
        !_escape.running ||
        !_dirty && (local - _pressedAt).distance < 3) {
      return;
    }
    final away = math.max(_bar.top - local.dy, local.dy - _stripHeight);
    setState(() {
      held.position =
          ((local.dx + _grip - _bar.left) / _bar.width * 100).clamp(0.0, 100.0);
      _pulledOff = away > _pullOff && !_isEnd(held);
      _dirty = true;
    });
    widget.onPreview(_ramp);
  }

  void _release() {
    final held = _dragging;
    if (!_escape.end() || held == null) return;
    setState(() {
      if (_pulledOff) {
        _between.remove(held);
        _selected = _start;
      }
      _dragging = null;
      _pulledOff = false;
    });
    if (_dirty) widget.onCommit(_ramp);
    _dirty = false;
  }

  void _pickColour() {
    if (_pressed == null ||
        !identical(_pressed, _pressedBefore) ||
        _isEnd(_selected) && widget.fixedEnds) {
      return;
    }
    WidgetsBinding.instance
      ..addPostFrameCallback((_) => _picker.currentState?.open())
      ..scheduleFrame();
  }

  _Stop? _stopAt(Offset local) {
    _Stop? best;
    var bestD = _grabRadius;
    for (final s in [_start, _end, ..._between]) {
      final d = (local.dx - _xOf(s)).abs();
      if (d > bestD) continue;
      bestD = d;
      best = s;
    }
    return best;
  }

  void _addAt(Offset local) {
    final made = _sampled(
        ((local.dx - _bar.left) / _bar.width * 100).clamp(0.0, 100.0));
    setState(() {
      _between.add(made);
      _selected = made;
    });
    widget.onCommit(_ramp);
  }

  void _reverse() {
    setState(() {
      final colour = _start.colour, opacity = _start.opacity;
      if (!widget.fixedEnds) {
        _start
          ..colour = _end.colour
          ..opacity = _end.opacity;
        _end
          ..colour = colour
          ..opacity = opacity;
      }
      final start = _start.position;
      _start.position = 100 - _end.position;
      _end.position = 100 - start;
      for (final s in _between) {
        s.position = 100 - s.position;
      }
    });
    widget.onCommit(_ramp);
  }

  void _spaceEvenly() {
    final ordered = [..._between]
      ..sort((a, b) => a.position.compareTo(b.position));
    final from = math.min(_start.position, _end.position);
    final to = math.max(_start.position, _end.position);
    setState(() {
      for (final (i, s) in ordered.indexed) {
        s.position = from + (i + 1) / (ordered.length + 1) * (to - from);
      }
    });
    widget.onCommit(_ramp);
  }

  void _menu(Offset local, Offset global) {
    final stop = _stopAt(local);
    if (stop != null) setState(() => _selected = stop);
    final onEnd = stop != null && _isEnd(stop);
    final room = _between.length < maxGradientStops;
    showMenuAt<void>(
      context: context,
      position: global,
      rows: (close) => [
        if (stop == null)
          MenuRow(
            key: const ValueKey('grad-menu-add'),
            enabled: room,
            onPressed: () {
              close(null);
              _addAt(local);
            },
            child: MenuLabel(l10n.gradientAddStop, enabled: room),
          )
        else
          MenuRow(
            key: const ValueKey('grad-menu-remove'),
            enabled: !onEnd,
            onPressed: () {
              close(null);
              _remove();
            },
            child: MenuLabel(l10n.shapeGradientStopRemove, enabled: !onEnd),
          ),
        const MenuDivider(),
        MenuRow(
          key: const ValueKey('grad-menu-reverse'),
          onPressed: () {
            close(null);
            _reverse();
          },
          child: MenuLabel(l10n.gradientReverse),
        ),
        MenuRow(
          key: const ValueKey('grad-menu-even'),
          enabled: _between.length > 1,
          onPressed: () {
            close(null);
            _spaceEvenly();
          },
          child: MenuLabel(l10n.gradientSpaceEvenly,
              enabled: _between.length > 1),
        ),
      ],
    );
  }

  void _remove() {
    if (_isEnd(_selected)) return;
    setState(() {
      _between.remove(_selected);
      _selected = _start;
    });
    widget.onCommit(_ramp);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      width: _width,
      padding: const EdgeInsets.all(1),
      decoration: t.m.overlayBox(context),
      clipBehavior: Clip.antiAlias,
      child: Entrance.content(
        spec: ThemeScope.of(context).motion.content,
        rise: ThemeScope.of(context).motion.contentRise,
        blur: ThemeScope.of(context).motion.contentBlur,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // The empty drag handlers put the ramp in the gesture arena ahead
            // of an enclosing scroll, and the Listener hears the first
            // pointer-down rather than waiting out the drag slop.
            GestureDetector(
              supportedDevices: dragDevices,
              behavior: HitTestBehavior.opaque,
              onVerticalDragUpdate: (_) {},
              onHorizontalDragUpdate: (_) {},
              onDoubleTap: _pickColour,
              onSecondaryTapUp: (d) => _menu(d.localPosition, d.globalPosition),
              child: Listener(
                key: const ValueKey<String>('grad-ramp'),
                onPointerDown: (e) {
                  if (e.buttons == kPrimaryButton) _grab(e.localPosition);
                },
                onPointerMove: (e) => _drag(e.localPosition),
                onPointerUp: (_) => _release(),
                onPointerCancel: (_) => _release(),
                child: CustomPaint(
                  size: const Size(_width, _stripHeight),
                  painter: GradientRampPainter(
                      ramp: _ramp, theme: t, bar: _bar),
                  foregroundPainter: _HandlesPainter(
                    bar: _bar,
                    handles: [
                      for (final s in [_start, ..._between, _end])
                        (
                          x: _xOf(s),
                          colour: _shown(s.colour, 100),
                          selected: identical(s, _selected),
                          leaving: _pulledOff && identical(s, _dragging),
                        ),
                    ],
                    theme: t,
                  ),
                ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(_inset, 2, _inset, 10),
              child: _controls(t),
            ),
          ],
        ),
      ),
    );
  }

  Widget _controls(LumitTheme t) {
    final stop = _selected;
    final end = _isEnd(stop);
    final fixed = end && widget.fixedEnds;
    // A column as wide as its control, so a longer word in another language
    // is cut short rather than pushing the row out of the popover.
    Widget under(String label, double width, Widget child) => SizedBox(
          width: width,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(label,
                  style: t.small,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis),
              const SizedBox(height: 4),
              SizedBox(
                height: 20,
                child: Align(alignment: Alignment.centerLeft, child: child),
              ),
            ],
          ),
        );
    return Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        under(
          l10n.shapeGradientStopColour,
          52,
          Inert(
            inert: fixed,
            child: ColourSwatchButton(
              key: const ValueKey<String>('grad-stop-colour'),
              picker: _picker,
              colour: _shown(stop.colour, 100),
              initial: PickedColour(
                  stop.colour.r, stop.colour.g, stop.colour.b),
              max: [1.0, stop.colour.r, stop.colour.g, stop.colour.b]
                  .reduce(math.max),
              // A shape's colours are scene-linear, so the picker counts in 0-1.
              linear: true,
              scale: ColourScale.unit,
              onPicked: (p) {
                setState(() => _selected.colour = BridgeColourRgba(
                    r: p.r, g: p.g, b: p.b, a: _selected.colour.a));
                widget.onCommit(_ramp);
              },
            ),
          ),
        ),
        const SizedBox(width: 12),
        under(
          l10n.shapeGradientStopOpacity,
          68,
          SizedBox(
            width: 68,
            child: fixed
                ? Align(
                    alignment: Alignment.centerLeft,
                    child: Text('${stop.opacity.round()}%',
                        style: t.mono.copyWith(color: t.textDisabled)),
                  )
                : DragValueField(
                    key: const ValueKey<String>('grad-stop-opacity'),
                    value: stop.opacity,
                    min: 0,
                    max: 100,
                    decimals: 1,
                    suffix: '%',
                    onDragCancel: _cancel,
                    onChanged: (v) {
                      _sliding = false;
                      setState(() => stop.opacity = v.toDouble());
                      widget.onCommit(_ramp);
                    },
                    stageLive: false,
                    onChangeLive: (v) {
                      _sliding = true;
                      setState(() => stop.opacity = v.toDouble());
                      widget.onPreview(_ramp);
                    },
                  ),
          ),
        ),
        const SizedBox(width: 12),
        under(
          l10n.shapeGradientStopPosition,
          68,
          SizedBox(
            width: 68,
            child: DragValueField(
              key: const ValueKey<String>('grad-stop-position'),
              value: stop.position,
              min: 0,
              max: 100,
              decimals: 1,
              suffix: '%',
              onDragCancel: _cancel,
              onChanged: (v) {
                _sliding = false;
                setState(() => stop.position = v.toDouble());
                widget.onCommit(_ramp);
              },
              stageLive: false,
              onChangeLive: (v) {
                _sliding = true;
                setState(() => stop.position = v.toDouble());
                widget.onPreview(_ramp);
              },
            ),
          ),
        ),
        const Spacer(),
        LumitTooltip(
          message: l10n.shapeGradientStopRemove,
          child: HouseButton(
            key: const ValueKey<String>('grad-stop-remove'),
            small: true,
            padding: const EdgeInsets.symmetric(horizontal: 6),
            onPressed: end ? null : _remove,
            child: LumitIcon(
              LumitIcons.delete,
              colour: end ? t.textDisabled : t.textPrimary,
              semanticLabel: l10n.shapeGradientStopRemove,
            ),
          ),
        ),
      ],
    );
  }
}

class _HandlesPainter extends CustomPainter {
  final Rect bar;
  final List<({double x, Color colour, bool selected, bool leaving})> handles;
  final LumitTheme theme;

  const _HandlesPainter({
    required this.bar,
    required this.handles,
    required this.theme,
  });

  @override
  void paint(Canvas canvas, Size size) {
    // The selected one last, so it is never under a neighbour.
    final ordered = [
      for (final h in handles)
        if (!h.selected) h,
      for (final h in handles)
        if (h.selected) h,
    ];
    for (final h in ordered) {
      final top = bar.bottom + 1;
      final shape = Path()
        ..moveTo(h.x, top)
        ..lineTo(h.x + 5, top + 5)
        ..lineTo(h.x + 5, top + _handleHeight)
        ..lineTo(h.x - 5, top + _handleHeight)
        ..lineTo(h.x - 5, top + 5)
        ..close();
      final fade = h.leaving ? 0.3 : 1.0;
      canvas.drawPath(
          shape, Paint()..color = h.colour.withValues(alpha: fade));
      canvas.drawPath(
        shape,
        Paint()
          ..color = (h.selected ? theme.textPrimary : theme.textMuted)
              .withValues(alpha: fade)
          ..strokeWidth = h.selected ? 1.5 : 1
          ..style = PaintingStyle.stroke,
      );
    }
  }

  @override
  bool shouldRepaint(_HandlesPainter old) => true;
}
