import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart' show kPrimaryButton;
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';

import '../theme/brand.dart';
import '../theme/materials.dart';
import '../theme/style_sheet.dart';
import '../theme/theme.dart';
import 'controls.dart';
import 'wave.dart';

const double _margin = 44;

class ProButton extends StatefulWidget {
  final Widget child;
  final VoidCallback? onPressed;
  final bool filled;
  final EdgeInsetsGeometry padding;
  final double? radius;
  final Color? face;

  final bool? lit;
  final double side;

  const ProButton({
    super.key,
    required this.onPressed,
    this.filled = false,
    this.padding = EdgeInsets.zero,
    this.radius,
    this.face,
    this.lit,
    this.side = 0,
    required this.child,
  });

  @override
  State<ProButton> createState() => _ProButtonState();
}

class _ProButtonState extends State<ProButton>
    with SingleTickerProviderStateMixin, WidgetsBindingObserver {
  final ControlFocusNode _focus = ControlFocusNode(debugLabel: 'pro button');
  late final _Light _light = _Light(widget.lit ?? true);
  late final Ticker _ticker = createTicker(_tick);
  ui.FragmentShader? _shader;
  Duration _last = Duration.zero;
  bool _hover = false, _down = false, _focused = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _shader = Wave.button();
    if (_shader == null) {
      unawaited(Wave.load().then((_) {
        if (mounted) setState(() => _shader = Wave.button());
      }));
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _run();
  }

  @override
  void didUpdateWidget(ProButton old) {
    super.didUpdateWidget(old);
    final lit = widget.lit ?? true;
    if (lit == _light.lit) return;
    _light.cross(lit, widget.side);
    if (!loops(context)) _light.rest(_hover);
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) => _run();

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _ticker.dispose();
    _focus.dispose();
    _light.dispose();
    _shader?.dispose();
    super.dispose();
  }

  void _run() {
    final front = switch (WidgetsBinding.instance.lifecycleState) {
      null || AppLifecycleState.resumed => true,
      _ => false,
    };
    final moves = loops(context);
    if (!moves) _light.rest(_hover);
    if (moves && front) {
      if (_ticker.isActive) return;
      _last = Duration.zero;
      unawaited(_ticker.start());
    } else {
      _ticker.stop();
    }
  }

  void _tick(Duration at) {
    final seconds = (at - _last).inMicroseconds / 1e6;
    if (!_light.quick && seconds < 0.031) return;
    _last = at;
    _light.step(math.min(seconds, 0.05));
  }

  void _over(bool over, Offset at) {
    setState(() {
      _hover = over;
      if (!over) _down = false;
    });
    _light.hover(over, at);
    if (!loops(context)) _light.rest(over);
  }

  void _press(Offset? at) {
    if (loops(context)) _light.press(at);
  }

  void _release() {
    if (mounted) setState(() => _down = false);
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final m = t.m;
    final enabled = widget.onPressed != null;
    final radius = widget.radius ?? math.max(m.rAction, m.rMd);
    final gives = scope.animationLevel == AnimationLevel.all;
    final label = widget.filled ? brandWordmarkInk : t.textPrimary;
    return Semantics(
      button: true,
      enabled: enabled,
      inMutuallyExclusiveGroup: widget.lit == null ? null : true,
      checked: widget.lit,
      child: FocusableActionDetector(
        focusNode: _focus,
        enabled: enabled,
        mouseCursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
        shortcuts: activateShortcuts,
        actions: <Type, Action<Intent>>{
          ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
            _press(null);
            widget.onPressed?.call();
            return null;
          }),
        },
        onFocusChange: (has) => setState(() => _focused = has),
        child: MouseRegion(
          onEnter: enabled ? (e) => _over(true, e.localPosition) : null,
          onHover: enabled ? (e) => _light.follow(e.localPosition) : null,
          onExit: (e) => _over(false, e.localPosition),
          child: Listener(
            onPointerDown: enabled
                ? (e) {
                    if (e.buttons & kPrimaryButton == 0) return;
                    setState(() => _down = true);
                    _press(e.localPosition);
                  }
                : null,
            onPointerUp: (_) => _release(),
            onPointerCancel: (_) => _release(),
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: widget.onPressed,
              child: AnimatedScale(
                scale: gives && _down ? 0.98 : 1,
                duration: scope.motion.hoverIn.duration,
                curve: scope.motion.hoverIn.curve,
                child: Opacity(
                  opacity: enabled ? 1 : 0.4,
                  child: DecoratedBox(
                    position: DecorationPosition.foreground,
                    decoration: _focused && enabled
                        ? m.focusRing(radius: radius)
                        : const BoxDecoration(),
                    child: RepaintBoundary(
                      child: CustomPaint(
                        painter: _LightPainter(
                          light: _light,
                          shader: _shader,
                          filled: widget.filled,
                          radius: radius,
                          face: widget.face ?? m.raised,
                          dark: t.mode == ThemeMode2.dark,
                          solid: StyleSheet.solid,
                          pixel: 1 / Materials.pixelRatio,
                        ),
                        child: Padding(
                          padding: widget.padding,
                          child: DefaultTextStyle.merge(
                            style: t.bodyStrong.copyWith(color: label),
                            child: widget.child,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _Light extends ChangeNotifier {
  Size size = Size.zero;
  double radius = 0;
  Offset jade = Offset.zero, blue = Offset.zero;
  Offset touch = Offset.zero, pressed = Offset.zero;
  double wake = 0, come = 0, pulse = -1, time = 0;
  Offset _pointer = Offset.zero;
  double _phase = 0.04;
  bool _over = false, _placed = false;
  bool lit;
  double _on;
  double? _away;

  _Light(this.lit) : _on = lit ? 1 : 0;

  bool get quick =>
      _over || pulse >= 0 || come < 1 || wake > 0.01 || (_on - _target).abs() > 0.01;

  double get _target => lit ? 1 : 0;
  double get strength => (1 - math.pow(1 - come, 3)) * _on;

  void cross(bool on, double side) {
    lit = on;
    final edge = side * size.width / 2;
    _away = on ? null : edge;
    if (on) {
      jade = Offset(edge, -8);
      blue = Offset(edge, 8);
    }
  }

  Offset _fromCentre(Offset at) => at - size.center(Offset.zero);

  void hover(bool over, Offset at) {
    _over = over;
    if (!over) return;
    _pointer = _fromCentre(at);
    if (wake < 0.05) touch = _pointer;
  }

  void follow(Offset at) => _pointer = _fromCentre(at);

  void press(Offset? at) {
    pulse = 0;
    pressed = at == null ? Offset.zero : _fromCentre(at);
  }

  void rest(bool over) {
    come = 1;
    _on = _target;
    pulse = -1;
    wake = over ? 1 : 0;
    touch = _pointer;
    _placed = false;
    notifyListeners();
  }

  void fit(Size box, double corner) {
    final r = math.min(corner, box.shortestSide / 2);
    if (box == size && r == radius && _placed) return;
    size = box;
    radius = r;
    if (come >= 1) {
      jade = _round(_phase);
      blue = _round(_phase + 0.5);
    } else if (!_placed) {
      jade = blue = Offset(0, -box.height / 2);
    }
    _placed = true;
  }

  void step(double dt) {
    if (size.isEmpty) return;
    double ease(double rate) => 1 - math.exp(-dt * rate);
    if (!quick && !lit) return;
    _on += (_target - _on) * ease(lit ? 9 : 7);
    time += dt;
    come = math.min(1, come + dt / 1.1);
    wake += ((_over ? 1 : 0) - wake) * ease(_over ? 11 : 5);
    touch += (_pointer - touch) * ease(16);
    _phase += dt / 26 * (1 - wake);
    final apart = Offset(math.min(26, size.width * 0.12), 0);
    final away = _away == null ? null : Offset(_away!, 0);
    final pull = ease(away != null
        ? 14
        : _over
            ? 12
            : come < 1
                ? 5
                : 3.2);
    jade += ((away ?? (_over ? touch - apart : _round(_phase))) - jade) * pull;
    blue += ((away ?? (_over ? touch + apart : _round(_phase + 0.5))) - blue) *
        pull;
    if (pulse >= 0) {
      pulse += dt / 0.75;
      if (pulse >= 1) pulse = -1;
    }
    notifyListeners();
  }

  Offset _round(double turn) {
    final r = radius;
    final x = size.width / 2, y = size.height / 2;
    final across = size.width - 2 * r, down = size.height - 2 * r;
    final bend = math.pi * r / 2;
    final half = across + down + 2 * bend;
    var s = (turn % 1) * 2 * half;
    final sign = s < half ? 1.0 : -1.0;
    if (s >= half) s -= half;
    Offset corner(double cx, double cy, double from, double along) =>
        Offset(cx, cy) + Offset.fromDirection(from + along / r, r);
    final Offset at;
    if (s < across) {
      at = Offset(-x + r + s, -y);
    } else if (s < across + bend) {
      at = corner(x - r, -y + r, -math.pi / 2, s - across);
    } else if (s < across + bend + down) {
      at = Offset(x, -y + r + s - across - bend);
    } else {
      at = corner(x - r, y - r, 0, s - across - bend - down);
    }
    return at * sign;
  }
}

final List<double> _inks = [
  ...oklab(brandKeyJade),
  ...oklab(brandKeyBlueLight),
  ...oklab(brandKeyBlue),
];

class _LightPainter extends CustomPainter {
  final _Light light;
  final ui.FragmentShader? shader;
  final bool filled, dark, solid;
  final double radius, pixel;
  final Color face;

  _LightPainter({
    required this.light,
    required this.shader,
    required this.filled,
    required this.radius,
    required this.face,
    required this.dark,
    required this.solid,
    required this.pixel,
  }) : super(repaint: light);

  late final List<double> _face = oklab(face);

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    light.fit(size, radius);
    final shader = this.shader;
    if (shader == null) return _plain(canvas, size);
    final pulse = light.pulse;
    var i = 0;
    for (final value in [
      size.width, size.height,
      light.radius, _margin, pixel, filled ? 1.0 : 0.0,
      light.jade.dx, light.jade.dy, light.blue.dx, light.blue.dy,
      light.touch.dx, light.touch.dy, light.wake, light.strength,
      light.pressed.dx, light.pressed.dy,
      pulse < 0 ? -1.0 : 1 - (1 - pulse) * (1 - pulse),
      light.time, solid ? 0.0 : 1.0, dark ? 1.0 : 0.0,
      ..._face,
      ..._inks,
    ]) {
      shader.setFloat(i++, value);
    }
    canvas.drawRect(
        (Offset.zero & size).inflate(_margin), Paint()..shader = shader);
  }

  void _plain(Canvas canvas, Size size) {
    final box = Offset.zero & size;
    final shape = RRect.fromRectAndRadius(box, Radius.circular(light.radius));
    final sweep = Paint()
      ..shader = ui.Gradient.linear(box.topLeft, box.bottomRight, brandProSweep);
    canvas.drawRRect(shape, sweep);
    if (!filled) canvas.drawRRect(shape.deflate(1), Paint()..color = face);
  }

  @override
  bool shouldRepaint(_LightPainter old) =>
      old.shader != shader ||
      old.filled != filled ||
      old.radius != radius ||
      old.face != face ||
      old.dark != dark ||
      old.solid != solid ||
      old.pixel != pixel;
}

class ProRipple extends StatefulWidget {
  final Animation<double> run;
  final Offset from;
  final double radius;

  const ProRipple(
      {super.key, required this.run, required this.from, required this.radius});

  @override
  State<ProRipple> createState() => _ProRippleState();
}

class _ProRippleState extends State<ProRipple> {
  final ui.FragmentShader? _shader = Wave.button();

  @override
  void dispose() {
    _shader?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => IgnorePointer(
        child: RepaintBoundary(
          child: CustomPaint(
            painter: _RipplePainter(_shader, widget.run, widget.from,
                widget.radius, ThemeScope.of(context).theme.mode == ThemeMode2.dark),
          ),
        ),
      );
}

class _RipplePainter extends CustomPainter {
  final ui.FragmentShader? shader;
  final Animation<double> run;
  final Offset from;
  final double radius;
  final bool dark;

  _RipplePainter(this.shader, this.run, this.from, this.radius, this.dark)
      : super(repaint: run);

  @override
  void paint(Canvas canvas, Size size) {
    final shader = this.shader, at = run.value;
    if (shader == null || at <= 0 || at >= 1) return;
    final centre = from - size.center(Offset.zero);
    var i = 0;
    for (final value in [
      size.width, size.height,
      radius, 0.0, 1 / Materials.pixelRatio, 2.0,
      0.0, 0.0, 0.0, 0.0,
      0.0, 0.0, 0.0, 1.0,
      centre.dx, centre.dy, 1 - (1 - at) * (1 - at),
      0.0, 1.0, dark ? 1.0 : 0.0,
      0.0, 0.0, 0.0,
      ..._inks,
    ]) {
      shader.setFloat(i++, value);
    }
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
  }

  @override
  bool shouldRepaint(_RipplePainter old) =>
      old.shader != shader ||
      old.run != run ||
      old.from != from ||
      old.radius != radius ||
      old.dark != dark;
}
