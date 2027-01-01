// The moving parts the house controls share: the entrance a floating surface
// makes, what a pressable thing does under the pointer, and the quarter turn a
// twirl takes.
//
// Timing is never stated here. Each of these is handed a `MotionSpec` from the
// theme scope's `motion` (theme/motion.dart), which is where the shape and the
// user's animation level are answered.

import 'dart:math' as math;
import 'dart:ui' as ui show Image;
import 'dart:ui' show ImageFilter;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter/widgets.dart';

import '../../icons/glyph_morph.dart';
import '../../icons/glyph_pairs.dart';
import '../../icons/icon_style.dart';
import '../../icons/lumit_icon.dart';
import '../../theme/motion.dart';
import 'base.dart';
import 'reveal.dart';

export '../../icons/glyph_pairs.dart' show glyphFor;

/// Plays [child] in once, when it is first put on screen: an edge reveal, with
/// a short travel from [rise] and a growth from [scale] where those are given.
///
/// In plain terms, this is how a menu, a dialogue or a tooltip arrives. It
/// only ever plays forwards and only once. Leaving is the caller taking the
/// widget away, which is immediate: what the user dismissed is gone when they
/// dismissed it, and nothing waits on an animation to finish.
///
/// **The child answers the pointer from its first frame.** The reveal and the
/// transform are paint only, so a menu can be clicked while it is still
/// arriving.
///
/// **Under a still spec no controller is made** (docs/15-DESIGN.md §8, "springs
/// don't mount"). Whether to play is decided once, when the widget mounts, and
/// the tree it builds is the same either way, so changing the animation level
/// while a window is open never rebuilds what is inside that window.
class Entrance extends StatefulWidget {
  final MotionSpec spec;

  /// Where the child starts, in pixels below its rest. Negative starts above.
  final double rise;

  /// The size the child starts at, 1 being its own.
  final double scale;

  final Alignment alignment;

  /// Whether this is the dimming behind a surface. Fixed by the call site rather than worked
  /// out from [rise] and [scale], which change with the animation level: the
  /// tree built here must not change shape under a child that is on screen.
  final bool scrim;

  final double blur;

  /// Whether this is what is on a surface rather than the surface itself. It
  /// then plays only inside an entrance that leads and is still playing, and
  /// starts a beat after it.
  final bool follows;

  /// Whether this is a floating surface arriving, which what is on it follows
  /// in. Off for content coming up in a place that was already there, a
  /// settings page or a tab's body, so a menu surface drawn inside one is not
  /// played again with every page.
  final bool leads;

  final Widget child;

  const Entrance({
    super.key,
    required this.spec,
    this.rise = 0,
    this.scale = 1,
    this.alignment = Alignment.center,
    this.leads = false,
    required this.child,
  })  : scrim = false,
        blur = 0,
        follows = false;

  const Entrance.scrim({super.key, required this.spec, required this.child})
      : rise = 0,
        scale = 1,
        alignment = Alignment.center,
        scrim = true,
        blur = 0,
        follows = false,
        leads = false;

  /// What is on a surface, following the surface in: a menu's rows, a
  /// dialogue's strips and body. The surface arrives first and this comes up
  /// behind it, out of [blur] and up from [rise].
  ///
  /// Wrapped round the content by the surface itself, which cannot know how
  /// it was put on screen. So this looks for the [Entrance] above it, and
  /// stays still unless that one leads and is still playing: a surface that
  /// is simply there or took over from another has its content with it.
  const Entrance.content({
    super.key,
    required this.spec,
    this.rise = 0,
    this.blur = 0,
    required this.child,
  })  : scale = 1,
        alignment = Alignment.center,
        scrim = false,
        follows = true,
        leads = false;

  @override
  State<Entrance> createState() => _EntranceState();
}

class _EntranceState extends State<Entrance>
    with SingleTickerProviderStateMixin {
  static const double _lag = 0.2;

  AnimationController? _controller;
  Animation<double> _fade = kAlwaysCompleteAnimation;
  Animation<double> _travel = kAlwaysCompleteAnimation;

  @override
  void initState() {
    super.initState();
    final spec = widget.spec;
    if (spec.isStill) return;
    final follows = widget.follows;
    if (follows) {
      final surface =
          context.getInheritedWidgetOfExactType<_EntranceScope>()?.progress;
      if (surface == null || surface.isCompleted) return;
    }
    final controller =
        AnimationController(vsync: this, duration: spec.duration);
    _controller = controller;
    // The fade is done in the first two thirds, so the surface is whole while
    // it is still coming to rest. A plain ease, because a curve that
    // overshoots would ask for an opacity above one.
    _fade = CurvedAnimation(
      parent: controller,
      curve: follows
          ? const Interval(_lag, 0.8, curve: Curves.easeOut)
          : const Interval(0, 0.66, curve: Curves.easeOut),
    );
    _travel = CurvedAnimation(
      parent: controller,
      curve: follows ? Interval(_lag, 1, curve: spec.curve) : spec.curve,
    );
    controller.forward();
  }

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => _EntranceScope(
        progress: widget.leads
            ? _controller ?? kAlwaysCompleteAnimation
            : kAlwaysCompleteAnimation,
        child: FadeTransition(
          opacity: widget.scrim ? _fade : _fade.drive(Tween(begin: 0.9, end: 1.0)),
          child: widget.scrim
              ? widget.child
              : AnimatedBuilder(
                  animation: _travel,
                  child: widget.child,
                  builder: (context, child) {
                    final left = 1 - _travel.value;
                    final stationary = widget.scale == 1 && widget.rise == 0;
                    if (stationary || !widget.leads) {
                      child = EdgeReveal(
                        progress: stationary
                            ? _travel.value
                            : (_travel.value * 2).clamp(0.0, 1.0),
                        edge: widget.alignment.y > 0
                            ? Alignment.bottomCenter
                            : Alignment.topCenter,
                        child: child!,
                      );
                    }
                    if (widget.follows) {
                      final sigma = widget.blur * left;
                      return ImageFiltered(
                        // Off at rest, so settled content is drawn straight
                        // and not through a layer.
                        enabled: sigma > 0.05,
                        imageFilter: ImageFilter.blur(
                          sigmaX: sigma,
                          sigmaY: sigma,
                          tileMode: TileMode.decal,
                        ),
                        child: Transform.translate(
                          offset: Offset(0, widget.rise * left),
                          // Rows are pressed where they will be, not where
                          // they are drawn on the way there.
                          transformHitTests: false,
                          child: child,
                        ),
                      );
                    }
                    final scale = 1 - (1 - widget.scale) * left;
                    return Transform(
                      transform: Matrix4.identity()
                        ..translateByDouble(0, widget.rise * left, 0, 1)
                        ..scaleByDouble(scale, scale, 1, 1),
                      alignment: widget.alignment,
                      transformHitTests: false,
                      child: child,
                    );
                  },
                ),
        ),
      );
}

class _EntranceScope extends InheritedWidget {
  final Animation<double> progress;

  const _EntranceScope({required this.progress, required super.child});

  // Read once, as the content mounts.
  @override
  bool updateShouldNotify(_EntranceScope old) => false;
}

class HoverFill extends StatefulWidget {
  final bool selected;

  final bool inset;
  final BorderRadius? radius;
  final MouseCursor cursor;
  final Widget? child;
  final Widget Function(bool over)? builder;

  const HoverFill({
    super.key,
    this.selected = false,
    this.inset = false,
    this.radius,
    this.cursor = MouseCursor.defer,
    this.child,
    this.builder,
  }) : assert(child != null || builder != null);

  @override
  State<HoverFill> createState() => _HoverFillState();
}

class _HoverFillState extends State<HoverFill> {
  bool _over = false;

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final m = scope.theme.m;
    final inset = widget.inset ? m.rowInset : 0.0;
    final child = widget.builder?.call(_over) ?? widget.child!;
    final box = m.rowBox(context, {
      if (_over) WidgetState.hovered,
      if (widget.selected) WidgetState.selected,
    });
    final step = widget.selected || _over
        ? scope.motion.mark
        : scope.motion.rowTrail;
    final fill = AnimatedContainer(
      duration: step.duration,
      curve: step.curve,
      decoration: box.copyWith(
        borderRadius: widget.radius ??
            (inset > 0 ? BorderRadius.circular(m.rSm) : null),
      ),
      child: inset > 0 ? null : child,
    );
    return MouseRegion(
      cursor: widget.cursor,
      onEnter: (_) => setState(() => _over = true),
      onExit: (_) => setState(() => _over = false),
      child: inset > 0
          ? Stack(children: [
              Positioned.fill(left: inset, right: inset, child: fill),
              child,
            ])
          : fill,
    );
  }
}

/// The lighting and the swelling a pressable thing does under the pointer,
/// kept apart from any one widget so a scrollbar's thumb and a mark move
/// alike.
///
/// [light] runs from 0 to 1. Every animation level keeps it, because it is what
/// says a thing can be pressed. [swell] is the growing that goes with it, which
/// only Full plays.
///
/// Nothing is made until the pointer first arrives, so a Timeline full of
/// switches nobody has pointed at holds no controllers.
class HoverGlow {
  final TickerProvider _vsync;
  final VoidCallback _onChange;
  AnimationController? _light;
  AnimationController? _swell;
  bool _over = false;
  bool _held = false;
  bool _gone = false;

  HoverGlow(this._vsync, this._onChange);

  bool get held => _held;

  /// How lit it is, 0 at rest and 1 under the pointer or in the hand.
  double get light => _light?.value ?? 0;

  /// Note where the pointer is. Only what is given changes. A null [motion]
  /// is a tree with no theme scope, where nothing is drawn lit anyway.
  void mark(Motion? motion,
      {bool? over, bool? held, bool snaps = false, bool swells = true}) {
    if (motion == null || _gone) return;
    final was = _over || _held;
    final wasHeld = _held;
    _over = over ?? _over;
    _held = held ?? _held;
    final now = _over || _held;
    if (now != was) {
      _run(
          _light ??= _make(),
          snaps
              ? MotionSpec.still
              : now
                  ? motion.hoverIn
                  : motion.hoverOut,
          now);
      if (swells || _swell != null) _run(_swell ??= _make(), motion.swell, now);
    } else if (_held != wasHeld) {
      _onChange();
    }
  }

  /// A press takes the swell back in, quickly, and letting go springs it out
  /// again, so a thing that swelled under the pointer gives under the finger.
  void press(Motion? motion, {required bool down}) {
    final swell = _swell;
    if (motion == null ||
        swell == null ||
        motion.swell.isStill ||
        !_over ||
        _gone) {
      return;
    }
    if (down) {
      swell.duration = motion.hoverIn.duration;
      swell.reverse();
    } else {
      _run(swell, motion.swell, true);
    }
  }

  /// How far out the swell is: 0 at rest, 1 at its size, and a little past 1
  /// on the way where the shape springs. Always 0 where nothing swells.
  double swell(Motion motion) {
    final controller = _swell;
    if (controller == null || motion.swell.isStill) return 0;
    // Out on the swell's own curve, back on a plain ease: a spring run
    // backwards would grow again before it shrank.
    return controller.status == AnimationStatus.reverse
        ? Curves.easeIn.transform(controller.value)
        : motion.swell.curve.transform(controller.value);
  }

  AnimationController _make() =>
      AnimationController(vsync: _vsync)..addListener(_onChange);

  static void _run(AnimationController controller, MotionSpec spec, bool on) {
    if (spec.isStill) {
      controller.value = on ? 1 : 0;
      return;
    }
    controller.duration = spec.duration;
    if (on) {
      controller.forward();
    } else {
      controller.reverse();
    }
  }

  void dispose() {
    _gone = true;
    _light?.dispose();
    _swell?.dispose();
  }
}

/// Says a thing can be pressed: it lights under the pointer and takes the
/// click cursor, and where [swells] is set it grows a little as well.
///
/// [builder] is handed how lit it is, 0 to 1 (see [HoverGlow]). The growing is
/// paint only, so nothing beside it moves.
///
/// Swelling is for a mark that stands alone and opens something: a tag, a
/// close mark, a swatch. A column of switches or a list of names only lights,
/// since a row of things all bobbing under a passing pointer is noise.
class HoverMark extends StatefulWidget {
  final bool swells;
  final bool snaps;
  final MouseCursor cursor;

  final Alignment alignment;
  final Widget Function(BuildContext context, double lit) builder;
  final VoidCallback? onPressed;
  final double? ringRadius;
  final bool ringInside;

  const HoverMark({
    super.key,
    this.swells = false,
    this.snaps = false,
    this.cursor = SystemMouseCursors.click,
    this.alignment = Alignment.center,
    this.onPressed,
    this.ringRadius,
    this.ringInside = false,
    required this.builder,
  });

  @override
  State<HoverMark> createState() => _HoverMarkState();
}

class _HoverMarkState extends State<HoverMark> with TickerProviderStateMixin {
  late final HoverGlow _glow = HoverGlow(this, () => setState(() {}));
  ControlFocusNode? _focus;
  bool _ringed = false;

  @override
  void dispose() {
    _glow.dispose();
    _focus?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final press = widget.onPressed;
    if (press == null) return _mark(context);
    final m = ThemeScope.of(context).theme.m;
    return FocusableActionDetector(
      focusNode: _focus ??= ControlFocusNode(debugLabel: 'mark'),
      shortcuts: const {
        SingleActivator(LogicalKeyboardKey.enter): ActivateIntent(),
        SingleActivator(LogicalKeyboardKey.numpadEnter): ActivateIntent(),
        SingleActivator(LogicalKeyboardKey.space): ActivateIntent(),
      },
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          press();
          return null;
        }),
      },
      onShowFocusHighlight: (on) => setState(() => _ringed = on),
      child: Container(
        foregroundDecoration:
            _ringed
                ? m.focusRing(
                    radius: widget.ringRadius, inset: widget.ringInside)
                : null,
        child: _mark(context),
      ),
    );
  }

  Widget _mark(BuildContext context) {
    final motion = ThemeScope.of(context).motion;
    final child = widget.builder(context, _glow.light);
    return MouseRegion(
      cursor: widget.cursor,
      onEnter: (_) => _glow.mark(motion, over: true,
          snaps: widget.snaps, swells: widget.swells),
      onExit: (_) => _glow.mark(motion, over: false,
          snaps: widget.snaps, swells: widget.swells),
      child: widget.swells
          ? Listener(
              onPointerDown: (_) => _glow.press(motion, down: true),
              onPointerUp: (_) => _glow.press(motion, down: false),
              onPointerCancel: (_) => _glow.press(motion, down: false),
              child: Transform.scale(
                scale: 1 + (motion.swellScale - 1) * _glow.swell(motion),
                alignment: widget.alignment,
                // Pressed where it rests, not where it is drawn on the way.
                transformHitTests: false,
                child: child,
              ),
            )
          : child,
    );
  }
}

class OpenReveal extends StatefulWidget {
  final bool open;
  final Widget child;

  const OpenReveal({super.key, required this.open, required this.child});

  @override
  State<OpenReveal> createState() => _OpenRevealState();
}

class _OpenRevealState extends State<OpenReveal> {
  Widget? _outgoing;

  @override
  void didUpdateWidget(OpenReveal oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.open) {
      _outgoing = null;
    } else if (oldWidget.open) {
      _outgoing = oldWidget.child;
    }
  }

  void _finishClose() {
    if (!widget.open && _outgoing != null) {
      setState(() => _outgoing = null);
    }
  }

  @override
  Widget build(BuildContext context) {
    final spec = ThemeScope.of(context).motion.reveal;
    if (spec.isStill) _outgoing = null;
    return TweenAnimationBuilder<double>(
      tween: Tween(end: widget.open ? 1.0 : 0.0),
      duration: spec.duration,
      curve: spec.curve,
      onEnd: spec.isStill || widget.open ? null : _finishClose,
      child: widget.open ? widget.child : _outgoing,
      builder: (_, amount, body) => amount == 0
          ? const SizedBox.shrink()
          : IgnorePointer(
              ignoring: !widget.open,
              child: ExcludeFocus(
                excluding: !widget.open,
                child: ClipRect(
                  child: Align(
                    alignment: Alignment.topCenter,
                    heightFactor: amount,
                    widthFactor: 1,
                    child: body,
                  ),
                ),
              ),
            ),
    );
  }
}

/// A twirl's triangle, turned a quarter as it opens or shuts.
///
/// [child] is the glyph for the state [open] says, exactly as the caller drew
/// it before. At rest nothing is rotated, so the glyph sits on the same pixels
/// it always did. It turns only when [open] changes while it is on screen: a
/// row scrolled into view arrives already facing the right way. Pressed again
/// mid-turn, it turns back from where it is.
class TwirlTurn extends StatefulWidget {
  final bool open;
  final Widget child;

  const TwirlTurn({super.key, required this.open, required this.child});

  @override
  State<TwirlTurn> createState() => _TwirlTurnState();
}

class _TwirlTurnState extends State<TwirlTurn>
    with SingleTickerProviderStateMixin {
  /// How open the triangle looks, 0 pointing right and 1 pointing down.
  AnimationController? _controller;

  @override
  void didUpdateWidget(TwirlTurn old) {
    super.didUpdateWidget(old);
    if (old.open == widget.open) return;
    final spec = ThemeScope.of(context).motion.mark;
    final controller = _controller ??=
        AnimationController(vsync: this, value: old.open ? 1 : 0)
          ..addListener(() => setState(() {}));
    final to = widget.open ? 1.0 : 0.0;
    if (spec.isStill) {
      controller.value = to;
      return;
    }
    controller
      ..duration = spec.duration
      ..animateTo(to, curve: spec.curve);
  }

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final open = _controller?.value ?? (widget.open ? 1.0 : 0.0);
    // The glyph for the state it is going to, turned back by how far it has
    // still to go: the down-pointing one anticlockwise, the right-pointing
    // one clockwise.
    final left = widget.open ? open - 1 : open;
    return Transform.rotate(
      angle: left * math.pi / 2,
      child: widget.child,
    );
  }
}

class Shake extends StatefulWidget {
  final int count;
  final Widget child;

  const Shake({super.key, required this.count, required this.child});

  @override
  State<Shake> createState() => _ShakeState();
}

class _ShakeState extends State<Shake> with SingleTickerProviderStateMixin {
  AnimationController? _run;
  double _reach = 0;

  @override
  void didUpdateWidget(Shake old) {
    super.didUpdateWidget(old);
    if (widget.count == old.count) return;
    final motion = ThemeScope.of(context).motion;
    if (motion.shake.isStill) return;
    _reach = motion.shakeReach;
    (_run ??= AnimationController(vsync: this))
      ..duration = motion.shake.duration
      ..forward(from: 0);
  }

  @override
  void dispose() {
    _run?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
        animation: _run ?? kAlwaysCompleteAnimation,
        child: widget.child,
        builder: (context, child) {
          final t = _run?.value ?? 1;
          return Transform.translate(
            offset:
                Offset(_reach * math.sin(t * math.pi * 4) * (1 - t), 0),
            transformHitTests: false,
            child: child,
          );
        },
      );
}

VoidCallback? leaveGhost(
  GlobalKey boundary,
  OverlayState overlay, {
  required MotionSpec spec,
  double scale = 1,
  Alignment alignment = Alignment.center,
  Color? scrim,
}) {
  if (spec.isStill || !overlay.mounted) return null;
  final box = boundary.currentContext?.findRenderObject();
  final ground = overlay.context.findRenderObject();
  if (box is! RenderRepaintBoundary || ground is! RenderBox || !box.attached) {
    return null;
  }
  final ui.Image image;
  final Rect rect;
  try {
    final at = box.localToGlobal(Offset.zero, ancestor: ground);
    final far = box.localToGlobal(box.size.bottomRight(Offset.zero),
        ancestor: ground);
    rect = Rect.fromPoints(at, far);
    if (rect.isEmpty) return null;
    final grown =
        (box.localToGlobal(const Offset(1, 0)) - box.localToGlobal(Offset.zero))
            .distance;
    final ratio = View.maybeOf(overlay.context)?.devicePixelRatio ?? 1;
    image = box.toImageSync(pixelRatio: ratio * grown);
  } on Object {
    return null;
  }
  var gone = false;
  late final OverlayEntry entry;
  void drop() {
    if (gone) return;
    gone = true;
    entry.remove();
  }

  entry = OverlayEntry(
    builder: (_) => _Ghost(
      image: image,
      rect: rect,
      spec: spec,
      scale: scale,
      alignment: alignment,
      scrim: scrim,
      done: drop,
    ),
  );
  overlay.insert(entry);
  return drop;
}

class _Ghost extends StatefulWidget {
  final ui.Image image;
  final Rect rect;
  final MotionSpec spec;
  final double scale;
  final Alignment alignment;
  final Color? scrim;
  final VoidCallback done;

  const _Ghost({
    required this.image,
    required this.rect,
    required this.spec,
    required this.scale,
    required this.alignment,
    required this.scrim,
    required this.done,
  });

  @override
  State<_Ghost> createState() => _GhostState();
}

class _GhostState extends State<_Ghost> with SingleTickerProviderStateMixin {
  late final AnimationController _run =
      AnimationController(vsync: this, duration: widget.spec.duration)
        ..addStatusListener((status) {
          if (status == AnimationStatus.completed) widget.done();
        })
        ..forward();
  late final Animation<double> _gone =
      CurvedAnimation(parent: _run, curve: widget.spec.curve);

  @override
  void dispose() {
    _run.dispose();
    widget.image.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Positioned.fill(
        child: IgnorePointer(
          child: Stack(
            children: [
              if (widget.scrim case final scrim?)
                Positioned.fill(child: FadeTransition(
                  opacity: ReverseAnimation(_gone), child: ColoredBox(color: scrim))),
              Positioned.fromRect(
                rect: widget.rect,
                child: revealSwap(ScaleTransition(
                  scale: Tween<double>(begin: 1, end: widget.scale).animate(_gone),
                  alignment: widget.alignment,
                  child: RawImage(image: widget.image, fit: BoxFit.fill),
                ), ReverseAnimation(_gone)),
              ),
            ],
          ),
        ),
      );
}

class SlideTray extends StatefulWidget {
  final Decoration chip;
  final bool shown;
  final Widget child;

  const SlideTray({
    super.key,
    required this.chip,
    this.shown = true,
    required this.child,
  });

  static bool around(BuildContext context) =>
      context.getInheritedWidgetOfExactType<_SlideScope>() != null;

  @override
  State<SlideTray> createState() => _SlideTrayState();
}

class _SlideScope extends InheritedWidget {
  final _SlideTrayState tray;

  const _SlideScope({required this.tray, required super.child});

  @override
  bool updateShouldNotify(_SlideScope old) => false;
}

class _SlideTrayState extends State<SlideTray>
    with SingleTickerProviderStateMixin {
  final ValueNotifier<int> _turn = ValueNotifier<int>(0);
  AnimationController? _run;
  MotionSpec _spec = MotionSpec.still;
  RenderBox? _target;
  Rect? _from;
  Rect? _shown;
  bool _live = true;

  void _aim(RenderBox? box) {
    if (!mounted || identical(box, _target)) return;
    if (box != null && !_live) return;
    _target = box;
    final shown = _shown;
    if (box != null && shown != null && !_spec.isStill) {
      _from = shown;
      (_run ??= AnimationController(vsync: this)
            ..addListener(() => _turn.value++))
        ..duration = _spec.duration
        ..forward(from: 0);
    } else if (box != null) {
      _from = null;
    }
    _turn.value++;
  }

  Rect? _place() {
    final target = _target;
    final tray = context.findRenderObject();
    if (target == null ||
        tray is! RenderBox ||
        !target.attached ||
        !target.hasSize) {
      return _shown = null;
    }
    final rest = target.localToGlobal(Offset.zero, ancestor: tray) & target.size;
    final from = _from;
    final t = _run?.value ?? 1;
    return _shown = from == null || t >= 1
        ? rest
        : Rect.lerp(from, rest, _spec.curve.transform(t));
  }

  @override
  void deactivate() {
    _live = false;
    super.deactivate();
  }

  @override
  void activate() {
    super.activate();
    _live = true;
  }

  @override
  void dispose() {
    _run?.dispose();
    _turn.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    _spec = ThemeScope.of(context).motion.slide;
    return _SlideScope(
      tray: this,
      child: CustomPaint(
        painter: _SlidePainter(this, widget.chip, widget.shown),
        child: widget.child,
      ),
    );
  }
}

class _SlidePainter extends CustomPainter {
  final _SlideTrayState tray;
  final Decoration chip;
  final bool shown;

  _SlidePainter(this.tray, this.chip, this.shown) : super(repaint: tray._turn);

  @override
  void paint(Canvas canvas, Size size) {
    final at = tray._place();
    if (at == null || !shown) return;
    final painter = chip.createBoxPainter();
    painter.paint(canvas, at.topLeft, ImageConfiguration(size: at.size));
    painter.dispose();
  }

  @override
  bool shouldRepaint(_SlidePainter old) =>
      old.chip != chip || old.shown != shown;
}

class SlideTarget extends SingleChildRenderObjectWidget {
  final bool active;

  const SlideTarget({super.key, required this.active, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderSlideTarget()
    ..tray = context.dependOnInheritedWidgetOfExactType<_SlideScope>()?.tray
    ..active = active;

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) {
    (renderObject as _RenderSlideTarget)
      ..tray = context.dependOnInheritedWidgetOfExactType<_SlideScope>()?.tray
      ..active = active;
  }
}

class _RenderSlideTarget extends RenderProxyBox {
  _SlideTrayState? _tray;
  bool _active = false;

  set tray(_SlideTrayState? to) {
    if (identical(to, _tray)) return;
    _leave();
    _tray = to;
    if (_active) to?._aim(this);
  }

  set active(bool on) {
    if (on == _active) return;
    _active = on;
    if (on) {
      _tray?._aim(this);
    } else {
      _leave();
    }
  }

  void _leave() {
    if (identical(_tray?._target, this)) _tray?._aim(null);
  }

  @override
  void detach() {
    _leave();
    super.detach();
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    if (_active) _tray?._aim(this);
  }
}

class GlyphSwap extends StatefulWidget {
  final String glyph;
  final Widget child;
  final double size;
  final Color? colour;

  const GlyphSwap({
    super.key,
    required this.glyph,
    required this.child,
    this.size = 16,
    this.colour,
  });

  @override
  State<GlyphSwap> createState() => _GlyphSwapState();
}

class _GlyphSwapState extends State<GlyphSwap>
    with SingleTickerProviderStateMixin {
  AnimationController? _run;
  CurvedAnimation? _arrive;
  Widget? _was;
  GlyphMorph? _morph;
  String? _from;
  Color? _fromColour;
  Curve _curve = Curves.easeOut;

  AnimationController _controller() =>
      _run ??= AnimationController(vsync: this)
        ..addStatusListener((status) {
          if (status == AnimationStatus.completed && mounted) {
            setState(() {
              _was = null;
              _morph = null;
            });
          }
        });

  Color? _tint(Color? colour) =>
      colour ?? DefaultTextStyle.of(context).style.color;

  @override
  void didUpdateWidget(GlyphSwap old) {
    super.didUpdateWidget(old);
    if (old.glyph == widget.glyph) return;
    final scope = ThemeScope.of(context);
    final motion = scope.motion;
    final before = old.glyph, after = widget.glyph;
    if (!motion.glyph.isStill) {
      final run = _controller();
      final running = _morph;
      if (running != null && run.isAnimating && _from == after) {
        _morph = running.back;
        _from = before;
        _fromColour = _tint(old.colour);
        run.forward(from: 1 - run.value);
        return;
      }
      final morph = GlyphMorph.between(
        IconStyle.resolve(before, scope.theme, widget.size),
        IconStyle.resolve(after, scope.theme, widget.size),
      );
      if (morph != null) {
        _was = null;
        _morph = morph;
        _from = before;
        _fromColour = _tint(old.colour);
        _curve = motion.glyph.curve;
        run
          ..duration = motion.glyph.duration
          ..forward(from: 0);
        return;
      }
    }
    _morph = null;
    if (motion.swap.isStill || !motion.carries) {
      _was = null;
      return;
    }
    _was = old.child;
    final run = _controller();
    _arrive ??= CurvedAnimation(parent: run, curve: Curves.easeOut);
    run
      ..duration = motion.swap.duration
      ..forward(from: 0);
  }

  @override
  void dispose() {
    _arrive?.dispose();
    _run?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final morph = _morph;
    final run = _run;
    if (morph != null && run != null) {
      final to = _tint(widget.colour);
      return RepaintBoundary(
        child: CustomPaint(
          size: Size.square(widget.size),
          painter: _MorphPainter(
              morph, run, _curve, _fromColour ?? to, to, widget.size),
        ),
      );
    }
    final arrive = _arrive;
    final was = _was;
    if (arrive == null || was == null) return widget.child;
    return AnimatedBuilder(
      animation: arrive,
      child: widget.child,
      builder: (_, child) => Stack(alignment: Alignment.center, children: [
        Transform.scale(scale: (2 * arrive.value - 1).clamp(0.0, 1.0), child: child),
        if (arrive.value < 0.5)
          Positioned.fill(child: IgnorePointer(child: Center(
            child: Transform.scale(scale: 1 - 2 * arrive.value, child: was),
          ))),
      ]),
    );
  }
}

class _MorphPainter extends CustomPainter {
  final GlyphMorph morph;
  final Animation<double> run;
  final Curve curve;
  final Color? from;
  final Color? to;
  final double size;

  _MorphPainter(this.morph, this.run, this.curve, this.from, this.to, this.size)
      : super(repaint: run);

  @override
  void paint(Canvas canvas, Size _) {
    final colour = Color.lerp(from, to, run.value);
    if (colour == null) return;
    morph.paint(canvas, size, colour, run.value, curve);
  }

  @override
  bool shouldRepaint(_MorphPainter old) =>
      old.morph != morph || old.from != from || old.to != to;
}

class ToggleGlyph extends StatelessWidget {
  final String glyph;
  final bool? on;
  final double size;
  final Color? colour;
  final String? semanticLabel;

  const ToggleGlyph(
    this.glyph, {
    super.key,
    this.on,
    this.size = 16,
    this.colour,
    this.semanticLabel,
  });

  @override
  Widget build(BuildContext context) {
    final drawn = on == null ? glyph : glyphFor(glyph, on: on!);
    return GlyphSwap(
      glyph: drawn,
      size: size,
      colour: colour,
      child: LumitIcon(drawn,
          size: size, colour: colour, semanticLabel: semanticLabel),
    );
  }
}

bool loops(BuildContext context) =>
    !ThemeScope.of(context).motion.loop.isStill &&
    !(MediaQuery.maybeDisableAnimationsOf(context) ?? false);

class Shimmer extends StatefulWidget {
  final Color base;
  final Color highlight;
  final Widget child;

  const Shimmer({
    super.key,
    required this.base,
    required this.highlight,
    required this.child,
  });

  @override
  State<Shimmer> createState() => _ShimmerState();
}

class _ShimmerState extends State<Shimmer> with SingleTickerProviderStateMixin {
  AnimationController? _run;

  @override
  void dispose() {
    _run?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final spec = ThemeScope.of(context).motion.loop;
    if (!loops(context)) {
      _run?.stop();
      return widget.child;
    }
    final run = _run ??= AnimationController(vsync: this);
    if (run.duration != spec.duration || !run.isAnimating) {
      run
        ..duration = spec.duration
        ..repeat();
    }
    return RepaintBoundary(
      child: AnimatedBuilder(
        animation: run,
        child: widget.child,
        builder: (context, child) {
          final at = run.value * 4 - 2;
          return ShaderMask(
            blendMode: BlendMode.srcIn,
            shaderCallback: (box) => LinearGradient(
              begin: Alignment(at - 0.7, 0),
              end: Alignment(at + 0.7, 0),
              colors: [widget.base, widget.highlight, widget.base],
            ).createShader(box),
            child: child,
          );
        },
      ),
    );
  }
}

class CheckPainter extends CustomPainter {
  final Color colour;
  final double drawn;
  final double weight;

  const CheckPainter(this.colour, {this.drawn = 1, this.weight = 1.5});

  @override
  void paint(Canvas canvas, Size size) {
    if (drawn <= 0) return;
    final w = size.width, h = size.height;
    final whole = Path()
      ..moveTo(w * 0.25, h * 0.52)
      ..lineTo(w * 0.43, h * 0.7)
      ..lineTo(w * 0.76, h * 0.32);
    var path = whole;
    if (drawn < 1) {
      final metric = whole.computeMetrics().first;
      path = metric.extractPath(0, metric.length * drawn);
    }
    canvas.drawPath(
      path,
      Paint()
        ..color = colour
        ..style = PaintingStyle.stroke
        ..strokeWidth = weight
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round,
    );
  }

  @override
  bool shouldRepaint(CheckPainter old) =>
      old.colour != colour || old.drawn != drawn || old.weight != weight;
}
