// The Type tool: making and editing text layers on the picture (docs/07 §1.7,
// §2.3.2).
//
// **In plain terms.** With the Type tool in hand, clicking empty picture makes a
// **new text layer** where you clicked and puts a caret there; clicking an
// existing text layer edits *that* one, with the caret where you clicked. Drag
// across the words to select some of them, double-click for a word, triple-click
// for the line, Shift-click to stretch a selection. What you type appears in the
// picture as you type it, and the edit ends when you press `Escape`, press
// `Enter`, click somewhere else, or put the tool down. `Shift+Enter` starts a
// new line. A new layer you never
// typed anything into is removed again — After Effects does the same, and a
// project full of empty text layers left by stray clicks is nobody's idea of a
// feature.
//
// **Why the document is written only once.** Every edit to the document is an
// undo step, so writing the layer on each keystroke would make `Ctrl+Z` walk
// back through a sentence one letter at a time. Instead the picture is kept in
// step with a staged write of the typed words — the same live path a
// dragged transform uses, which shows a provisional value without the
// document ever holding it — and the layer is written once, when the edit ends.
// One typing session, one undo step.
//
// **Where the caret comes from.** The typing itself is a real Flutter text
// field, so arrows, selection, backspace, paste and IME all behave as they do
// everywhere else — but its *drawing* is turned off, because the text the user
// should see is the engine's own rendering of the layer. What is drawn here is
// the caret and the selection, placed by the engine's own layout of the block
// (`measuredText`). It's the same layout the rasteriser sets the letters with,
// so the caret stands in the gap between two letters and the box hugs the
// words. Up, Down, Home and End are placed by that layout too, since the
// hidden field has no idea where the lines are.
//
// **Why the field is always there.** It stays mounted for as long as the tool
// is in hand, and only takes focus while an edit is open. A field built at the
// moment of the click takes the keyboard a frame late, so the first letters
// typed would run as shortcuts instead (`S` for Scale). Clicks on the picture
// are this tool's to read, and a click anywhere else in the application ends
// the edit.

import '../state/preview_throttle.dart';
import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/assets/style.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/tools.dart';

import '../l10n/strings.dart';
import '../state/dock.dart' show Panel, setPanelVisible;
import '../state/layer_bounds.dart'
    show fromLying, isVerticalText, lyingText, measuredText, toLying;
import '../state/text_documents.dart';
import '../widgets/controls.dart';
import 'artwork_target.dart';
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'transform_rows_frb.dart' show writeScalar;
import 'viewer_gizmo.dart';
import 'viewer_artwork.dart';
import 'viewer_shape_layer.dart' show ShapeSpace;
import 'viewer_tool_cursor.dart';
import '../widgets/drag_escape.dart';
import '../widgets/escape_ladder.dart';
import 'viewer_layer_map.dart';

/// The anchor a text layer saying [document] wants: the middle of the box the
/// engine draws it into, so it scales and turns about itself rather than about
/// its first letter. Empty text has no middle, and keeps its anchor where the
/// line starts.
Offset textAnchor(BridgeTextDocument document) {
  final block = measuredText(document);
  if (document.text.isEmpty) {
    final line = block.lines.first;
    return isVerticalText(document)
        ? Offset(line.baseline, line.carets.first)
        : Offset(line.carets.first, line.baseline);
  }
  return Offset(block.width * 0.5, block.height * 0.5);
}

/// How far the engine moves the anchor when a line is retyped from [before]
/// to [after]: point text lined up on the centre or the right keeps that side
/// of its words where it is, so it grows from there. Nothing for anything
/// else. The engine's own rule (`restyle_shift`), for a line not yet written.
Offset typedAnchorShift(BridgeTextDocument before, BridgeTextDocument after) {
  final align = after.paragraph.align;
  final vertical = isVerticalText(after);
  if (before.text == after.text ||
      (before.expression ?? '').trim().isNotEmpty ||
      (after.expression ?? '').trim().isNotEmpty ||
      (align == BridgeTextAlign.left && !vertical) ||
      (after.paragraph.boxWidth ?? 0) > 0 ||
      before.path != null ||
      after.path != null) {
    return Offset.zero;
  }
  double side(BridgeTextBlock b) => switch (align) {
        BridgeTextAlign.left => b.left,
        BridgeTextAlign.centre => (b.left + b.right) * 0.5,
        BridgeTextAlign.right => b.right,
      };
  final was = measuredText(before);
  final now = measuredText(after);
  final along = side(now) - side(was);
  final across = now.lines.first.baseline - was.lines.first.baseline;
  return vertical ? Offset(across, along) : Offset(along, across);
}

/// The gap on [line] nearest [x] (layer pixels), counted from the line's own
/// first character.
int nearestGapOn(BridgeTextBlockLine line, double x) {
  final carets = line.carets;
  var best = 0;
  var bestDistance = double.infinity;
  for (var i = 0; i < carets.length; i++) {
    final d = (carets[i] - x).abs();
    if (d < bestDistance) {
      best = i;
      bestDistance = d;
    }
  }
  return best;
}

/// The character gap nearest [at] (layer pixels) in [block], which is the
/// caret a click there puts down: the line whose baseline is nearest, then the
/// nearest gap on it. Counted in characters over the whole text, as the engine
/// counts them.
int caretNearest(BridgeTextBlock block, Offset at) {
  var line = block.lines.first;
  var bestDistance = double.infinity;
  // A line's letters sit above its baseline, so the middle of that band is
  // what a click is nearest to.
  final middle = (block.ascent - block.descent) * 0.5;
  for (final candidate in block.lines) {
    final d = (candidate.baseline - middle - at.dy).abs();
    if (d < bestDistance) {
      line = candidate;
      bestDistance = d;
    }
  }
  return line.start + nearestGapOn(line, at.dx);
}

/// Where the caret in front of character [index] stands in [block]: which
/// line, and how far along it. The break that ends a line belongs to the line
/// it ends, so a caret there stands after its last letter.
({int line, double x}) caretPlace(BridgeTextBlock block, int index) {
  var at = 0;
  for (var i = 1; i < block.lines.length; i++) {
    if (block.lines[i].start <= index) at = i;
  }
  final line = block.lines[at];
  final gap = (index - line.start).clamp(0, line.carets.length - 1);
  return (line: at, x: line.carets[gap]);
}

int? caretBeside(BridgeTextBlock block, int index,
    {required bool right, required int length}) {
  final line = block.lines[caretPlace(block, index).line];
  final carets = line.carets;
  var ordered = true;
  for (var i = 1; i < carets.length; i++) {
    if (carets[i] < carets[i - 1]) ordered = false;
  }
  if (ordered) return null;
  final x = carets[(index - line.start).clamp(0, carets.length - 1)];
  int? best;
  for (var i = 0; i < carets.length; i++) {
    final away = right ? carets[i] - x : x - carets[i];
    final bestAway = best == null
        ? double.infinity
        : (right ? carets[best] - x : x - carets[best]);
    if (away > 0 && away < bestAway) best = i;
  }
  if (best != null) return line.start + best;
  final forward = (carets.first > carets.last) != right;
  return forward
      ? (line.start + carets.length).clamp(0, length)
      : (line.start - 1).clamp(0, length);
}

/// [text]'s UTF-16 offset (what a [TextSelection] counts) as a character index
/// (what the engine's carets count). The two differ past any character outside
/// the Basic Multilingual Plane, since an emoji is two of one and one of the
/// other.
int characterIndexOf(String text, int utf16) {
  final end = utf16.clamp(0, text.length);
  var characters = 0;
  for (var i = 0; i < end; i++) {
    final unit = text.codeUnitAt(i);
    if (unit < 0xDC00 || unit > 0xDFFF) characters++;
  }
  return characters;
}

int utf16OffsetOf(String text, int characters, {bool forward = false}) {
  var offset = 0;
  var seen = 0;
  for (final rune in text.runes) {
    if (seen >= characters) break;
    offset += rune > 0xFFFF ? 2 : 1;
    seen++;
  }
  final within = CharacterRange.at(text, offset);
  return within.stringBeforeLength + (forward ? within.current.length : 0);
}

/// The word round UTF-16 offset [at] in [text], which a double-click selects.
/// A run of letters and digits, a run of spaces, or one other character.
TextSelection wordAround(String text, int at) {
  if (text.isEmpty) return const TextSelection.collapsed(offset: 0);
  final word = RegExp(r'[\p{L}\p{M}\p{N}_]', unicode: true);
  final space = RegExp(r'\s');
  int classOf(int i) {
    final c = text[i];
    if (word.hasMatch(c)) return 0;
    if (space.hasMatch(c)) return 1;
    return 2;
  }

  final i = at.clamp(0, text.length - 1);
  final kind = classOf(i);
  if (kind == 2) {
    // An emoji is several code units here. Part of one is no character at
    // all, and typing over it leaves the rest behind.
    final whole = CharacterRange.at(text, i, i + 1);
    final from = whole.stringBeforeLength;
    return TextSelection(
        baseOffset: from, extentOffset: from + whole.current.length);
  }
  var start = i;
  var end = i + 1;
  while (start > 0 && classOf(start - 1) == kind) {
    start--;
  }
  while (end < text.length && classOf(end) == kind) {
    end++;
  }
  return TextSelection(baseOffset: start, extentOffset: end);
}

/// A text layer the Selection tool's double-click asked to have opened for
/// typing: the view it was clicked in, the layer, and where on it. The gizmo
/// sets this and arms the Type tool; that view's Type layer reads it as the
/// tool arrives, and the gizmo clears it when the frame is done. No view is
/// whichever view takes it, and no place picks the words whole.
({int? view, LayerReference layer, Offset? at})? viewerTypeEditRequest;

class ViewerTypeLayer extends StatefulWidget {
  final bool active;

  /// The engine's id for the view this is drawn over, so a request made in one
  /// view is not answered in another.
  final int? viewId;

  final ToolMode tool;
  final CompositionReference comp;
  final LumitState state;
  final LumitUiState uiState;

  final List<LayerBox> boxes;
  final ViewerArtworkBox? artwork;

  final Rect fitted;

  final Size compSize;

  final Color accent;

  final VoidCallback onChanged;

  final bool Function(Offset at)? gripAt;

  const ViewerTypeLayer({
    super.key,
    required this.active,
    required this.tool,
    required this.comp,
    required this.state,
    required this.uiState,
    required this.boxes,
    this.artwork,
    required this.fitted,
    required this.compSize,
    required this.accent,
    required this.onChanged,
    this.gripAt,
    this.viewId,
  });

  @override
  State<ViewerTypeLayer> createState() => _ViewerTypeLayerState();
}

class _ViewerTypeLayerState extends State<ViewerTypeLayer> {
  LayerReference? _editing;
  ViewerArtwork? _editingArtwork;
  ({
    CompositionReference host,
    BridgeArtworkSpan span,
    BridgeTextDocument document,
    double x,
    double y,
    double? width,
  })? _pending;

  bool _created = false;

  bool _movedLive = false;

  /// The document the edit opened on, for the moment the layer can't be read.
  BridgeTextDocument? _held;

  String _typed = '';

  Offset? _pointer;

  /// Whether the press under way belongs to the words: it landed on a text
  /// layer, so a drag from it selects rather than panning the picture.
  bool _pressOnText = false;

  int _tapClicks = 0;

  /// Where a drag-select is anchored, as a UTF-16 offset: the end of the
  /// selection that stays put while the other follows the pointer.
  int _dragBase = 0;

  TextSelection? _dragUnit;

  int _clicks = 0;
  Offset? _lastClickPos;
  Timer? _clickRun;

  final TextEditingController _controller = TextEditingController();

  /// Never tabbed to, and unable to take focus unless an edit is open, since a
  /// field holding the keyboard with no edit under way would swallow every
  /// shortcut in the application.
  final FocusNode _focus = FocusNode(
    debugLabel: 'Type tool',
    skipTraversal: true,
    canRequestFocus: false,
  );
  final PreviewThrottle _throttle = PreviewThrottle();

  /// Whether the drag recogniser takes part in a press. It asks as the press
  /// arrives, which is after [_onPointerDown] has looked at where it landed.
  /// A drag that starts on the words selects, and one on empty picture draws
  /// the box new text will wrap to.
  bool _dragAllowed(int buttons) => buttons == kPrimaryButton;

  final DragEscape _boxEscape = DragEscape();
  Offset? _boxFrom;
  Offset? _boxTo;

  static const double _smallestBox = 8;

  void _dragStart(Offset at) {
    if (_pressOnText) return _dragTo(at);
    _boxEscape.begin(_dropBox);
    setState(() {
      _boxFrom = _lastClickPos ?? at;
      _boxTo = at;
    });
  }

  void _dropBox() => setState(() => _boxFrom = _boxTo = null);

  void _dragUpdate(Offset at) {
    if (_boxFrom == null) return _dragTo(at);
    setState(() => _boxTo = at);
  }

  void _dragEnd() {
    _dragUnit = null;
    _boxEscape.end();
    final from = _boxFrom;
    final to = _boxTo;
    if (from == null || to == null) return;
    setState(() => _boxFrom = _boxTo = null);
    final box = Rect.fromPoints(from, to);
    final vertical = widget.tool == ToolMode.typeVertical;
    if ((vertical ? box.height : box.width) < _smallestBox) {
      return _create(from);
    }
    _create(box.topLeft, box: box);
  }

  @override
  void initState() {
    super.initState();
    _controller.addListener(_onTyped);
    HardwareKeyboard.instance.addHandler(_onKey);
    _escapeRelease = EscapeLadder.register(EscapeRung.gesture, _escape);
  }

  VoidCallback? _escapeRelease;

  /// Escape ends the edit, which the tool always promised and never did — the
  /// ladder's gesture rung (widgets/escape_ladder.dart), because a sentence
  /// being typed is the innermost thing on screen.
  bool _escape() {
    if (!_editingNow) return false;
    _finish();
    return true;
  }

  /// The other key a typing session has to answer while the text field has the
  /// keyboard; Escape is [_escape] on the ladder.
  ///
  /// **Ctrl+Z** ends the edit as well and then lets go: an undo pressed mid-sentence
  /// used to be swallowed by the text field, so the document did not move and
  /// the application looked as though undo had stopped working. Ending the edit
  /// first is what makes the next `Ctrl+Z` undo the thing the user means — the
  /// line they just typed, and after that the layer itself.
  ///
  /// **Shift+Enter** starts a new line. The keys that move by line are
  /// answered from the engine's layout in [_onLineKey], on the way to the
  /// field and not here: a handler here cannot keep a key from the field, and
  /// the field would move its own caret after the engine's had been placed.
  bool _onKey(KeyEvent event) {
    if (!_editingNow || composingInField) return false;
    if (event is! KeyDownEvent) return false;
    final keys = HardwareKeyboard.instance;
    final enter = event.logicalKey == LogicalKeyboardKey.enter ||
        event.logicalKey == LogicalKeyboardKey.numpadEnter;
    if (enter && keys.isShiftPressed) {
      final value = _controller.value;
      final selection = value.selection.isValid
          ? value.selection
          : TextSelection.collapsed(offset: value.text.length);
      _controller.value = TextEditingValue(
        text: value.text.replaceRange(selection.start, selection.end, '\n'),
        selection: TextSelection.collapsed(offset: selection.start + 1),
      );
      return true;
    }
    final undo = event.logicalKey == LogicalKeyboardKey.keyZ &&
        (keys.isControlPressed || keys.isMetaPressed);
    if (!undo) return false;
    // Written, then handed on: the shell's own undo takes it from here, so
    // there is one undo path in the application rather than two.
    _finish();
    return false;
  }

  /// Up, Down, Home, End, and Left and Right among right-to-left words go to
  /// the gap the engine's layout says, Shift stretching the selection. Up on
  /// the first line goes to the start of the text, Down on the last to its end.
  bool _moveByLine(KeyEvent event) {
    final key = event.logicalKey;
    final vertical = _vertical;
    final up = key ==
        (vertical ? LogicalKeyboardKey.arrowRight : LogicalKeyboardKey.arrowUp);
    final down = key ==
        (vertical ? LogicalKeyboardKey.arrowLeft : LogicalKeyboardKey.arrowDown);
    final keys = HardwareKeyboard.instance;
    final command = defaultTargetPlatform == TargetPlatform.macOS &&
        !vertical &&
        keys.isMetaPressed &&
        !keys.isControlPressed &&
        !keys.isAltPressed;
    final erase = command && key == LogicalKeyboardKey.backspace;
    final home = erase ||
        key == LogicalKeyboardKey.home ||
        command && key == LogicalKeyboardKey.arrowLeft;
    final end = key == LogicalKeyboardKey.end ||
        command && key == LogicalKeyboardKey.arrowRight;
    final left = key ==
        (vertical ? LogicalKeyboardKey.arrowUp : LogicalKeyboardKey.arrowLeft);
    final right = key ==
        (vertical ? LogicalKeyboardKey.arrowDown : LogicalKeyboardKey.arrowRight);
    if (!(up || down || home || end || left || right)) return false;
    if (!(command && (home || end)) &&
        (keys.isControlPressed || keys.isMetaPressed || keys.isAltPressed)) {
      return false;
    }
    final block = _block;
    final selection = _controller.selection;
    if (block == null || !selection.isValid) return false;
    if (erase && !selection.isCollapsed) return false;
    final text = _controller.text;
    final here =
        caretPlace(block, characterIndexOf(text, selection.extentOffset));
    final line = block.lines[here.line];
    final int target;
    final index = characterIndexOf(text, selection.extentOffset);
    if (home) {
      target = line.start;
    } else if (end) {
      target = line.start + line.carets.length - 1;
    } else if (left || right) {
      final length = characterIndexOf(text, text.length);
      final step =
          caretBeside(block, index, right: right, length: length) ??
              (vertical ? (index + (right ? 1 : -1)).clamp(0, length) : null);
      if (step == null) return false;
      target = step;
    } else if (up && here.line == 0) {
      target = 0;
    } else if (down && here.line == block.lines.length - 1) {
      target = characterIndexOf(text, text.length);
    } else {
      final next = block.lines[here.line + (down ? 1 : -1)];
      target = next.start + nearestGapOn(next, here.x);
    }
    final offset = utf16OffsetOf(text, target, forward: target > index);
    if (erase) {
      _controller.value = _controller.value
          .replaced(TextRange(start: offset, end: selection.extentOffset), '');
      return true;
    }
    _controller.selection = keys.isShiftPressed
        ? selection.extendTo(TextPosition(offset: offset))
        : TextSelection.collapsed(offset: offset);
    return true;
  }

  /// Up, Down, Home and End, taken before the hidden field sees them. The
  /// field is one pixel wide, so its own idea of a line is one character.
  KeyEventResult _onLineKey(FocusNode node, KeyEvent event) {
    if (_editing == null || event is KeyUpEvent) return KeyEventResult.ignored;
    return _moveByLine(event) ? KeyEventResult.handled : KeyEventResult.ignored;
  }

  @override
  void didUpdateWidget(ViewerTypeLayer old) {
    super.didUpdateWidget(old);
    // Putting the tool down finishes the edit, as does swapping horizontal for
    // vertical: an edit belongs to the tool that started it.
    //
    // After the frame, not inside it. This runs while the tree above is
    // building, and [_finish] writes the document, clears the live-text
    // notifier and calls `onChanged` — a notifier that fires mid-build marks
    // an ancestor dirty in the middle of its own build, which is an assertion
    // in a debug build and a dropped rebuild in a release one. The edit ends
    // either way; it now ends as the frame commits rather than during it.
    // Repeat calls are harmless: the first clears `_editing` and the rest
    // return at the top.
    if (!widget.active || widget.tool != old.tool || widget.comp != old.comp) {
      // A double-click with the Selection tool arms this tool and asks for a
      // layer to be opened with it. Read now and opened after the frame, once
      // whatever was being typed has been written.
      final asked = viewerTypeEditRequest;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        _finish();
        if (asked == null ||
            !widget.active ||
            (asked.view != null && asked.view != widget.viewId)) {
          return;
        }
        final id = asked.layer.internallayerId;
        if (widget.artwork case final artwork? when artwork.box.id == id) {
          _begin(asked.layer, created: false, box: artwork.box,
              at: asked.at, artwork: artwork.scope);
          return;
        }
        for (final box in widget.boxes) {
          if (box.id != id) continue;
          _begin(asked.layer, created: false, box: box, at: asked.at);
          if (asked.at == null) {
            _controller.selection = TextSelection(
                baseOffset: 0, extentOffset: _controller.text.length);
          }
          break;
        }
      });
    }
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    _escapeRelease?.call();
    _escapeRelease = null;
    _boxEscape.dispose();
    widget.state.heldTyping.remove(_finish);
    _clearLive();
    _throttle.cancel();
    _clickRun?.cancel();
    _controller.dispose();
    _focus.dispose();
    super.dispose();
  }

  bool get _editingNow => _editing != null || _pending != null;

  /// The box of the layer being typed into, as the Viewer has it this frame.
  /// Null for the frame between a new layer being made and the boxes being
  /// walked again.
  LayerBox? get _editingBox {
    final id = _editing?.internallayerId;
    if (id == null) return null;
    final artwork = widget.artwork;
    if (artwork?.box.id == id) return artwork!.box;
    for (final box in widget.boxes) {
      if (box.id == id) return box;
    }
    return null;
  }

  /// The document being typed into, as the layer has it now. The Text panel
  /// can restyle the layer while an edit is open, so it is read each time.
  BridgeTextDocument? get _document {
    final layer = _editing;
    if (layer == null) return null;
    try {
      return layer.getText() ?? _held;
    } catch (_) {
      return _held;
    }
  }

  Rect? get _draftBox {
    final pending = _pending;
    if (pending == null) return null;
    final space = ShapeSpace.ofComp(
        fitted: widget.fitted, compSize: widget.compSize);
    final baseline = space.toScreen(pending.x, pending.y);
    final width = pending.width == null
        ? math.max(80.0, widget.fitted.right - baseline.dx)
        : pending.width! * space.screenScale;
    final size = pending.document.size * space.screenScale;
    final lines = '\n'.allMatches(_controller.text).length + 1;
    return Rect.fromLTWH(baseline.dx, baseline.dy - size, width,
        math.max(28.0, size * 1.4 * lines));
}

  bool get _vertical {
    final document = _document;
    return document != null && isVerticalText(document);
  }

  BridgeTextBlock? get _block {
    final document = _document;
    if (document == null) return null;
    return lyingText(measuredText(document, text: _controller.text),
        isVerticalText(document));
  }

  int _offsetAt(LayerBox box, Offset at) {
    final block = _block;
    if (block == null) return _controller.text.length;
    return utf16OffsetOf(_controller.text,
        caretNearest(block, toLying(box.map.layerOf(at), _vertical)));
  }

  /// Whether a press at [at] is on the words being typed: inside the layer's
  /// box, or the band the carets occupy, with a little room round either so a
  /// click just past the last letter still lands on the line.
  bool _onEditingText(Offset at) {
    final box = _editingBox;
    final block = _block;
    if (box == null || block == null) return false;
    final p = toLying(box.map.layerOf(at), _vertical);
    final pad = (_document?.size ?? 72) * 0.25;
    final top = block.lines.first.baseline - block.ascent;
    final bottom = block.lines.last.baseline + block.descent;
    final inBand = p.dx >= block.left - pad &&
        p.dx <= block.right + pad &&
        p.dy >= top - pad &&
        p.dy <= bottom + pad;
    final followsPath = _document?.path != null ||
        widget.tool == ToolMode.typeVertical;
    return inBand || (followsPath && box.contains(at));
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.active) return const SizedBox.shrink();
    final viewScale = widget.fitted.width / widget.compSize.width;
    // Horizontal type wears the system's own I-beam; vertical type has one
    // drawn for it, because no platform ships a sideways beam.
    final vertical = widget.tool == ToolMode.typeVertical;
    final t = ThemeScope.of(context).theme;
    final pending = _pending;
    final draft = _draftBox;
    final box = _editingNow ? _editingBox : null;
    final document = _document;
    final lying = document != null && isVerticalText(document);
    final block = document == null
        ? null
        : lyingText(measuredText(document, text: _controller.text), lying);
    final text = _controller.text;
    final selection = _controller.selection;
    final valid = selection.isValid;
    final start = characterIndexOf(text, valid ? selection.start : text.length);
    final end = characterIndexOf(text, valid ? selection.end : text.length);
    final place = block == null ? null : caretPlace(block, end);
    final caretTop = place == null
        ? null
        : fromLying(
            Offset(place.x, block!.lines[place.line].baseline - block.ascent),
            lying);
    final caretAt =
        caretTop == null ? null : box?.map.toScreen(caretTop.dx, caretTop.dy);
    // Clicks on the picture are this tool's (they place the caret, or make a
    // layer), so they are inside the field's tap region and don't take its
    // focus away. A click anywhere else in the application is outside it, and
    // ends the edit.
    return Positioned.fill(
      child: TextFieldTapRegion(
        child: DrawnPointerRegion(
          cursor: vertical ? SystemMouseCursors.none : SystemMouseCursors.text,
          // Only the drawn beam of vertical type follows the pointer, so
          // only that asks for a rebuild as it moves.
          onPointer: (at) => vertical
              ? setState(() => _pointer = at)
              : _pointer = at,
          child: RawGestureDetector(
            behavior: HitTestBehavior.opaque,
            gestures: {
              PanGestureRecognizer:
                  GestureRecognizerFactoryWithHandlers<PanGestureRecognizer>(
                () => PanGestureRecognizer(
                  debugOwner: this,
                  allowedButtonsFilter: _dragAllowed,
                ),
                (r) => r
                  ..onStart = ((d) => _dragStart(d.localPosition))
                  ..onUpdate = ((d) => _dragUpdate(d.localPosition))
                  ..onEnd = ((_) => _dragEnd())
                  ..onCancel = (() {
                    _boxEscape.end();
                    _dropBox();
                  }),
              ),
              TapGestureRecognizer:
                  GestureRecognizerFactoryWithHandlers<TapGestureRecognizer>(
                () => TapGestureRecognizer(debugOwner: this),
                (r) => r.onTapUp = _onTapUp,
              ),
            },
            // Under the recognisers, so the press is read and the caret put down
            // before either of them is asked whether it wants it.
            child: Listener(
              behavior: HitTestBehavior.opaque,
              onPointerDown: _onPointerDown,
              child: Stack(
                children: [
                  if (_boxFrom != null && _boxTo != null)
                    Positioned.fromRect(
                      rect: Rect.fromPoints(_boxFrom!, _boxTo!),
                      child: IgnorePointer(
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            border: Border.all(color: widget.accent),
                          ),
                        ),
                      ),
                    ),
                  if (vertical)
                    TextPointer(
                      at: _pointer,
                      mark: t.textPrimary,
                      outline: t.surface0,
                    ),
                  Positioned(
                    left: draft?.left ?? caretAt?.dx ?? 0,
                    top: draft?.top ?? caretAt?.dy ?? 0,
                    width: draft?.width ?? 1,
                    height: draft == null ? 1 : null,
                    // The field itself never shows: the text a user should see
                    // is the engine's rendering of the layer, and a second copy
                    // of it in a different font on top of that would only
                    // disagree. What it is here for is the keyboard — arrows,
                    // backspace, selection, paste and IME, all of it for free.
                    // Invisible rather than *offstage*, because an offstage
                    // field is not built, and one that is not built takes no
                    // keystrokes. Placed on the caret so an IME's candidate
                    // window opens beside the words.
                    child: Opacity(
                      opacity: draft == null ? 0 : 1,
                      child: Focus(
                        canRequestFocus: false,
                        skipTraversal: true,
                        onKeyEvent: _onLineKey,
                        child: EditableText(
                          controller: _controller,
                          focusNode: _focus,
                          style: TextStyle(
                              color: t.textPrimary,
                              fontSize: (pending?.document.size ?? document?.size ?? 72) * viewScale),
                          cursorColor: widget.accent,
                          backgroundCursorColor: widget.accent,
                          // Several lines, so a pasted break is kept. Enter
                          // still ends the edit, and Shift+Enter is what breaks
                          // a line ([_onKey]).
                          maxLines: null,
                          textInputAction: TextInputAction.done,
                          // A desktop field selects all its text when it takes
                          // focus, which would throw away the caret a click
                          // just placed.
                          selectAllOnFocus: false,
                          onSubmitted: (_) => _finish(),
                          // A press outside the picture ends the edit; a press
                          // on it never reaches here (the tap region above).
                          onTapOutside: (_) => _finish(),
                        ),
                      ),
                    ),
                  ),
                  Positioned.fill(
                    child: IgnorePointer(
                      child: CustomPaint(
                        painter: _SelectionPainter(
                          map: box?.map,
                          block: block,
                          vertical: lying,
                          start: start,
                          end: end,
                          accent: widget.accent,
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// A press on the picture, read before any recogniser decides what it is.
  ///
  /// On the words being typed it puts the caret down where it landed. A second
  /// or third click selects the word or the line, and Shift stretches the
  /// selection there. On another text layer it ends this edit and opens that
  /// one, caret where it landed. Either way the press now belongs to the
  /// words, so dragging on selects. On empty picture it ends the edit and
  /// leaves the rest to the tap (which makes a layer) or to the pan.
  void _onPointerDown(PointerDownEvent event) {
    _pressOnText = false;
    _tapClicks = 0;
    if (event.buttons != kPrimaryButton) return;
    final at = event.localPosition;
    final clicks = _countClick(event);

    if (_editingNow && _onEditingText(at)) {
      _pressOnText = true;
      final box = _editingBox!;
      final hit = _offsetAt(box, at);
      final text = _controller.text;
      final TextSelection selection;
      if (clicks >= 3) {
        selection = TextSelection(baseOffset: 0, extentOffset: text.length);
      } else if (clicks == 2) {
        selection = wordAround(text, hit);
      } else if (HardwareKeyboard.instance.isShiftPressed &&
          _controller.selection.isValid) {
        selection = _controller.selection.extendTo(TextPosition(offset: hit));
      } else {
        selection = TextSelection.collapsed(offset: hit);
      }
      _dragUnit = clicks >= 2 ? selection : null;
      _dragBase = selection.baseOffset;
      _controller.selection = selection;
      _takeKeyboard();
      return;
    }

    if (_draftBox?.contains(at) == true) {
      _pressOnText = true;
      return;
    }
    final onGrip = widget.gripAt?.call(at) ?? false;
    _finish();
    final existing = _textLayerAt(at);
    if (existing == null) return;
    if (onGrip) {
      _tapClicks = clicks;
      return;
    }
    _open(existing, at, clicks);
  }

  void _open(({LayerBox box, LayerReference layer, ViewerArtwork? artwork}) existing, Offset at,
      int clicks) {
    _pressOnText = true;
    _begin(existing.layer, created: false, box: existing.box, at: at,
        artwork: existing.artwork);
    _dragUnit = null;
    _dragBase = _controller.selection.baseOffset;
  }

  /// Counts this press into a run of clicks in one place, by the platform's
  /// double-click time and distance, and returns where in the run it is. The
  /// run is ended by a timer, the same way the framework's own double-tap
  /// recogniser does it.
  int _countClick(PointerDownEvent event) {
    final lastPos = _lastClickPos;
    final near = lastPos != null &&
        (event.localPosition - lastPos).distance <= kDoubleTapSlop;
    _clicks = _clicks > 0 && near ? _clicks + 1 : 1;
    _lastClickPos = event.localPosition;
    _clickRun?.cancel();
    _clickRun = Timer(kDoubleTapTimeout, () => _clicks = 0);
    return _clicks;
  }

  void _dragTo(Offset at) {
    final box = _editingBox;
    if (!_editingNow || box == null) return;
    final text = _controller.text;
    final hit = _offsetAt(box, at);
    final unit = _dragUnit;
    if (unit != null && !unit.isCollapsed) {
      if (unit.end - unit.start == text.length) return;
      final word = wordAround(text, hit);
      _controller.selection = hit < unit.start
          ? TextSelection(baseOffset: unit.end, extentOffset: word.start)
          : TextSelection(
              baseOffset: unit.start,
              extentOffset: word.end > unit.end ? word.end : unit.end,
            );
      return;
    }
    _controller.selection =
        TextSelection(baseOffset: _dragBase, extentOffset: hit);
  }

  void _onTapUp(TapUpDetails details) {
    // A click on the words was handled as it went down.
    if (_pressOnText) return;
    final at = details.localPosition;
    final under = _tapClicks > 0 ? _textLayerAt(at) : null;
    if (under != null) return _open(under, at, _tapClicks);
    _create(at);
  }

  /// Give the hidden field the keyboard now. It is always built while the tool
  /// is in hand, so the request lands this frame.
  ///
  /// And once more after the frame, in case something else answering the same
  /// press (a panel claiming the click, say) moved focus after this did.
  void _takeKeyboard() {
    _focus.canRequestFocus = true;
    if (!_focus.hasFocus) _focus.requestFocus();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _editingNow && !_focus.hasFocus) _focus.requestFocus();
    });
  }

  /// The topmost text layer whose box contains [at], or null.
  ///
  /// Which layers are text comes off the read model, so a click costs
  /// no bridge calls however deep the stack — it used to ask `getText()` of
  /// every layer under the pointer. The one read the edit needs is asked of
  /// the layer chosen, in [_begin].
  ///
  /// Only a layer on screen at the playhead counts. One before its in point or
  /// past its out has no words in the picture to click, and opening it took
  /// the click a new layer should have had.
  ({LayerBox box, LayerReference layer, ViewerArtwork? artwork})? _textLayerAt(Offset at) {
    final frame = widget.uiState.playheadFrame.value;
    final textIds = {
      for (final entry in widget.uiState.model.heldLayers)
        if (entry.info.kind == BridgeLayerKind.text &&
            frame >= entry.info.inFrame &&
            frame < entry.info.outFrame)
          entry.layer.internallayerId,
    };
    final artwork = widget.artwork;
    for (final box in [if (artwork?.scope.isText == true) artwork!.box, ...widget.boxes]) {
      final scope = box.id == artwork?.box.id ? artwork!.scope : null;
      if ((scope == null && !textIds.contains(box.id)) || !box.contains(at)) continue;
      try {
        final document = box.layer.getText();
        if (document == null) continue;
        if (document.path == null &&
            widget.tool != ToolMode.typeVertical &&
            document.number == null) {
          final text = document.keys == null && document.expression == null
              ? document.text
              : box.layer.textAt(frame: scope?.sourceFrame(frame) ?? frame);
          final block = measuredText(document, text: text);
          final point = box.map.layerOf(at);
          if (!block.lines.any((line) =>
              line.carets.length > 1 &&
              point.dy >= line.baseline - block.ascent &&
              point.dy <= line.baseline + block.descent &&
              line.carets.any((x) => x <= point.dx) &&
              line.carets.any((x) => x >= point.dx))) {
            continue;
          }
        }
        return (box: box, layer: box.layer, artwork: scope);
      } catch (_) {}
    }
    return null;
  }

  /// Make a text layer where the pointer is, and start typing into it.
  ///
  /// [box] is a box dragged out with its top left at [at]. The text then wraps
  /// to it, and starts inside its top corner (the right one for vertical type)
  /// rather than standing on the point.
  void _create(Offset at, {Rect? box}) {
    final ui = widget.uiState;
    final selected = viewerEditsClips(ui) && widget.artwork == null
        ? selectedViewerClip(ui)
        : null;
    if (selected != null) {
      try {
        final content = widget.comp.artworkLayer(
            layer: selected.layer.internallayerId, clip: selected.clip);
        if (content?.getText() != null) {
          setPanelVisible(ui.split, Panel.text, true);
          ui.frontPanel(Panel.text);
          ui.workspace.touch();
          return;
        }
      } catch (_) {}
    }
    final options = widget.uiState.tools;
    final space =
        ShapeSpace.ofComp(fitted: widget.fitted, compSize: widget.compSize);
    var (cx, cy) = space.ofScreen(at);
    final vertical = widget.tool == ToolMode.typeVertical;
    var paragraph = options.paragraphStyle.copyWith(
        orientation: vertical
            ? BridgeTextOrientation.vertical
            : BridgeTextOrientation.horizontal);
    if (box != null && space.screenScale > 0) {
      paragraph = vertical
          ? paragraph.copyWith(boxHeight: box.height / space.screenScale)
          : paragraph.copyWith(boxWidth: box.width / space.screenScale);
      // The engine stands the new layer's first baseline on the point it is
      // given, so the point is moved from the box's corner to that baseline.
      final block = measuredText(
          BridgeTextDocument(
            text: '',
            size: options.textSize,
            fill: options.fillRgba,
            pathOffset: const BridgeScalar.static_(0),
            animators: const [],
            style: options.textStyle,
            paragraph: paragraph,
          ),
          text: '');
      final along = block.lines.first.carets.first - block.left;
      if (vertical) {
        (cx, cy) = space.ofScreen(box.topRight);
        cx -= block.ascent;
        cy += along;
      } else {
        cx += along;
        cy += block.ascent;
      }
    }
    final document = BridgeTextDocument(
      text: '',
      size: options.textSize,
      fill: options.fillRgba,
      pathOffset: const BridgeScalar.static_(0),
      animators: const [],
      style: options.textStyle,
      paragraph: paragraph,
    );
    final span = viewerArtworkSpan(widget.uiState);
    if (span != null) {
      setState(() {
        _pending = (host: widget.comp, span: span, document: document, x: cx, y: cy,
            width: box == null ? null : paragraph.boxWidth);
        _controller.clear();
      });
      _takeKeyboard();
      return;
    }
    try {
      // One op, so one undo step, and undoing it takes the layer away.
      // This used to be three — a layer saying "Text" in the middle of the
      // composition, then an empty line written into it, then a move to the
      // click — so `Ctrl+Z` walked back through two states nobody had ever
      // seen before the layer finally went.
      //
      // The anchor the engine gives it sits on the left end of the baseline, so
      // what is typed runs to the right of the pointer and sits on it rather
      // than straddling it; it is recentred on the finished line when the edit
      // ends.
      final layer = widget.comp.createArtwork(
        artwork: BridgeArtwork.text(document: document, x: cx, y: cy),
      ).content;
      widget.uiState.setSelection([layer]);
      _begin(layer, created: true);
      widget.onChanged();
    } catch (_) {
      widget.state.postNotice(l10n.couldNotAddTextLayer, error: true);
    }
  }

  void _begin(
    LayerReference layer, {
    required bool created,
    LayerBox? box,
    Offset? at,
    ViewerArtwork? artwork,
  }) {
    final document = () {
      try {
        return layer.getText();
      } catch (_) {
        return null;
      }
    }();
    if (document == null) return;
    if (document.number != null) {
      widget.uiState.setSelection([layer]);
      return;
    }
    // Keyed words are typed at the playhead: the edit opens on the word shown
    // there, and the preview and the write treat it as the layer's own words.
    final keyed = document.keys != null;
    final frame = widget.uiState.playheadFrame.value;
    final text = keyed
        ? layer.textAt(frame: artwork?.sourceFrame(frame) ?? frame)
        : document.text;
    final caret = box != null && at != null
        ? utf16OffsetOf(
            text,
            caretNearest(
                lyingText(
                    measuredText(keyed
                        ? document.copyWith(text: text, clearKeys: true)
                        : document),
                    isVerticalText(document)),
                toLying(box.map.layerOf(at), isVerticalText(document))),
          )
        : text.length;
    setState(() {
      _editing = layer;
      _editingArtwork = artwork;
      _created = created;
      _held = keyed ? document.copyWith(text: text, clearKeys: true) : document;
      _typed = text;
      _controller.value = TextEditingValue(
        text: text,
        selection: TextSelection.collapsed(offset: caret),
      );
    });
    widget.state.heldTyping.add(_finish);
    _takeKeyboard();
    _publishLive(layer);
  }

  /// Tell the Viewer's boxes what is being typed, and stop telling it when the
  /// edit ends — the document is the only truth from then on.
  void _publishLive(LayerReference layer) {
    final document = _document;
    if (document == null) return;
    final typed = document.copyWith(text: _controller.text, clearKeys: true);
    widget.uiState.liveText.value = {layer.internallayerId: typed};
    // Centred or right-aligned point text grows from that side, so the
    // preview moves its anchor, and the box and caret move with it. Keyed
    // words keep the side of the words typed before the stopwatch went on.
    final shift = typedAnchorShift(document, typed);
    BridgeTransform? tf;
    if (shift != Offset.zero) {
      try {
        tf = layer.getTransform();
      } catch (_) {
      }
    }
    final x = tf == null ? null : _shifted(tf.anchorX, shift.dx);
    final y = tf == null ? null : _shifted(tf.anchorY, shift.dy);
    if (tf != null && x != null && y != null) {
      final moved = writeScalar(tf, BridgeTransformProp.anchorX, x);
      widget.uiState.liveTransforms.value = {
        layer.internallayerId:
            writeScalar(moved, BridgeTransformProp.anchorY, y),
      };
      _movedLive = true;
    } else {
      _clearMoved();
    }
  }

  void _clearLive() {
    if (widget.uiState.liveText.value.isNotEmpty) {
      widget.uiState.liveText.value = const {};
    }
    _clearMoved();
  }

  void _clearMoved() {
    if (!_movedLive) return;
    _movedLive = false;
    widget.uiState.liveTransforms.value = const {};
  }

  /// Every keystroke: the picture keeps up through the preview path, and the
  /// caret moves. The document is not touched.
  void _onTyped() {
    if (!_editingNow) return;
    setState(() {});
    if (_pending != null) return;
    // The controller speaks for a moved caret or a dragged selection as well
    // as for a letter typed; only a change to the words re-renders them.
    if (_controller.text == _typed) return;
    _typed = _controller.text;
    final layer = _editing!;
    // What the box round the words should be measured from while they are
    // being typed. The document still holds the old line — it is
    // written once, when the edit ends — so a box measured from the document
    // does not grow as the words do.
    _publishLive(layer);
    _throttle.request(() {
      try {
        final document = _typedDocument(_controller.text);
        if (document == null) return;
        widget.comp.renderFrameWithTextPreview(
          occurrence: _editingArtwork?.editTarget.occurrence,
          frame: widget.uiState.playheadFrame.value,
          scale: widget.uiState.viewerScale,
          layer: layer,
          document: document,
        );
      } catch (_) {
        // A preview is a courtesy; the typing carries on without it.
      }
    });
  }

  void _finish() {
    if (_pending case final pending?) {
      final text = _controller.text;
      setState(() => _pending = null);
      _controller.clear();
      _focus.unfocus();
      _focus.canRequestFocus = false;
      if (text.isEmpty) return;
      try {
        final made = pending.host.createArtwork(
          artwork: BridgeArtwork.text(document: pending.document.copyWith(text: text),
              x: pending.x, y: pending.y),
          span: pending.span,
        );
        widget.onChanged();
        if (widget.uiState.selectedComp == pending.host) {
          selectArtwork(widget.uiState, made);
        }
      } catch (_) {
        widget.state.postNotice(l10n.couldNotAddTextLayer, error: true);
      }
      return;
    }
    final layer = _editing;
    if (layer == null) return;
    final artwork = _editingArtwork;
    final text = _controller.text;
    // Read before the edit is closed, since it is the open edit's document.
    final document = _typedDocument(text);
    final unchanged = !_created && text == _held?.text;
    _clearLive();
    setState(() {
      _editing = null;
      _editingArtwork = null;
      _held = null;
      _typed = '';
      _controller.clear();
    });
    _focus.unfocus();
    // Unable to take the keyboard again until the next edit opens, so nothing
    // can hand it back to a field with no edit under way.
    _focus.canRequestFocus = false;

    try {
      if (text.isEmpty && artwork == null) {
        // An empty line renders nothing, so a layer left empty by a stray click
        // would be an invisible row in the Timeline. One this tool made goes
        // away again; one the user already had keeps whatever it had.
        if (_created) {
          layer.delete();
          widget.onChanged();
        }
        return;
      }
      if (document != null && !unchanged) _write(layer, document, artwork);
      widget.onChanged();
    } catch (_) {
    } finally {
      _throttle.cancel();
    }
  }

  /// Write what was typed, as **one** undo step.
  ///
  /// For a layer this tool made that means the document and the recentred
  /// anchor together: they are one action to the user — "I typed a line" — and
  /// committing them separately made the first `Ctrl+Z` undo a pivot the user
  /// had never moved, leaving the words exactly where they were and the undo
  /// looking broken.
  ///
  /// A layer still wearing the name it was made with takes the first line as
  /// its name in the same step, so a comp of titles doesn't read Text, Text.
  void _write(LayerReference original, BridgeTextDocument document,
      ViewerArtwork? artwork) {
    final words = document.text.trim().split(RegExp(r'[\r\n]')).first.trim();
    void write(LayerReference layer) {
      if (!_created && layer.getText()?.keys != null) {
        // A key at the playhead, so the other keys keep their words.
        final frame = widget.uiState.playheadFrame.value;
        layer.setTextKeyAt(frame: artwork?.sourceFrame(frame) ?? frame,
            text: document.text);
      } else if (!_created) {
        layer.setText(document: document);
      } else {
        final placed = _recentredAnchor(layer, document);
        layer.setTextPlaced(
          document: document,
          anchorX: placed.anchor.dx,
          anchorY: placed.anchor.dy,
          positionX: placed.position.dx,
          positionY: placed.position.dy,
        );
      }
      if (words.isNotEmpty && layer.getName() == 'Text') {
        layer.rename(name: words);
      }
    }
    if (artwork == null) {
      asOneUndoStep(widget.state.project, () => write(original));
    } else if (widget.uiState.selectedComp == artwork.host &&
        selectedViewerClip(widget.uiState) == artwork.target) {
      artwork.editTarget.edit(write);
    }
  }

  /// The open edit's document saying [text]. Everything else is carried
  /// along, since the document is written whole: typing into a line that runs
  /// round a curve must not straighten it, or throw away its animators or its
  /// style. An expression is the one thing typing replaces, as it always has.
  BridgeTextDocument? _typedDocument(String text) =>
      _document?.copyWith(text: text, expression: '', clearKeys: true);

  /// Where a new layer's anchor and position want to be once the line is known:
  /// the pivot in the middle of the text, **without the line moving** — the
  /// pivot slides and Position compensates, the same pan-behind sum the Anchor
  /// point tool commits.
  ({Offset anchor, Offset position}) _recentredAnchor(
      LayerReference layer, BridgeTextDocument document) {
    final transform = layer.getTransform();
    final written = layer.getText();
    final old = Offset(
          staticValueOf(transform.anchorX) ?? 0,
          staticValueOf(transform.anchorY) ?? 0,
        ) +
        (written == null ? Offset.zero : typedAnchorShift(written, document));
    final here = Offset(
      staticValueOf(transform.positionX) ?? 0,
      staticValueOf(transform.positionY) ?? 0,
    );
    final wanted = textAnchor(document);
    return (
      anchor: wanted,
      position: panBehindPosition(
        oldAnchor: old,
        newAnchor: wanted,
        position: here,
        scaleXPercent: staticValueOf(transform.scaleX) ?? 100,
        scaleYPercent: staticValueOf(transform.scaleY) ?? 100,
        rotationDegrees: staticValueOf(transform.rotation) ?? 0,
      ),
    );
  }
}

/// [scalar] moved by [by], every key of a keyed one, as the engine moves the
/// anchor when the words are written. Null for one an expression drives.
BridgeScalar? _shifted(BridgeScalar scalar, double by) => switch (scalar) {
      BridgeScalar_Static(:final field0) => BridgeScalar.static_(field0 + by),
      BridgeScalar_Keyframed(:final field0) => BridgeScalar.keyframed([
          for (final k in field0)
            BridgeKeyframe(
                time: k.time,
                value: k.value + by,
                interpIn: k.interpIn,
                interpOut: k.interpOut),
        ]),
      _ => null,
    };

/// A transform channel's plain value, or null when it is keyframed and so has
/// no one value to read.
double? staticValueOf(BridgeScalar scalar) =>
    scalar is BridgeScalar_Static ? scalar.field0 : null;

/// The caret, or the selection, and nothing else: the text belongs to the
/// picture.
///
/// Both are drawn in the layer's own pixels and carried to the screen by its
/// map, so they turn and scale with the layer exactly as its words do.
class _SelectionPainter extends CustomPainter {
  /// The layer's map, or null when there is nothing to draw: no edit open, or
  /// a layer the Viewer has not boxed yet.
  final ViewerLayerMap? map;
  final BridgeTextBlock? block;
  final bool vertical;

  /// The selection, in characters: equal for a caret.
  final int start;
  final int end;
  final Color accent;

  const _SelectionPainter({
    required this.map,
    required this.block,
    required this.vertical,
    required this.start,
    required this.end,
    required this.accent,
  });

  @override
  void paint(Canvas canvas, Size canvasSize) {
    final map = this.map;
    final block = this.block;
    if (map == null || block == null) return;
    Offset at(double x, double y) {
      final p = fromLying(Offset(x, y), vertical);
      return map.toScreen(p.dx, p.dy);
    }

    if (start == end) {
      final place = caretPlace(block, end);
      final baseline = block.lines[place.line].baseline;
      canvas.drawLine(
        at(place.x, baseline - block.ascent),
        at(place.x, baseline + block.descent),
        Paint()
          ..color = accent
          ..strokeWidth = 1.5,
      );
      return;
    }
    final paint = Paint()..color = accent.withValues(alpha: 0.35);
    for (final line in block.lines) {
      final last = line.start + line.carets.length - 1;
      if (end < line.start || start > last) continue;
      final x0 = line.carets[(start - line.start).clamp(0, last - line.start)];
      final x1 = line.carets[(end - line.start).clamp(0, last - line.start)];
      if (x0 == x1) continue;
      final top = line.baseline - block.ascent;
      final bottom = line.baseline + block.descent;
      canvas.drawPath(
        Path()
          ..addPolygon([
            at(x0, top),
            at(x1, top),
            at(x1, bottom),
            at(x0, bottom),
          ], true),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_SelectionPainter old) =>
      old.map != map ||
      old.block != block ||
      old.vertical != vertical ||
      old.start != start ||
      old.end != end ||
      old.accent != accent;
}
