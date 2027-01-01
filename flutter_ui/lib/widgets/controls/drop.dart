import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';

import '../../theme/motion.dart';
import '../dashed_outline.dart';
import '../drag_out.dart';
import '../window_drag.dart';
import 'base.dart';
import 'motion.dart';
import 'reveal.dart';

int _landings = 0;
int _quiet = -1;

class LiftDraggable<T extends Object> extends StatefulWidget {
  final T data;
  final Widget feedback;
  final Widget child;
  final bool clickable;
  final VoidCallback? onDragStarted;
  final DragUpdateCallback? onDragUpdate;
  final VoidCallback? onDragEnd;

  const LiftDraggable({
    super.key,
    required this.data,
    required this.feedback,
    required this.child,
    this.clickable = false,
    this.onDragStarted,
    this.onDragUpdate,
    this.onDragEnd,
  });

  @override
  State<LiftDraggable<T>> createState() => _LiftDraggableState<T>();
}

class _LiftDraggableState<T extends Object> extends State<LiftDraggable<T>> {
  final _away = ValueNotifier(false);
  WindowDrag? _flight;

  Drag _start(Drag drag, Offset at) {
    final locate = context.getInheritedWidgetOfExactType<WindowDrags>()?.locate;
    final binding = WidgetsBinding.instance;
    if (locate == null || binding is! DragHitTesting) return drag;
    return _flight = WindowDrag(drag, View.of(context).viewId, locate,
        _Carried(child: widget.feedback), _away, binding, at);
  }

  @override
  Widget build(BuildContext context) {
    final across = WindowDrags.of(context)?.locate != null;
    final feedback = _Carried(child: widget.feedback);
    if (!across && !widget.clickable) {
      return Draggable<T>(
        data: widget.data,
        dragAnchorStrategy: pointerDragAnchorStrategy,
        feedback: feedback,
        onDragStarted: widget.onDragStarted,
        onDragUpdate: widget.onDragUpdate,
        onDragEnd: _end,
        child: widget.child,
      );
    }
    return _LiftDrag<T>(
      data: widget.data,
      clickable: widget.clickable,
      start: _start,
      dragAnchorStrategy: pointerDragAnchorStrategy,
      feedback: ValueListenableBuilder<bool>(
        valueListenable: _away,
        child: feedback,
        builder: (_, away, child) => away ? const SizedBox.shrink() : child!,
      ),
      onDragStarted: widget.onDragStarted,
      onDragUpdate: (details) {
        if (_away.value) {
          dragOut.start();
        } else {
          widget.onDragUpdate?.call(_flight?.original ?? details);
        }
      },
      onDragEnd: _end,
      child: widget.child,
    );
  }

  void _end(DraggableDetails details) {
    final flight = _flight;
    _flight = null;
    widget.onDragEnd?.call();
    if (details.wasAccepted) _landings++;
    if (!mounted) return;
    final scope = context.getInheritedWidgetOfExactType<ThemeScope>();
    final remote = flight?.remote;
    final overlay = remote != null && details.wasAccepted
        ? remote.overlay : Overlay.maybeOf(context);
    if (overlay == null || !overlay.mounted) return;
    final ground = overlay.context.findRenderObject();
    final home = context.findRenderObject();
    if (scope == null ||
        !scope.motion.carries ||
        ground is! RenderBox ||
        home is! RenderBox ||
        !home.attached) {
      return;
    }
    final feedback = widget.feedback;
    final from = ground.globalToLocal(!details.wasAccepted && flight != null
        ? flight.position : details.offset);
    final back = details.wasAccepted
        ? null
        : home.localToGlobal(Offset.zero, ancestor: ground);
    late final OverlayEntry entry;
    entry = OverlayEntry(
      builder: (_) => _Landing(
        from: from,
        home: back,
        spec: details.wasAccepted ? scope.motion.settle : scope.motion.tie,
        ring: scope.theme.m.drop,
        landing: _landings,
        done: entry.remove,
        child: feedback,
      ),
    );
    overlay.insert(entry);
  }
}

class _LiftDrag<T extends Object> extends Draggable<T> {
  final Drag Function(Drag, Offset) start;
  final bool clickable;
  const _LiftDrag({
    required this.start,
    required this.clickable,
    required super.child,
    required super.feedback,
    super.data,
    super.dragAnchorStrategy,
    super.onDragStarted,
    super.onDragUpdate,
    super.onDragEnd,
  });

  @override
  MultiDragGestureRecognizer createRecognizer(
          GestureMultiDragStartCallback onStart) {
    final recognizer = clickable
        ? _ButtonDragRecognizer()
        : ImmediateMultiDragGestureRecognizer(allowedButtonsFilter: allowedButtonsFilter);
    return recognizer..onStart = (at) {
      final drag = onStart(at);
      return drag == null ? null : start(drag, at);
    };
  }
}

class _ButtonDragRecognizer extends ImmediateMultiDragGestureRecognizer {
  @override
  MultiDragPointerState createNewPointerState(PointerDownEvent event) =>
      event.kind == PointerDeviceKind.mouse
          ? _ButtonPress(event.position, event.kind, gestureSettings)
          : super.createNewPointerState(event);
}

class _ButtonPress extends MultiDragPointerState {
  _ButtonPress(super.initialPosition, super.kind, super.gestureSettings);

  @override
  void checkForResolutionAfterMove() {
    if (pendingDelta!.distance > 6) resolve(GestureDisposition.accepted);
  }

  @override
  void accepted(GestureMultiDragStartCallback starter) => starter(initialPosition);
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
  final int landing;
  final VoidCallback done;
  final Widget child;

  const _Landing({
    required this.from,
    required this.home,
    required this.spec,
    required this.ring,
    required this.landing,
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
                ? EdgeReveal(
                    progress: 1 - Curves.easeIn.transform(((_run.value - 0.5) * 2).clamp(0, 1)),
                    edge: Alignment.centerLeft,
                    child: child!,
                  )
                : CustomPaint(
                    painter: _PuffPainter(
                        _run.value, widget.ring, widget.landing),
                    child: EdgeReveal(
                      progress: 1 - Curves.easeOut.transform(_run.value),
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
  final int landing;
  const _PuffPainter(this.t, this.colour, this.landing);

  @override
  void paint(Canvas canvas, Size size) {
    if (landing == _quiet) return;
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
  final bool quiet;
  final Widget? child;

  const DropZone({
    super.key,
    required this.lit,
    this.weight = 2,
    this.wash = 0,
    this.quiet = false,
    this.child,
  });

  @override
  State<DropZone> createState() => _DropZoneState();
}

class _DropZoneState extends State<DropZone> with TickerProviderStateMixin {
  AnimationController? _here;
  AnimationController? _took;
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
    final here = _here ??=
        AnimationController(vsync: this, value: old.lit ? 1 : 0);
    if (widget.lit) {
      _seen = _landings;
      _go(here, motion.dropZone, 1);
    } else if (_landings != _seen && motion.carries) {
      here.value = 0;
      if (widget.quiet) {
        _quiet = _landings;
      } else {
        (_took ??= AnimationController(vsync: this))
          ..duration = motion.settle.duration * 2
          ..forward(from: 0);
      }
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

  @override
  void dispose() {
    _here?.dispose();
    _took?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    return CustomPaint(
      foregroundPainter: _ZonePainter(
        here: _here,
        took: _took,
        lit: widget.lit,
        colour: scope.theme.m.drop,
        weight: widget.weight,
        wash: widget.wash,
        arrive: scope.motion.carries ? scope.motion.settle.curve : null,
      ),
      child: widget.child,
    );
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

  _ZonePainter({
    required this.here,
    required this.took,
    required this.lit,
    required this.colour,
    required this.weight,
    required this.wash,
    required this.arrive,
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
      old.arrive != arrive;
}
