// The Captions panel's rows: one caption each, its times, its words as they
// read and how fast they ask to be read.
//
// Every row's height is known before it is drawn (its words laid out at the
// panel's width, and whether the times sit side by side or one over the
// other), so the list can be a lazy one and still be scrolled straight to any
// caption of thousands.

import 'word_search.dart';

import 'package:flutter/foundation.dart' show ValueListenable;

import 'package:flutter/rendering.dart' show RenderParagraph;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';

import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'caption_layers.dart';

typedef CaptionCursor = ({int? cue, int? spoken, int? word});

class CaptionRow {
  final BridgeCue cue;
  final CaptionSpan shown;
  final int start;
  final int end;
  final List<List<(int, BridgeCueWord)>> lines;

  /// Its words as typed: lines on lines of their own, no speaker label.
  final String text;

  final List<bool> spaced;

  CaptionRow._(this.cue, this.shown, this.start, this.end, this.lines,
      this.spaced, this.text);

  factory CaptionRow.of(BridgeCue cue, (int, int) fps, [CaptionSpan? span]) {
    final lines = <List<(int, BridgeCueWord)>>[];
    if (cue.words.isEmpty) {
      for (final line in cue.text.split('\n')) {
        lines.add([(-1, BridgeCueWord(text: line, emphasis: false, needsReview: false))]);
      }
    } else {
      final breaks = cue.breaks.toSet();
      for (var i = 0; i < cue.words.length; i++) {
        if (i == 0 || breaks.contains(i)) lines.add([]);
        if (cue.words[i].text.isNotEmpty) lines.last.add((i, cue.words[i]));
      }
      lines.removeWhere((line) => line.isEmpty);
    }
    final spaced = <bool>[];
    final typed = StringBuffer();
    final label = cue.label ?? '';
    var at = label.isEmpty ? 0 : label.length + 1;
    for (final (l, line) in lines.indexed) {
      if (l > 0) typed.write('\n');
      for (final (w, (_, word)) in line.indexed) {
        final from = cue.text.indexOf(word.text, at);
        final gap = w > 0 && (from < 0 || from > at);
        if (from >= 0) at = from + word.text.length;
        spaced.add(gap);
        if (gap) typed.write(' ');
        typed.write(word.text);
      }
    }
    return CaptionRow._(
        cue,
        span ?? captionSpans(cue, fps, null).first,
        captionFrame(cue.start!, fps),
        captionFrame(cue.end!, fps),
        lines,
        spaced,
        typed.toString());
  }

  int get index => cue.index;
}

const double captionArrowWidth = 20;
const double captionLineHeight = 15;
const double _pad = 5;
const double _splitWidth = 12;

/// Every row's height, from its words laid out at the width they have, so
/// the list knows where each row is before it is drawn. Kept per caption
/// until its words change, and all of it until the width, face or text size
/// does.
class CaptionRowHeights {
  Expando<double> _known = Expando<double>();
  double _width = -1;
  TextStyle? _style;
  TextScaler _scaler = TextScaler.noScaling;

  bool lay(double width, TextStyle style, TextScaler scaler) {
    if (width == _width && style == _style && scaler == _scaler) return false;
    _known = Expando<double>();
    _width = width;
    _style = style;
    _scaler = scaler;
    return true;
  }

  double estimate({required bool wide}) =>
      captionLineHeight * (wide ? 1 : 2) + _pad * 2;

  /// How tall [row] is: all of its words, or its two times when they are
  /// stacked, whichever is more. One being typed into gets room for three
  /// lines.
  double of(CaptionRow row,
      {required bool wide, bool typing = false, bool timing = false}) {
    final style = _style;
    var words = captionLineHeight;
    if (style != null && _width > 0) {
      final known = _known[row];
      if (known != null) {
        words = known;
      } else {
        final boundaries = row.lines.fold<int>(0, (n, line) => n + line.length) - 1;
        final painter = TextPainter(
          text: captionRowSpan(row, style, label: style, accent: style,
              after: const SizedBox.shrink()),
          textDirection: TextDirection.ltr,
          textScaler: _scaler,
        )..setPlaceholderDimensions([
          for (var i = 0; i < boundaries; i++)
            const PlaceholderDimensions(
              size: Size(_splitWidth, captionLineHeight),
              alignment: PlaceholderAlignment.middle,
            ),
          const PlaceholderDimensions(
            size: Size(captionArrowWidth, captionLineHeight),
            alignment: PlaceholderAlignment.middle,
          )
        ])..layout(maxWidth: _width);
        words = painter.height.ceilToDouble();
        painter.dispose();
        _known[row] = words;
      }
    }
    final minimum = typing ? 3 * captionLineHeight : wide ? 0.0 : 2 * captionLineHeight;
    final least = words < minimum ? minimum : words;
    return least + _pad * 2 + (typing || timing ? 6 : 0);
  }
}

TextSpan captionRowSpan(CaptionRow row, TextStyle style,
    {required TextStyle label,
    required TextStyle accent,
    List<int> found = const [],
    int findLength = 0,
    Color? wash,
    Widget Function(int)? divider,
    required Widget after}) {
  final spans = <InlineSpan>[
    if (row.cue.label?.isNotEmpty ?? false)
      TextSpan(text: '${row.cue.label} ', style: label),
  ];
  var offset = 0;
  var place = 0;
  for (var i = 0; i < row.lines.length; i++) {
    for (var w = 0; w < row.lines[i].length; w++, place++) {
      final (index, word) = row.lines[i][w];
      if (w > 0 || i > 0) {
        spans.add(WidgetSpan(
          alignment: PlaceholderAlignment.middle,
          child: SizedBox(
            width: _splitWidth,
            height: captionLineHeight,
            child: divider?.call(index),
          ),
        ));
        if (w == 0) spans.add(TextSpan(text: '\n', style: style));
        if (w == 0 || row.spaced[place]) offset++;
      }
      final base = word.emphasis ? accent : style;
      if (found.isEmpty) {
        spans.add(TextSpan(text: word.text, style: base));
        offset += word.text.length;
        continue;
      }
      var run = StringBuffer();
      bool? washed;
      void flush() {
        if (run.isEmpty) return;
        spans.add(TextSpan(
            text: run.toString(),
            style:
                washed == true ? base.copyWith(backgroundColor: wash) : base));
        run = StringBuffer();
      }

      for (var c = 0; c < word.text.length; c++) {
        final at = offset + c;
        final hit = found.any((f) => at >= f && at < f + findLength);
        if (washed != null && hit != washed) flush();
        washed = hit;
        run.write(word.text[c]);
      }
      flush();
      offset += word.text.length;
    }
  }
  spans.add(TextSpan(text: '\u2060', style: style));
  spans.add(WidgetSpan(alignment: PlaceholderAlignment.middle, child: after));
  return TextSpan(children: spans);
}

/// Which of [row]'s words is drawn under [global] in [paragraph], by its place
/// in the caption's words, or null off the words.
int? captionWordAt(RenderParagraph paragraph, CaptionRow row, Offset global) {
  if (row.cue.words.isEmpty || !paragraph.hasSize) return null;
  final local = paragraph.globalToLocal(global);
  for (final (index, range) in _wordRanges(row)) {
    if (paragraph.getBoxesForSelection(range).any((b) => b.toRect().inflate(1).contains(local))) {
      return index;
    }
  }
  return null;
}

Iterable<(int, TextSelection)> _wordRanges(CaptionRow row) sync* {
  final label = row.cue.label;
  var at = label?.isNotEmpty ?? false ? label!.length + 1 : 0;
  for (final (i, line) in row.lines.indexed) {
    if (i > 0) at++;
    for (final (index, word) in line) {
      yield (index, TextSelection(baseOffset: at, extentOffset: at + word.text.length));
      at += word.text.length + 1; // the space, or the line's end
    }
  }
}

class _SpokenWord extends CustomPainter {
  _SpokenWord(this.words, this.row, this.mark, this.color) : super(repaint: mark);

  final GlobalKey words;
  final CaptionRow row;
  final ValueListenable<(bool, int?)> mark;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final spoken = mark.value.$2;
    if (spoken == null) return;
    final text = words.currentContext?.findRenderObject();
    if (text is! RenderParagraph || !text.hasSize) return;
    for (final (index, range) in _wordRanges(row)) {
      if (index != spoken) continue;
      final paint = Paint()..color = color;
      for (final box in text.getBoxesForSelection(range)) {
        canvas.drawRect(box.toRect(), paint);
      }
      break;
    }
  }

  @override
  bool shouldRepaint(_SpokenWord old) =>
      old.row != row || old.mark != mark || old.color != color;
}

TextStyle captionTimeStyle(LumitTheme t) =>
    t.mono.copyWith(fontSize: 10, color: t.textMuted, height: 1.5);

List<int> captionMatches(
  String text,
  String find, {
  required bool matchCase,
  required bool wholeWord,
}) =>
    wordMatches(text, find, matchCase: matchCase, wholeWord: wholeWord);

class CaptionRowView extends StatefulWidget {
  final CaptionRow row;
  final (int, int) fps;
  final int startFrame;
  final bool wide;
  final double timeWidth;
  final bool selected;
  final ValueListenable<CaptionCursor> cursor;

  /// Above this reading speed the figure turns amber. Nought: never.
  final int readingSpeed;
  final String find;
  final int? activeHit;
  final bool matchCase;
  final bool wholeWord;

  final Widget? typing;
  final Widget? timing;

  final bool timingEnd;
  final void Function(Offset at, int? word, bool? end) onPress;

  final VoidCallback? onPrevious;
  final VoidCallback? onNext;
  final ValueChanged<int>? onSplit;
  final void Function(Offset at, int? word) onMenu;

  const CaptionRowView({
    super.key,
    required this.row,
    required this.fps,
    required this.startFrame,
    required this.wide,
    required this.timeWidth,
    required this.selected,
    required this.cursor,
    required this.readingSpeed,
    required this.find,
    this.activeHit,
    required this.matchCase,
    required this.wholeWord,
    required this.onPress,
    required this.onMenu,
    required this.onSplit,
    this.onPrevious,
    this.onNext,
    this.typing,
    this.timing,
    this.timingEnd = false,
  });

  @override
  State<CaptionRowView> createState() => _CaptionRowViewState();
}

class _CaptionRowViewState extends State<CaptionRowView> {
  final GlobalKey _words = GlobalKey();
  late final ValueNotifier<(bool, int?)> _mark;

  (bool, int?) _readMark() {
    final cursor = widget.cursor.value;
    final id = widget.row.index;
    return (cursor.cue == id, cursor.spoken == id ? cursor.word : null);
  }

  void _updateMark() {
    _mark.value = _readMark();
  }

  @override
  void initState() {
    super.initState();
    _mark = ValueNotifier(_readMark());
    widget.cursor.addListener(_updateMark);
  }

  @override
  void didUpdateWidget(CaptionRowView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.cursor != oldWidget.cursor) {
      oldWidget.cursor.removeListener(_updateMark);
      widget.cursor.addListener(_updateMark);
    }
    _updateMark();
  }

  @override
  void dispose() {
    widget.cursor.removeListener(_updateMark);
    _mark.dispose();
    super.dispose();
  }

  Widget _divider(LumitTheme t, int index) {
    final split = widget.onSplit;
    if (split == null || index <= 0) return const SizedBox.shrink();
    return LumitTooltip(
      message: l10n.captionSplitHere,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => split(index),
        child: HoverMark(
          builder: (_, light) => Center(
            child: light == 0
                ? null
                : ToggleGlyph(LumitIcons.razor, size: _splitWidth,
                    colour: t.accent.withValues(alpha: light)),
          ),
        ),
      ),
    );
  }

  Widget _arrow(LumitTheme t, bool previous) {
    final callback = previous ? widget.onPrevious : widget.onNext;
    final enabled = callback != null && widget.typing == null &&
        widget.row.cue.words.isNotEmpty;
    return SizedBox(
      width: captionArrowWidth,
      height: captionLineHeight,
      child: !enabled ? null : LumitTooltip(
        message: previous ? l10n.captionMoveFirstBack : l10n.captionMoveLastForward,
        child: HouseButton(
          small: true,
          frameless: true,
          padding: EdgeInsets.zero,
          onPressed: callback,
          child: Caret(colour: t.textSecondary,
              direction: previous ? AxisDirection.up : AxisDirection.down),
        ),
      ),
    );
  }


  String _time(int frame) => timecodeOfRate(
      frame + widget.startFrame, widget.fps.$1, widget.fps.$2);

  int? _wordAt(Offset global) {
    final paragraph = _words.currentContext?.findRenderObject();
    return paragraph is RenderParagraph
        ? captionWordAt(paragraph, widget.row, global)
        : null;
  }

  @override
  Widget build(BuildContext context) {
    final w = widget;
    final row = w.row;
    final t = ThemeScope.of(context).theme;
    final timeStyle = captionTimeStyle(t);
    Widget time(bool end) {
      if (w.timing != null && w.timingEnd == end) {
        return SizedBox(width: w.timeWidth + 8, child: w.timing);
      }
      return GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTapUp: (event) => w.onPress(event.globalPosition, null, end),
        child: SizedBox(
          width: w.timeWidth + 8,
          height: captionLineHeight,
          child: Text(_time(end ? row.shown.to : row.shown.from),
              key: ValueKey<String>(
                  'caption-${end ? 'out' : 'in'}-${row.index}'),
              maxLines: 1,
              style:
                  end ? timeStyle.copyWith(color: t.textDisabled) : timeStyle),
        ),
      );
    }

    final times = w.wide
        ? Row(mainAxisSize: MainAxisSize.min, children: [
            time(false),
            const SizedBox(width: 6),
            time(true),
          ])
        : Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [time(false), time(true)],
          );

    final fast = w.readingSpeed > 0 && row.cue.readingSpeed > w.readingSpeed;
    final speed = LumitTooltip(
      message: l10n.captionsReadingSpeedTip(row.cue.readingSpeed.round()),
      child: SizedBox(
        width: 22,
        child: Text(
          '${row.cue.readingSpeed.round()}',
          key: ValueKey<String>('caption-cps-${row.index}'),
          textAlign: TextAlign.end,
          maxLines: 1,
          style: timeStyle.copyWith(color: fast ? t.warning : t.textMuted),
        ),
      ),
    );

    return GestureDetector(
      key: ValueKey<String>('caption-row-${row.index}'),
      behavior: HitTestBehavior.opaque,
      onTapUp: (event) => w.onPress(event.globalPosition, _wordAt(event.globalPosition), null),
      onSecondaryTapDown: (d) =>
          w.onMenu(d.globalPosition, _wordAt(d.globalPosition)),
      child: HoverFill(
        selected: w.selected,
        child: SizedBox(
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              ValueListenableBuilder(
                valueListenable: _mark,
                builder: (_, mark, child) => Container(
                  width: 2,
                  margin: const EdgeInsets.symmetric(vertical: 2),
                  color: mark.$1 ? t.textPrimary : null,
                ),
              ),
              const SizedBox(width: 6),
              Padding(
                padding: const EdgeInsets.symmetric(vertical: _pad),
                child: times,
              ),
              const SizedBox(width: 2),
              Padding(padding: const EdgeInsets.only(top: _pad), child: _arrow(t, true)),
              Expanded(
                child: Padding(
                  padding: EdgeInsets.symmetric(
                      vertical: w.typing != null ? _pad - 2 : _pad),
                  child: w.typing ?? _wordTools(context, t),
                ),
              ),
              const SizedBox(width: 8),
              Padding(
                padding: const EdgeInsets.symmetric(vertical: _pad),
                child: speed,
              ),
              const SizedBox(width: 8),
            ],
          ),
        ),
      ),
    );
  }

  /// The words as they read, whole: the row is as tall as they are
  /// ([CaptionRowHeights] measured the same span at the same width).
  Widget _wordTools(BuildContext context, LumitTheme t) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: CustomPaint(
        painter: _SpokenWord(_words, widget.row, _mark, t.accent.withValues(alpha: 0.42)),
        child: _wordsOf(context, t),
      ),
    );
  }

  Widget _wordsOf(BuildContext context, LumitTheme t) {
    final style = captionWordStyle(t);
    return RichText(
      key: _words,
      textScaler: MediaQuery.textScalerOf(context),
      text: captionRowSpan(
        widget.row,
        style,
        label: style.copyWith(color: t.textMuted),
        accent: style.copyWith(color: t.accent),
        found: widget.activeHit != null
            ? [widget.activeHit!]
            : captionMatches(
                widget.row.text,
                widget.find,
                matchCase: widget.matchCase,
                wholeWord: widget.wholeWord,
              ),
        findLength: widget.find.length,
        wash: t.accent.withValues(alpha: 0.28),
        divider: (index) => _divider(t, index),
        after: _arrow(t, false),
      ),
    );
  }
}

TextStyle captionWordStyle(LumitTheme t) =>
    t.body.copyWith(color: t.textPrimary, height: 15 / 11);

/// The field a caption is typed into: Enter keeps it, Shift+Enter starts a
/// new line, Escape puts it back.
class CaptionTypingField extends StatelessWidget {
  final TextEditingController controller;
  final FocusNode focusNode;
  final VoidCallback onCommit;
  final VoidCallback onCancel;
  const CaptionTypingField({
    super.key,
    required this.controller,
    required this.focusNode,
    required this.onCommit,
    required this.onCancel,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: (_, event) {
        if (event is! KeyDownEvent) return KeyEventResult.ignored;
        final enter = event.logicalKey == LogicalKeyboardKey.enter ||
            event.logicalKey == LogicalKeyboardKey.numpadEnter;
        if (enter && !HardwareKeyboard.instance.isShiftPressed) {
          onCommit();
          return KeyEventResult.handled;
        }
        return KeyEventResult.ignored;
      },
      child: HouseTextField(
        key: const ValueKey('caption-typing'),
        controller: controller,
        focusNode: focusNode,
        multiline: true,
        topAlign: true,
        autofocus: true,
        style: captionWordStyle(t),
        width: double.infinity,
        onTapOutside: onCommit,
        onCancelled: onCancel,
      ),
    );
  }
}
