
import 'dart:async';
import 'dart:math' show min;

import 'package:clock/clock.dart';
import 'package:flutter/gestures.dart'
    show
        GestureBinding,
        HitTestEntry,
        HitTestResult,
        PointerEnterEvent,
        kPrimaryButton,
        kSecondaryButton;
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart'
    show
        BoxHitTestEntry,
        BoxHitTestResult,
        RenderMetaData,
        RenderParagraph,
        RenderPointerListener,
        RenderProxyBox;
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:provider/provider.dart';

import '../../state/ui_state.dart';
import '../../theme/motion.dart';
import '../../theme/style_sheet.dart';
import '../edge_fade.dart';
import '../escape_ladder.dart';
import 'base.dart';
import 'motion.dart';

class _PopupHandle {
  _PopupHandle(this.dismiss, this.body, this.from);

  final VoidCallback dismiss;
  final GlobalKey body;
  final _PopupSource from;
}

typedef _PopupSource = ({RenderObject? opener, Offset position});

/// What the press now down has shut, so a second click on an opener only shuts.
List<(_PopupSource, RenderBox?)> _popupPressShut = const [];

bool _shutByPress(_PopupSource from) => _popupPressShut.any((shut) {
      final (was, control) = shut;
      if (was.opener != from.opener) return false;
      return was.position == from.position ||
          _isOn(control, from.position);
    });

bool _isOn(RenderBox? box, Offset at) =>
    box != null &&
    box.attached &&
    box.hasSize &&
    box.size.contains(box.globalToLocal(at));

void _forgetShutAfter(int pointer) {
  final shut = _popupPressShut;
  final router = GestureBinding.instance.pointerRouter;
  void forget() {
    if (identical(_popupPressShut, shut)) _popupPressShut = const [];
  }

  void route(PointerEvent event) {
    final next = event is PointerDownEvent && event.pointer != pointer;
    final ended = event.pointer == pointer &&
        (event is PointerUpEvent || event is PointerCancelEvent);
    if (!next && !ended) return;
    router.removeGlobalRoute(route);
    if (next) return forget();
    SchedulerBinding.instance
      ..addPostFrameCallback((_) => forget())
      ..scheduleFrame();
  }

  router.addGlobalRoute(route);
}

const Object popupPressStops = 'popup-press-stops';

const Object popupPressPasses = 'popup-press-passes';

bool _onPopup(Offset at) => _popupChain.any((handle) {
      final box = handle.body.currentContext?.findRenderObject();
      return box is RenderBox && _isOn(box, at);
    });

/// **The one chain of open popups, outermost first**.
///
/// Every menu, dropdown, picker and flyout in the application goes through
/// [showLumitPopup]. A popup raised from a context *inside*
/// an open popup — a submenu flying out of a menu row — extends the chain;
/// one raised from anywhere else starts a new chain, which closes whatever was
/// up. One click on a barrier, or one Escape, takes the whole chain.
final List<_PopupHandle> _popupChain = [];

/// The depths of the chain that have lost a popup since the last frame, for
/// telling a menu that takes over from another apart from one opening afresh.
///
/// Crossing the menu bar with a menu open closes one list and opens the next
/// inside a single pointer event, and so does moving from one submenu row to
/// its neighbour. A list that arrives that way is a continuation of the one it
/// replaced, and it makes no entrance: playing one for every heading crossed
/// would have the bar flickering under a moving pointer. Only the first popup
/// of a chain, opened onto nothing, arrives with motion.
///
/// Emptied after the next frame, which the dismissal itself schedules, so
/// "took over" means opened before the screen had shown the gap.
final Set<int> _popupJustLeft = {};
bool _popupJustLeftClears = false;

void _notePopupLeft(int depth) {
  _popupJustLeft.add(depth);
  if (_popupJustLeftClears) return;
  _popupJustLeftClears = true;
  SchedulerBinding.instance.addPostFrameCallback((_) {
    _popupJustLeft.clear();
    _popupJustLeftClears = false;
  });
}

bool _popupReplaced = false;

void _truncatePopups(int depth) {
  while (_popupChain.length > depth) {
    _notePopupLeft(_popupChain.length - 1);
    _popupChain.removeLast().dismiss();
  }
  if (_popupChain.isEmpty) {
    _popupEscapeRelease?.call();
    _popupEscapeRelease = null;
    lumitPopupUp.value = false;
  }
}

void closeLumitPopups() => _truncatePopups(0);

void closeLumitPopupsOver(BuildContext context) => _truncatePopups(
    (context.getInheritedWidgetOfExactType<_PopupScope>()?.depth ?? -1) + 1);

bool inLumitPopup(BuildContext context) =>
    context.getInheritedWidgetOfExactType<_PopupScope>() != null;

/// Take down the flyout [context] is in, and anything it opened, leaving the
/// menu it flew out of. False when [context] is not in a flyout.
bool closeLumitFlyout(BuildContext context) {
  final depth =
      context.getInheritedWidgetOfExactType<_PopupScope>()?.depth ?? 0;
  if (depth == 0) return false;
  _truncatePopups(depth);
  return true;
}

/// Whether any popup is up. The menus are not a modal — panels keep their
/// keyboard, all but the keys a menu walks with (see `menuTakesKey`) — so
/// this is for tests and for Escape, not for gating commands.
bool get lumitPopupOpen => _popupChain.isNotEmpty;

int? get lumitPopupView {
  final body = _popupChain.firstOrNull?.body.currentContext;
  return body == null ? null : View.maybeOf(body)?.viewId;
}

final ValueNotifier<bool> lumitPopupUp = ValueNotifier<bool>(false);

/// Escape while a chain is up dismisses all of it.
///
/// The ladder's popup rung (widgets/escape_ladder.dart), not Flutter's own
/// [DismissIntent], because a menu holds no focus: the intent would be
/// dispatched at whatever widget the focus was on when the menu opened, which
/// is outside the popup's subtree, so an `Actions` entry there would never be
/// reached. Registered only while a chain is open, so nothing else pays for it
/// — and below the gesture rung, so a menu open over a drag in flight is not
/// what one press takes.
VoidCallback? _popupEscapeRelease;

bool _popupEscape() {
  if (_popupChain.isEmpty) return false;
  closeLumitPopups();
  return true;
}

/// Marks a popup's own subtree, so a popup raised from inside one knows it is
/// a flyout of that popup rather than a new chain.
class _PopupScope extends InheritedWidget {
  final int depth;
  const _PopupScope({required this.depth, required super.child});

  @override
  bool updateShouldNotify(_PopupScope old) => old.depth != depth;
}

/// A window point in the coordinate space of the overlay that is going to draw
/// it.
///
/// `localToGlobal` answers in window pixels, but a popup is laid out inside an
/// [Overlay], and the UI scale (widgets/ui_scale.dart) sets the two apart. An
/// overlay with no box yet leaves the point alone, which is always right at 1×.
Offset overlayLocal(BuildContext context, Offset windowPoint) {
  final box = Overlay.of(context).context.findRenderObject();
  return box is RenderBox && box.hasSize
      ? box.globalToLocal(windowPoint)
      : windowPoint;
}

BuildContext lastingContext(BuildContext context) {
  final overlay = Overlay.of(context);
  final above = <BuildContext>[context];
  context.visitAncestorElements((element) {
    if (element == overlay.context) return false;
    above.add(element);
    return true;
  });
  return above.reversed.firstWhere((c) => Overlay.maybeOf(c) == overlay);
}

Offset lineAnchor(RenderBox box) {
  final at = box.localToGlobal(Offset.zero);
  return at.dy < 200 ? box.localToGlobal(Offset(0, box.size.height + 4)) : at;
}

Future<T?> showLumitPopup<T>({
  required BuildContext context,
  // Where the popup is anchored, in **window** coordinates — what a control's
  // `localToGlobal` hands back. It is converted into the overlay's own space
  // here, once, so no call site has to know what is between them.
  required Offset position,
  required Widget Function(void Function(T?) close) builder,
  // Whether what is underneath still feels the pointer while this popup is up.
  // Menus want it — hovering another heading or another row is how a menu is
  // navigated — and nothing else does: a dropdown that let the panel behind it
  // light up under the pointer would be answering to a click it will not get.
  bool hoverThrough = false,
  // Where a click does not count as a click away, in window coordinates: the
  // submenu row a flyout opened from, so clicking that row leaves the menu
  // open rather than closing the whole chain.
  Rect? keepOpenOn,
  bool passes = false,
  bool hangsFromEnd = false,
  bool keepsTop = false,
  bool scrolls = true,
}) {
  final opener = context.findRenderObject();
  final from = (opener: opener, position: position);
  if (_shutByPress(from)) return Future<T?>.value();
  final overlay = Overlay.of(context);
  var anchor = overlayLocal(context, position);
  // Right to left, the anchor is the popup's top right corner, and one hung
  // from a control's left edge hangs from its right edge instead. The popup
  // takes the direction of the panel it opened from.
  final direction = Directionality.maybeOf(context) ?? TextDirection.ltr;
  final rtl = (direction == TextDirection.rtl) != hangsFromEnd;
  final completer = Completer<T?>();
  final flipped = ValueNotifier<bool>(false);
  final held = keepsTop ? <Size, (bool, double)>{} : null;
  final ghost = GlobalKey();
  late OverlayEntry entry;
  late _PopupHandle handle;
  late final int depth;
  void close(T? v) {
    if (completer.isCompleted) return;
    completer.complete(v);
    final motion = ghost.currentContext
        ?.getInheritedWidgetOfExactType<ThemeScope>()
        ?.motion;
    if (depth == 0 && !_popupReplaced && motion != null && motion.leaves) {
      leaveGhost(ghost, overlay,
          spec: motion.popup.exit,
          scale: 0.99,
          alignment: Alignment(rtl ? 1 : -1, flipped.value ? 1 : -1));
    }
    entry.remove();
    final at = _popupChain.indexOf(handle);
    if (at >= 0) _truncatePopups(at);
  }

  // Where this popup sits on the chain: one deeper than the popup it was
  // raised from, or the root when it was raised from outside every popup —
  // in which case the chain that was up is dismissed first.
  final parentDepth =
      context.getInheritedWidgetOfExactType<_PopupScope>()?.depth ?? -1;
  // Where the popup's bottom edge goes when there is no room under the
  // anchor: over the control it hangs from, or over the pointer for one
  // opened at the pointer, never on top of either. A flyout is only pulled
  // up as far as fits, so it stays beside its row.
  double? above;
  if (rtl &&
      !hangsFromEnd &&
      opener is RenderBox &&
      opener.attached &&
      opener.hasSize) {
    final at = opener.localToGlobal(Offset.zero);
    if ((position.dx - at.dx).abs() <= 1) {
      final end = opener.localToGlobal(Offset(opener.size.width, 0));
      anchor = overlayLocal(context, Offset(end.dx, position.dy));
    }
  }
  if (parentDepth < 0) {
    above = anchor.dy;
    if (opener is RenderBox && opener.attached && opener.hasSize) {
      final at = opener.globalToLocal(position);
      final gap = at.dy - opener.size.height;
      if (gap > -0.5 &&
          gap < 6.5 &&
          at.dx > -1.5 &&
          at.dx < opener.size.width + 0.5) {
        above =
            overlayLocal(context, opener.localToGlobal(Offset(0, -gap))).dy;
      }
    }
  }
  _popupReplaced = true;
  _truncatePopups(parentDepth + 1);
  _popupReplaced = false;
  depth = _popupChain.length;
  final takesOver = _popupJustLeft.contains(depth);
  handle = _PopupHandle(() => close(null), ghost, from);
  _popupChain.add(handle);
  lumitPopupUp.value = true;
  if (_popupChain.length == 1) {
    _popupEscapeRelease = EscapeLadder.register(EscapeRung.popup, _popupEscape);
  }

  Widget? built;
  Widget content() {
    final last = built;
    if (last != null && !context.mounted) return last;
    return built = builder(close);
  }

  Widget scrolled(Widget body) => scrolls
      ? EdgeFade(
          axis: Axis.vertical, child: SingleChildScrollView(child: body))
      : body;

  entry = OverlayEntry(
    // LayoutBuilder, not MediaQuery: what matters is the room the overlay
    // actually has, and the two disagree wherever a MediaQuery has been
    // overridden.
    builder: (_) => LayoutBuilder(
      builder: (context, constraints) => Stack(
        children: [
          Positioned.fill(
            // Translucent lets hover through to the menu bar and to the menu
            // this one flew out of. The tap is only for a press the barrier
            // keeps: any other shuts the popup on the way down.
            child: _Barrier(
              keepOpenOn: keepOpenOn,
              passes: passes,
              child: GestureDetector(
                behavior: hoverThrough
                    ? HitTestBehavior.translucent
                    : HitTestBehavior.opaque,
                onTapUp: (d) {
                  if (keepOpenOn?.contains(d.globalPosition) ?? false) return;
                  closeLumitPopups();
                },
              ),
            ),
          ),
          Positioned.fill(
            child: CustomSingleChildLayout(
              delegate: _PopupLayout(anchor,
                  above: above, flipped: flipped, rtl: rtl, held: held),
              child: scrolled(
                _PopupScope(
                  depth: depth,
                  child: Directionality(
                    textDirection: direction,
                    child: ValueListenableBuilder<bool>(
                      valueListenable: flipped,
                      child: RepaintBoundary(key: ghost, child: content()),
                      builder: (_, up, child) => _PopupEntrance(
                        flyout: depth > 0,
                        still: takesOver,
                        up: up,
                        rtl: rtl,
                        child: child!,
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    ),
  );
  overlay.insert(entry);
  return completer.future;
}

/// The click-away barrier, which hands the press on to what is under it.
///
/// A press beside an open menu does what it would have done with no menu up:
/// it presses a button, starts a drag or opens another menu. The barrier is
/// above everything, so the press is hit tested again without it and given to
/// what it covered, on the way down so that a drag can still be won.
class _Barrier extends SingleChildRenderObjectWidget {
  const _Barrier(
      {this.keepOpenOn, required this.passes, required super.child});

  final Rect? keepOpenOn;
  final bool passes;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderBarrier(keepOpenOn, passes);

  @override
  void updateRenderObject(BuildContext context, _RenderBarrier renderObject) =>
      renderObject
        ..keepOpenOn = keepOpenOn
        ..passes = passes;
}

class _RenderBarrier extends RenderProxyBox {
  _RenderBarrier(this.keepOpenOn, this.passes);

  Rect? keepOpenOn;
  bool passes;

  /// Shared by every barrier: a closed popup's barrier stays in the tree
  /// until the next frame, so with two up each would hand the press to the
  /// other for ever.
  static bool _passing = false;

  /// Whether the last press stopped here. A barrier that lets hover through
  /// lets presses through too, and those need nothing handing on.
  bool _covers = false;

  bool _keeps = false;

  final Map<int, List<HitTestEntry>> _handed = {};

  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) {
    if (_passing || !size.contains(position)) return false;
    final at = localToGlobal(position);
    if (passes) {
      final view = lumitPopupView;
      if (view != null && _wears(_hitsUnder(at, view), popupPressPasses)) {
        return false;
      }
    }
    _keeps = (keepOpenOn?.contains(at) ?? false) || _onPopup(at);
    _covers = hitTestChildren(_keeps ? result : BoxHitTestResult(),
        position: position);
    result.add(BoxHitTestEntry(this, position));
    return _covers;
  }

  @override
  void handleEvent(PointerEvent event, covariant HitTestEntry entry) {
    if (event is PointerDownEvent) {
      if (attached) _press(event);
      return;
    }
    if (_handed[event.pointer] case final targets?) _deliver(targets, event);
    if (event is PointerUpEvent || event is PointerCancelEvent) {
      _handed.remove(event.pointer);
    }
  }

  void _press(PointerDownEvent event) {
    final under = _hitsUnder(event.position, event.viewId);
    if (event.buttons & kSecondaryButton == 0) {
      if (_keeps || event.buttons & kPrimaryButton == 0) return;
      final pressed = under.path
          .map((hit) => hit.target)
          .whereType<RenderPointerListener>()
          .firstOrNull;
      _popupPressShut = [
        ..._popupPressShut,
        for (final _PopupHandle(:from) in _popupChain)
          (from, _isOn(pressed, from.position) ? pressed : null),
      ];
      _forgetShutAfter(event.pointer);
    }
    closeLumitPopups();
    if (!_covers) return;
    if (_wears(under, popupPressStops)) return;
    // What the press reaches anyway (the overlay, the window, the binding)
    // is left out, so nothing hears it twice.
    final reached = <Object>{WidgetsBinding.instance};
    for (RenderObject? r = this; r != null; r = r.parent) {
      reached.add(r);
    }
    final targets = [
      for (final hit in under.path)
        if (!reached.contains(hit.target)) hit,
    ];
    _handed[event.pointer] = targets;
    _deliver(targets, event);
  }

  static bool _wears(HitTestResult under, Object tag) =>
      under.path.any((hit) => switch (hit.target) {
            RenderMetaData(:final metaData) => metaData == tag,
            _ => false,
          });

  static HitTestResult _hitsUnder(Offset at, int view) {
    final under = HitTestResult();
    _passing = true;
    try {
      WidgetsBinding.instance.hitTestInView(under, at, view);
    } finally {
      _passing = false;
    }
    return under;
  }

  static void _deliver(List<HitTestEntry> targets, PointerEvent event) {
    for (final hit in targets) {
      hit.target.handleEvent(event.transformed(hit.transform), hit);
    }
  }
}

/// How a popup arrives (docs/15-DESIGN.md §8): the first of a chain fades in
/// while it settles from its anchor, a flyout only fades, and one taking over
/// from another is simply there.
///
/// The spec is read when the popup mounts and [Entrance] plays once, so a
/// rebuild of the overlay never replays it.
class _PopupEntrance extends StatelessWidget {
  final bool flyout;
  final bool still;

  final bool up;
  final bool rtl;
  final Widget child;

  const _PopupEntrance({
    required this.flyout,
    required this.still,
    required this.up,
    required this.rtl,
    required this.child,
  });

  @override
  Widget build(BuildContext context) {
    final motion = ThemeScope.maybeOf(context)?.motion;
    if (motion == null || still) {
      return Entrance(spec: MotionSpec.still, child: child);
    }
    if (flyout) return Entrance(spec: motion.flyout, child: child);
    return Entrance(
      spec: motion.popup,
      rise: up ? -motion.popupRise : motion.popupRise,
      scale: motion.popupScale,
      alignment: Alignment(rtl ? 1 : -1, up ? 1 : -1),
      leads: true,
      child: child,
    );
  }
}

/// Places a popup at its anchor, then pulls it back on screen if it would hang
/// off an edge.
class _PopupLayout extends SingleChildLayoutDelegate {
  final Offset anchor;

  /// Where the popup's bottom edge goes when there is no room under the
  /// anchor. A tip on a control at the foot of the window then sits over the
  /// control and not on top of it. Null only pulls it up as far as fits.
  final double? above;

  /// Told whether the popup went above, for its entrance to come up from
  /// below. Told after the frame it is laid out in, so the entrance turns
  /// from its second frame, while it is still clear.
  final ValueNotifier<bool>? flipped;

  /// Whether [anchor] is the popup's top right corner rather than its left.
  final bool rtl;

  final Map<Size, (bool, double)>? held;
  const _PopupLayout(this.anchor,
      {this.above, this.flipped, this.rtl = false, this.held});

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) =>
      BoxConstraints.loose(Size(
        constraints.maxWidth,
        (constraints.maxHeight - 16).clamp(80.0, double.infinity),
      ));

  @override
  Offset getPositionForChild(Size size, Size childSize) {
    final over = above;
    final was = held?[size];
    final up = over != null &&
        (was?.$1 ??
            anchor.dy + childSize.height > size.height &&
                over > size.height - anchor.dy);
    final flip = flipped;
    if (flip != null && flip.value != up) {
      // After the frame, as a rebuild cannot be asked for during layout.
      SchedulerBinding.instance.addPostFrameCallback((_) => flip.value = up);
    }
    var top = (up ? over - childSize.height : anchor.dy)
        .clamp(0.0, (size.height - childSize.height).clamp(0.0, 1e6));
    if (was != null) top = min(top, was.$2);
    held?[size] = (up, top);
    final left = rtl ? anchor.dx - childSize.width : anchor.dx;
    return Offset(
      left.clamp(0.0, (size.width - childSize.width).clamp(0.0, 1e6)),
      top,
    );
  }

  @override
  bool shouldRelayout(_PopupLayout old) =>
      old.anchor != anchor ||
      old.above != above ||
      old.flipped != flipped ||
      old.rtl != rtl;
}

/// A tooltip that honours Settings → Interface → Show tooltips app-wide —
/// the one thing Flutter's own Tooltip cannot do.
class LumitTooltip extends StatelessWidget {
  final String message;
  final bool onlyWhenClipped;

  /// The keymap action the control runs, when it has one. Its chord is shown
  /// after the message, read from the keymap as the tip appears, so a rebound
  /// shortcut is taught rebound and an unbound one is left out.
  final String? action;

  /// How wide the tip may be before its words wrap. For one that says a
  /// name of any length, which would otherwise be one line across the
  /// window. Null leaves it on one line.
  final double? maxWidth;

  /// More to say under the message, for the rare tip that is a list. A tip
  /// with one stays up while the pointer moves onto it, so it can scroll.
  final Widget? body;
  final Widget child;
  const LumitTooltip(
      {super.key,
      required this.message,
      this.onlyWhenClipped = false,
      this.action,
      this.maxWidth,
      this.body,
      required this.child});

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    if (!scope.showTooltips) return child;
    return _HoverTip(
        message: message,
        onlyWhenClipped: onlyWhenClipped,
        action: action,
        maxWidth: maxWidth,
        body: body,
        child: child);
  }
}

class _HoverTip extends StatefulWidget {
  final String message;
  final bool onlyWhenClipped;
  final String? action;
  final double? maxWidth;
  final Widget? body;
  final Widget child;
  const _HoverTip(
      {required this.message,
      required this.onlyWhenClipped,
      this.action,
      this.maxWidth,
      this.body,
      required this.child});

  @override
  State<_HoverTip> createState() => _HoverTipState();
}

class _HoverTipState extends State<_HoverTip> {
  OverlayEntry? _entry;

  /// The pending show, so leaving cancels it.
  ///
  /// Without this a tooltip could appear *after* the pointer had already gone,
  /// and stick on screen with no pointer left to leave and dismiss it.
  Timer? _pending;

  /// The control was pressed: the tip stays away until the pointer leaves,
  /// so it does not come up over what the press did.
  bool _pressed = false;

  final ValueNotifier<bool> _flipped = ValueNotifier<bool>(false);

  /// When a tip last went away. The next one within a moment is shown at
  /// once and without its entrance, so running the pointer along a bar reads
  /// each control in turn without the wait.
  static DateTime? _lastGone;
  static Offset? _lastAt;
  static const Duration _warm = Duration(milliseconds: 300);

  _HoverTipState? get _around =>
      context.findAncestorStateOfType<_HoverTipState>();

  void _show(PointerEnterEvent e) {
    _around?._hide();
    _pending?.cancel();
    _pressed = false;
    final gone = _lastGone;
    if (gone != null && clock.now().difference(gone) < _warm) {
      _present(still: true);
      return;
    }
    _showSoon();
  }

  void _showSoon() =>
      _pending = Timer(const Duration(milliseconds: 500), _present);

  void _present({bool still = false}) {
    if (!mounted || _entry != null || _pressed) return;
    final box = context.findRenderObject() as RenderBox?;
    if (box == null || !box.attached) return;
    if (widget.onlyWhenClipped) {
      RenderBox? line = box;
      while (line is RenderProxyBox) {
        line = line.child;
      }
      if (line is! RenderParagraph || !line.didExceedMaxLines) return;
    }
    // In the overlay's own space, or the UI scale puts the tip further from
    // its control the further the control is from the window's corner.
    final origin = overlayLocal(
        context, box.localToGlobal(Offset(0, box.size.height + 6)));
    final above =
        overlayLocal(context, box.localToGlobal(const Offset(0, -6))).dy;
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    // Null outside the shell (a bare widget test), where there is no keymap.
    final action = widget.action;
    final chord = action == null
        ? null
        : Provider.of<LumitUiState?>(context, listen: false)
            ?.keymap
            .chordFor(action);
    final tip = partStyle(context, t, 'tooltip');
    final motion = scope.motion;
    final last = _lastAt;
    final travel = still && !motion.tooltip.isStill && last != null
        ? last - origin
        : Offset.zero;
    _lastAt = origin;
    _entry = OverlayEntry(builder: (_) {
      // Read from the widget as it is now, not as it was when the tip opened,
      // so a message that moves (the update's per cent) moves while it is up.
      final body = widget.body;
      // The chord reads as a menu row's does: small and muted. Isolated left
      // to right, so a right to left tip keeps Shift+= as it is.
      final words = body == null
          ? t.body.copyWith(
              color: t.surface1, fontSize: 10.5, fontWeight: FontWeight.w500)
          : t.bodyPrimary;
      final says = chord == null
          ? Text(widget.message, style: words)
          : Text.rich(
              TextSpan(text: widget.message, children: [
                TextSpan(
                  text: '  \u2066$chord\u2069',
                  style: words.copyWith(
                    fontSize: t.small.fontSize,
                    fontWeight: FontWeight.w400,
                    color: words.color!.withValues(alpha: 0.55),
                  ),
                ),
              ]),
              style: words,
            );
      return Positioned.fill(
        child: IgnorePointer(
          ignoring: body == null,
          child: CustomSingleChildLayout(
            delegate: _PopupLayout(origin, above: above, flipped: _flipped),
            child: MouseRegion(
              onEnter: (_) => _pending?.cancel(),
              onExit: (_) => _leave(),
              child: ValueListenableBuilder<bool>(
                valueListenable: _flipped,
                builder: (_, up, child) => Entrance(
                  spec: still ? MotionSpec.still : scope.motion.tooltip,
                  rise: up
                      ? -scope.motion.tooltipRise
                      : scope.motion.tooltipRise,
                  scale: motion.popupScale,
                  child: TweenAnimationBuilder<Offset>(
                    tween: Tween<Offset>(
                        begin: travel.distance < 480 ? travel : Offset.zero,
                        end: Offset.zero),
                    duration: motion.slide.duration,
                    curve: motion.slide.curve,
                    child: child,
                    builder: (_, off, child) =>
                        Transform.translate(offset: off, child: child),
                  ),
                ),
                child: frosted(tip, BorderRadius.circular(tip.radius ?? t.m.rMd), Container(
                  constraints: BoxConstraints(
                      maxWidth: widget.maxWidth ?? double.infinity),
                  padding:
                      const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
                  decoration: body == null
                      ? t.m.tipBox(context, style: tip)
                      : t.m.overlayBox(context, style: tip),
                  child: body == null
                      ? says
                      : Column(
                          mainAxisSize: MainAxisSize.min,
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [says, body],
                        ),
                )),
              ),
            ),
          ),
        ),
      );
    });
    Overlay.of(context).insert(_entry!);
  }

  @override
  void didUpdateWidget(_HoverTip old) {
    super.didUpdateWidget(old);
    if (_entry == null) return;
    // After the frame: the tip is not under this widget, and marking it
    // during this build would be marking something outside it.
    WidgetsBinding.instance
        .addPostFrameCallback((_) => _entry?.markNeedsBuild());
  }

  void _hide() {
    _pending?.cancel();
    _pending = null;
    if (_entry != null) _lastGone = clock.now();
    _entry?.remove();
    _entry = null;
  }

  /// The pointer has left the control or the tip. A tip with a body waits a
  /// moment, so the pointer can cross the gap onto it.
  void _leave() {
    if (_entry == null || widget.body == null) return _hide();
    _pending?.cancel();
    _pending = Timer(const Duration(milliseconds: 150), _hide);
  }

  @override
  void dispose() {
    _hide();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MouseRegion(
        onEnter: _show,
        onExit: (_) {
          _leave();
          _around?._showSoon();
        },
        child: Listener(
          onPointerDown: (_) {
            _pressed = true;
            _hide();
          },
          child: widget.child,
        ),
      );
}
