
import 'package:flutter/gestures.dart' show kPrimaryButton;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../theme/motion.dart';
import '../../theme/theme.dart';
import '../../theme/style_sheet.dart';
import 'base.dart';
import 'selection.dart';
import 'motion.dart';

/// Enter, numpad Enter and Space, once per press (never on key repeat) —
/// what "press the focused control" means for every house control.
const Map<ShortcutActivator, Intent> activateShortcuts = {
  SingleActivator(LogicalKeyboardKey.enter, includeRepeats: false):
      ActivateIntent(),
  SingleActivator(LogicalKeyboardKey.numpadEnter, includeRepeats: false):
      ActivateIntent(),
  SingleActivator(LogicalKeyboardKey.space, includeRepeats: false):
      ActivateIntent(),
};

class ControlTap extends StatefulWidget {
  final VoidCallback onTap;
  final GestureTapUpCallback? onSecondaryTapUp;
  final GestureTapUpCallback? onTertiaryTapUp;
  final double? radius;
  final Widget child;

  const ControlTap({
    super.key,
    required this.onTap,
    this.onSecondaryTapUp,
    this.onTertiaryTapUp,
    this.radius,
    required this.child,
  });

  @override
  State<ControlTap> createState() => _ControlTapState();
}

class _ControlTapState extends State<ControlTap> {
  final _focus = ControlFocusNode();

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final m = ThemeScope.of(context).theme.m;
    return FocusableActionDetector(
      focusNode: _focus,
      shortcuts: activateShortcuts,
      actions: {
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          widget.onTap();
          return null;
        }),
      },
      child: ListenableBuilder(
        listenable: _focus,
        builder: (context, child) => DecoratedBox(
          position: DecorationPosition.foreground,
          decoration: _focus.hasPrimaryFocus
              ? m.focusRing(radius: widget.radius ?? m.rSm, inset: true)
              : const BoxDecoration(),
          child: child,
        ),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          onSecondaryTapUp: widget.onSecondaryTapUp,
          onTertiaryTapUp: widget.onTertiaryTapUp,
          child: widget.child,
        ),
      ),
    );
  }
}

/// The house button, in the faces the materials give it:
///
/// - The default: a raised face with a ring and a small shadow. `frameless`
///   is the ghost, with no face until the pointer is on it.
/// - **Primary** ([primary]): the single filled action on the surface, in
///   the accent.
/// - **Dropdown** ([dropdown]): the raised face, with its value and a caret.
///
/// Hover firms the ring and lays a little ink over the face, press a little
/// more.
class HouseButton extends StatefulWidget {
  final Widget child;
  final VoidCallback? onPressed;
  final bool frameless;
  final bool small;
  final EdgeInsets? padding;

  /// The default action of the window it sits in — what `Enter` presses, and
  /// the one filled button the surface is allowed (§3.1).
  final bool primary;

  /// The closed face of a dropdown, which lays its value out to the caret.
  final bool dropdown;

  /// Take keyboard focus on first build — for the default button of a
  /// confirmation window, so `Enter` presses it the moment the window opens.
  /// Pair it with [primary] so what Enter will do is visible.
  final bool autofocus;

  /// The chosen one of a set, or a toggle that is on: an ink fill inside an
  /// ink ring, never the accent.
  ///
  /// [primary] is a different thing: that is what `Enter` would press, this is
  /// which of several is currently in force.
  final bool active;

  final bool current;

  final bool open;

  final bool snaps;

  const HouseButton({
    super.key,
    required this.child,
    this.onPressed,
    this.frameless = false,
    this.small = false,
    this.padding,
    this.primary = false,
    this.dropdown = false,
    this.autofocus = false,
    this.active = false,
    this.current = false,
    this.open = false,
    this.snaps = false,
  });

  @override
  State<HouseButton> createState() => _HouseButtonState();
}

class _HouseButtonState extends State<HouseButton> {
  bool _hover = false;
  bool _down = false;
  bool _focused = false;
  final ControlFocusNode _focusNode = ControlFocusNode(debugLabel: 'button');

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  void _release() {
    if (mounted) setState(() => _down = false);
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final enabled = widget.onPressed != null;
    final m = t.m;
    final lit = enabled && (_hover || _down || widget.open);
    final states = {
      if (enabled && (_hover || widget.open)) WidgetState.hovered,
      if (enabled && _down) WidgetState.pressed,
      if (widget.active || widget.current) WidgetState.selected,
      if (!enabled) WidgetState.disabled,
      if (_focused) WidgetState.focused,
    };
    final dressed = m.part(context, 'button', states, {
      if (widget.primary) 'primary',
      if (widget.dropdown) 'dropdown',
    });
    final ghost = widget.frameless;
    final label = dressed.colour ??
        (widget.primary
            ? accentInk(t)
            : ghost && !widget.active && !widget.current && !lit
                ? t.textSecondary
                : t.textPrimary);
    final pad = _paddingOf(widget);
    final radius = BorderRadius.circular(m.rAction);
    final step = widget.snaps
        ? MotionSpec.still
        : _hover || _down
            ? scope.motion.hoverIn
            : scope.motion.hoverOut;
    final gives = scope.animationLevel == AnimationLevel.all;
    final slides = SlideTray.around(context);
    final box = frosted(dressed, radius, insetShadows(dressed, radius, AnimatedContainer(
          duration: step.duration,
          curve: step.curve,
          padding: pad,
          decoration: widget.current && !slides
              ? m.currentBox(context, states, style: dressed)
              : m.raisedBox(
                  context,
                  slides
                      ? states.difference(const {WidgetState.selected})
                      : states,
                  primary: widget.primary,
                  ghost: ghost,
                  open: widget.open,
                  style: dressed),
          foregroundDecoration: m.raisedEdge(
              widget.current
                  ? states.difference(const {WidgetState.selected})
                  : states,
              primary: widget.primary,
              style: dressed),
          child: DefaultTextStyle(
            style: _labelOf(t, widget).copyWith(color: label),
            child: widget.dropdown
                ? _face(widget.child)
                : _centred(_capitalised(t, widget.child, widget.primary)),
          ),
        )));
    return FocusableActionDetector(
      focusNode: _focusNode,
      enabled: enabled,
      autofocus: widget.autofocus,
      mouseCursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
      shortcuts: activateShortcuts,
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          widget.onPressed?.call();
          return null;
        }),
      },
      onFocusChange: (has) => setState(() => _focused = has),
      onShowHoverHighlight: (over) => setState(() {
        _hover = over;
        if (!over) _down = false;
      }),
      // The press shows from the moment the pointer goes down. A tap's own
      // down waits out the drag recogniser in a dialogue or a list, so a
      // quick click there showed no press at all.
      child: Listener(
        onPointerDown: enabled
            ? (e) {
                if (e.buttons & kPrimaryButton != 0) {
                  setState(() => _down = true);
                }
              }
            : null,
        onPointerUp: enabled ? (_) => _release() : null,
        onPointerCancel:
            enabled ? (_) => _release() : null,
        child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onPressed,
        child: AnimatedScale(
        scale: gives && _down ? 0.97 : 1,
        duration: scope.motion.hoverIn.duration,
        curve: scope.motion.hoverIn.curve,
        child: Opacity(
          opacity: enabled ? 1 : 0.4,
          child: slides
              ? SlideTarget(active: widget.current, child: box)
              : box,
        ),
        ),
        ),
      ),
    );
  }
}

/// The label, held in the middle of whatever box the button was given.
///
/// A `Container`'s padding passes its own constraints straight down, so a button
/// handed a *height* hands the label a **tight** box, and a paragraph in a tight
/// box paints its single line at the **top**. With both factors set to 1 the
/// `Align` shrink-wraps, so a button sizing itself to its own words still does.
/// `Container(alignment:)` would make every button in a bounded row grow to that
/// row's full height, and a `Column` reports an overflow wherever a caller
/// states a box **smaller** than its label.
Widget _centred(Widget label) => Align(
      alignment: Alignment.center,
      widthFactor: 1,
      heightFactor: 1,
      child: label,
    );

/// A dropdown's closed face. Where a form stretches the button across its
/// value column, the whole width is handed on, so the label starts on the
/// column's edge and the caret stands at the far one ([dropdownFace]). A
/// button that sizes itself centres it like any label.
Widget _face(Widget face) => LayoutBuilder(
      builder: (context, box) => box.hasTightWidth
          ? Align(
              heightFactor: 1,
              child: SizedBox(width: box.maxWidth, child: face),
            )
          : _centred(face),
    );

/// The primary button's label cased for the shape, when it is a plain word.
///
/// Flutter has no text transform, and the case is a *style* rather than part
/// of the phrase, so the arb file keeps one sentence-case key, translated
/// once, and [LumitTheme.kickerCase] sets it on the way to the screen. A child
/// that is anything but a bare [Text] (an icon, a row) is handed back
/// untouched.
EdgeInsets _paddingOf(HouseButton button) =>
    (button.padding ??
        (button.small
            ? const EdgeInsets.symmetric(horizontal: 5, vertical: 2)
            : const EdgeInsets.symmetric(horizontal: 8, vertical: 3))) +
    const EdgeInsets.all(1);

TextStyle _labelOf(LumitTheme t, HouseButton button) => button.primary
    ? t.kicker.copyWith(
        fontSize: t.body.fontSize,
        letterSpacing:
            t.kicker.letterSpacing! * t.body.fontSize! / t.kicker.fontSize!)
    : button.dropdown
        ? t.body
        : t.bodyStrong;

Size lineSize(BuildContext context, String text, TextStyle style) {
  final painter = TextPainter(
    text: TextSpan(text: text, style: style),
    maxLines: 1,
    textDirection: Directionality.of(context),
    textScaler: MediaQuery.textScalerOf(context),
  )..layout();
  final size = Size(painter.width.ceilToDouble(), painter.height);
  painter.dispose();
  return size;
}

double houseButtonWidth(BuildContext context, HouseButton button) {
  final t = ThemeScope.of(context).theme;
  final label = _capitalised(t, button.child, button.primary) as Text;
  return lineSize(context, label.data!, _labelOf(t, button)).width +
      _paddingOf(button).horizontal;
}

Widget _capitalised(LumitTheme t, Widget child, bool on) =>
    on && child is Text && child.data != null
        ? Text(t.kickerCase(child.data!), style: child.style)
        : child;

/// The word on an accent fill: whichever of `text_primary` and `surface_0`
/// stands out more against the accent. Dark words on the default spruce, or
/// on any dark accent, made a live button look switched off.
Color accentInk(LumitTheme t) {
  final fill = t.accent.computeLuminance() + 0.05;
  double contrast(Color c) {
    final ink = c.computeLuminance() + 0.05;
    return ink > fill ? ink / fill : fill / ink;
  }

  return contrast(t.textPrimary) >= contrast(t.surface0)
      ? t.textPrimary
      : t.surface0;
}

class HouseCheckbox extends StatefulWidget {
  final bool value;
  final ValueChanged<bool>? onChanged;

  final String? label;
  const HouseCheckbox(
      {super.key, required this.value, required this.onChanged, this.label});

  @override
  State<HouseCheckbox> createState() => _HouseCheckboxState();
}

class _HouseCheckboxState extends State<HouseCheckbox> {
  bool _focused = false;
  final ControlFocusNode _focusNode = ControlFocusNode(debugLabel: 'checkbox');

  /// How many times the box has been ticked while on screen. The block pops
  /// in when somebody ticks it and not when a window full of ticked boxes
  /// opens, so a box that mounts already ticked counts nought and stays still.
  int _ticked = 0;

  @override
  void didUpdateWidget(HouseCheckbox old) {
    super.didUpdateWidget(old);
    if (widget.value && !old.value) _ticked++;
  }

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final onChanged = widget.onChanged;
    final live = onChanged != null;
    final on = widget.value;
    final m = t.m;
    Widget mark(double lit) {
      final states = {
        if (on) WidgetState.selected,
        if (lit > 0.5) WidgetState.hovered,
        if (_focused && live) WidgetState.focused,
        if (!live) WidgetState.disabled,
      };
      final style = m.part(context, 'check', states);
      return Opacity(
        opacity: live ? 1 : 0.4,
        child: SizedBox(
          width: 14,
          height: 14,
          child: Center(
            child: Container(
              width: 12,
              height: 12,
              decoration: m.markBox(context, states, style: style),
              foregroundDecoration: m.markEdge(states, style: style),
              child: on
                  ? TweenAnimationBuilder<double>(
                      key: ValueKey<int>(_ticked),
                      tween: Tween<double>(
                          begin: _ticked == 0 || scope.motion.check.isStill
                              ? 1
                              : 0,
                          end: 1),
                      duration: scope.motion.check.duration,
                      curve: scope.motion.check.curve,
                      builder: (context, drawn, _) => CustomPaint(
                          painter: CheckPainter(style.colour ?? m.panel,
                              drawn: drawn)),
                    )
                  : null,
            ),
          ),
        ),
      );
    }
    Widget labelled(double lit) {
      final label = widget.label;
      if (label == null) return mark(lit);
      return Text.rich(
        TextSpan(children: [
          WidgetSpan(
            alignment: PlaceholderAlignment.middle,
            child: Padding(
                padding: const EdgeInsetsDirectional.only(end: 6), child: mark(lit)),
          ),
          TextSpan(text: label),
        ]),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: t.body.copyWith(
            color: onChanged == null ? t.textDisabled : t.textSecondary),
      );
    }

    if (onChanged == null) return labelled(0);
    return FocusableActionDetector(
      focusNode: _focusNode,
      shortcuts: activateShortcuts,
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          onChanged(!widget.value);
          return null;
        }),
      },
      onFocusChange: (has) => setState(() => _focused = has),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => onChanged(!widget.value),
        child: HoverMark(builder: (context, lit) => labelled(lit)),
      ),
    );
  }
}

class HouseToggle extends StatefulWidget {
  final bool value;
  final ValueChanged<bool> onChanged;
  const HouseToggle({super.key, required this.value, required this.onChanged});

  @override
  State<HouseToggle> createState() => _HouseToggleState();
}

class _HouseToggleState extends State<HouseToggle> {
  bool _focused = false;
  final ControlFocusNode _focusNode = ControlFocusNode(debugLabel: 'toggle');

  static const double _width = 22;
  static const double _height = 12;
  static const double _knob = 8;
  static const double _inset = 2;

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final m = scope.theme.m;
    return FocusableActionDetector(
      focusNode: _focusNode,
      shortcuts: activateShortcuts,
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          widget.onChanged(!widget.value);
          return null;
        }),
      },
      onFocusChange: (has) => setState(() => _focused = has),
      mouseCursor: SystemMouseCursors.click,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => widget.onChanged(!widget.value),
        child: HoverMark(
          builder: (context, lit) {
            final states = {
              if (widget.value) WidgetState.selected,
              if (lit > 0.5) WidgetState.hovered,
              if (_focused) WidgetState.focused,
            };
            final style = m.part(context, 'check', states);
            return SizedBox(
              width: _width + 4,
              height: _height + 4,
              child: Center(
                child: AnimatedContainer(
                  duration: scope.motion.toggle.duration,
                  curve: Curves.easeOut,
                  width: _width,
                  height: _height,
                  decoration:
                      m.markBox(context, states, track: true, style: style),
                  foregroundDecoration:
                      m.markEdge(states, track: true, style: style),
                  alignment: AlignmentDirectional.centerStart,
                  padding: const EdgeInsetsDirectional.only(start: _inset),
                  child: AnimatedSlide(
                    duration: scope.motion.toggle.duration,
                    curve: scope.motion.toggle.curve,
                    offset: Offset(
                        widget.value
                            ? (_width - _knob - 2 * _inset) /
                                _knob *
                                (Directionality.of(context) ==
                                        TextDirection.rtl
                                    ? -1
                                    : 1)
                            : 0,
                        0),
                    child: Container(
                      width: _knob,
                      height: _knob,
                      decoration: BoxDecoration(
                        color: widget.value
                            ? style.colour ?? m.panel
                            : m.knob,
                        shape: BoxShape.circle,
                        boxShadow: widget.value ? null : m.knobShadow,
                      ),
                    ),
                  ),
                ),
              ),
            );
          },
        ),
      ),
    );
  }
}

class HouseRadio extends StatefulWidget {
  final bool selected;
  final bool enabled;
  final VoidCallback? onChanged;

  const HouseRadio({
    super.key,
    required this.selected,
    this.enabled = true,
    this.onChanged,
  });

  @override
  State<HouseRadio> createState() => _HouseRadioState();
}

class _HouseRadioState extends State<HouseRadio> {
  bool _focused = false;
  final ControlFocusNode _focusNode = ControlFocusNode(debugLabel: 'radio');

  int _chosen = 0;

  @override
  void didUpdateWidget(HouseRadio old) {
    super.didUpdateWidget(old);
    if (widget.selected && !old.selected) _chosen++;
  }

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final m = scope.theme.m;
    final live = widget.enabled;
    final on = widget.selected;

    return FocusableActionDetector(
      focusNode: _focusNode,
      enabled: widget.enabled,
      shortcuts: activateShortcuts,
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          widget.onChanged?.call();
          return null;
        }),
      },
      onFocusChange: (has) => setState(() => _focused = has),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.enabled ? widget.onChanged : null,
        child: HoverMark(
          cursor: widget.enabled ? SystemMouseCursors.click : MouseCursor.defer,
          builder: (context, lit) {
            final states = {
              if (on) WidgetState.selected,
              if (lit > 0.5 && live) WidgetState.hovered,
              if (_focused && live) WidgetState.focused,
              if (!live) WidgetState.disabled,
            };
            final style = m.part(context, 'check', states);
            return Opacity(
              opacity: live ? 1 : 0.4,
              child: SizedBox(
                width: 14,
                height: 14,
                child: Center(
                  child: Container(
                    width: 12,
                    height: 12,
                    alignment: Alignment.center,
                    decoration:
                        m.markBox(context, states, round: true, style: style),
                    foregroundDecoration:
                        m.markEdge(states, round: true, style: style),
                    child: on
                        ? Entrance(
                            key: ValueKey<int>(_chosen),
                            spec: _chosen == 0
                                ? MotionSpec.still
                                : scope.motion.pop,
                            scale: scope.motion.popScale,
                            child: Container(
                              width: 4,
                              height: 4,
                              decoration: BoxDecoration(
                                color: style.colour ?? m.panel,
                                shape: BoxShape.circle,
                              ),
                            ),
                          )
                        : null,
                  ),
                ),
              ),
            );
          },
        ),
      ),
    );
  }
}

class HouseCard extends StatefulWidget {
  final bool chosen;
  final VoidCallback? onTap;
  final EdgeInsetsGeometry padding;
  final double? height;
  final AlignmentGeometry? alignment;
  final Widget child;

  const HouseCard({
    super.key,
    this.chosen = false,
    required this.onTap,
    this.padding = const EdgeInsets.all(9),
    this.height,
    this.alignment,
    required this.child,
  });

  @override
  State<HouseCard> createState() => _HouseCardState();
}

class _HouseCardState extends State<HouseCard> {
  bool _hover = false;
  bool _down = false;

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final m = scope.theme.m;
    final step = _hover ? scope.motion.hoverIn : scope.motion.hoverOut;
    final gives = scope.animationLevel == AnimationLevel.all;
    return Semantics(
      button: true,
      selected: widget.chosen,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hover = true),
        onExit: (_) => setState(() => _hover = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTapDown: (_) => setState(() => _down = true),
          onTapUp: (_) => setState(() => _down = false),
          onTapCancel: () => setState(() => _down = false),
          onTap: widget.onTap,
          child: AnimatedScale(
            scale: gives && _down ? 0.98 : 1,
            duration: scope.motion.hoverIn.duration,
            curve: scope.motion.hoverIn.curve,
            child: SelectionFrame(
              selected: widget.chosen,
              radius: m.rMd,
              child: AnimatedContainer(
                duration: step.duration,
                curve: step.curve,
                height: widget.height,
                padding: widget.padding,
                alignment: widget.alignment,
                decoration: m.raisedBox(context, {
                  if (_hover) WidgetState.hovered,
                  if (_down) WidgetState.pressed,
                }, radius: m.rMd),
                child: widget.child,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
