
import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/vector_export_frb.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Lottie and SVG window (frb)', () {
    Future<({LumitState state, LumitUiState uiState, LayerReference solid})>
        open(WidgetTester tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final solid = comp.addSolidLayer()..addEffect(name: 'glow');
      p.uiState.setSelectedComp(comp);
      await tester.pumpWidget(hostPanel(
        size: const Size(1200, 800),
        child: Builder(
          builder: (context) => HouseButton(
            key: const ValueKey<String>('open'),
            onPressed: () => showVectorExportFrb(context),
            child: const Text('open'),
          ),
        ),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.tap(find.byKey(const ValueKey<String>('open')));
      await tester.pump();
      expect(find.text(l10n.vectorTitle), findsOneWidget);
      // The first export of a project stands up its worker, so this waits as
      // long as a first frame does.
      await settleFrb(tester,
          maxRounds: coldWorkerRounds,
          until: () =>
              find.byKey(const ValueKey<String>('vector-left-out')).evaluate().isNotEmpty);
      return (state: p.state, uiState: p.uiState, solid: solid);
    }

    testWidgets('the window shows the check, the size and plays the file',
        (tester) async {
      await open(tester);

      expect(find.text(l10n.vectorOutcomeLeftOut), findsOneWidget);
      expect(find.text(l10n.vectorReasonEffect('Glow')), findsOneWidget,
          reason: 'the glow is named as left out, in the reader\'s words');
      final summary = tester.widget<Text>(
          find.byKey(const ValueKey<String>('vector-summary')));
      expect(summary.data, contains(l10n.unitKb),
          reason: 'the footer says how big the file is');

      num frame() => tester
          .widget<DragValueField>(
              find.byKey(const ValueKey<String>('vector-frame')))
          .value;
      expect(frame(), 0);
      await tester.tap(find.byKey(const ValueKey<String>('vector-play')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(frame(), isNot(0),
          reason: 'play moves the frame, which is the player\'s own clock');
    });

    testWidgets('a typed rate is still there when the window opens again',
        (tester) async {
      await open(tester);
      final box = find.byKey(const ValueKey<String>('vector-rate'));
      Finder reads(String text) => find.descendant(
          of: box, matching: find.text(text, findRichText: true));
      expect(reads(l10n.sourceTextRateComp), findsOneWidget);
      await tester.tapAt(tester.getTopLeft(box) + const Offset(12, 10),
          kind: PointerDeviceKind.mouse);
      await tester.pump();
      await tester.enterText(
          find.descendant(of: box, matching: find.byType(EditableText)), '15');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey<String>('vector-summary')),
          kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      expect(reads('15'), findsOneWidget);

      final dir = Directory.systemTemp.createTempSync('lumit-vector');
      addTearDown(() => dir.deleteSync(recursive: true));
      final file = File('${dir.path}/logo.json');
      await tester.enterText(
          find.descendant(
              of: find.byKey(const ValueKey<String>('vector-path')),
              matching: find.byType(EditableText)),
          file.path);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey<String>('vector-export')));
      await settleFrb(tester, until: file.existsSync);

      await tester.tap(find.byKey(const ValueKey<String>('vector-close')));
      await tester.pump();
      expect(box, findsNothing);
      await tester.tap(find.byKey(const ValueKey<String>('open')));
      await tester.pump();
      expect(reads('15'), findsOneWidget);
      expect(reads(l10n.sourceTextRateComp), findsNothing);
    });

    testWidgets('the window closes with its project', (tester) async {
      final p = await open(tester);
      p.state.newProject();
      await settleFrb(tester);
      expect(find.text(l10n.vectorTitle), findsNothing);
      expect(tester.takeException(), isNull);
    });

    testWidgets('a closed window no longer follows the playhead',
        (tester) async {
      final p = await open(tester);
      await tester.tap(find.byKey(const ValueKey<String>('vector-follow')));
      await tester.pump();
      p.uiState.playheadFrame.value = 6;
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey<String>('vector-close')));
      await tester.pumpAndSettle();
      expect(find.text(l10n.vectorTitle), findsNothing);
      p.uiState.playheadFrame.value = 12;
      expect(tester.takeException(), isNull);
    });

    testWidgets('the window closes with its composition', (tester) async {
      final p = await open(tester);
      p.state.project!.getItems().first.delete();
      await settleFrb(tester,
          until: () => find.text(l10n.vectorTitle).evaluate().isEmpty);
      expect(find.text(l10n.vectorTitle), findsNothing);
      expect(tester.takeException(), isNull);
    });

    testWidgets('a name typed without an ending gets one', (tester) async {
      await open(tester);
      final field = find.descendant(
          of: find.byKey(const ValueKey<String>('vector-path')),
          matching: find.byType(EditableText));
      await tester.enterText(field, '/films/logo.v2');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(tester.widget<EditableText>(field).controller.text,
          '/films/logo.v2.json');
    });

    testWidgets('a file already there is asked about', (tester) async {
      await open(tester);
      final dir = Directory.systemTemp.createTempSync('lumit-vector');
      addTearDown(() => dir.deleteSync(recursive: true));
      final file = File('${dir.path}/logo.json')..writeAsStringSync('mine');
      await tester.enterText(
          find.descendant(
              of: find.byKey(const ValueKey<String>('vector-path')),
              matching: find.byType(EditableText)),
          file.path);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();

      Future<void> export(String? answer) async {
        await tester.tap(find.byKey(const ValueKey<String>('vector-export')));
        await tester.pump();
        expect(file.readAsStringSync(), 'mine');
        expect(find.text(l10n.exportOverwriteQuestion('logo.json')),
            answer == null ? findsNothing : findsOneWidget);
        if (answer == null) return;
        tester.takeException();
        await tester.tap(find.text(answer));
        await tester.pump();
      }

      await export(l10n.exportKeepBoth);
      final beside = File('${dir.path}/logo_2.json');
      await settleFrb(tester, until: beside.existsSync);
      expect(beside.existsSync(), isTrue);
      expect(file.readAsStringSync(), 'mine');
      await export(null);
    });

    testWidgets('a place selects its layer', (tester) async {
      final p = await open(tester);
      expect(p.uiState.selectedLayer.value, isNull);

      final place = find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').startsWith('Scene › '));
      expect(place, findsWidgets);
      await tester.tap(place.first);
      await tester.pump();

      expect(p.uiState.selectedLayer.value?.internallayerId,
          p.solid.internallayerId);
      expect(find.text(l10n.vectorTitle), findsOneWidget,
          reason: 'the window stays up: it is modeless');
    });
  }, skip: !engineAvailable);
}
