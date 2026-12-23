import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/transcript_text.dart';

void main() {
  test('a phrase is found across a mark that stands on its own', () {
    final page = TranscriptModel(
      tokens: [
        for (final (i, text) in ['We', 'love', 'rock', '&', 'roll', '—', 'yes']
            .indexed)
          TranscriptToken(
            kind: TranscriptKind.word,
            text: text,
            startFrame: i,
            endFrame: i + 1,
            heardStartFrame: i,
            heardEndFrame: i + 1,
          ),
      ],
      speakers: const [],
      fpsNum: 30,
      fpsDen: 1,
    );
    expect(page.find('rock & roll', whole: true), [(2, 5)]);
    expect(page.find('roll yes'), [(4, 7)]);
    expect(page.find('yes'), [(6, 7)]);
  });
}
