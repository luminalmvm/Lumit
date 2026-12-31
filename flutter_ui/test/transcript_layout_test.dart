import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/transcript_text.dart';

const _word = TextStyle(fontSize: 14, height: TranscriptStyles.lineHeight);

TranscriptModel _page(List<String> paragraphs) {
  final tokens = <TranscriptToken>[];
  for (final paragraph in paragraphs) {
    for (final (i, word) in paragraph.split(' ').indexed) {
      final at = tokens.length * 10;
      tokens.add(TranscriptToken(
        kind: word == '...'
            ? TranscriptKind.pause
            : word.startsWith('-')
                ? TranscriptKind.removed
                : TranscriptKind.word,
        text: word, silenceMs: word == '...' ? 400 : 0,
        startFrame: at,
        endFrame: at + 10,
        heardStartFrame: at,
        heardEndFrame: at + 10,
        paragraph: i == 0,
        filler:
            word == 'um' ? TranscriptFiller.hesitation : TranscriptFiller.none,
      ));
    }
  }
  return TranscriptModel(
      tokens: tokens, speakers: const [], fpsNum: 60, fpsDen: 1);
}

TranscriptLayout _lay(List<String> paragraphs, double width, bool labels,
        [TranscriptLayout? replacing]) =>
    TranscriptLayout.lay(
      model: _page(paragraphs),
      styles: TranscriptStyles(
        word: _word,
        filler: _word.copyWith(decoration: TextDecoration.underline),
        removed: _word.copyWith(decoration: TextDecoration.lineThrough),
        uncertain: _word.copyWith(decoration: TextDecoration.overline),
        pauseLabel: _word.copyWith(fontSize: 9),
        size: 14,
      ),
      width: width,
      pauseLabels: labels,
      headingHeight: 22,
      replacing: replacing,
    );

List<TranscriptParagraph> _paragraphs(TranscriptLayout page) =>
    page.blocks.whereType<TranscriptParagraph>().toList();

List<Object?> _shown(TranscriptLayout page) => [
      for (final p in _paragraphs(page)) ...[
        p.from,
        p.to,
        p.heading,
        p.height,
        p.painter.plainText,
        for (final span in (p.painter.text! as TextSpan).children!) span.style,
        for (var i = p.from; i < p.to; i++) p.rectsOf(i),
      ],
    ];

void main() {
  testWidgets('a page laid out again after an edit is the page laid out new',
      (tester) async {
    const before = [
      'So this is the first take',
      'um it goes on ... for a while',
      'Yes',
      'Yes',
      'and here it ends',
    ];
    const after = [
      'So this is the first take',
      'um it goes ... for a while',
      'Yes',
      'A new line',
      'and -here it ends',
      'So this is the first take',
    ];
    var page = _lay(before, 300, false);
    for (final (text, width, labels, kept) in [
      (after, 300.0, false, 2),
      (after, 300.0, true, 0),
      (after, 120.0, true, 0),
      (before, 120.0, true, 2),
      (before, 120.0, true, 5),
    ]) {
      final had = [for (final p in _paragraphs(page)) p.painter];
      page = _lay(text, width, labels, page);
      final has = [for (final p in _paragraphs(page)) p.painter];
      final fresh = _lay(text, width, labels);
      expect(_shown(page), _shown(fresh));
      expect(had.where(has.contains), hasLength(kept));
      expect(had.where((p) => p.debugDisposed), hasLength(had.length - kept));
      fresh.dispose();
    }
    page.dispose();
  });
}
