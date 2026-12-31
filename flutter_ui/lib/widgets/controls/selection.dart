import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../../theme/motion.dart';
import 'base.dart';

class SelectionBuilder extends StatelessWidget {
  const SelectionBuilder({
    super.key,
    required this.selection,
    required this.selected,
    required this.builder,
  });

  final Listenable selection;
  final bool Function() selected;
  final Widget Function(bool) builder;

  @override
  Widget build(BuildContext context) {
    late final picked = builder(true);
    late final rest = builder(false);
    return ListenableBuilder(
      listenable: selection,
      builder: (context, _) => selected() ? picked : rest,
    );
  }
}

class SelectionMotion<T> extends ValueNotifier<int> {
  SelectionMotion(TickerProvider vsync)
    : _clock = AnimationController(vsync: vsync, value: 1),
      super(0) {
    _clock.addListener(notifyListeners);
    _clock.addStatusListener((status) {
      if (status == AnimationStatus.completed) _from.clear();
    });
  }

  final AnimationController _clock;
  final _from = <T, double>{};
  bool get changing => _from.isNotEmpty;
  Curve _curve = Curves.linear;

  void change(Set<T> old, Set<T> changed, MotionSpec spec) {
    if (spec.isStill) {
      _from.clear();
      _clock.value = 1;
      notifyListeners();
      return;
    }
    final values = <T, double>{
      for (final id in {..._from.keys, ...changed})
        id: amount(id, old.contains(id)),
    };
    _from
      ..clear()
      ..addAll(values);
    _curve = spec.curve;
    _clock.duration = spec.duration;
    _clock.forward(from: 0);
  }

  double amount(T id, bool picked) {
    final end = picked ? 1.0 : 0.0;
    final start = _from[id];
    if (start == null) return end;
    return start + (end - start) * _curve.transform(_clock.value);
  }

  @override
  void dispose() {
    _clock.dispose();
    super.dispose();
  }
}

class SelectionPaint<T> extends StatefulWidget {
  const SelectionPaint({
    super.key,
    required this.selected,
    required this.builder,
  });

  final Set<T> selected;
  final Widget Function(SelectionMotion<T>) builder;

  @override
  State<SelectionPaint<T>> createState() => _SelectionPaintState<T>();
}

class _SelectionPaintState<T> extends State<SelectionPaint<T>>
    with SingleTickerProviderStateMixin {
  late final _motion = SelectionMotion<T>(this);

  @override
  void didUpdateWidget(SelectionPaint<T> oldWidget) {
    super.didUpdateWidget(oldWidget);
    final old = oldWidget.selected;
    final next = widget.selected;
    if (!setEquals(old, next)) {
      _motion.change(
        old,
        old.difference(next)..addAll(next.difference(old)),
        ThemeScope.of(context).motion.mark,
      );
    }
  }

  @override
  Widget build(BuildContext context) => widget.builder(_motion);

  @override
  void dispose() {
    _motion.dispose();
    super.dispose();
  }
}

class SelectionFrame extends StatelessWidget {
  const SelectionFrame({
    super.key,
    required this.selected,
    required this.radius,
    this.child,
    this.error = false,
    this.underlay,
  });

  final bool selected;
  final bool error;
  final double radius;
  final Widget? child;
  final Widget Function(double)? underlay;

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final spec = scope.motion.mark;
    return TweenAnimationBuilder<double>(
      tween: Tween(end: selected ? 1.0 : 0.0),
      duration: spec.duration,
      curve: spec.curve,
      child: child,
      builder: (_, amount, body) => DecoratedBox(
        decoration:
            scope.theme.m.pickRing(
              selected: amount > 0,
              strength: amount,
              error: error,
              radius: radius,
            ) ??
            const BoxDecoration(),
        position: DecorationPosition.foreground,
        child:
            body ?? (error || amount == 1 ? null : underlay?.call(1 - amount)),
      ),
    );
  }
}
