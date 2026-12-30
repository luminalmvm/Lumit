
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/transcript_panel_frb.dart';
import 'package:lumit_flutter/panels/transcript_text.dart';
import 'package:lumit_flutter/src/rust/api/cut/transcript.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';
import 'package:lumit_flutter/state/dock.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Transcript panel (frb)', () {
    testWidgets('Word and pause edits follow the marked frames and undo cleanly',
        (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newComposition(name: 'Talk');
      final footage = project.importFootage(path: _toneWavFile());
      comp.addFootageLayer(footage: footage);
      p.uiState.workspace.interface
        ..transcriptShowPauses = false
        ..transcriptPauseMs = 500
        ..transcriptLongerThanMs = 75
        ..transcriptShortenToMs = 0;
      BridgeRational ms(int n) => BridgeRational(num: n, den: 1000);
      const starts = [0, 60, 130, 315, 460];
      const ends = [60, 130, 235, 400, 500];
      const said = ['one', 'two', 'three', 'four', 'five'];
      footage.setTranscript(
        transcript: BridgeTranscript(
          language: 'en',
          stream: 0,
          model: 'test',
          speakers: const [],
          words: [
            for (final (i, text) in said.indexed)
              BridgeWord(
                text: text,
                start: ms(starts[i]),
                end: ms(ends[i]),
                confidence: 1,
                paragraph: i == 0,
              ),
          ],
        ),
      );
      p.uiState.setSelectedComp(comp);

      await tester.pumpWidget(hostPanel(
        child: const TranscriptPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await settleFrb(tester,
          until: () =>
              find.byKey(const ValueKey('transcript-page')).evaluate().isNotEmpty);

      final read = await tester.runAsync(() => comp.cutTranscript(
          look: const BridgeSpokenLook(pauseMs: 500, showRemoved: false)));
      final words = read!.tokens
          .where((t) => t.kind == BridgeSpokenKind.word)
          .toList();
      expect(words.map((t) => t.text), said);
      final start = words[1].startFrame;
      final taken = words[2].endFrame - start;
      expect(taken, greaterThan(0));

      // A footage layer carries no clips until a cut makes it a Sequence
      // layer, so the length to check against is the layer's own span.
      ({int start, int end}) span() {
        final info = p.uiState.model.layers.single.info;
        return (start: info.inFrame, end: info.outFrame);
      }
      List<(int, int)> clips() => (comp.getLayers().single.getClips()
            ..sort((a, b) => a.startFrame.compareTo(b.startFrame)))
          .map((c) => (c.startFrame, c.endFrame))
          .toList();
      final before = span();
      final length = before.end - before.start;
      expect(before.start, 0);
      expect(length, greaterThan(taken));

      final paragraph = find.byWidgetPredicate(
          (w) => w is CustomPaint && w.painter is TranscriptParagraphPainter);
      TranscriptParagraphPainter paint() =>
          tester.widget<CustomPaint>(paragraph).painter! as TranscriptParagraphPainter;
      await tester.tapAt(tester.getTopLeft(paragraph) +
          paint().paragraph.rectsOf(2).first.center);
      await tester.pump();
      expect(p.uiState.playheadFrame.value, words[2].heardStartFrame);
      expect(paint().marks.current, 2);

      p.uiState.activePane.value = Panel.transcript.pane();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.home);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      expect(p.uiState.activeCutTimeSelection,
          (comp: comp.internalid, start: start, end: start + taken),
          reason: 'the Cut timeline is told the selected words\' stretch');

      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await settleFrb(tester);

      expect(p.uiState.activeCutTimeSelection, isNull);
      expect(clips(), [(0, start), (start, length - taken)]);

      project.undo();
      await settleFrb(tester);
      expect(span(), before);
      final again = await tester.runAsync(() => comp.cutTranscript(
          look: const BridgeSpokenLook(pauseMs: 500, showRemoved: false)));
      expect(
          again!.tokens
              .where((t) => t.kind == BridgeSpokenKind.word)
              .map((t) => t.text),
          said);

      await tester.tap(find.byKey(const ValueKey('transcript-pauses')));
      await settleFrb(tester);
      expect(paint().model.pauses(0), [3]);
      expect(paint().model.pauses(75), [3]);
      expect(paint().model.pauses(80), isEmpty);
      for (final action in ['transcript-delete-all', 'transcript-shorten-all']) {
        await tester.tap(find.byKey(ValueKey(action)));
        await settleFrb(tester);
        expect(clips(), [(0, 15), (15, length - 3)]);
        expect(paint().model.pauses(0), isEmpty);
        project.undo();
        await settleFrb(tester);
        expect(span(), before);
        expect(paint().model.pauses(0), [3]);
      }
    });

    testWidgets('an open correction keeps to its word while others correct',
        (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newComposition(name: 'Talk');
      final footage = project.importFootage(path: _toneWavFile());
      comp.addFootageLayer(footage: footage);
      BridgeRational ms(int n) => BridgeRational(num: n, den: 1000);
      footage.setTranscript(
        transcript: BridgeTranscript(
          language: 'en',
          stream: 0,
          model: 'test',
          speakers: const [],
          words: [
            for (final i in [0, 1, 2, 3])
              BridgeWord(
                text: 'no',
                start: ms(i * 100),
                end: ms(i * 100 + 100),
                confidence: 1,
                paragraph: i == 0,
              ),
          ],
        ),
      );
      p.uiState.setSelectedComp(comp);
      await tester.pumpWidget(hostPanel(
        child: const TranscriptPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await settleFrb(tester,
          until: () => find
              .byKey(const ValueKey('transcript-page'))
              .evaluate()
              .isNotEmpty);
      p.uiState.activePane.value = Panel.transcript.pane();
      final paragraph = find.byWidgetPredicate(
          (w) => w is CustomPaint && w.painter is TranscriptParagraphPainter);
      final word = tester.getTopLeft(paragraph) +
          (tester.widget<CustomPaint>(paragraph).painter!
                  as TranscriptParagraphPainter)
              .paragraph
              .rectsOf(2)
              .first
              .center;
      await tester.tapAt(word);
      await tester.pump(const Duration(milliseconds: 50));
      await tester.tapAt(word);
      await tester.pump();
      final box = find.byKey(const ValueKey('transcript-correct'));
      await tester.enterText(box, 'yes');

      await tester.runAsync(() => project.correctWords(edits: [
            BridgeWordsEdit(
                item: footage,
                at: 0,
                remove: 1,
                expected: const ['no'],
                texts: const []),
          ]));
      p.state.notifyDocumentChanged();
      await settleFrb(tester);
      expect(box, findsOneWidget);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      List<BridgeWord> words() => footage.transcript()!.words;
      await settleFrb(tester,
          until: () => words().any((w) => w.text == 'yes'));
      expect([for (final w in words()) (w.start.num / w.start.den, w.text)],
          [(0.1, 'no'), (0.2, 'yes'), (0.3, 'no')]);
    });

    testWidgets('only the file being heard is locked', (tester) async {
      final p = freshProject();
      final project = p.state.project!;
      final comp = project.newComposition(name: 'Talk');
      final heard = project.importFootage(path: _toneWavFile());
      final footage = project.importFootage(path: _toneWavFile());
      comp.addFootageLayer(footage: footage);
      BridgeRational ms(int n) => BridgeRational(num: n, den: 1000);
      footage.setTranscript(
        transcript: BridgeTranscript(
          language: 'en',
          stream: 0,
          model: 'test',
          speakers: const [],
          words: [
            for (final (i, text) in ['one', 'two', 'three'].indexed)
              BridgeWord(
                text: text,
                start: ms(i * 150),
                end: ms(i * 150 + 150),
                confidence: 1,
                paragraph: i == 0,
              ),
          ],
        ),
      );
      p.uiState.setSelectedComp(comp);
      await tester.pumpWidget(hostPanel(
        child: const TranscriptPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await settleFrb(tester,
          until: () =>
              find.byKey(const ValueKey('transcript-page')).evaluate().isNotEmpty);
      p.uiState.activePane.value = Panel.transcript.pane();
      final job = p.state.transcription.progress;
      addTearDown(() => job.value = null);

      Future<int> clipsAfterDeleting(FootageReference item) async {
        job.value = BridgeTranscribeEvent(
          item: '${item.internalid}',
          fraction: 0.5,
          stage: BridgeTranscribeStage.listening,
          speed: 1,
          remaining: 1,
        );
        await settleFrb(tester);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.home);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.delete);
        await settleFrb(tester);
        return comp.getLayers().single.getClips().length;
      }

      final whole = comp.getLayers().single.getClips().length;
      expect(await clipsAfterDeleting(footage), whole);
      expect(await clipsAfterDeleting(heard), 2,
          reason: 'the word in the middle has gone');
      job.value = null;
      await settleFrb(tester);
    });
  }, skip: !engineAvailable);
}

String _toneWavFile() {
  final dir = Directory.systemTemp.createTempSync('lumit-transcript');
  final file = File('${dir.path}/talk.wav');
  const rate = 8000;
  const samples = 4000;
  const dataBytes = samples * 2;
  final out = BytesBuilder();
  void ascii(String s) => out.add(s.codeUnits);
  void u16(int v) => out.add([v & 0xff, (v >> 8) & 0xff]);
  void u32(int v) =>
      out.add([v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff, (v >> 24) & 0xff]);
  ascii('RIFF');
  u32(36 + dataBytes);
  ascii('WAVE');
  ascii('fmt ');
  u32(16);
  u16(1);
  u16(1);
  u32(rate);
  u32(rate * 2);
  u16(2);
  u16(16);
  ascii('data');
  u32(dataBytes);
  final data = Uint8List(dataBytes);
  for (var i = 0; i < samples; i++) {
    final v = (i ~/ 9).isEven ? 12000 : -12000;
    data[i * 2] = v & 0xff;
    data[i * 2 + 1] = (v >> 8) & 0xff;
  }
  out.add(data);
  file.writeAsBytesSync(out.toBytes());
  return file.path;
}
