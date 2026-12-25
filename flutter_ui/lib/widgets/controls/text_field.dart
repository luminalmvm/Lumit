import 'dart:async';

import 'package:flutter/material.dart';

import '../../theme/style_sheet.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import '../../l10n/strings.dart';
import '../../state/app_state.dart' show LumitState;
import '../autofill.dart';
import 'base.dart';
import 'buttons.dart';
import 'menus.dart';
import 'popups.dart';

bool get typingInField {
  final focused = FocusManager.instance.primaryFocus?.context;
  return focused != null &&
      (focused.widget is EditableText ||
          focused.findAncestorWidgetOfExactType<EditableText>() != null);
}

bool get composingInField {
  final focused = FocusManager.instance.primaryFocus?.context;
  if (focused == null) return false;
  final field = focused is StatefulElement && focused.state is EditableTextState
      ? focused.state as EditableTextState
      : focused.findAncestorStateOfType<EditableTextState>();
  final composing = field?.textEditingValue.composing;
  return composing != null && composing.isValid && !composing.isCollapsed;
}

KeyEventResult leaveToInputMethod(KeyEvent event) {
  if (event is KeyUpEvent || !composingInField) return KeyEventResult.ignored;
  _keepFromFocusTree(FocusManager.instance.primaryFocus!);
  return KeyEventResult.skipRemainingHandlers;
}

FocusNode? _keptFromTree;

void _keepFromFocusTree(FocusNode field) {
  if (_keptFromTree == field) return;
  final own = field.onKeyEvent;
  _keptFromTree = field;
  field.onKeyEvent = (_, __) => KeyEventResult.skipRemainingHandlers;
  scheduleMicrotask(() {
    field.onKeyEvent = own;
    _keptFromTree = null;
  });
}

/// Cut, Copy, Paste and Select all for [field], in Lumit's own menu at [at].
///
/// A press outside the selection moves the caret there first, and a press on
/// it keeps it, so Copy takes what was showing as picked. Clicking a row must
/// not count as clicking away from the field, which would commit an inline
/// rename, hence the tap region.
///
/// [more] is rows the field's place adds under them: what its value can do
/// besides being typed.
Future<void> showTextFieldMenu(
    BuildContext context, EditableTextState field, Offset at,
    {List<Widget> Function(VoidCallback close)? more}) async {
  final value = field.textEditingValue;
  final selection = value.selection;
  final under = field.renderEditable.getPositionForPoint(at).offset;
  if (!selection.isValid ||
      under < selection.start ||
      under > selection.end) {
    field.userUpdateTextEditingValue(
        value.copyWith(selection: TextSelection.collapsed(offset: under)),
        SelectionChangedCause.tap);
  }
  // Paste is offered without asking the clipboard first: the ask is a round
  // trip to the system, and a menu that waits on it opens late. With nothing
  // to paste the row does nothing.
  final canPaste = field.pasteEnabled;
  final picked = field.textEditingValue.selection;
  final some = picked.isValid && !picked.isCollapsed;
  final text = field.textEditingValue.text;
  Widget row(String key, String label, String action, bool enabled,
          void Function() run, void Function() close) =>
      MenuRow(
        key: ValueKey<String>('text-menu-$key'),
        enabled: enabled,
        onPressed: () {
          close();
          run();
        },
        child: MenuLabel(label, action: action, enabled: enabled),
      );
  await showLumitPopup<void>(
    context: context,
    position: at,
    builder: (close) {
      void shut() => close(null);
      return TextFieldTapRegion(
        child: FloatSurface(
          width: 180,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              row('cut', l10n.menuCut, 'edit.cut', some && field.cutEnabled,
                  () => field.cutSelection(SelectionChangedCause.toolbar), shut),
              row('copy', l10n.menuCopy, 'edit.copy', some && field.copyEnabled,
                  () => field.copySelection(SelectionChangedCause.toolbar),
                  shut),
              row('paste', l10n.menuPaste, 'edit.paste', canPaste,
                  () => field.pasteText(SelectionChangedCause.toolbar), shut),
              const MenuDivider(),
              row(
                  'select-all',
                  l10n.menuSelectAll,
                  'edit.select.all',
                  text.isNotEmpty && field.selectAllEnabled,
                  () => field.selectAll(SelectionChangedCause.toolbar),
                  shut),
              if (more?.call(shut) case final rows? when rows.isNotEmpty) ...[
                const MenuDivider(),
                ...rows,
              ],
            ],
          ),
        ),
      );
    },
  );
}

class TextFieldGestures extends TextSelectionGestureDetectorBuilder {
  TextFieldGestures(
      {required super.delegate, required this.context, this.more});

  final BuildContext context;

  final List<Widget> Function(VoidCallback close)? Function()? more;
  Offset _at = Offset.zero;

  @override
  void onSecondaryTapDown(TapDownDetails details) {
    super.onSecondaryTapDown(details);
    _at = details.globalPosition;
  }

  @override
  void onSecondaryTap() {
    final field = delegate.editableTextKey.currentState;
    if (field != null) {
      showTextFieldMenu(context, field, _at, more: more?.call());
    }
  }
}

class HouseTextField extends StatefulWidget {
  final TextEditingController controller;
  final double width;
  final ValueChanged<String>? onSubmitted;
  final bool submitOnLostFocus;

  /// A pointer went down somewhere that is not this field. What an inline
  /// rename commits on: clicking away is a person finishing the edit, and a
  /// field that kept what was typed only when `Enter` was pressed threw the
  /// work away for everyone who clicks instead.
  final VoidCallback? onTapOutside;

  /// `Escape`: throw the edit away and close the editor, keeping what the
  /// thing was called before. The counterpart to [onSubmitted] — every other
  /// way out of an inline rename *commits* (Enter, clicking away), so without
  /// this there is no way to change your mind, and Escape fell through to the
  /// modal dismissal that an inline editor has no modal for.
  ///
  /// Handled on the field's own focus node, ahead of the shortcut system, so
  /// it cannot be swallowed by `EditableText`'s own `DismissIntent` handling.
  final VoidCallback? onCancelled;
  final TextStyle? style;
  final ExpressionAutofillGenerator? autofill;

  final bool autofocus;

  /// The field's focus, owned by the caller — for a caller that has to steer
  /// it after build (the FX console keeps its field focused for its whole
  /// life). Null and the field makes and disposes its own, as every other
  /// caller wants.
  final FocusNode? focusNode;

  final String? hint;

  /// A mark inside the well, before the text — the search glyph on a field
  /// whose job is searching (§12A.1). Decorative by default: it takes no
  /// pointer, so a click on it still lands in the field behind it.
  final Widget? leading;

  /// Whether [leading] answers the pointer. A mark that only says what the
  /// field is for must not swallow a click meant for the text behind it; a
  /// leading that is itself a control — the Project panel's colour filter,
  /// which lives inside the search well — has to be clickable.
  final bool leadingInteractive;

  /// Which end of the well the text sits at. The default reads from the start,
  /// which is what a name or a search term wants; a **number** reads from the
  /// right, so the digits of one line up with the digits of the next — the
  /// drawings right-align every numeric well they draw (the composition's
  /// frame rate, its size, its shutter angle).
  final TextAlign textAlign;

  /// The well's own inset. Overridden by the one caller that has to fit a
  /// **secondary row** (18 px — the Timeline's timecode/search/mode row), where
  /// the default 3 px above and below would burst it.
  final EdgeInsets padding;

  /// Many lines instead of one, filling the height the parent gives it —
  /// what a **code well** is (docs/impl/custom-shader.md CS3). Enter inserts a
  /// newline rather than submitting, and the text scrolls inside the box.
  ///
  /// The single-line well is still the default and still what every other
  /// caller gets: a well is one line unless somebody asks for a page.
  final bool multiline;

  final bool keepsLines;

  final bool readOnly;

  /// Tab indents instead of moving focus on, for a well that holds code.
  /// Only with [multiline]; a note or a description keeps Tab for moving on.
  final bool indentOnTab;

  /// The well's scroll position, owned by the caller — for a gutter that has
  /// to follow the text it numbers. Null and [EditableText] makes its own, as
  /// every single-line caller wants.
  final ScrollController? scrollController;

  /// The well's fill, for the two grounds the mockups actually draw. The
  /// default `surface0` is the recess every well takes (§2.1) — the Timeline's
  /// layer search, the ease popup's fields, an inline rename. A search well
  /// that sits *on* `surface1` with nothing else in its row takes `surface2`
  /// instead, which is the Project panel's (the manifests decide, and they
  /// disagree about this one on purpose — a well over a busy row has to sink, a
  /// well alone in its own row only has to be a well).
  final Color? fill;

  /// No well at all: bare text on whatever surface the caller sits it on, for
  /// a field whose surroundings are already the box — the FX console's search
  /// row is drawn as one popover, and a second edge inside it would draw a box
  /// in a box (the 2026-08-30 board draws none).
  final bool frameless;

  final bool bare;

  final bool topAlign;

  /// Draw dots in place of what is typed, for a password. The text itself is
  /// untouched, and is kept out of the system's autofill and suggestions.
  final bool obscure;

  final List<Widget> Function(VoidCallback close)? menuRows;

  const HouseTextField({
    super.key,
    required this.controller,
    this.width = 200,
    this.padding = const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
    this.fill,
    this.frameless = false,
    this.bare = false,
    this.onSubmitted,
    this.submitOnLostFocus = false,
    this.onTapOutside,
    this.onCancelled,
    this.autofill,
    this.autofocus = false,
    this.focusNode,
    this.style,
    this.topAlign = false,
    this.hint,
    this.multiline = false,
    this.keepsLines = false,
    this.readOnly = false,
    this.indentOnTab = false,
    this.scrollController,
    this.leading,
    this.leadingInteractive = false,
    this.textAlign = TextAlign.start,
    this.obscure = false,
    this.menuRows,
  });

  @override
  State<HouseTextField> createState() => _HouseTextFieldState();
}

class _HouseTextFieldState extends State<HouseTextField>
    implements TextSelectionGestureDetectorBuilderDelegate {
  late FocusNode _focus;
  final GlobalKey<EditableTextState> textFieldKey = GlobalKey();
  final layerLink = LayerLink();

  // Made once, not per build: it keeps where a drag started, and the field
  // rebuilds on every selection change. A new one mid-drag forgot how far the
  // text had scrolled, so selecting in scrolled code jumped.
  late final _gestures = TextFieldGestures(
      delegate: this, context: context, more: () => widget.menuRows);
  OverlayEntry? _overlay;
  bool _over = false;

  @override
  void initState() {
    super.initState();
    _focus = widget.focusNode ?? FocusNode();
    _focus.onKeyEvent = onKeyEvent;
    widget.controller.addListener(_changed);
    _focus.addListener(_redraw);
    _held = Provider.of<LumitState?>(context, listen: false)?.heldTyping;
    _held?.add(_keep);
  }

  Set<VoidCallback>? _held;

  String? _submitted;

  bool _left = false;

  void _keep() {
    if (!mounted || !_focus.hasFocus) return;
    _submit();
    _leave();
  }

  void _leave() {
    if (_left) return;
    _left = true;
    widget.onTapOutside?.call();
  }

  void _submit() {
    if (!widget.submitOnLostFocus || _submitted == widget.controller.text) {
      return;
    }
    _submitted = widget.controller.text;
    widget.onSubmitted?.call(_submitted!);
  }

  void _redraw() {
    if (_focus.hasFocus) {
      _submitted = null;
      _left = false;
    } else {
      _submit();
      final next = FocusManager.instance.primaryFocus;
      if (next is! FocusScopeNode &&
          next?.nearestScope == _focus.nearestScope) {
        _leave();
      }
    }
    if (mounted) setState(() {});
  }

  List<dynamic> suggestions = List.empty();
  int? highlightedSuggestion;

  void _changed() {
    if (_submitted != null && widget.controller.text != _submitted) {
      _left = false;
    }
    if (widget.autofill == null) {
      setState(() {});
      return;
    }

    setState(() {
      suggestions = widget.autofill!.getSuggestions(
          widget.controller.text, widget.controller.selection.baseOffset);
      if ((highlightedSuggestion ?? 0) >= suggestions.length) {
        highlightedSuggestion = null;
      }
    });

    if (suggestions.isEmpty) {
      hideOverlay();
    } else {
      showOverlay();
    }
  }

  KeyEventResult onKeyEvent(FocusNode node, KeyEvent event) {
    // Escape first, and before the shortcut system sees it: an inline rename
    // is not a modal, so `DismissIntent` finds nothing to dismiss and the
    // editor used to sit there with no way out but committing.
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape &&
        widget.onCancelled != null) {
      _submitted = widget.controller.text;
      _left = true;
      widget.onCancelled!();
      return KeyEventResult.handled;
    }
    if (suggestions.isNotEmpty) {
      if (event is! KeyDownEvent) {
        return KeyEventResult.ignored;
      }

      if (event.logicalKey == LogicalKeyboardKey.tab) {
        setState(() {
          if (highlightedSuggestion == null) {
            highlightedSuggestion = 0;
          } else {
            highlightedSuggestion =
                (highlightedSuggestion! + 1) % suggestions.length;
          }

          showOverlay();
        });
        return KeyEventResult.handled;
      }

      if (event.logicalKey == LogicalKeyboardKey.enter ||
          event.logicalKey == LogicalKeyboardKey.numpadEnter) {
        if (highlightedSuggestion != null) {
          _applySuggestion(highlightedSuggestion!);
          return KeyEventResult.handled;
        }
      }
    }

    // In a page of code Tab indents and Shift+Tab takes it back out. Left
    // alone, the framework takes either as a move to another control and the
    // caret leaves the code. Four spaces rather than a tab, so the shader
    // well's width sum stays one character per column.
    if (widget.multiline &&
        widget.indentOnTab &&
        event is! KeyUpEvent &&
        event.logicalKey == LogicalKeyboardKey.tab) {
      final value = widget.controller.value;
      if (value.selection.isValid) {
        widget.controller.value = HardwareKeyboard.instance.isShiftPressed
            ? _outdent(value)
            : value.replaced(value.selection, '    ');
      }
      return KeyEventResult.handled;
    }

    return KeyEventResult.ignored;
  }

  void _applySuggestion(int i) {
    setState(() {
      widget.autofill!.applySuggestion(suggestions[i], widget.controller);
      highlightedSuggestion = null;
    });

    WidgetsBinding.instance.addPostFrameCallback((_) {
      textFieldKey.currentState?.bringIntoView(
          TextPosition(offset: widget.controller.selection.baseOffset));
    });

    hideOverlay();
  }

  static TextEditingValue _outdent(TextEditingValue value) {
    final text = value.text;
    final sel = value.selection;
    final cuts = <(int, int)>[];
    var line = sel.start == 0 ? 0 : text.lastIndexOf('\n', sel.start - 1) + 1;
    while (true) {
      var n = 0;
      while (n < 4 && line + n < text.length && text[line + n] == ' ') {
        n++;
      }
      if (n > 0) cuts.add((line, n));
      final next = text.indexOf('\n', line);
      if (next < 0 || next >= sel.end) break;
      line = next + 1;
    }
    if (cuts.isEmpty) return value;
    int moved(int at) =>
        at - cuts.fold(0, (sum, c) => sum + (at - c.$1).clamp(0, c.$2));
    var out = text;
    for (final (at, n) in cuts.reversed) {
      out = out.replaceRange(at, at + n, '');
    }
    return TextEditingValue(
      text: out,
      selection: sel.copyWith(
        baseOffset: moved(sel.baseOffset),
        extentOffset: moved(sel.extentOffset),
      ),
    );
  }

  void showOverlay() {
    if (_overlay != null) {
      hideOverlay();
    }

    final t = ThemeScope.of(context);
    _overlay?.remove();
    _overlay = null;
    _overlay = OverlayEntry(
      canSizeOverlay: true,
      builder: (c) {
        return Stack(
          children: [
            // The follower outermost: it is hit tested where it is drawn, under
            // the field, and anything around it would only be hit at the
            // overlay's corner, where it is laid out.
            CompositedTransformFollower(
              link: layerLink,
              offset: const Offset(-5, 16),
              child: Material(
              // Fully transparent: the completion list draws its own surface
              // below, and Material is here only for the text style and ink.
              // Spelled as a zero colour rather than the Material palette's
              // named constant, which is a hex by another route and so is
              // refused by the design-token lint (docs/15-DESIGN.md §4.1).
              color: const Color(0x00000000),
              child: ThemeScope(
                  theme: t.theme,
                  animationLevel: t.animationLevel,
                  showTooltips: t.showTooltips,
                    // Part of the field as far as clicks go, so pressing a
                    // suggestion does not count as clicking away from it.
                    child: TextFieldTapRegion(
                    child: Container(
                      padding: EdgeInsets.all(t.theme.m.pad),
                      decoration: t.theme.m.overlayBox(c),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          for (int i = 0; i < suggestions.length; i++)
                            HouseButton(
                              frameless: i != highlightedSuggestion,
                              onPressed: () => _applySuggestion(i),
                              child: widget.autofill?.buildSuggestion(
                                      suggestions[i], t.theme) ??
                                  Text(suggestions[i].word),
                            )
                        ],
                      ),
                    ),
                    ),
                  )),
            ),
          ],
        );
      },
    );

    rootOverlayOf(context)!.insert(_overlay!);
  }

  void hideOverlay() {
    _overlay?.remove();
    _overlay = null;
  }

  @override
  void dispose() {
    _held?.remove(_keep);
    widget.controller.removeListener(_changed);
    _focus.removeListener(_redraw);
    // The completion list is an OverlayEntry, which lives in the Overlay rather
    // than under this widget — so it outlives the field that opened it unless
    // it is taken down here, and a field disposed with suggestions showing
    // leaves them on screen over whatever comes next.
    hideOverlay();
    if (widget.focusNode == null) {
      _focus.dispose();
    } else {
      // A borrowed node goes back the way it came: handler detached, life
      // still the caller's.
      _focus.onKeyEvent = null;
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final hint = widget.hint;
    final many = widget.multiline ||
        widget.keepsLines && widget.controller.text.contains('\n');
    final leading = widget.leading;
    final m = t.m;
    final states = {if (_focus.hasFocus) WidgetState.focused};
    final well =
        widget.frameless ? PartStyle.none : m.part(context, 'well', states);
    final field = AnimatedContainer(
      duration: scope.motion.mark.duration,
      curve: scope.motion.mark.curve,
      width: widget.width,
      padding: widget.frameless
          ? widget.padding
          : widget.padding + const EdgeInsets.all(1),
      // Fill the height the caller gives (a well is its stated height, not
      // its text's): with an alignment the box expands to bounded
      // constraints instead of shrink-wrapping the 11px line — the project
      // panel's 20px search well rendered 16 without this.
      alignment: AlignmentDirectional.centerStart,
      foregroundDecoration: widget.frameless ||
              (widget.bare && !_over && !_focus.hasFocus)
          ? null
          : m.wellEdge(states, style: well),
      decoration: widget.frameless || widget.bare
          ? null
          : m.wellBox(context, states, fill: widget.fill, style: well),
      child: _withLeading(
        leading,
        widget.leadingInteractive,
        Stack(
          fit: widget.topAlign ? StackFit.expand : StackFit.loose,
          children: [
            if (hint != null && widget.controller.text.isEmpty)
              Text(hint,
                  style: t.body.copyWith(color: t.textDisabled),
                  maxLines: 1,
                  softWrap: false,
                  overflow: TextOverflow.ellipsis),
            // Focus on the *down* stroke, not the resolved tap: a press that
            // slides straight into a drag is someone selecting text in one
            // motion, and the field must already be theirs when the drag's
            // highlight starts. The I-beam says the text can be typed in.
            MouseRegion(
              cursor: SystemMouseCursors.text,
              child: Listener(
              onPointerDown: (_) {
                if (!_focus.hasFocus) _focus.requestFocus();
              },
              child: _gestures.buildGestureDetector(
                child: CompositedTransformTarget(
                  link: layerLink,
                  child: EditableText(
                    key: textFieldKey,
                    controller: widget.controller,
                    focusNode: _focus,
                    autofocus: widget.autofocus,
                    style: widget.style ?? t.bodyPrimary,
                    textAlign: widget.textAlign,
                    // A page rather than a line: `expands` fills the height the
                    // caller gave the well, and the multiline keyboard type is
                    // what makes Enter a newline instead of a submission.
                    maxLines: many ? null : 1,
                    expands: many,
                    readOnly: widget.readOnly,
                    obscureText: widget.obscure,
                    enableSuggestions: !widget.obscure,
                    autocorrect: !widget.obscure,
                    keyboardType: widget.multiline
                        ? TextInputType.multiline
                        : TextInputType.text,
                    scrollController: widget.scrollController,
                    // **No clearance around the caret in a page of text.**
                    // EditableText's default `scrollPadding` is 20 on every
                    // side, and it reveals the caret by that inflated rect on
                    // every selection change - so dragging a selection within
                    // twenty pixels of an edge scrolls the view although
                    // nothing is off screen, and the anchor the drag recomputes
                    // each move then lands mid-animation and fires a second,
                    // synchronous jump to the base. Two scrolls a tick, two
                    // targets: the ping a tester reported selecting shader code.
                    // At zero the reveal only fires when the caret genuinely
                    // leaves the viewport, which is when scrolling is the point.
                    // A single line has no room to scroll vertically and keeps
                    // the framework's default.
                    scrollPadding: widget.multiline
                        ? EdgeInsets.zero
                        : const EdgeInsets.all(20.0),
                    cursorColor: m.accentLine,
                    backgroundCursorColor: t.surface2,
                    selectionColor: t.accent.withValues(alpha: 0.5),
                    onSubmitted: (text) {
                      _submitted = text;
                      _left = true;
                      widget.onSubmitted?.call(text);
                    },
                    selectionControls: desktopTextSelectionHandleControls,
                    onTapOutside: (event) {
                      _submit();
                      _leave();
                      _focus.unfocus();
                      hideOverlay();
                    },
                  ),
                ),
              ),
            ),
            ),
          ],
        ),
      ),
    );
    return widget.bare
        ? MouseRegion(
            onEnter: (_) => setState(() => _over = true),
            onExit: (_) => setState(() => _over = false),
            child: field)
        : field;
  }

  static Widget _withLeading(Widget? leading, bool interactive, Widget field) =>
      leading == null
          ? field
          : Row(children: [
              interactive ? leading : IgnorePointer(child: leading),
              const SizedBox(width: 5),
              Expanded(child: field),
            ]);

  @override
  GlobalKey<EditableTextState> get editableTextKey => textFieldKey;

  @override
  bool get forcePressEnabled => false;

  @override
  bool get selectionEnabled => true;
}
