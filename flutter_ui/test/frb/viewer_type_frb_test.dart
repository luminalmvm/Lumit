
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/text_animation_presets.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart' show LayerBox;
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_type.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/expressions.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/tools.dart';

import 'frb_test_support.dart';

const _words = 'Hello, this is a text';
const _size = 72.0;

BridgeTextBlock _measured() => measureText(
      text: _words,
      size: _size,
      style: plainTextStyle,
      paragraph: plainParagraphStyle,
      animated: false,
      boxed: false,
    );

void main() {
  setUpAll(initEngineForTests);

  ({
    LumitState state,
    LumitUiState uiState,
    CompositionReference comp,
    LayerReference layer,
  }) withLine() {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addTextLayerAt(
      document: const BridgeTextDocument(
        style: plainTextStyle,
        paragraph: plainParagraphStyle,
        text: _words,
        size: _size,
        fill: BridgeColourRgba(r: 1, g: 1, b: 1, a: 1),
        pathOffset: BridgeScalar.static_(0),
        animators: [],
      ),
      x: 400,
      y: 500,
    );
    p.uiState.setSelectedComp(comp);
    p.uiState.tools.select(ToolMode.typeHorizontal);
    p.uiState.model.refresh();
    return (state: p.state, uiState: p.uiState, comp: comp, layer: layer);
  }

  Future<void> mount(WidgetTester tester, dynamic p) async {
    await tester.pumpWidget(hostPanel(
      child: const ViewerPanelFrb(),
      state: p.state as LumitState,
      uiState: p.uiState as LumitUiState,
      size: const Size(900, 600),
    ));
    await tester.pump();
  }

  LayerBox boxOf(WidgetTester tester, LayerReference layer) => tester
      .widget<ViewerTypeLayer>(find.byType(ViewerTypeLayer))
      .boxes
      .firstWhere((b) => b.id == layer.internallayerId);

  Offset screenOf(WidgetTester tester, LayerBox box, double x, double y) =>
      tester.getTopLeft(find.byType(ViewerTypeLayer)) + box.map.toScreen(x, y);

  Offset gap(WidgetTester tester, LayerBox box, int i) {
    final line = _measured().lines.first;
    return screenOf(tester, box, line.carets[i], line.baseline - _size * 0.3);
  }

  TextEditingController field(WidgetTester tester) =>
      tester.widget<EditableText>(find.byType(EditableText)).controller;

  group('Type tool (frb)', () {
    testWidgets('a preset range stays visible with the Type tool',
        (tester) async {
      final p = withLine();
      p.uiState.setSelection([p.layer]);
      await mount(tester, p);
      final offset = find.byKey(const ValueKey('viewer-range-0-0-offset'));
      expect(offset, findsNothing);
      expect(addTextPreset(p.layer, TextAnimationPreset.fadeByLetter, p.comp, 0),
          isTrue);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();

      expect(offset, findsOneWidget);
      List<BridgeKeyframe> keys() =>
          (p.layer.getText()!.animators.single.selector.offset
                  as BridgeScalar_Keyframed)
              .field0;
      final before = keys();
      p.uiState.scrubTo(p.comp.fps().round() ~/ 2);
      await tester.pumpAndSettle();
      final drag = await tester.startGesture(tester.getCenter(offset),
          kind: PointerDeviceKind.mouse);
      for (var i = 0; i < 6; i++) {
        await drag.moveBy(const Offset(5, 0));
        await tester.pump();
      }
      await drag.up();
      await tester.pump();
      expect(keys(), hasLength(before.length + 1));
      expect(keys().first.value, before.first.value);
      expect(keys().last.value, before.last.value);
    });

    testWidgets('the box round a line is the line the engine draws',
        (tester) async {
      final p = withLine();
      await mount(tester, p);

      final block = _measured();
      final line = block.lines.first;
      final box = boxOf(tester, p.layer);
      expect(box.bounds.width, block.width,
          reason: 'the raster the engine draws the words into');
      expect(box.bounds.height, block.height);
      expect(box.bounds.width, lessThan(_words.length * _size * 0.5 * 0.9),
          reason: 'well inside the old half-a-size-per-letter estimate');
      expect(line.carets.length, _words.length + 1);
      expect(line.carets.last, closeTo(block.width, 1),
          reason: 'the caret after the last letter is on the box\'s edge');
    });

    testWidgets(
        'a click into a finished line takes the keyboard at once, with the'
        ' caret where it landed', (tester) async {
      final p = withLine();
      await mount(tester, p);

      await tester.tapAt(gap(tester, boxOf(tester, p.layer), 4));
      await tester.pump();

      expect(FocusManager.instance.primaryFocus?.debugLabel, 'Type tool',
          reason: 'one click: the next letter typed is text, not a shortcut');
      expect(field(tester).selection, const TextSelection.collapsed(offset: 4),
          reason: 'the caret goes in the gap clicked, not after the line');
      // As Windows, since a desktop field selects all its text on focus.
    }, variant: TargetPlatformVariant.only(TargetPlatform.windows));

    testWidgets('typing into keyed words stops playback on the word shown',
        (tester) async {
      final p = withLine();
      p.layer.startTextKeys(frame: 0);
      p.uiState.model.refresh();
      await mount(tester, p);
      p.uiState.playing.value = true;
      await tester.tapAt(gap(tester, boxOf(tester, p.layer), 4));
      expect(p.uiState.playing.value, isFalse);
      await tester.pump(kDoubleTapTimeout);
    });

    testWidgets('typing over an expression on keyed words shows what is typed',
        (tester) async {
      final p = withLine();
      p.layer.startTextKeys(frame: 0);
      setTextExpression(
          layer: p.layer,
          expression: '"driven"',
          language: textExpressionLanguage(layer: p.layer));
      p.uiState.model.refresh();
      await mount(tester, p);
      viewerTypeEditRequest = null;
      await tester.tapAt(gap(tester, boxOf(tester, p.layer), 1));
      await tester.pump(kDoubleTapTimeout);
      field(tester).text = 'Typed';
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(p.layer.shownTextAt(frame: 0).words, 'Typed');
      p.state.project!.undo();
      expect(p.layer.shownTextAt(frame: 0).words, 'driven');
    });

    testWidgets('Command with an arrow or Backspace goes by the line',
        (tester) async {
      final p = withLine();
      await mount(tester, p);
      await tester.tapAt(gap(tester, boxOf(tester, p.layer), 4));
      await tester.pump(kDoubleTapTimeout);
      field(tester).selection = const TextSelection.collapsed(offset: 4);
      Future<int> press(LogicalKeyboardKey key) async {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.metaLeft);
        await tester.sendKeyEvent(key);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.metaLeft);
        await tester.pump();
        return field(tester).selection.extentOffset;
      }

      expect(await press(LogicalKeyboardKey.arrowRight), _words.length);
      expect(await press(LogicalKeyboardKey.arrowLeft), 0);
      field(tester).selection = const TextSelection.collapsed(offset: 7);
      expect(await press(LogicalKeyboardKey.backspace), 0);
      expect(field(tester).text, _words.substring(7));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
    }, variant: TargetPlatformVariant.only(TargetPlatform.macOS));

    testWidgets('dragging across the words selects them, and pans nothing',
        (tester) async {
      final p = withLine();
      await mount(tester, p);
      final box = boxOf(tester, p.layer);
      Rect picture() =>
          tester.widget<ViewerTypeLayer>(find.byType(ViewerTypeLayer)).fitted;
      final before = picture();

      final drag = await tester.startGesture(gap(tester, box, 0),
          kind: PointerDeviceKind.mouse, buttons: kPrimaryButton);
      await tester.pump();
      await drag.moveTo(gap(tester, box, 2));
      await tester.pump();
      await drag.moveTo(gap(tester, box, 5));
      await tester.pump();
      await drag.up();
      await tester.pump();

      expect(field(tester).selection,
          const TextSelection(baseOffset: 0, extentOffset: 5));
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'Type tool');
      expect(picture(), before,
          reason: 'a drag on the words is a selection, not a pan');
    });

    testWidgets('a double-click selects a word, a triple-click the line',
        (tester) async {
      final p = withLine();
      await mount(tester, p);
      final at = gap(tester, boxOf(tester, p.layer), 8);

      await tester.tapAt(at);
      await tester.pump(const Duration(milliseconds: 50));
      await tester.tapAt(at);
      await tester.pump(const Duration(milliseconds: 50));
      expect(field(tester).selection,
          const TextSelection(baseOffset: 7, extentOffset: 11));

      await tester.tapAt(at);
      await tester.pump(const Duration(milliseconds: 50));
      expect(field(tester).selection,
          const TextSelection(baseOffset: 0, extentOffset: _words.length));
      await tester.pump(const Duration(seconds: 1));
    });

    testWidgets('Shift-click stretches the selection from the caret',
        (tester) async {
      final p = withLine();
      await mount(tester, p);
      final box = boxOf(tester, p.layer);

      await tester.tapAt(gap(tester, box, 2));
      await tester.pump(const Duration(seconds: 1));
      await simulateKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tapAt(gap(tester, box, 7));
      await simulateKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();

      expect(field(tester).selection,
          const TextSelection(baseOffset: 2, extentOffset: 7));
    });

    testWidgets(
        'Shift+Enter breaks the line, the arrows move by the engine\'s lines,'
        ' and the style survives the edit', (tester) async {
      final p = withLine();
      final styled = p.layer.getText()!;
      p.layer.setText(
        document: styled.copyWith(
            style: styled.style.copyWith(tracking: 40)),
      );
      p.uiState.model.refresh();
      await mount(tester, p);

      final document = p.layer.getText()!;
      final line = measureText(
        text: document.text,
        size: document.size,
        style: document.style,
        paragraph: document.paragraph,
        animated: false,
        boxed: false,
      ).lines.first;
      await tester.tapAt(screenOf(tester, boxOf(tester, p.layer),
          line.carets[5], line.baseline - _size * 0.3));
      await tester.pump(const Duration(seconds: 1));
      expect(field(tester).selection, const TextSelection.collapsed(offset: 5));

      await simulateKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await simulateKeyDownEvent(LogicalKeyboardKey.enter);
      await simulateKeyUpEvent(LogicalKeyboardKey.enter);
      await simulateKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      expect(field(tester).text, 'Hello\n, this is a text');
      expect(field(tester).selection, const TextSelection.collapsed(offset: 6),
          reason: 'the caret starts the new line');

      await simulateKeyDownEvent(LogicalKeyboardKey.arrowUp);
      await simulateKeyUpEvent(LogicalKeyboardKey.arrowUp);
      expect(field(tester).selection, const TextSelection.collapsed(offset: 0));
      await simulateKeyDownEvent(LogicalKeyboardKey.end);
      await simulateKeyUpEvent(LogicalKeyboardKey.end);
      expect(field(tester).selection, const TextSelection.collapsed(offset: 5));
      await simulateKeyDownEvent(LogicalKeyboardKey.arrowDown);
      await simulateKeyUpEvent(LogicalKeyboardKey.arrowDown);
      expect(field(tester).selection.baseOffset, greaterThan(6),
          reason: 'down a line, at about the same x');

      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      final written = p.layer.getText()!;
      expect(written.text, 'Hello\n, this is a text');
      expect(written.style.tracking, 40);
      expect(
          measureText(
            text: written.text,
            size: written.size,
            style: written.style,
            paragraph: written.paragraph,
            animated: false,
            boxed: false,
          ).lines.length,
          2);
      await tester.pump(const Duration(seconds: 1));
    }, variant: TargetPlatformVariant.only(TargetPlatform.windows));
  });
}
