import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart' show RenderRepaintBoundary;
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../../theme/motion.dart';
import '../../theme/style_sheet.dart';
import '../../theme/theme.dart';
import '../dashed_outline.dart';
import '../wave.dart';
import 'base.dart';
import 'motion.dart';

int _landings = 0;
Offset? _carriedAt;

class LiftDraggable<T extends Object> extends StatelessWidget {
  final T data;
  final Widget feedback;
  final Widget child;

  const LiftDraggable({
    super.key,
    required this.data,
    required this.feedback,
    required this.child,
  });

  @override
  Widget build(BuildContext context) => Draggable<T>(
        data: data,
        dragAnchorStrategy: pointerDragAnchorStrategy,
        feedback: _Carried(child: feedback),
        onDragStarted: () => _carriedAt = null,
        onDragUpdate: (details) => _carriedAt = details.globalPosition,
        onDragEnd: (details) => _end(context, details),
        child: child,
      );

  void _end(BuildContext context, DraggableDetails details) {
    if (details.wasAccepted) _landings++;
    if (!context.mounted) return;
    final scope = context.getInheritedWidgetOfExactType<ThemeScope>();
    final overlay = Overlay.maybeOf(context);
    final ground = overlay?.context.findRenderObject();
    final home = context.findRenderObject();
    if (scope == null ||
        !scope.motion.carries ||
        overlay == null ||
        ground is! RenderBox ||
        home is! RenderBox ||
        !home.attached) {
      return;
    }
    late final OverlayEntry entry;
    entry = OverlayEntry(
      builder: (_) => _Landing(
        from: ground.globalToLocal(details.offset),
        home: details.wasAccepted
            ? null
            : home.localToGlobal(Offset.zero, ancestor: ground),
        spec: details.wasAccepted ? scope.motion.settle : scope.motion.tie,
        ring: scope.theme.m.drop,
        done: entry.remove,
        child: feedback,
      ),
    );
    overlay.insert(entry);
  }
}

class _Carried extends StatefulWidget {
  final Widget child;
  const _Carried({required this.child});

  @override
  State<_Carried> createState() => _CarriedState();
}

class _CarriedState extends State<_Carried>
    with SingleTickerProviderStateMixin {
  static const double _stiff = 320;

  final ValueNotifier<double> _lean = ValueNotifier<double>(0);
  Ticker? _ticker;
  Motion? _motion;
  double _speed = 0;
  double _turn = 0;
  Duration _last = Duration.zero;

  @override
  void initState() {
    super.initState();
    final motion = context.getInheritedWidgetOfExactType<ThemeScope>()?.motion;
    if (motion == null || motion.lean == 0) return;
    _motion = motion;
    _ticker = createTicker(_tick);
    GestureBinding.instance.pointerRouter.addGlobalRoute(_moved);
  }

  @override
  void dispose() {
    if (_ticker != null) {
      GestureBinding.instance.pointerRouter.removeGlobalRoute(_moved);
    }
    _ticker?.dispose();
    _lean.dispose();
    super.dispose();
  }

  void _moved(PointerEvent event) {
    if (event is! PointerMoveEvent) return;
    _speed += event.delta.dx;
    final ticker = _ticker!;
    if (!ticker.isActive) {
      _last = Duration.zero;
      ticker.start();
    }
  }

  void _tick(Duration now) {
    final motion = _motion!;
    final dt = math.min((now - _last).inMicroseconds / 1e6, 0.032);
    _last = now;
    _speed *= math.exp(-dt * 14);
    final aim = (_speed * 0.008).clamp(-1.0, 1.0) * motion.lean;
    _turn += (_stiff * (aim - _lean.value) -
            2 * math.sqrt(_stiff) * motion.leanDamp * _turn) *
        dt;
    final at = _lean.value + _turn * dt;
    if (aim.abs() < 0.0005 && at.abs() < 0.0005 && _turn.abs() < 0.005) {
      _speed = _turn = 0;
      _lean.value = 0;
      _ticker!.stop();
      return;
    }
    _lean.value = at;
  }

  @override
  Widget build(BuildContext context) => Entrance(
        spec: ThemeScope.of(context).motion.lift,
        scale: 0.92,
        alignment: Alignment.topLeft,
        child: ValueListenableBuilder<double>(
          valueListenable: _lean,
          child: widget.child,
          builder: (context, lean, child) => Transform.rotate(
            angle: lean,
            alignment: Alignment.topLeft,
            child: child,
          ),
        ),
      );
}

class _Landing extends StatefulWidget {
  final Offset from;
  final Offset? home;
  final MotionSpec spec;
  final Color ring;
  final VoidCallback done;
  final Widget child;

  const _Landing({
    required this.from,
    required this.home,
    required this.spec,
    required this.ring,
    required this.done,
    required this.child,
  });

  @override
  State<_Landing> createState() => _LandingState();
}

class _LandingState extends State<_Landing>
    with SingleTickerProviderStateMixin {
  late final AnimationController _run =
      AnimationController(vsync: this, duration: widget.spec.duration)
        ..addStatusListener((status) {
          if (status == AnimationStatus.completed) widget.done();
        })
        ..forward();

  @override
  void dispose() {
    _run.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final home = widget.home;
    final travel = CurvedAnimation(parent: _run, curve: widget.spec.curve);
    return AnimatedBuilder(
      animation: _run,
      child: widget.child,
      builder: (context, child) {
        final at = home == null
            ? widget.from
            : Offset.lerp(widget.from, home, travel.value)!;
        return Positioned(
          left: at.dx,
          top: at.dy,
          child: IgnorePointer(
            child: home != null
                ? Opacity(
                    opacity: 1 -
                        Curves.easeIn
                            .transform(((_run.value - 0.5) * 2).clamp(0, 1)),
                    child: child,
                  )
                : CustomPaint(
                    painter: _PuffPainter(_run.value, widget.ring),
                    child: Opacity(
                      opacity: 1 - Curves.easeOut.transform(_run.value),
                      child: Transform.scale(
                        scale: 1 - 0.14 * travel.value,
                        alignment: Alignment.topLeft,
                        child: child,
                      ),
                    ),
                  ),
          ),
        );
      },
    );
  }
}

class _PuffPainter extends CustomPainter {
  final double t;
  final Color colour;
  const _PuffPainter(this.t, this.colour);

  @override
  void paint(Canvas canvas, Size size) {
    final out = Curves.easeOut.transform(t);
    canvas.drawCircle(
      Offset.zero,
      4 + 16 * out,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.5
        ..color = colour.withValues(alpha: colour.a * 0.5 * (1 - out)),
    );
  }

  @override
  bool shouldRepaint(_PuffPainter old) => old.t != t || old.colour != colour;
}

class DropSlot extends StatelessWidget {
  const DropSlot({super.key});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 3, vertical: 2),
      child: DashedOutline(
        colour: t.m.inkAt(0.4),
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: t.m.sunk,
            borderRadius: BorderRadius.circular(t.tokens.rSm),
          ),
          child: const SizedBox.expand(),
        ),
      ),
    );
  }
}

class DropZone extends StatefulWidget {
  final bool lit;
  final double weight;
  final double wash;
  final bool wave;
  final bool bend;
  final Widget? child;

  const DropZone({
    super.key,
    required this.lit,
    this.weight = 2,
    this.wash = 0,
    this.wave = false,
    this.bend = true,
    this.child,
  });

  @override
  State<DropZone> createState() => _DropZoneState();
}

class _DropZoneState extends State<DropZone> with TickerProviderStateMixin {
  AnimationController? _here;
  AnimationController? _took;
  AnimationController? _sheen;
  AnimationController? _ripple;
  ui.FragmentShader? _shader;
  ui.Image? _picture;
  Offset? _landed;
  Curve _rippleCurve = Curves.linear;
  final _boundary = GlobalKey();
  int _seen = 0;

  @override
  void initState() {
    super.initState();
    _seen = _landings;
  }

  @override
  void didUpdateWidget(DropZone old) {
    super.didUpdateWidget(old);
    if (widget.lit == old.lit) return;
    final motion = ThemeScope.of(context).motion;
    final here =
        _here ??= (AnimationController(vsync: this, value: old.lit ? 1 : 0)
          ..addStatusListener((_) {
            if (_here?.value == 0 && _here?.isAnimating == false) {
              _sheen?.stop();
            }
          }));
    if (widget.lit) {
      _seen = _landings;
      _go(here, motion.dropZone, 1);
      if (widget.wave &&
          !motion.sheen.isStill &&
          Wave.ready &&
          !StyleSheet.solid) {
        (_sheen ??= AnimationController(vsync: this))
            .repeat(period: motion.sheen.duration);
      }
    } else if (_landings != _seen && motion.carries) {
      here.value = 0;
      (_took ??= AnimationController(vsync: this))
        ..duration = motion.settle.duration * 2
        ..forward(from: 0);
      if (widget.wave) _land(motion);
    } else {
      _go(here, motion.dropZone.exit, 0);
    }
  }

  static void _go(AnimationController run, MotionSpec spec, double to) {
    if (spec.isStill) {
      run.value = to;
    } else {
      run.animateTo(to, duration: spec.duration);
    }
  }

  void _land(Motion motion) {
    final at = _local(_carriedAt);
    if (at == null ||
        motion.ripple.isStill ||
        !Wave.ready ||
        StyleSheet.solid) {
      return;
    }
    _dropPicture();
    _landed = at;
    _rippleCurve = motion.ripple.curve;
    (_ripple ??= (AnimationController(vsync: this)
      ..addStatusListener((status) {
        if (status == AnimationStatus.completed) _dropPicture();
      })))
      ..duration = motion.ripple.duration
      ..forward(from: 0);
    if (!widget.bend) return;
    SchedulerBinding.instance.addPostFrameCallback(
        (_) => SchedulerBinding.instance.addPostFrameCallback((_) => _snap()));
  }

  void _snap() {
    final box = _boundary.currentContext?.findRenderObject();
    if (!mounted ||
        _ripple?.isAnimating != true ||
        box is! RenderRepaintBoundary ||
        !box.hasSize) {
      return;
    }
    final ground = context.getInheritedWidgetOfExactType<ThemeScope>();
    final was =
        box.toImageSync(pixelRatio: MediaQuery.devicePixelRatioOf(context));
    _picture = ground == null ? was : Wave.grounded(was, ground.theme.m.panel);
    if (ground != null) was.dispose();
  }

  void _dropPicture() {
    final picture = _picture;
    _picture = null;
    if (picture != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) => picture.dispose());
    }
  }

  Offset? _local(Offset? global) {
    final box = context.findRenderObject();
    return global == null || box is! RenderBox || !box.attached
        ? null
        : box.globalToLocal(global);
  }

  WaveRing? _ring(Size size) {
    final ripple = _ripple;
    if (ripple != null && ripple.isAnimating) {
      final t = ripple.value;
      return WaveRing.landing(_landed!, size, t, _rippleCurve.transform(t),
          t * ripple.duration!.inMicroseconds / 1e6);
    }
    final sheen = _sheen;
    final shown = _here?.value ?? 0;
    if (sheen == null || shown <= 0) return null;
    return WaveRing.sheen(
        _local(_carriedAt) ?? size.center(Offset.zero),
        sheen.value,
        shown,
        (sheen.lastElapsedDuration?.inMicroseconds ?? 0) / 1e6);
  }

  @override
  void dispose() {
    _here?.dispose();
    _took?.dispose();
    _sheen?.dispose();
    _ripple?.dispose();
    _shader?.dispose();
    _picture?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final wave = widget.wave;
    final solid = StyleSheet.solid;
    var child = widget.child;
    if (wave) {
      if (widget.bend) child = RepaintBoundary(key: _boundary, child: child);
      final shader = scope.motion.carries && Wave.ready && !solid
          ? _shader ??= Wave.shader()
          : null;
      child = CustomPaint(
        foregroundPainter: shader == null
            ? null
            : RingPainter(
                shader: shader,
                ring: _ring,
                picture: () => _picture,
                inks: WaveInks.of(scope.theme.accent, solid: false),
                repaint: Listenable.merge([_here, _sheen, _ripple]),
              ),
        child: child,
      );
    }
    final zone = CustomPaint(
      foregroundPainter: _ZonePainter(
        here: _here,
        took: _took,
        lit: widget.lit,
        colour: wave && solid ? scope.theme.accent : scope.theme.m.drop,
        weight: widget.weight,
        wash: widget.wash,
        arrive: scope.motion.carries ? scope.motion.settle.curve : null,
        edge: wave && !solid && scope.motion.level == AnimationLevel.minimal
            ? scope.theme.accent
            : null,
      ),
      child: child,
    );
    return wave ? RepaintBoundary(child: zone) : zone;
  }
}

class _ZonePainter extends CustomPainter {
  final Animation<double>? here;
  final Animation<double>? took;
  final bool lit;
  final Color colour;
  final double weight;
  final double wash;
  final Curve? arrive;
  final Color? edge;

  _ZonePainter({
    required this.here,
    required this.took,
    required this.lit,
    required this.colour,
    required this.weight,
    required this.wash,
    required this.arrive,
    this.edge,
  }) : super(repaint: Listenable.merge([here, took]));

  @override
  void paint(Canvas canvas, Size size) {
    final shown = here?.value ?? (lit ? 1.0 : 0.0);
    final taking = took;
    final flash = taking == null || !taking.isAnimating ? 0.0 : taking.value;
    final glow = flash == 0 ? 0.0 : 1 - Curves.easeOut.transform(flash);
    final ring = math.max(shown, glow);
    if (ring <= 0) return;
    final inset = (arrive == null ? 0.0 : (1 - arrive!.transform(shown)) * 3) +
        4 * math.sin(math.pi * flash) * (1 - flash);
    final box = (Offset.zero & size).deflate(weight / 2 + inset);
    final edge = this.edge;
    if (edge != null && shown > 0) {
      canvas
        ..save()
        ..clipRect(Offset.zero & size)
        ..drawRect(
            (Offset.zero & size).deflate(1),
            Paint()
              ..style = PaintingStyle.stroke
              ..strokeWidth = 6
              ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 6)
              ..color = edge.withValues(alpha: edge.a * 0.3 * shown))
        ..restore();
    }
    final fill = wash * shown + 0.05 * glow;
    if (fill > 0) {
      canvas.drawRect(Offset.zero & size,
          Paint()..color = colour.withValues(alpha: colour.a * fill));
    }
    canvas.drawRect(
      box,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = weight
        ..color = colour.withValues(alpha: colour.a * ring),
    );
  }

  @override
  bool shouldRepaint(_ZonePainter old) =>
      old.here != here ||
      old.took != took ||
      old.lit != lit ||
      old.colour != colour ||
      old.weight != weight ||
      old.wash != wash ||
      old.arrive != arrive ||
      old.edge != edge;
}
