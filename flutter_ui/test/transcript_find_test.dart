import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/transcript_find.dart';
import 'package:lumit_flutter/panels/transcript_text.dart';
import 'package:lumit_flutter/state/settings.dart';

TranscriptModel _said(List<(String, int?, int)> words,
        {List<String> speakers = const [], String? item, List<int>? starts}) =>
    TranscriptModel(
      tokens: [
        for (final (i, (text, speaker, index)) in words.indexed)
          TranscriptToken(silenceMs: 0,
            kind: TranscriptKind.word,
            text: text,
            startFrame: starts?[i] ?? i * 10,
            endFrame: starts == null ? i * 10 + 10 : starts[i + 1],
            heardStartFrame: i * 10,
            heardEndFrame: i * 10 + 10,
            item: item == null ? null : 0,
            itemId: item,
            index: item == null ? null : index,
            speaker: speaker,
          ),
      ],
      speakers: [for (final s in speakers) TranscriptSpeaker(id: s, name: s)],
      fpsNum: 30,
      fpsDen: 1,
    );

void main() {
  final settings = InterfaceSettings();

  test('a speaker with nothing left leaves the list empty', () {
    final find = TranscriptFind()..speaker = 'ann';
    find.show(TranscriptFindMode.speakers);
    find.refresh(
        _said([('Yes', 0, 0), ('No', 1, 1)], speakers: ['ann', 'bo']),
        settings);
    expect(find.results, [(0, 1)]);
    find.refresh(_said([('No', 0, 1)], speakers: ['bo']), settings);
    expect(find.results, isEmpty);
  });

  test('Replace moves on to the next match', () {
    final find = TranscriptFind()..query.text = 'York';
    find.show(TranscriptFindMode.search);
    final before = _said([('York', null, 0), ('and', null, 1), ('York', null, 2)]);
    find.refresh(before, settings);
    find.step(before, 1);
    find.passCurrent(before);
    find.refresh(
        _said([
          ('New', null, 0),
          ('York', null, 1),
          ('and', null, 2),
          ('York', null, 3)
        ], starts: [0, 5, 10, 20, 30]),
        settings);
    expect(find.currentRange, (3, 4));
  });

  test('a clip used twice keeps the result in hand', () {
    final find = TranscriptFind()..query.text = 'um';
    find.show(TranscriptFindMode.search);
    final page = _said([('um', null, 4), ('um', null, 4)], item: 'clip');
    find.refresh(page, settings);
    find.step(page, -1);
    expect(find.current, 1);
    find.refresh(page, settings);
    expect(find.current, 1);
  });

  test('a selection of nothing is empty', () {
    expect(TranscriptSelection.of(3, 3).isEmpty, isTrue);
  });

  test('a phrase is found across a mark that stands on its own', () {
    final page = TranscriptModel(
      tokens: [
        for (final (i, text) in ['We', 'love', 'rock', '&', 'roll', '—', 'yes']
            .indexed)
          TranscriptToken(silenceMs: 0,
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
