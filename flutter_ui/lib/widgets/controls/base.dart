
import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/material.dart';

import '../../theme/motion.dart';
import '../../theme/theme.dart';

/// The devices whose drags mean "move this thing" — **the trackpad's
/// two-finger scroll deliberately excluded**.
///
/// A two-finger scroll on a Mac trackpad arrives as a pan *gesture*, not as the
/// wheel's pointer signal, so any pan recogniser laid over a scrollable area
/// wins it in the arena and the area cannot be scrolled at all: reported as "I
/// can't scroll the timeline with my trackpad", and invisible to anyone with a
/// mouse. Excluding the trackpad here costs nothing that a user wants — a
/// *click*-drag on a trackpad is an ordinary pointer drag and is unaffected —
/// and hands two-finger scrolling back to the scrollable underneath.
const Set<PointerDeviceKind> dragDevices = {
  PointerDeviceKind.mouse,
  PointerDeviceKind.touch,
  PointerDeviceKind.stylus,
  PointerDeviceKind.invertedStylus,
  PointerDeviceKind.unknown,
};

/// The focus node every house control that answers the keyboard holds
/// (buttons, checkboxes, value boxes). The global shortcut handler in
/// `main.dart` stands down while one of these has focus — the same courtesy
/// it pays a focused text field — so `Enter` or `Space` on a focused control
/// presses the control and never also runs a panel command underneath it.
class ControlFocusNode extends FocusNode {
  ControlFocusNode({super.debugLabel});
}

class ThemeScope extends InheritedWidget {
  final LumitTheme theme;
  final AnimationLevel animationLevel;
  final bool showTooltips;

  final WireStyle wireStyle;

  final bool dimmed;

  const ThemeScope({
    super.key,
    required this.theme,
    required this.animationLevel,
    required this.showTooltips,
    this.wireStyle = WireStyle.curved,
    this.dimmed = false,
    required super.child,
  });

  static ThemeScope of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ThemeScope>()!;

  /// The scope, or null where there is none above [context]: an overlay entry
  /// in a test that never mounted one.
  static ThemeScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ThemeScope>();

  Motion get motion => Motion.of(theme.shape, animationLevel);

  Color? glyph(Color? colour) => dimmed &&
          (colour == theme.textPrimary ||
              colour == theme.textMuted ||
              colour == theme.animated)
      ? theme.textDisabled
      : colour;

  @override
  bool updateShouldNotify(ThemeScope old) =>
      old.theme != theme ||
      old.animationLevel != animationLevel ||
      old.showTooltips != showTooltips ||
      old.wireStyle != wireStyle ||
      old.dimmed != dimmed;
}

class Dimmed extends StatelessWidget {
  final Widget child;
  const Dimmed({super.key, required this.child});

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    return ThemeScope(
      theme: scope.theme.dimmed,
      animationLevel: scope.animationLevel,
      showTooltips: scope.showTooltips,
      wireStyle: scope.wireStyle,
      dimmed: true,
      child: child,
    );
  }
}

/// The outermost overlay in the window [context] is drawn in. A popped-out
/// panel sits in the tree under the main window, whose overlay is the root
/// one, but what it opens has to open in its own window.
OverlayState? rootOverlayOf(BuildContext context) {
  final root = Overlay.maybeOf(context, rootOverlay: true);
  if (root == null || View.maybeOf(root.context) == View.maybeOf(context)) {
    return root;
  }
  return Overlay.maybeOf(context);
}

class Inert extends StatelessWidget {
  final bool inert;
  final Widget child;
  const Inert({super.key, required this.inert, required this.child});

  @override
  Widget build(BuildContext context) => IgnorePointer(
        ignoring: inert,
        child: ExcludeFocus(excluding: inert, child: child),
      );
}
