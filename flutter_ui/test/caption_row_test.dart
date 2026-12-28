import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/caption_layers.dart';
import 'package:lumit_flutter/panels/captions_rows_frb.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/caption_tracks.dart';

void main() {
  BridgeCue cue(String shown, List<String> words,
          {String? label, int index = 0, int start = 0}) =>
      BridgeCue(protected: false, canGroupNext: false,
        index: index,
        start: BridgeRational(num: start, den: 1),
        end: BridgeRational(num: start + 1, den: 1),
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
      );
  CaptionRow row(String shown, List<String> words, {String? label}) =>
      CaptionRow.of(cue(shown, words, label: label), (25, 1));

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

  test('a caption is followed by its words and time, never to its twin', () {
    CaptionTrack track(List<(String, int)> said) => CaptionTrack.of(
        BridgeCaptions(
          language: 'en',
          limits: const BridgeCaptionLimits(
            charsPerLine: 42,
            lines: 2,
            words: 0,
            minDurationMs: 0,
            maxDurationMs: 0,
            gapFrames: 0,
            fillGapsUpToMs: 0,
            readingSpeed: 0,
            splitOnSpeaker: false,
            splitPunctuation: 0,
            removePunctuation: 0,
            pauseMs: 0,
            balanceLines: false,
            speakerLabels: BridgeSpeakerLabels.off,
          ),
          speakers: const [],
          cues: [
            for (final (i, (text, start)) in said.indexed)
              cue(text, [text], index: i, start: start),
          ],
        ),
        25,
        null);
    final before = track([('Hello', 1), ('Yeah', 3), ('So', 5), ('Yeah', 7)]);
    List<int?> now(List<(String, int)> said) =>
        [for (var i = 0; i < 4; i++) track(said).follow(before, i)];
    expect(now([('Hello', 1), ('So', 5), ('Yeah', 7)]), [0, null, 1, 2]);
    expect(now([('Hello', 1), ('So', 5), ('Yeah', 7), ('New', 9)]),
        [0, null, 1, 2]);
    expect(now([('Hello', 2), ('Yeah', 4), ('So', 6), ('Yeah', 8)]),
        [0, 1, 2, 3]);
    expect(now([('New', 0), ('Hello', 2), ('Yeah', 3), ('So', 5), ('Yeah', 7)]),
        [1, 2, 3, 4]);
  });
}
