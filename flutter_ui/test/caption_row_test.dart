import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/caption_layers.dart';
import 'package:lumit_flutter/panels/captions_rows_frb.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

void main() {
  CaptionRow row(String shown, List<String> words, {String? label}) =>
      CaptionRow.of(
          BridgeCue(protected: false, canGroupNext: false,
            index: 0,
            start: const BridgeRational(num: 0, den: 1),
            end: const BridgeRational(num: 1, den: 1),
            text: shown,
            words: [
              for (final word in words)
                BridgeCueWord(needsReview: false, text: word, emphasis: false),
            ],
            breaks: Uint32List(0),
            label: label,
            readingSpeed: 1,
            offsetX: 0,
            offsetY: 0,
          ),
          (25, 1));

  test('a caption reads with spaces only where its script has them', () {
    expect(row('今日は、晴れ。', ['今', '日', 'は、', '晴れ。']).text, '今日は、晴れ。');
    expect(
        row('So: So it is', ['So', 'it', 'is'], label: 'So:').text, 'So it is');
  });

  test('a caption is on the first frame that shows it', () {
    int frame(int num, int den) =>
        captionFrame(BridgeRational(num: num, den: den), (30, 1));
    expect(frame(1234, 1000), 38);
    expect(frame(1, 6), 5);
    expect(frame(117599997, 705600000), 5);
  });
}
