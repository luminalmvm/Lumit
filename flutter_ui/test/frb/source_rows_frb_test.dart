// The source rows on frb: what a layer is made of.
//
// Driven through the Effect controls panel, because the rows only appear for
// the kinds that have them and "which rows appear" is half of what they do.

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/widgets/controls.dart' show Caret, MenuRow;
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Source rows (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      // The Transform card is off by default; this file asserts it
      // sits beside the Source card, so it asks for it.
      (p.uiState as LumitUiState)
          .workspace
          .interface
          .transformInEffectControls = true;
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(520, 700),
      ));
      await tester.pump();
    }

    testWidgets('a text layer can be retyped and resized in the shared controls',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.selectedLayer.value = text;
      await mount(tester, p);

      // A kicker now, which Studio draws as written.
      expect(find.text('Source'), findsOneWidget);
      expect(find.byKey(const ValueKey('src-text')), findsOneWidget);

      await tester.enterText(find.byKey(const ValueKey('src-text')), 'Hello');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(text.getText()!.text, 'Hello',
          reason: 'the words reached the document');

      final size = find.byKey(const ValueKey('text-size'));
      await tester.ensureVisible(size);
      await tester.tap(size);
      await tester.pump();
      await tester.enterText(find.byType(EditableText).last, '96');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(text.getText()!.size, 96);

      text.setText(document: text.getText()!.copyWith(text: 'Goodbye'));
      p.state.notifyDocumentChanged();
      await tester.pump();
      expect(
          tester
              .widget<EditableText>(find.descendant(
                  of: find.byKey(const ValueKey('src-text')),
                  matching: find.byType(EditableText)))
              .controller
              .text,
          'Goodbye');
    });

    testWidgets('timecode text takes a typed rate, its list and its word',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer()..startTextNumber(frame: 0);
      p.uiState.selectedLayer.value = text;
      await mount(tester, p);
      final format = find.byKey(const ValueKey('src-number-format'));
      await tester.ensureVisible(format);
      await tester.tap(format);
      await tester.pumpAndSettle();
      await tester.tap(find.text(l10n.sourceTextTimecode).last);
      await tester.pumpAndSettle();

      final box = find.byKey(const ValueKey('src-number-rate'));
      final editor =
          find.descendant(of: box, matching: find.byType(EditableText));
      (int, int) rate() {
        final n = text.getText()!.number!;
        return (n.rateNum, n.rateDen);
      }

      Future<void> type(String said) async {
        await tester.ensureVisible(box);
        await tester.tapAt(tester.getTopLeft(box) + const Offset(10, 8),
            kind: PointerDeviceKind.mouse);
        await tester.pumpAndSettle();
        await tester.enterText(editor, said);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pumpAndSettle();
        expect(editor, findsNothing);
      }

      expect(rate(), (0, 0));
      await type('12.5');
      expect(rate(), (25, 2));
      await type('composition');
      expect(rate(), (0, 0));
      await tester.tap(find.descendant(of: box, matching: find.byType(Caret)),
          kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      await tester.tap(find.descendant(
          of: find.byType(MenuRow), matching: find.text('29.97')));
      await tester.pumpAndSettle();
      expect(rate(), (30000, 1001));
      expect(editor, findsNothing);
    });

    testWidgets('typing into words on two lines keeps the lines',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      text.setText(document: text.getText()!.copyWith(text: 'One\nTwo'));
      p.uiState.selectedLayer.value = text;
      await mount(tester, p);
      await tester.enterText(
          find.byKey(const ValueKey('src-text')), 'One\nTwos');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(text.getText()!.text, 'One\nTwos');
    });

    testWidgets('words typed before a press on the ruler key the frame left',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      p.uiState.selectedLayer.value = text;
      text.startTextKeys(frame: 0);
      final before = text.textAt(frame: 30);
      text.setTextKeyAt(frame: 30, text: before);
      await mount(tester, p);
      await tester.enterText(find.byKey(const ValueKey('src-text')), 'Hello');
      p.uiState.scrubTo(30);
      FocusManager.instance.primaryFocus?.unfocus();
      await tester.pump();
      expect(text.textAt(frame: 0), 'Hello');
      expect(text.textAt(frame: 30), before);
    });

    testWidgets('a text layer runs its words along one of its masks',
        (tester) async {
      final p = withComp();
      final text = p.comp.addTextLayer();
      text.addMask(
        mask: BridgeMask(
          id: UuidValue.fromString(const Uuid().v4()),
          name: 'Arc',
          vertices: const [
            BridgeVertex(
                x: 0, y: 40, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            BridgeVertex(
                x: 200, y: 40, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
          ],
          closed: false,
          inverted: false,
          opacity: const BridgeScalar.static_(100),
          mode: BridgeMaskMode.none,
          feather: const BridgeScalar.static_(0),
          vertexFeather: const [],
          expansion: const BridgeScalar.static_(0),
          pathKeys: const [],
        ),
      );
      p.uiState.selectedLayer.value = text;
      await mount(tester, p);

      expect(text.getText()!.path, isNull);
      expect(find.byKey(const ValueKey('src-text-path-offset')), findsNothing);

      await tester.tap(find.byKey(const ValueKey('src-text-path')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Arc').last);
      await tester.pumpAndSettle();

      expect(text.getText()!.path, text.getMasks().single.id,
          reason: 'the picked mask reached the document');
      expect(find.byKey(const ValueKey('src-text-path-offset')), findsOneWidget,
          reason: 'a curve to slide along brings the dial with it');

      await tester.tap(find.byKey(const ValueKey('src-text-path-offset')));
      await tester.pump();
      await tester.enterText(find.byType(EditableText).last, '25');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(
          (text.getText()!.pathOffset as BridgeScalar_Static).field0, 25);

      await tester.enterText(find.byKey(const ValueKey('src-text')), 'Lumit');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(text.getText()!.path, isNotNull,
          reason: 'a retype must not straighten the line');
    });

  }, skip: !engineAvailable);
}
